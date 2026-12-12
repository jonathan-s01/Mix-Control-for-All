// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

extension CustomPanel: Identifiable {}
extension CustomPage: Identifiable {}
extension CustomSection: Identifiable {}
extension CustomControl: Identifiable {}
extension TemplateInfo: Identifiable {}
extension GroupChoice: Identifiable {
    public var id: String { path }
}

/// A custom panel (spec 9.1): pages, then sections as headings, then controls in order.
struct CustomPanelView: View {
    @Environment(AppModel.self) private var model
    let panelId: String
    @State private var pageId: String?
    @State private var editing = false
    @State private var addingTo: CustomSection?

    var body: some View {
        if let panel = model.customPanels.first(where: { $0.id == panelId }) {
            let page = panel.pages.first(where: { $0.id == pageId }) ?? panel.pages.first
            List {
                // Edit, undo and redo are rows, not toolbar buttons: toolbar text does not
                // follow Dynamic Type.
                if model.client?.role() == "admin" {
                    Section {
                        Button(editing ? "Done editing" : "Edit panel") { editing.toggle() }
                            .keyboardShortcut("e", modifiers: .command)
                            .accessibilityIdentifier("editPanel")
                        if editing {
                            Button("Undo last edit") { model.tryEdit { try $0.undoEdit() } }
                                .keyboardShortcut("z", modifiers: .command)
                            Button("Redo") { model.tryEdit { try $0.redoEdit() } }
                                .keyboardShortcut("z", modifiers: [.command, .shift])
                        }
                    }
                }
                if panel.pages.count > 1 {
                    Picker("Page", selection: Binding(
                        get: { page?.id ?? "" },
                        set: { pageId = $0 }
                    )) {
                        ForEach(panel.pages) { Text($0.title).tag($0.id) }
                    }
                }
                if let page {
                    ForEach(page.sections) { section in
                        Section {
                            ForEach(section.controls) { control in
                                CustomControlRow(control: control)
                                    .modifier(EditActions(panel: panel.id, control: control, editing: editing))
                            }
                            if editing {
                                Button {
                                    addingTo = section
                                } label: {
                                    Label("Add a control to \(section.title)", systemImage: "plus")
                                }
                            }
                        } header: {
                            SectionHeader(section.title)
                        }
                    }
                    if editing {
                        Section {
                            AddSectionRow(panel: panel.id, page: page.id)
                        }
                    }
                }
            }
            .navigationTitle(panel.name)
            .sheet(item: $addingTo) { section in
                AddControlSheet(panel: panel.id, section: section)
            }
        } else {
            ContentUnavailableView("This panel is no longer available", systemImage: "questionmark")
        }
    }
}

/// One control on a custom panel.
struct CustomControlRow: View {
    @Environment(AppModel.self) private var model
    let control: CustomControl

    var body: some View {
        switch control.kind {
        case "strip":
            if let strip = control.strip {
                StripRow(strip: strip)
            } else {
                Text("\(control.title), not available on this device")
            }
        case "fader", "knob", "selector":
            HStack {
                StepButton(systemImage: "minus", label: "\(control.title) down") { model.controlAdjust(control, steps: -1) }
                HStack {
                    Text(control.title).font(.headline)
                    Spacer()
                    Text(model.controlValue(control))
                        .font(.body.monospacedDigit().weight(.semibold))
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(control.title)
                .accessibilityValue(model.controlValue(control))
                .accessibilityAdjustableAction { d in
                    model.controlAdjust(control, steps: d == .increment ? 1 : -1)
                }
                .accessibilityAction(named: "Coarse step up") { model.controlAdjust(control, steps: 1, coarse: true) }
                .accessibilityAction(named: "Coarse step down") { model.controlAdjust(control, steps: -1, coarse: true) }
                StepButton(systemImage: "plus", label: "\(control.title) up") { model.controlAdjust(control, steps: 1) }
            }
        case "toggle":
            Button {
                model.controlActivate(control)
            } label: {
                ValueRow(control.title, value: model.controlValue(control))
            }
            .accessibilityLabel(control.title)
            .accessibilityValue(model.controlValue(control))
        case "button":
            Button(control.title) { model.controlActivate(control) }
        case "scene_list":
            NavigationLink(control.title) { ScenesView() }
        default:
            ValueRow(control.title, value: model.controlValue(control))
        }
    }
}

/// Edit actions on a control (spec 9.2): every edit is a list operation.
struct EditActions: ViewModifier {
    @Environment(AppModel.self) private var model
    let panel: String
    let control: CustomControl
    let editing: Bool
    @State private var renaming = false
    @State private var newName = ""

