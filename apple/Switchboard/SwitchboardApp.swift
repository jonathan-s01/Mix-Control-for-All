// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

@main
struct SwitchboardApp: App {
    @State private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .tint(Palette.accent)
        }
    }
}

/// Chooses the screen for the connection state.
struct RootView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            switch (model.phase, Kiosk.shared.running) {
            case (.connected, true):
                KioskView()
            case (.disconnected, true), (.connecting, true):
                KioskConnectingView()
            case (.disconnected, _), (.connecting, _):
                ConnectView()
            case (.pairing, _):
                PairingView()
            case (.connected, false):
                PanelView()
            }
        }
        .alert(
            model.confirmation?.text ?? "",
            isPresented: Binding(
                get: { model.confirmation != nil },
                set: { if !$0 { model.confirmation = nil } }
            )
        ) {
            Button("Confirm", role: .destructive) { model.confirmPending() }
            Button("Cancel", role: .cancel) { model.confirmation = nil }
        }
    }
}
