// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

/// A page of a device that is not a mixer, such as lights or Companion buttons: headings,
/// then controls in order.
struct ControlPageView: View {
    @Environment(AppModel.self) private var model
    let page: ControlPage

    var body: some View {
        List {
            ForEach(page.sections, id: \.id) { section in
                Section {
                    ForEach(section.controls, id: \.path) { DeviceControlRow(control: $0) }
                } header: {
                    SectionHeader(section.title)
                }
            }
        }
        .navigationTitle(page.title)
        .safeAreaInset(edge: .bottom) {
            if ProcessInfo.processInfo.arguments.contains("-showRuleState") {
                // UI tests only: they cannot hear announcements.
                Text("Said: \(model.announcer.last)")
                    .font(.caption)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityIdentifier("said")
            }
        }
    }
}

/// One control, shown as what it does.
struct DeviceControlRow: View {
    @Environment(AppModel.self) private var model
    let control: DeviceControl
    @State private var entry: EntryTarget?

    var body: some View {
        let value = model.valueText(control.path)
        Group {
            if control.style == .slider {
                slider(value)
            } else {
                simple(value).accessibilityIdentifier("control \(control.path)")
            }
        }
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }

    @ViewBuilder
    private func simple(_ value: String) -> some View {
        switch control.style {
        case .toggle:
            Button {
                model.toggle(control.path)
            } label: {
                ValueRow(control.name, value: value)
            }
            .accessibilityLabel(control.name)
            .accessibilityValue(value)
        case .button:
            Button(control.name) { model.trigger(control.path) }
                .accessibilityHint(control.confirm ? "You will be asked to confirm." : "")
        case .choice:
            // A row that opens a list wraps a long value; a menu would shorten it.
            // No value yet reads "unknown", as every other row does, and is not a choice to pick.
            ChoiceLink(control.name, selection: Binding(get: { value }, set: choose),
                       choices: control.options.map { ($0, $0) }, unlisted: value)
        case .text:
            Button {
                entry = EntryTarget(path: control.path)
            } label: {
                ValueRow(control.name, value: value)
            }
            .accessibilityLabel(control.name)
            .accessibilityValue(value)
            .accessibilityHint("Opens a field to change it.")
        case .reading, .slider:
            ValueRow(control.name, value: value)
        }
    }

    private func slider(_ value: String) -> some View {
        HStack {
            StepButton(systemImage: "minus", label: "\(control.name) down") { step(-1) }
            ValueRow(control.name, value: value)
                .contentShape(Rectangle())
                .onTapGesture { entry = EntryTarget(path: control.path) }
                .accessibilityAdjustableAction { step($0 == .increment ? 1 : -1) }
                .accessibilityAction(named: "Coarse step up") { step(1, coarse: true) }
                .accessibilityAction(named: "Coarse step down") { step(-1, coarse: true) }
                .accessibilityAction(named: "Set exact value") { entry = EntryTarget(path: control.path) }
                .accessibilityIdentifier("control \(control.path)")
            StepButton(systemImage: "plus", label: "\(control.name) up") { step(1) }
        }
    }

    private func step(_ steps: Int32, coarse: Bool = false) {
        if control.confirm {
            model.nudge(control.path, steps: steps, coarse: coarse)
        } else {
            model.adjust(control.path, steps: steps, coarse: coarse)
        }
    }

    private func choose(_ option: String) {
        Task {
            if let problem = await model.setText(control.path, option) {
                model.announcer.say(problem, priority: .high)
            }
        }
    }
}
