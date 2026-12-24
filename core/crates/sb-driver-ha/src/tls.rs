// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Encrypted connections (wss). The server's certificate is always checked: against the
//! computer's own trusted roots, or against a certificate file for a home-made certificate.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};

/// How to reach Home Assistant over TLS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tls {
    /// The host name the certificate must be for, for example home.example.com.
    pub host: String,
    /// A PEM file to trust instead of the computer's roots: either Home Assistant's own
    /// certificate, or the authority that signed it.
    pub cert_file: Option<PathBuf>,
}

/// Accepts a certificate that is exactly one of `pinned`, and otherwise checks as usual.
///
/// The exact match is needed because home-made certificates are usually marked as an
/// authority, which the usual check refuses to accept from a server.
#[derive(Debug)]
struct PinnedOr {
    pinned: Vec<CertificateDer<'static>>,
    usual: Arc<WebPkiServerVerifier>,
}

impl ServerCertVerifier for PinnedOr {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if self.pinned.iter().any(|c| c == end_entity) {
            return Ok(ServerCertVerified::assertion());
        }
        self.usual
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    // The server must still prove it holds the certificate's key.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.usual.supported_verify_schemes()
    }
}

/// The TLS settings for a connection. Errors are speakable.
pub fn client_config(cert_file: Option<&Path>) -> Result<Arc<ClientConfig>, String> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    let Some(file) = cert_file else {
        // iOS has no certificate files to read, so it asks the system to check certificates.
        #[cfg(target_os = "ios")]
        {
            use rustls_platform_verifier::BuilderVerifierExt;
            return Ok(Arc::new(
                builder
                    .with_platform_verifier()
                    .map_err(|e| e.to_string())?
                    .with_no_client_auth(),
            ));
        }
        #[cfg(not(target_os = "ios"))]
        {
            let mut roots = RootCertStore::empty();
            roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            if roots.is_empty() {
                return Err(
                    "This computer has no trusted certificates. Name Home Assistant's own in cert_file.".into(),
                );
            }
            return Ok(Arc::new(builder.with_root_certificates(roots).with_no_client_auth()));
        }
    };
    let verifier = pinned(file, provider)?;
    Ok(Arc::new(
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth(),
    ))
}

fn pinned(file: &Path, provider: Arc<CryptoProvider>) -> Result<PinnedOr, String> {
    let bad = || format!("The certificate file {} has no usable certificate.", file.display());
    let pinned: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(file)
        .map_err(|_| format!("Could not read the certificate file {}.", file.display()))?
        .collect::<Result<_, _>>()
        .map_err(|_| bad())?;
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(pinned.iter().cloned());
    let usual = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
        .build()
        .map_err(|_| bad())?;
    Ok(PinnedOr { pinned, usual })
}
