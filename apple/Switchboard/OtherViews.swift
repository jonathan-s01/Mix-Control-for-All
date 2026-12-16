// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit

extension Page: Identifiable {}

/// A value to type in exactly.
struct EntryTarget: Identifiable {
    let path: String
    var id: String { path }
}

/// Type an exact value such as "-6", "off", "centre" or "L30" (spec 8.3). Parsing is the core's.
struct EntrySheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let target: EntryTarget
    @State private var text = ""
    @State private var error: String?
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    ValueRow("Now", value: model.valueText(target.path))
                    TextField("New value", text: $text)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused)
                        .submitLabel(.done)
                        .onSubmit(apply)
                        .accessibilityIdentifier("entry")
                } footer: {
                    SectionNote(model.entryHint(target.path))
                }
                if let error {
                    Section {
                        Label(error, systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle(model.name(target.path))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Set", action: apply)
                }
            }
            .onAppear { focused = true }
        }
    }

    private func apply() {
        Task {
            if let e = await model.setText(target.path, text) {
                error = e
                model.announcer.say(e, priority: .high)
            } else {
                dismiss()
            }
        }
    }
}

/// Scenes as a list of buttons. Recall needs confirmation (spec 12).
struct ScenesView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let scenes = model.scenes()
        List {
            if scenes.isEmpty {
                Text("No named scenes on this device.")
            }
            ForEach(scenes, id: \.number) { scene in
                Button {
                    model.trigger(scene.recall)
                } label: {
                    ValueRow(scene.name.isEmpty ? "Scene \(scene.number)" : scene.name, value: "\(scene.number)")
                }
                .accessibilityLabel(scene.name.isEmpty ? "Scene \(scene.number)" : "\(scene.name), scene \(scene.number)")
                .accessibilityHint("Recalls this scene. You will be asked to confirm.")
            }
        }
        .navigationTitle("Scenes")
    }
}

/// App settings.
struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @State private var speech = Settings.speech
    @State private var shortForm = Settings.shortForm
    @State private var announceElsewhere = Settings.announceElsewhere
    @State private var keepAwake = Settings.keepAwake
    @State private var rate = Settings.speechRate

    var body: some View {
        @Bindable var model = model
        Form {
            Section {
                Picker("Strip layout", selection: $model.layout) {
                    ForEach(StripLayout.allCases) { Text($0.title).tag($0) }
                }
                .onChange(of: model.layout) { _, new in Settings.layout = new }
            } header: {
                SectionHeader("Layout")
            } footer: {
                SectionNote("Compact makes each strip one item: swipe up or down to change the level, and use the actions rotor for mute, solo, pan and more.")
            }

            Section {
                Picker("Announcements", selection: $speech) {
                    ForEach(SpeechMode.allCases) { Text($0.title).tag($0) }
                }
                .onChange(of: speech) { _, new in Settings.speech = new }
                Toggle("Short values, such as minus 6 instead of minus 6 dB", isOn: $shortForm)
                    .onChange(of: shortForm) { _, new in
                        Settings.shortForm = new
                        model.client?.setShortForm(enabled: new)
                        model.bump()
                    }
                Toggle("Announce changes made elsewhere", isOn: $announceElsewhere)
                    .onChange(of: announceElsewhere) { _, new in Settings.announceElsewhere = new }
                if speech == .builtInOnly || speech == .automatic {
                    VStack(alignment: .leading) {
                        Text("Built-in speech rate")
                        Slider(value: $rate, in: 0.3 ... 0.7) { Text("Built-in speech rate") }
                            .onChange(of: rate) { _, new in Settings.speechRate = new }
                    }
                }
            } header: {
                SectionHeader("Speech")
            } footer: {
                SectionNote("Automatic speaks through VoiceOver when it is on, and with built-in speech when it is off.")
            }

            Section {
                Toggle("Test mode: say what actions would do, without doing them", isOn: $model.testMode)
            } header: {
                SectionHeader("Programming")
            }

            Section {
                Toggle("Keep the screen on while connected", isOn: $keepAwake)
                    .onChange(of: keepAwake) { _, new in
                        Settings.keepAwake = new
                        UIApplication.shared.isIdleTimerDisabled = new
                    }
            }

            Section {
                ValueRow("App", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "unknown")
                ValueRow("Core", value: coreVersion())
                if let role = model.client?.role() {
                    ValueRow("Role on this server", value: role)
                }
            } header: {
                SectionHeader("About")
            }
        }
        .navigationTitle("Settings")
    }
}

/// A section heading in full-contrast text, marked as a heading for the rotor.
struct SectionHeader: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.headline)
            .foregroundStyle(Color(uiColor: .label))
            .textCase(nil)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A section's explanation in full-contrast text. The default grey is too faint for low vision.
struct SectionNote: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .foregroundStyle(Color(uiColor: .label))
            .fixedSize(horizontal: false, vertical: true)
    }
}