    func body(content: Content) -> some View {
        if editing {
            content
                .accessibilityAction(named: "Move up") { model.tryEdit { try $0.moveControl(panel: panel, control: control.id, by: -1) } }
                .accessibilityAction(named: "Move down") { model.tryEdit { try $0.moveControl(panel: panel, control: control.id, by: 1) } }
                .accessibilityAction(named: "Rename") { newName = control.title; renaming = true }
                .accessibilityAction(named: "Remove") { model.tryEdit { try $0.removeControl(panel: panel, control: control.id) } }
                .contextMenu {
                    Button("Move up") { model.tryEdit { try $0.moveControl(panel: panel, control: control.id, by: -1) } }
                    Button("Move down") { model.tryEdit { try $0.moveControl(panel: panel, control: control.id, by: 1) } }
                    Button("Rename") { newName = control.title; renaming = true }
                    Button("Remove", role: .destructive) { model.tryEdit { try $0.removeControl(panel: panel, control: control.id) } }
                }
                .alert("Rename \(control.title)", isPresented: $renaming) {
                    TextField("Label", text: $newName)
                    Button("Rename") { model.tryEdit { try $0.renameControl(panel: panel, control: control.id, label: newName) } }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("Leave it empty to use the parameter's own name.")
                }
        } else {
            content
        }
    }
}

/// Adds a section at the end of a page.
struct AddSectionRow: View {
    @Environment(AppModel.self) private var model
    let panel: String
    let page: String
    @State private var title = ""

    var body: some View {
        TextField("New section name", text: $title)
            .onSubmit(add)
        Button("Add section", action: add)
    }

    private func add() {
        let t = title.trimmingCharacters(in: .whitespaces)
        guard !t.isEmpty else {
            model.announcer.say("Type a name for the section first.", priority: .high)
            return
        }
        model.tryEdit { try $0.addSection(panel: panel, page: page, title: t) }
        title = ""
    }
}

/// "Add control" (spec 9.2): learn it by moving the console, or pick a strip and then a
/// parameter, searchable by name.
struct AddControlSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let panel: String
    let section: CustomSection
    @State private var search = ""

    var body: some View {
        NavigationStack {
            List {
                Section {
                    if model.learnTarget == nil {
                        Button("Learn: move a control on the console") {
                            model.startLearn(panel: panel, section: section.id)
                        }
                    } else {
                        Text("Listening. Move a control on the console.")
                        Button("Stop learning") { model.stopLearn() }
                    }
                } footer: {
                    SectionNote("The next fader, knob or switch you move on the console is added here.")
                }
                Section {
                    ForEach(matchingStrips(), id: \.id) { strip in
                        NavigationLink(strip.name + ", " + strip.numberLabel) {
                            StripParamPicker(panel: panel, section: section.id, strip: strip) { dismiss() }
                        }
                    }
                } header: {
                    SectionHeader("Strips")
                }
            }
            .searchable(text: $search, prompt: "Search by name")
            .navigationTitle("Add to \(section.title)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } } }
            .onChange(of: model.customPanels) { _, _ in
                if model.learnTarget == nil { dismiss() }
            }
        }
    }

    private func matchingStrips() -> [Strip] {
        let all = model.pages.filter { !$0.id.hasPrefix("sends-") }.flatMap(\.strips)
        let q = search.trimmingCharacters(in: .whitespaces).lowercased()
        return q.isEmpty ? all : all.filter { $0.name.lowercased().contains(q) || $0.numberLabel.lowercased().contains(q) }
    }
}

/// Pick what to add from one strip: the whole strip, or one of its controls.
struct StripParamPicker: View {
    @Environment(AppModel.self) private var model
    let panel: String
    let section: String
    let strip: Strip
    let done: () -> Void

