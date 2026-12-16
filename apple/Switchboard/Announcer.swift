// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import AVFoundation
import SwiftUI
import UIKit

/// Speaks announcements through VoiceOver, or with built-in speech when VoiceOver is off
/// (spec 13.3).
@MainActor
@Observable
final class Announcer {
    @ObservationIgnored private let synth = AVSpeechSynthesizer()
    /// The last thing said, for UI tests, which cannot hear announcements.
    private(set) var last = ""

    func say(_ text: String, priority: AnnouncementPriority = .normal, interrupt: Bool = false) {
        guard !text.isEmpty else { return }
        last = text
        let mode = Settings.speech
        let voiceOver = UIAccessibility.isVoiceOverRunning
        switch (mode, voiceOver) {
        case (.silent, _):
            return
        case (.automatic, true), (.screenReaderOnly, true):
            var s = AttributedString(text)
            s.accessibilitySpeechAnnouncementPriority = switch priority {
            case .critical, .high: .high
            case .normal: .default
            case .low: .low
            }
            AccessibilityNotification.Announcement(s).post()
        case (.screenReaderOnly, false):
            return
        case (.automatic, false), (.builtInOnly, _):
            if interrupt || priority == .critical {
                synth.stopSpeaking(at: .immediate)
            }
            let u = AVSpeechUtterance(string: text)
            u.rate = Settings.speechRate
            synth.speak(u)
        }
    }
}
