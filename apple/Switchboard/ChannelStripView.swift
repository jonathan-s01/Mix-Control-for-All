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
                NavigationLink("EQ overview, graph and bands") { EqScreen(strip: strip) }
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

    var body: some View {
        let spoken = model.name(control.path)
        let value = model.valueText(control.path)
        switch control.kind {
        case .switch:
            let on = value == control.onText
            HStack {
                Text(control.label).font(.headline)
                Spacer()
                ToggleButton(path: control.path, title: on ? control.onText.capitalized : "Off", on: on, onText: control.onText, offText: value)
                    .accessibilityLabel(spoken)
                    .accessibilityIdentifier("setting \(control.path)")
            }
        case .number, .choice:
            HStack(spacing: 8) {
                StepButton(systemImage: "minus", label: "\(spoken) down") { model.adjust(control.path, steps: -1) }
                HStack {
                    Text(control.label).font(.headline)
                    Spacer()
                    Text(value)
                        .font(.body.monospacedDigit().weight(.semibold))
                        .foregroundStyle(Color(uiColor: .label))
                }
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
            }
            .sheet(item: $entry) { EntrySheet(target: $0) }
        }
    }
}
