// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit

/// Colours chosen for contrast. The system blue, red and grey tints are too faint for
/// low-vision users and fail Xcode's contrast audit.
enum Palette {
    /// Accent: dark blue in light mode, light blue in dark mode.
    static let accent = Color(uiColor: UIColor { t in
        t.userInterfaceStyle == .dark
            ? UIColor(red: 0.55, green: 0.75, blue: 1.0, alpha: 1)
            : UIColor(red: 0.0, green: 0.28, blue: 0.70, alpha: 1)
    })

    /// Background of a selected row, under white text in both modes.
    static let selection = Color(red: 0.0, green: 0.28, blue: 0.70)

    /// Fill of a switch that is on: dark red for mute, yellow for solo.
    static func onFill(solo: Bool) -> Color {
        solo ? Color(red: 1.0, green: 0.84, blue: 0.0) : Color(red: 0.70, green: 0.0, blue: 0.0)
    }

    /// Text on that fill.
    static func onText(solo: Bool) -> Color {
        solo ? .black : .white
    }
}

/// A row above a sheet's navigation bar with a Done button on its leading edge. The system
/// toolbar caps its buttons at 36 points high; this one answers taps in at least 44 by 44, and
/// it is drawn on an opaque fill, since the system's see-through button background let the
/// contrast audit fail on the Done label.
extension View {
    func doneHeader(_ action: @escaping () -> Void) -> some View {
        safeAreaInset(edge: .top, spacing: 0) {
            HStack {
                DoneButton(action: action)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .frame(maxWidth: .infinity)
            .background(Color(uiColor: .systemGroupedBackground))
        }
    }
}

private struct DoneButton: View {
    let action: () -> Void
    /// Both grow with the text size. The capsule is 36 points high at the default size; the
    /// area that answers a tap is at least 44 by 44.
    @ScaledMetric(relativeTo: .body) private var capsuleHeight = 36
    @ScaledMetric(relativeTo: .body) private var tapSize = 44

    var body: some View {
        Button(action: action) {
            Text("Done")
                .foregroundStyle(Palette.accent)
                .padding(.horizontal, 14)
                .frame(minHeight: capsuleHeight)
                .background(Capsule().fill(Color(uiColor: .secondarySystemGroupedBackground)))
                .overlay(Capsule().strokeBorder(Color(uiColor: .separator), lineWidth: 1))
                .frame(minWidth: tapSize, minHeight: tapSize)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("Done")
    }
}
