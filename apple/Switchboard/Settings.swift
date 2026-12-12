// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation

/// How a channel strip is presented (spec 8.2).
enum StripLayout: String, CaseIterable, Identifiable {
    /// The whole strip is one element. Default with a screen reader.
    case compact
    /// Fader, mute, solo and pan are separate elements.
    case expanded

    var id: String { rawValue }
    var title: String {
        switch self {
        case .compact: "Compact, one item per strip"
        case .expanded: "Expanded, separate controls"
        }
    }
}

/// Where announcements go (spec 13.3).
enum SpeechMode: String, CaseIterable, Identifiable {
    case automatic, screenReaderOnly, builtInOnly, silent

    var id: String { rawValue }
    var title: String {
        switch self {
        case .automatic: "Automatic"
        case .screenReaderOnly: "Screen reader only"
        case .builtInOnly: "Built-in speech only"
        case .silent: "Silent"
        }
    }
}

/// User settings, stored in UserDefaults.
struct Settings {
    private static let d = UserDefaults.standard

    static var layout: StripLayout? {
        get { d.string(forKey: "layout").flatMap(StripLayout.init(rawValue:)) }
        set { d.set(newValue?.rawValue, forKey: "layout") }
    }
    static var speech: SpeechMode {
        get { d.string(forKey: "speech").flatMap(SpeechMode.init(rawValue:)) ?? .automatic }
        set { d.set(newValue.rawValue, forKey: "speech") }
    }
    static var shortForm: Bool {
        get { d.bool(forKey: "shortForm") }
        set { d.set(newValue, forKey: "shortForm") }
    }
    static var announceElsewhere: Bool {
        get { d.bool(forKey: "announceElsewhere") }
        set { d.set(newValue, forKey: "announceElsewhere") }
    }
    /// Keep the screen on while connected (spec 13.4).
    static var keepAwake: Bool {
        get { d.object(forKey: "keepAwake") as? Bool ?? true }
        set { d.set(newValue, forKey: "keepAwake") }
    }
    static var lastConsoleAddress: String {
        get { d.string(forKey: "lastConsoleAddress") ?? "" }
        set { d.set(newValue, forKey: "lastConsoleAddress") }
    }
    static var lastAddress: String {
        get { d.string(forKey: "lastAddress") ?? "" }
        set { d.set(newValue, forKey: "lastAddress") }
    }
    static var speechRate: Float {
        get { d.object(forKey: "speechRate") as? Float ?? 0.5 }
        set { d.set(newValue, forKey: "speechRate") }
    }
    /// This install's stable ID, sent to the server.
    static var clientId: String {
        if let id = d.string(forKey: "clientId") { return id }
        let id = "ipad-" + UUID().uuidString.lowercased()
        d.set(id, forKey: "clientId")
        return id
    }
}
