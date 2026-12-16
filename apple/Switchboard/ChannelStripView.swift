// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

extension StripSection: Identifiable {}
extension StripControl: Identifiable {
    public var id: String { path }
}

/// The channel strip settings of one strip: preamp, high-pass, gate, compressor and EQ.
/// Each section is a heading (a VoiceOver rotor stop) and each setting is its own adjustable
/// control that speaks its full name, for example "Vocal 1 compressor threshold".
struct ChannelStripView: View {
    @Environment(AppModel.self) private var model
    let strip: Strip

    var body: some View {
        let sections = model.channelStrip(of: strip.id)
        List {
            if model.eqView(of: strip.id) != nil {
                NavigationLink { EqScreen(strip: strip) } label: {
                    // Same text style as the settings below, which scales with Dynamic Type.
                    SettingLabel(text: "EQ overview, graph and bands")
                }
                .frame(minHeight: 44)
                    .accessibilityIdentifier("openEq")
            }
            if sections.isEmpty {
                Text("This strip has no channel strip settings.")
            }
            ForEach(sections) { section in
                Section {
                    ForEach(section.controls) { control in
                        StripSettingRow(control: control)
                    }
                } header: {
                    SectionHeader(section.title)
                }
            }
        }
        .navigationTitle("\(strip.name) channel strip")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("channelStrip \(strip.id)")
    }
}

/// One setting: a switch, or a value stepped up and down.
struct StripSettingRow: View {
    @Environment(AppModel.self) private var model
    let control: StripControl
    @State private var entry: EntryTarget?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let spoken = model.name(control.path)
        let value = model.valueText(control.path)
        switch control.kind {
        case .switch:
            let on = value == control.onText
            // One element for VoiceOver, like the stepped rows: the visible name and the switch
            // read together, and double tap toggles.
            HStack {
                SettingLabel(text: control.label)
                Spacer()
                ToggleButton(path: control.path, title: on ? control.onText.capitalized : "Off", on: on, onText: control.onText, offText: value)
            }
            .contentShape(Rectangle())
            .onTapGesture { model.toggle(control.path) }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(spoken)
            .accessibilityValue(on ? control.onText : value)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { model.toggle(control.path) }
            .accessibilityIdentifier("setting \(control.path)")
        case .number, .choice:
            HStack(spacing: 8) {
                StepButton(systemImage: "minus", label: "\(spoken) down") { model.adjust(control.path, steps: -1) }
                    .accessibilityIdentifier("down \(control.path)")
                // Side by side, stacked at the accessibility text sizes so nothing is cut off.
                let stacked = typeSize.isAccessibilitySize
                let layout = stacked
                    ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
                    : AnyLayout(HStackLayout())
                layout {
                    SettingLabel(text: control.label)
                    if !stacked { Spacer(minLength: 8) }
                    SettingValue(text: value)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { entry = EntryTarget(path: control.path) }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(spoken)
                .accessibilityValue(value)
                .accessibilityAddTraits(.isButton)
                .accessibilityHint("Swipe up or down to adjust. Double tap to type a value.")
                .accessibilityAdjustableAction { d in
                    model.adjust(control.path, steps: d == .increment ? 1 : -1)
                }
                .accessibilityAction(named: "Coarse step up") { model.adjust(control.path, steps: 1, coarse: true) }
                .accessibilityAction(named: "Coarse step down") { model.adjust(control.path, steps: -1, coarse: true) }
                .accessibilityAction(named: "Set exact value") { entry = EntryTarget(path: control.path) }
                .accessibilityIdentifier("setting \(control.path)")
                StepButton(systemImage: "plus", label: "\(spoken) up") { model.adjust(control.path, steps: 1) }
                    .accessibilityIdentifier("up \(control.path)")
            }
            .sheet(item: $entry) { EntrySheet(target: $0) }
        }
    }
}

/// A setting's name. Wraps rather than truncating at large text sizes.
struct SettingLabel: View {
    let text: String
    var body: some View {
        Text(text)
            .font(.headline)
            .foregroundStyle(Color(uiColor: .label))
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A setting's value. Wraps rather than truncating at large text sizes.
private struct SettingValue: View {
    let text: String
    var body: some View {
        Text(text)
            .font(.body.monospacedDigit().weight(.semibold))
            .foregroundStyle(Color(uiColor: .label))
            .fixedSize(horizontal: false, vertical: true)
    }
}
