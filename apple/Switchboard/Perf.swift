// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation

/// Optional performance counters, off unless the SB_PERF environment variable is set (launch
/// with it from Xcode or `xcrun simctl launch` with SIMCTL_CHILD_SB_PERF=1). With SB_STRESS=<hz>
/// the app also feeds itself fake fader changes, so redraw cost can be measured without a
/// mixer. Output goes to the system log, one line every five seconds.
@MainActor
enum Perf {
    static let enabled = ProcessInfo.processInfo.environment["SB_PERF"] != nil
    private static var counts: [String: Int] = [:]
    private static var timer: Timer?
    private static var lastCpu = cpuSeconds()
    private static var lastWall = Date()

    /// Counts one event, such as a read of the core or a view body running.
    static func count(_ name: String) {
        guard enabled else { return }
        counts[name, default: 0] += 1
        if timer == nil {
            lastWall = Date()
            lastCpu = cpuSeconds()
            timer = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { _ in
                MainActor.assumeIsolated { report() }
            }
        }
    }

    /// Runs `body` and logs how long it took on the main thread, when measuring.
    static func time<T>(_ name: String, _ body: () throws -> T) rethrows -> T {
        guard enabled else { return try body() }
        let t = CFAbsoluteTimeGetCurrent()
        defer { NSLog("SBTIME %@ %.0f ms", name, (CFAbsoluteTimeGetCurrent() - t) * 1000) }
        return try body()
    }

    private static func cpuSeconds() -> Double {
        var u = rusage()
        getrusage(RUSAGE_SELF, &u)
        func s(_ t: timeval) -> Double { Double(t.tv_sec) + Double(t.tv_usec) / 1e6 }
        return s(u.ru_utime) + s(u.ru_stime)
    }

    private static func report() {
        let wall = max(Date().timeIntervalSince(lastWall), 0.001)
        let cpu = cpuSeconds()
        let pct = (cpu - lastCpu) / wall * 100
        let line = counts.sorted { $0.key < $1.key }.map { "\($0.key)=\(Int(Double($0.value) / wall))/s" }.joined(separator: " ")
        NSLog("SBPERF cpu=%.1f%% %@", pct, line)
        counts = [:]
        lastCpu = cpu
        lastWall = Date()
    }

    /// Fake fader changes at `hz` per second on the first page's strips, for measuring.
    static func startStress(model: AppModel) {
        guard enabled, let hz = Double(ProcessInfo.processInfo.environment["SB_STRESS"] ?? ""), hz > 0 else { return }
        var n = 0
        Timer.scheduledTimer(withTimeInterval: 1 / hz, repeats: true) { _ in
            MainActor.assumeIsolated {
                let strips = model.pages.flatMap(\.strips).compactMap(\.fader)
                guard !strips.isEmpty else { return }
                n += 1
                model.onValue(path: strips[n % strips.count], spoken: "", fromElsewhere: false)
            }
        }
    }
}
