// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation
import Network
import Observation

/// Finds Switchboard servers advertised with Bonjour (_switchboard._tcp).
@MainActor
@Observable
final class Discovery {
    struct Server: Identifiable, Hashable {
        let name: String
        let endpoint: NWEndpoint
        var id: String { name }
    }

    var servers: [Server] = []
    var searching = false
    private var browser: NWBrowser?

    func start() {
        guard browser == nil else { return }
        let b = NWBrowser(for: .bonjour(type: "_switchboard._tcp", domain: nil), using: .tcp)
        b.browseResultsChangedHandler = { [weak self] results, _ in
            let found = results.compactMap { r -> Server? in
                if case let .service(name, _, _, _) = r.endpoint { return Server(name: name, endpoint: r.endpoint) }
                return nil
            }.sorted { $0.name < $1.name }
            Task { @MainActor in self?.servers = found }
        }
        b.start(queue: .main)
        browser = b
        searching = true
    }

    func stop() {
        browser?.cancel()
        browser = nil
        searching = false
    }

    /// Resolves a found server to "host:port".
    nonisolated static func resolve(_ endpoint: NWEndpoint) async -> String? {
        await withCheckedContinuation { (cont: CheckedContinuation<String?, Never>) in
            let conn = NWConnection(to: endpoint, using: .tcp)
            let done = OnceFlag()
            conn.stateUpdateHandler = { state in
                switch state {
                case .ready:
                    var result: String?
                    if case let .hostPort(host, port) = conn.currentPath?.remoteEndpoint {
                        var h = "\(host)"
                        if let i = h.firstIndex(of: "%") { h = String(h[..<i]) }
                        result = h.contains(":") ? "[\(h)]:\(port)" : "\(h):\(port)"
                    }
                    conn.cancel()
                    if done.set() { cont.resume(returning: result) }
                case .failed, .cancelled:
                    if done.set() { cont.resume(returning: nil) }
                default:
                    break
                }
            }
            conn.start(queue: .global())
        }
    }
}

/// A flag that can be set once, safely from any thread.
final class OnceFlag: @unchecked Sendable {
    private let lock = NSLock()
    private var isSet = false

    /// Returns true the first time only.
    func set() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if isSet { return false }
        isSet = true
        return true
    }
}
