// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! WebSocket transport: JSON text frames carrying [`Message`]s.

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, accept_async, connect_async};

use crate::Message;

/// Transport errors.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// WebSocket failure.
    #[error("Connection error: {0}")]
    Ws(#[from] tokio_tungstenite::tungstenite::Error),
    /// Network failure.
    #[error("Network error: {0}")]
    Io(#[from] std::io::Error),
    /// The other side closed the connection.
    #[error("The connection closed.")]
    Closed,
}

/// One side of a connection, split into a sender and a receiver of messages.
pub struct Connection {
    /// Send messages here.
    pub tx: mpsc::UnboundedSender<Message>,
    /// Messages arrive here. Ends when the connection closes. Frames that are not valid
    /// messages arrive as `Err` with the text, so the receiver can answer with an error.
    pub rx: mpsc::UnboundedReceiver<Result<Message, String>>,
}

fn spawn<S>(ws: WebSocketStream<S>) -> Connection
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
    let (in_tx, in_rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            let Ok(text) = serde_json::to_string(&m) else { continue };
            if sink.send(Frame::text(text)).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    tokio::spawn(async move {
        while let Some(frame) = stream.next().await {
            let text = match frame {
                Ok(Frame::Text(t)) => t.to_string(),
                Ok(Frame::Close(_)) | Err(_) => break,
                Ok(_) => continue,
            };
            let parsed = serde_json::from_str::<Message>(&text).map_err(|e| format!("Not a valid message: {e}"));
            if in_tx.send(parsed).is_err() {
                break;
            }
        }
    });
    Connection { tx: out_tx, rx: in_rx }
}

/// Accepts one WebSocket connection on an accepted TCP stream.
pub async fn accept(stream: TcpStream) -> Result<Connection, TransportError> {
    let _ = stream.set_nodelay(true);
    Ok(spawn(accept_async(stream).await?))
}

/// Binds a listener.
pub async fn listen(addr: &str) -> Result<TcpListener, TransportError> {
    Ok(TcpListener::bind(addr).await?)
}

/// Connects to a server, for example `ws://192.168.1.20:8650`.
pub async fn connect(url: &str) -> Result<Connection, TransportError> {
    let (ws, _) = connect_async(url).await?;
    if let MaybeTlsStream::Plain(s) = ws.get_ref() {
        let _ = s.set_nodelay(true);
    }
    Ok(spawn(ws))
}
