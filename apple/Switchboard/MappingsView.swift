// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

/// Mapping files for control surfaces: new from the default, edit, duplicate and delete. Every
/// action is a list row, so none needs a swipe or a drag.
struct MappingsView: View {
    @Environment(AppModel.self) private var model
    private var store: MappingStore { MappingStore.shared }
    @State private var editing: String?
    @State private var pendingDelete: String?
    @State private var confirmDelete = false
    @State private var pasting = false
    @State private var pastedText: String?
    @State private var notice: ImportNotice?

    var body: some View {
        List {
            Section {
                Button {
                    run { try store.newFromDefault() } done: { stem in
                        say("Created \(stem) from the default mapping.")
                        editing = stem
                    }
                } label: {
                    Text("New from default").foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityIdentifier("newMapping")
                .accessibilityHint("Writes the default surface mapping as a text file you can edit.")
                Button { pasting = true } label: {
                    Text("Add from the clipboard").foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityIdentifier("pasteMapping")
                .accessibilityHint("Adds a mapping copied from somewhere else, for example one written by an AI. It is checked before it is added.")
            } header: {
                SectionHeader("Surface mappings")
            } footer: {
                SectionNote("A mapping says what each button and fader on a control surface does. The first valid mapping, by name, is used the next time a surface connects. With none, the default is used.")
            }
            if store.files.isEmpty {
                Section {
                    Text("No mappings yet.").foregroundStyle(Color(uiColor: .label))
                }
            }
            ForEach(store.files) { e in
                Section {
                    Button { editing = e.stem } label: {
                        Text("Edit").foregroundStyle(Color(uiColor: .label))
                    }
                    .accessibilityLabel("Edit \(e.stem)")
                    .accessibilityIdentifier("editMapping \(e.stem)")
                    Button {
                        run { try store.duplicate(e.stem) } done: { copy in say("Duplicated \(e.stem) as \(copy).") }
                    } label: {
                        Text("Duplicate").foregroundStyle(Color(uiColor: .label))
                    }
                    .accessibilityLabel("Duplicate \(e.stem)")
                    .accessibilityIdentifier("duplicateMapping \(e.stem)")
                    Button(role: .destructive) {
                        pendingDelete = e.stem
                        confirmDelete = true
                    } label: {
                        Text("Delete")
                    }
                    .accessibilityLabel("Delete \(e.stem)")
                    .accessibilityIdentifier("deleteMapping \(e.stem)")
                } header: {
                    SectionHeader(e.stem)
                }
            }
        }
        .navigationTitle("Mappings")
        .navigationDestination(item: $editing) { stem in MappingEditorView(stem: stem) }
        .confirmationDialog("Delete this mapping?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete mapping", role: .destructive) {
                if let s = pendingDelete {
                    run { try store.delete(s) } done: { _ in say("Deleted \(s).") }
                }
            }
            Button("Keep it", role: .cancel) {}
        } message: {
            Text("The file moves to the Deleted folder inside Mappings, so you can bring it back with the Files app.")
        }
        .sheet(isPresented: $pasting, onDismiss: {
            // Import once the paste sheet has closed, so the problems sheet is not dropped.
            if let text = pastedText {
                pastedText = nil
                importMapping(text)
            }
        }) {
            PasteLayoutSheet(noun: "mapping") { pastedText = $0 }
        }
        .sheet(item: $notice) { n in
            ImportProblemSheet(report: n.report, imported: n.imported, noun: n.noun)
        }
        .onAppear { store.reload() }
    }

    private func report(_ text: String) -> String {
        if let client = model.client, let device = model.deviceId {
            return client.mappingReportForDevice(text: text, device: device)
        }
        return mappingReport(text: text)
    }

    /// Adds pasted mapping text. On success it opens; with warnings the report is shown too.
    private func importMapping(_ text: String) {
        do {
            let (stem, full) = try store.importText(text, report: report)
            editing = stem
            if let full {
                let n = DashboardStore.warningCount(in: full)
                say("Imported \(stem). \(n) \(n == 1 ? "warning" : "warnings"). The details are on screen.")
                notice = ImportNotice(report: full, imported: true, noun: "mapping")
            } else {
                say("Imported \(stem).")
            }
        } catch let failure as LayoutImportFailure {
            notice = ImportNotice(report: failure.report, imported: false, noun: "mapping")
            say("The mapping was not imported. The problems are on screen.")
        } catch {
            say(AppModel.message(error))
        }
    }

    private func say(_ text: String) { model.announcer.say(text, priority: .high) }

    private func run<T>(_ work: () throws -> T, done: (T) -> Void) {
        do { done(try work()) } catch { say(AppModel.message(error)) }
    }
}

/// A text editor for one mapping, with Check and Save as list rows.
struct MappingEditorView: View {
    @Environment(AppModel.self) private var model
    let stem: String
    @State private var text = ""
    @State private var result = ""
    @State private var loaded = false

    var body: some View {
        Form {
            Section {
                TextEditor(text: $text)
                    .font(.body.monospaced())
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .frame(minHeight: 320)
                    .accessibilityLabel("Mapping text")
                    .accessibilityIdentifier("mappingText")
            } header: {
                SectionHeader("Mapping text")
            }
            Section {
                Button { check() } label: {
                    Text("Check").foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityLabel("Check mapping")
                .accessibilityHint("Reads the text and says what is wrong, if anything.")
                .accessibilityIdentifier("checkMapping")
                Button { save() } label: {
                    Text("Save").foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityLabel("Save mapping")
                .accessibilityHint("Saves the file. Saving is allowed even when the check finds problems.")
                .accessibilityIdentifier("saveMapping")
                if !result.isEmpty {
                    Text(result)
                        .foregroundStyle(Color(uiColor: .label))
                        .accessibilityIdentifier("mappingResult")
                }
            } header: {
                SectionHeader("Check and save")
            }
        }
        .navigationTitle(stem)
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            guard !loaded else { return }
            loaded = true
            do { text = try MappingStore.shared.text(stem) } catch { report(AppModel.message(error)) }
        }
    }

    private func report(_ s: String) {
        result = s
        model.announcer.say(s, priority: .high)
    }

    private func verdict() -> String? { MappingStore.problems(in: text) }

    private func check() {
        report(verdict() ?? "No problems found.")
    }

    private func save() {
        let problem = verdict()
        do {
            try MappingStore.shared.write(text, stem: stem)
        } catch {
            report(AppModel.message(error))
            return
        }
        if let problem {
            report("Saved, but it has problems and will be skipped until they are fixed. \(problem)")
        } else {
            report("Saved. It is used the next time a surface connects.")
        }
    }
}
