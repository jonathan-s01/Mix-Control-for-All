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

/// The Done button of a sheet, drawn on an opaque fill. The system's own see-through button
/// background lets whatever is behind the sheet change the contrast, which Xcode's audit
/// reports as low contrast on the Done label.
struct DoneToolbar: ToolbarContent {
    let action: () -> Void

    var body: some ToolbarContent {
        if #available(iOS 26.0, *) {
            ToolbarItem(placement: .cancellationAction) { DoneButton(action: action) }
                .sharedBackgroundVisibility(.hidden)
        } else {
            ToolbarItem(placement: .cancellationAction) { DoneButton(action: action) }
        }
    }
}

private struct DoneButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text("Done")
                .foregroundStyle(Palette.accent)
                .padding(.horizontal, 14)
                .frame(minHeight: 36)
                .background(Capsule().fill(Color(uiColor: .secondarySystemGroupedBackground)))
                .overlay(Capsule().strokeBorder(Color(uiColor: .separator), lineWidth: 1))
        }
        .accessibilityLabel("Done")
    }
}
