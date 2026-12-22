// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit

/// Snapshots: save the settings of the whole system, hear what recalling one would change, then
/// recall it. The server does the work; this screen asks and says what came back. Server mode only.
struct SnapshotsView: View {
    @Environment(AppModel.self) private var model
    @State private var names: [String] = []
    @State private var status = "Loading the snapshots."
    @State private var busy = false
    @State private var saveName = ""
    @State private var only = ""
    @State private var includeNames = false
    @State private var formError = ""
    @State private var recalling: RecallRequest?
    @State private var deleting: String?

    /// A recall waiting for the person to confirm, with what it would change.
    private struct RecallRequest: Identifiable {
        let name: String
        let plan: String
        var id: String { name }
    }

    private var canChange: Bool { model.client?.role() != "viewer" }

    var body: some View {
        List {
            Section {
                Text("A snapshot keeps the settings of your devices together, so one action puts them back. Recalling never changes settings that need confirmation, such as muting the main mix. It tells you which it left alone.")
                    .foregroundStyle(Color(uiColor: .label))
            }
            Section {
                Text(status)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityIdentifier("snapshot status")
                ForEach(names, id: \.self) { name in
                    snapshotRows(name)
                }
            } header: {
                SectionHeader("Saved snapshots")
            }
            if canChange {
                saveForm
            } else {
                Section {
                    Text("This device can only view, so it cannot save or recall snapshots.")
                        .foregroundStyle(Color(uiColor: .label))
                }
            }
        }
        .navigationTitle("Snapshots")
        .task { await load() }
        .alert(
            "Recall \(recalling?.name ?? "")?",
            isPresented: Binding(get: { recalling != nil }, set: { if !$0 { recalling = nil } }),
            presenting: recalling
        ) { r in
            Button("Recall \(r.name)") { Task { await recall(r.name) } }
            Button("Cancel", role: .cancel) {}
        } message: { r in
            Text("\(r.plan) Settings that need confirmation are left alone.")
        }
        .alert(
            "Delete the snapshot \(deleting ?? "")?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            presenting: deleting
        ) { name in
            Button("Delete \(name)", role: .destructive) { Task { await delete(name) } }
            Button("Cancel", role: .cancel) {}
        }
    }

    @ViewBuilder
    private func snapshotRows(_ name: String) -> some View {
        Text(name)
            .font(.headline)
            .foregroundStyle(Color(uiColor: .label))
            .accessibilityAddTraits(.isHeader)
        rowButton("Hear what \(name) would change", id: "snapshot plan \(name)") {
            Task {
                let r = await ask("plan", name)
                say(r.text, ok: r.ok)
            }
        }
        if canChange {
            rowButton("Recall \(name)", id: "snapshot recall \(name)") {
                Task {
                    let plan = await ask("plan", name)
                    guard plan.ok else { return say(plan.text, ok: false) }
                    recalling = RecallRequest(name: name, plan: plan.text)
                }
            }
            rowButton("Delete \(name)", id: "snapshot delete \(name)") { deleting = name }
        }
    }

    private func rowButton(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .foregroundStyle(Color(uiColor: .label))
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .disabled(busy)
        .accessibilityIdentifier(id)
    }

    private var saveForm: some View {
        Section {
            LabelledField(
                label: "Name",
                hint: "For example Sunday service. Saving with a name that exists replaces it.",
                text: $saveName,
                id: "snapshot name"
            )
            LabelledField(
                label: "Only these parts, optional",
                hint: "Paths to include, separated by commas, for example bus/ for the buses only. Leave empty for everything.",
                text: $only,
                id: "snapshot only",
                plain: true
            )
            Toggle("Include channel names and colours", isOn: $includeNames)
                .foregroundStyle(Color(uiColor: .label))
                .accessibilityIdentifier("snapshot names")
            if !formError.isEmpty {
                Text(formError)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityIdentifier("snapshot error")
            }
            rowButton("Save snapshot", id: "snapshot save") { Task { await save() } }
        } header: {
            SectionHeader("Save the current settings")
        }
    }

    // MARK: Asking the server

    private func ask(_ action: String, _ name: String, prefixes: [String] = [], names: Bool = false) async -> SnapshotReply {
        guard let client = model.client else {
            return SnapshotReply(ok: false, text: "Not connected.", names: [])
        }
        busy = true
        defer { busy = false }
        return await client.snapshotCommand(action: action, name: name, prefixes: prefixes, names: names)
    }

    private func say(_ text: String, ok: Bool = true) {
        status = text
        model.announcer.say(text, priority: ok ? .normal : .high)
    }

    private func load() async {
        let r = await ask("list", "")
        status = r.text
        names = r.names
    }

    private func recall(_ name: String) async {
        let r = await ask("recall", name)
        say(r.text, ok: r.ok)
    }

    private func delete(_ name: String) async {
        let r = await ask("delete", name)
        say(r.text, ok: r.ok)
        let list = await ask("list", "")
        names = list.names
    }

    private func save() async {
        formError = ""
        let n = saveName.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty else {
            formError = "Give the snapshot a name."
            model.announcer.say(formError, priority: .high)
            return
        }
        let prefixes = only.split(whereSeparator: { $0 == "," || $0 == "\n" })
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        let r = await ask("save", n, prefixes: prefixes, names: includeNames)
        guard r.ok else {
            formError = r.text
            model.announcer.say(r.text, priority: .high)
            return
        }
        say(r.text)
        saveName = ""
        only = ""
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        let list = await ask("list", "")
        names = list.names
    }
}

/// A text field with its label and hint drawn above it in full label colour. The grey placeholder
/// text of a plain field fails the contrast audit, so the field has none.
struct LabelledField: View {
    let label: String
    var hint: String?
    @Binding var text: String
    let id: String
    var plain = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label)
                .font(.body.weight(.semibold))
                .foregroundStyle(Color(uiColor: .label))
                .accessibilityHidden(true)
            if let hint {
                Text(hint)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityHidden(true)
            }
            TextField("", text: $text)
                .textFieldStyle(.roundedBorder)
                .textInputAutocapitalization(plain ? .never : .sentences)
                .autocorrectionDisabled(plain)
                .accessibilityLabel(label)
                .accessibilityHint(hint ?? "")
                .accessibilityIdentifier(id)
        }
    }
}
