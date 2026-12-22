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

/// The mixers direct mode can talk to. Raw values are the names the Rust core accepts.
enum DirectMixer: String, CaseIterable, Identifiable, Codable {
    case x32, xair, wing, sq, dlive, soundcraft

    var id: String { rawValue }
    var title: String {
        switch self {
        case .x32: "Behringer or Midas X32 and M32"
        case .xair: "Behringer X Air or Midas MR"
        case .wing: "Behringer WING"
        case .sq: "Allen and Heath SQ"
        case .dlive: "Allen and Heath dLive"
        case .soundcraft: "Soundcraft Ui"
        }
    }
    /// Only the X32 has been tried on real hardware.
    var testedOnHardware: Bool { self == .x32 }
}

/// The X Air and MR family models. Raw values are what the core accepts.
enum XAirModel: String, CaseIterable, Identifiable, Codable {
    case xr18, xr16, xr12

    var id: String { rawValue }
    var title: String {
        switch self {
        case .xr18: "XR18 or MR18"
        case .xr16: "XR16"
        case .xr12: "XR12"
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
    static var directMixer: DirectMixer {
        get { d.string(forKey: "directMixer").flatMap(DirectMixer.init(rawValue:)) ?? .x32 }
        set { d.set(newValue.rawValue, forKey: "directMixer") }
    }
    static var xairModel: XAirModel {
        get { d.string(forKey: "xairModel").flatMap(XAirModel.init(rawValue:)) ?? .xr18 }
        set { d.set(newValue.rawValue, forKey: "xairModel") }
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
