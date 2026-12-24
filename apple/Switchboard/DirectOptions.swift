// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

// Settings for a whole generic device (the options of spec/generic-drivers.md), saved with the
// device and passed to the core as JSON. An empty field is not sent, so the profile's value or
// the default applies. Passwords and tokens are never here: they stay in the keychain.

struct SavedHeader: Codable, Identifiable, Equatable {
    let uid = UUID()
    var name = ""
    var value = ""
    enum CodingKeys: String, CodingKey { case name, value }
    var id: UUID { uid }
}

struct SavedOptions: Codable, Equatable {
    var pollMs = ""
    var timeoutMs = ""
    /// "" (not set), lf, crlf, cr, none (each chunk is a message) or custom.
    var delimiter = ""
    var delimiterCustom = ""
    var binary = false
    var listenPort = ""
    var path = ""
    var headers: [SavedHeader] = []
    /// "" for UDP, or size or slip for OSC over TCP.
    var oscFraming = ""
    var tls = false
    var username = ""
    var clientId = ""
    /// "" for none, or bearer, basic, pjlink.
    var auth = ""
    /// Settings a profile has that this screen has no field for, such as keepalive, as JSON
    /// text. They are kept and sent unchanged.
    var extraJson = ""

    init() {}

    /// From the options of a pasted profile: what it sets is filled in, what has no field is kept.
    init(profile o: [String: Any]) {
        func str(_ k: String) -> String? {
            if let n = o[k] as? Int { return String(n) }
            return o[k] as? String
        }
        pollMs = str("poll_ms") ?? ""
        timeoutMs = str("timeout_ms") ?? ""
        listenPort = str("listen_port") ?? ""
        path = o["path"] as? String ?? ""
        oscFraming = o["osc_framing"] as? String ?? ""
        username = o["username"] as? String ?? ""
        clientId = o["client_id"] as? String ?? ""
        auth = o["auth"] as? String ?? ""
        binary = o["binary"] as? Bool ?? false
        tls = o["tls"] as? Bool ?? false
        if let d = o["delimiter"] as? String {
            switch d {
            case "\n": delimiter = "lf"
            case "\r\n": delimiter = "crlf"
            case "\r": delimiter = "cr"
            case "": delimiter = "none"
            default: delimiter = "custom"; delimiterCustom = d.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\n", with: "\\n").replacingOccurrences(of: "\r", with: "\\r").replacingOccurrences(of: "\t", with: "\\t")
            }
        }
        if let h = o["headers"] as? [String: String] {
            headers = h.keys.sorted().map { var x = SavedHeader(); x.name = $0; x.value = h[$0] ?? ""; return x }
        }
        let known: Set = ["poll_ms", "timeout_ms", "listen_port", "path", "osc_framing", "username", "client_id", "auth", "binary", "tls", "delimiter", "headers", "cert_file"]
        let rest = o.filter { !known.contains($0.key) }
        if !rest.isEmpty, let data = try? JSONSerialization.data(withJSONObject: rest, options: [.sortedKeys]) {
            extraJson = String(data: data, encoding: .utf8) ?? ""
        }
    }