    var body: some View {
        List {
            Button("The whole strip") { add(strip.id) }
            ForEach(options(), id: \.0) { path, title in
                Button(title) { add(path) }
            }
        }
        .navigationTitle(strip.name)
    }

    private func options() -> [(String, String)] {
        [strip.fader, strip.toggle, strip.solo, strip.pan].compactMap { $0 }.map { ($0, model.name($0)) }
    }

    private func add(_ path: String) {
        guard let device = model.deviceId else { return }
        model.tryEdit { try $0.addControl(panel: panel, section: section, device: device, path: path) }
        done()
    }
}

/// Make, copy and remove custom panels.
struct PanelManagerView: View {
    @Environment(AppModel.self) private var model
    @State private var copyName = ""
    @State private var template: TemplateInfo?

    var body: some View {
        List {
            Section {
                if model.customPanels.isEmpty {
                    Text("No custom panels yet.")
                }
                ForEach(model.customPanels) { p in
                    Text(p.name)
                        .accessibilityAction(named: "Remove") { model.tryEdit { try $0.removePanel(panel: p.id) } }
                        .contextMenu {
                            Button("Remove", role: .destructive) { model.tryEdit { try $0.removePanel(panel: p.id) } }
                        }
                }
            } header: {
                SectionHeader("Custom panels")
            }
            Section {
                ForEach(model.client?.templates() ?? []) { t in
                    Button {
                        if t.needs == nil {
                            addTemplate(t, choice: nil)
                        } else {
                            template = t
                        }
                    } label: {
                        VStack(alignment: .leading) {
                            Text(t.name).font(.headline)
                            Text(t.description)
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
            } header: {
                SectionHeader("New from a template")
            }
            Section {
                TextField("Name for the copy", text: $copyName)
                Button("Copy the automatic pages") {
                    let n = copyName.trimmingCharacters(in: .whitespaces)
                    guard let device = model.deviceId, !n.isEmpty else {
                        model.announcer.say("Type a name for the new panel first.", priority: .high)
                        return
                    }
                    model.tryEdit { try $0.copyAutoPanel(device: device, name: n) }
                    copyName = ""
                }
            } header: {
                SectionHeader("Start from the automatic pages")
            }
        }
        .navigationTitle("Manage panels")
        .sheet(item: $template) { t in
            NavigationStack {
                List(model.client?.groups(device: model.deviceId ?? "", category: t.needs ?? "") ?? []) { g in
                    Button(g.name) {
                        addTemplate(t, choice: g.path)
                        template = nil
                    }
                }
                .navigationTitle(t.prompt ?? t.name)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { template = nil } } }
            }
        }
    }

    private func addTemplate(_ t: TemplateInfo, choice: String?) {
        guard let device = model.deviceId else { return }
        model.tryEdit { try $0.addFromTemplate(device: device, template: t.id, choice: choice) }
    }
}

/// Performance lock (spec 12): only the chosen panel keeps working until the PIN unlocks it.
struct LockSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var pin = ""
    @State private var allowPanel = ""

    var body: some View {
        NavigationStack {
            Form {
                if model.locked {
                    Section {
                        SecureField("PIN", text: $pin)
                            .keyboardType(.numberPad)
                        Button("Unlock") {
                            model.tryEdit { try $0.unlock(pin: pin) }
                            dismiss()
                        }
                    } footer: {
                        SectionNote("An admin device can unlock without the PIN.")
                    }
                } else {
                    Section {
                        SecureField("Choose a PIN, at least 4 digits", text: $pin)
                            .keyboardType(.numberPad)
                        Picker("What keeps working", selection: $allowPanel) {
                            Text("Nothing").tag("")
                            ForEach(model.customPanels) { Text("Only \($0.name)").tag("panel:" + $0.id) }
                        }
                        Button("Lock") {
                            model.tryEdit { try $0.lock(pin: pin, allow: allowPanel.isEmpty ? [] : [allowPanel]) }
                            dismiss()
                        }
                    } footer: {
                        SectionNote("Every device connected to this server is locked until someone unlocks it with the PIN.")
                    }
                }
            }
            .navigationTitle(model.locked ? "Unlock" : "Lock controls")
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}
