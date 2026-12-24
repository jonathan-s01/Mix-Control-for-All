// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation
import Network
import Observation

/// Finds AES70 devices advertised with Bonjour (_oca._tcp) for a few seconds.
@MainActor
@Observable
final class OcaFinder {
    var found: [Discovery.Server] = []
    var searching = false
    /// True once the time is up with nothing found.
    var noneFound = false
    private var browser: NWBrowser?
    private var timer: Task<Void, Never>?
    /// Seconds to look for.
    static let seconds = 6

    func start() {
        stop()
        found = []
        noneFound = false
        let b = NWBrowser(for: .bonjour(type: "_oca._tcp", domain: nil), using: .tcp)
        b.browseResultsChangedHandler = { [weak self] results, _ in
            let list = results.compactMap { r -> Discovery.Server? in
                if case let .service(name, _, _, _) = r.endpoint { return Discovery.Server(name: name, endpoint: r.endpoint) }
                return nil
            }.sorted { $0.name < $1.name }
            Task { @MainActor in self?.found = list }
        }
        b.start(queue: .main)
        browser = b
        searching = true
        timer = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Self.seconds))
            guard !Task.isCancelled else { return }
            self?.finish()
        }
    }

    private func finish() {
        browser?.cancel()
        browser = nil
        searching = false
        noneFound = found.isEmpty
    }

    func stop() {
        timer?.cancel()
        timer = nil
        browser?.cancel()
        browser = nil
        searching = false
    }
}