    // Lists saved before an option existed lack its key.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        func s(_ k: CodingKeys) throws -> String { try c.decodeIfPresent(String.self, forKey: k) ?? "" }
        pollMs = try s(.pollMs); timeoutMs = try s(.timeoutMs); delimiter = try s(.delimiter)
        delimiterCustom = try s(.delimiterCustom); extraJson = try s(.extraJson); listenPort = try s(.listenPort); path = try s(.path)
        oscFraming = try s(.oscFraming); username = try s(.username); clientId = try s(.clientId); auth = try s(.auth)
        binary = try c.decodeIfPresent(Bool.self, forKey: .binary) ?? false
        tls = try c.decodeIfPresent(Bool.self, forKey: .tls) ?? false
        headers = try c.decodeIfPresent([SavedHeader].self, forKey: .headers) ?? []
    }

    static let delimiterChoices = ["", "lf", "crlf", "cr", "none", "custom"]

    static func delimiterTitle(_ d: String) -> String {
        switch d {
        case "": "Not set"
        case "lf": "A new line"
        case "crlf": "Carriage return and new line"
        case "cr": "A carriage return"
        case "none": "Each chunk that arrives is one message"
        case "custom": "Other text"
        default: d
        }
    }

    static func framingTitle(_ f: String) -> String {
        switch f {
        case "": "UDP, the usual"
        case "size": "OSC over TCP, length in front (OSC 1.0)"
        case "slip": "OSC over TCP, SLIP (OSC 1.1)"
        default: f
        }
    }

    static func authTitle(_ a: String) -> String {
        switch a {
        case "": "None"
        case "bearer": "Bearer token"
        case "basic": "User name and password"
        case "pjlink": "PJLink password"
        default: a
        }
    }

    /// Which settings a driver has.
    struct Applies {
        let delimiter, binary, listenPort, framing, path, headers, tls, mqtt, auth: Bool
        let authChoices: [String]
        var usernameShown: Bool { mqtt || auth }
    }

    static func applies(_ driver: String) -> Applies {
        Applies(
            delimiter: driver == "tcp" || driver == "websocket",
            binary: driver == "tcp" || driver == "udp",
            listenPort: driver == "osc" || driver == "udp",
            framing: driver == "osc",
            path: driver == "websocket" || driver == "http",
            headers: driver == "http",
            tls: ["http", "websocket", "mqtt"].contains(driver),
            mqtt: driver == "mqtt",
            auth: driver == "http" || driver == "tcp",
            authChoices: driver == "http" ? ["", "bearer", "basic"] : driver == "tcp" ? ["", "pjlink"] : []
        )
    }

    /// Text typed with backslash escapes, as the core wants it: \n, \r, \t and \\.
    static func unescaped(_ s: String) -> String {
        var out = ""
        var it = s.makeIterator()
        while let ch = it.next() {
            guard ch == "\\", let n = it.next() else { out.append(ch); continue }
            switch n {
            case "n": out.append("\n")
            case "r": out.append("\r")
            case "t": out.append("\t")
            case "\\": out.append("\\")
            default: out.append(ch); out.append(n)
            }
        }
        return out
    }

    /// The options as JSON text for the core (empty for none), or the first mistake in words.
    /// `certPath` is a trusted certificate file already saved for this device, if any.
    func jsonText(driver: String, certPath: String?, hasSecret: Bool) -> Result<String, ControlProblem> {
        let a = Self.applies(driver)
        var d: [String: Any] = [:]
        func whole(_ text: String, _ key: String, _ title: String, min: Int, max: Int) -> ControlProblem? {
            let t = text.trimmingCharacters(in: .whitespaces)
            if t.isEmpty { return nil }
            guard let n = Int(t), n >= min, n <= max else {
                return ControlProblem("\(title) must be a whole number from \(min) to \(max).")
            }
            d[key] = n
            return nil
        }
        if let e = whole(pollMs, "poll_ms", "How often to ask for values", min: 100, max: 3_600_000) { return .failure(e) }
        if let e = whole(timeoutMs, "timeout_ms", "How long to wait", min: 1, max: 3_600_000) { return .failure(e) }
        if a.listenPort, let e = whole(listenPort, "listen_port", "The port to listen on", min: 1, max: 65535) { return .failure(e) }
        if a.delimiter, !delimiter.isEmpty {
            switch delimiter {
            case "lf": d["delimiter"] = "\n"
            case "crlf": d["delimiter"] = "\r\n"
            case "cr": d["delimiter"] = "\r"
            case "none": d["delimiter"] = ""
            default:
                if delimiterCustom.isEmpty { return .failure(ControlProblem("Type the text that ends a message, or choose another delimiter.")) }
                d["delimiter"] = Self.unescaped(delimiterCustom)
            }
        }
        if a.binary, binary { d["binary"] = true }
        if a.framing, !oscFraming.isEmpty { d["osc_framing"] = oscFraming }
        if a.path, !path.trimmingCharacters(in: .whitespaces).isEmpty { d["path"] = path.trimmingCharacters(in: .whitespaces) }
        if a.headers {
            var h: [String: String] = [:]
            for x in headers {
                let n = x.name.trimmingCharacters(in: .whitespaces)
                if n.isEmpty { return .failure(ControlProblem("Give every header a name.")) }
                h[n] = x.value
            }
            if !h.isEmpty { d["headers"] = h }
        }
        if a.tls, tls {
            d["tls"] = true
            if let certPath { d["cert_file"] = certPath }
        }
        if a.mqtt {
            if !clientId.trimmingCharacters(in: .whitespaces).isEmpty { d["client_id"] = clientId.trimmingCharacters(in: .whitespaces) }
        }
        if a.usernameShown, !username.trimmingCharacters(in: .whitespaces).isEmpty {
            d["username"] = username.trimmingCharacters(in: .whitespaces)
        }
        if a.auth, !auth.isEmpty, a.authChoices.contains(auth) {
            d["auth"] = auth
            if auth == "basic", username.trimmingCharacters(in: .whitespaces).isEmpty {
                return .failure(ControlProblem("Sign in with a user name and password needs a user name."))
            }
            if auth != "pjlink", !hasSecret {
                return .failure(ControlProblem("Sign-in needs the password or token filled in."))
            }
        }
        if !extraJson.isEmpty, let data = extraJson.data(using: .utf8),
           let more = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            for (k, v) in more where d[k] == nil { d[k] = v }
        }
        if d.isEmpty { return .success("") }
        guard let data = try? JSONSerialization.data(withJSONObject: d, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8) else {
            return .failure(ControlProblem("The settings could not be written."))
        }
        return .success(text)
    }
}

/// Trusted certificates for devices with a home-made one, kept as PEM files in the app's
/// Documents folder, one per device. The core reads the file by its full path.
enum DirectCerts {
    private static var folder: URL {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("Certs", isDirectory: true)
    }

    static func url(_ id: String) -> URL { folder.appendingPathComponent("\(id).pem") }

    /// The full path of this device's saved certificate, if there is one.
    static func path(_ id: String) -> String? {
        FileManager.default.fileExists(atPath: url(id).path) ? url(id).path : nil
    }

    static func read(_ id: String) -> String { (try? String(contentsOf: url(id), encoding: .utf8)) ?? "" }

    static func write(_ pem: String, for id: String) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try pem.write(to: url(id), atomically: true, encoding: .utf8)
    }

    static func remove(_ id: String) { try? FileManager.default.removeItem(at: url(id)) }

    /// Whether the text looks like a certificate, in words if not.
    static func problem(_ pem: String) -> String? {
        let t = pem.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.isEmpty { return nil }
        if !t.contains("-----BEGIN CERTIFICATE-----") || !t.contains("-----END CERTIFICATE-----") {
            return "The certificate text must start with BEGIN CERTIFICATE and end with END CERTIFICATE, each between rows of dashes."
        }
        return nil
    }
}

/// What a profile sets for the device, as sentences.
enum ProfileOptionsText {
    static func sentences(_ json: String) -> [String] {
        guard let data = json.data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return [] }
        return o.keys.sorted().map { k in
            let v = o[k]
            let shown: String
            if let b = v as? Bool { shown = b ? "on" : "off" }
            else if let s = v as? String { shown = s.isEmpty ? "empty" : s.debugDescription.trimmingCharacters(in: CharacterSet(charactersIn: "\"")) }
            else if let d = v as? [String: Any] {
                shown = d.keys.sorted().map { "\($0) \(d[$0] ?? "")" }.joined(separator: ", ")
            }
            else { shown = "\(v ?? "")" }
            return "\(k.replacingOccurrences(of: "_", with: " ")) is \(shown)."
        }
    }
}

/// The settings section of the device edit screen.
struct DirectOptionsSection: View {
    @Binding var device: SavedDevice
    @Binding var certText: String
    let hasSecret: Bool
    let profileOptions: [String]

    private var a: SavedOptions.Applies { SavedOptions.applies(device.driver) }

    private func field(_ title: String, _ prompt: String, _ text: Binding<String>, id: String, numbers: Bool = false) -> some View {
        TextField(title, text: text, prompt: Text(prompt), axis: .vertical)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(numbers ? .numbersAndPunctuation : .default)
            .accessibilityIdentifier(id)
    }

    var body: some View {
        Section {
            if !device.options.extraJson.isEmpty {
                Text("Kept from the pasted profile, with no field here: " + ProfileOptionsText.sentences(device.options.extraJson).joined(separator: " "))
                    .accessibilityIdentifier("extraOptions")
            }
            if !profileOptions.isEmpty {
                Text("Set by the profile: " + profileOptions.joined(separator: " "))
                    .accessibilityIdentifier("profileOptions")
                SectionNote("A field left empty below keeps the profile's value.")
            }
            field("How often to ask for values, in milliseconds", "For example 1000, at least 100", $device.options.pollMs, id: "optPoll", numbers: true)
            field("How long to wait, in milliseconds", "For example 3000", $device.options.timeoutMs, id: "optTimeout", numbers: true)
            if a.listenPort {
                field("Port to listen on", "Only if the device answers to a fixed port", $device.options.listenPort, id: "optListen", numbers: true)
            }
            if a.framing {
                Picker("How OSC is sent", selection: $device.options.oscFraming) {
                    ForEach(["", "size", "slip"], id: \.self) { Text(SavedOptions.framingTitle($0)).tag($0) }
                }
                .accessibilityIdentifier("optFraming")
            }
            if a.delimiter {
                Picker("What ends an incoming message", selection: $device.options.delimiter) {
                    ForEach(SavedOptions.delimiterChoices, id: \.self) { Text(SavedOptions.delimiterTitle($0)).tag($0) }
                }
                .accessibilityIdentifier("optDelimiter")
                if device.options.delimiter == "custom" {
                    field("The text that ends a message", "Use \\n for a new line and \\r for a carriage return", $device.options.delimiterCustom, id: "optDelimiterText")
                }
            }
            if a.binary {
                Toggle("Messages are hexadecimal bytes", isOn: $device.options.binary)
                    .accessibilityIdentifier("optBinary")
            }
            if a.path {
                field(device.driver == "http" ? "Path put in front of every request" : "Path to connect to", "For example /api", $device.options.path, id: "optPath")
            }
        } header: {
            SectionHeader("Settings for this device")
        }
        if a.headers {
            Section {
                ForEach(Array($device.options.headers.enumerated()), id: \.element.id) { index, $h in
                    VStack(alignment: .leading, spacing: 8) {
                        field("Name of header \(index + 1)", "For example Content-Type", $h.name, id: "headerName \(index + 1)")
                        field("Value of header \(index + 1)", "For example application/json", $h.value, id: "headerValue \(index + 1)")
                        Button("Remove header \(index + 1)", role: .destructive) {
                            device.options.headers.removeAll { $0.id == h.id }
                        }
                        .accessibilityIdentifier("removeHeader \(index + 1)")
                    }
                }
                Button("Add a header") { device.options.headers.append(SavedHeader()) }
                    .accessibilityIdentifier("addHeader")
                SectionNote("Headers are saved in the list. Do not put a password or token in one: use the sign-in below and the password field.")
            } header: {
                SectionHeader("Headers")
            }
        }
        if a.auth || a.mqtt {
            Section {
                if a.auth {
                    Picker("Sign in with", selection: $device.options.auth) {
                        ForEach(a.authChoices, id: \.self) { Text(SavedOptions.authTitle($0)).tag($0) }
                    }
                    .accessibilityIdentifier("optAuth")
                }
                if a.usernameShown, device.options.auth == "basic" || a.mqtt {
                    field("User name", "Not the password: that goes in its own field above", $device.options.username, id: "optUsername")
                }
                if a.mqtt {
                    field("Client name", "Only if the broker needs a particular one", $device.options.clientId, id: "optClientId")
                }
                SectionNote("The password or token is the field in the first section. It is kept in the keychain.")
            } header: {
                SectionHeader("Signing in")
            }
        }
        if a.tls {
            Section {
                Toggle("Use an encrypted connection", isOn: $device.options.tls)
                    .accessibilityIdentifier("optTls")
                if device.options.tls {
                    field("Trust a certificate file: paste its text", "Only for a device with a home-made certificate", $certText, id: "optCert")
                    SectionNote("Paste the certificate in PEM form, which starts with BEGIN CERTIFICATE. It is saved on this device as a file for this device only. Leave empty to trust the usual certificates.")
                }
            } header: {
                SectionHeader("Encryption")
            }
        }
    }
}
