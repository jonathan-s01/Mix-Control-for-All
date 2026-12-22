// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit

/// "Set up a control surface": one plain question at a time. The server holds the questions, so
/// the web page, the command line and this app all ask the same ones. Server mode only.
struct WizardView: View {
    @Environment(AppModel.self) private var model
    @State private var step: WizardStep?
    @State private var problem = ""
    @State private var choice = 1
    @State private var typed = ""
    @State private var busy = false
    @State private var copied = false
    @AccessibilityFocusState private var questionFocused: Bool

    var body: some View {
        List {
            Section {
                Text("Answer a few questions and Switchboard writes the surface's settings for you. Nothing changes on your devices.")
                    .foregroundStyle(Color(uiColor: .label))
            }
            if let step {
                if step.done {
                    done(step)
                } else if step.question.isEmpty {
                    stopped(step)
                } else {
                    question(step)
                }
            } else {
                Section {
                    Text("Starting.").foregroundStyle(Color(uiColor: .label))
                }
            }
        }
        .navigationTitle("Set up a control surface")
        .task { if step == nil { await send("start", "") } }
    }

    // MARK: A question

    @ViewBuilder
    private func question(_ s: WizardStep) -> some View {
        Section {
            Text(s.question)
                .font(.headline)
                .foregroundStyle(Color(uiColor: .label))
                .accessibilityAddTraits(.isHeader)
                .accessibilityFocused($questionFocused)
                .accessibilityIdentifier("wizard question")
            if s.options.isEmpty {
                TextField("", text: $typed)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityLabel(s.question)
                    .accessibilityIdentifier("wizard text")
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit { Task { await next() } }
            } else {
                ForEach(Array(s.options.enumerated()), id: \.offset) { i, option in
                    let selected = choice == i + 1
                    Button { choice = i + 1 } label: {
                        HStack(alignment: .firstTextBaseline) {
                            Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                                .accessibilityHidden(true)
                            Text(option).frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .foregroundStyle(Color(uiColor: .label))
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityValue("option \(i + 1) of \(s.options.count)")
                    .accessibilityIdentifier("wizard option \(i + 1)")
                }
            }
            if !problem.isEmpty {
                Text(problem)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityIdentifier("wizard error")
            }
        }
        Section {
            actionRow("Back", id: "wizard back") { Task { await send("back", "") } }
            actionRow("Cancel setup", id: "wizard cancel") { Task { await send("cancel", "") } }
            actionRow("Next", id: "wizard next", bold: true) { Task { await next() } }
        }
    }

    private func actionRow(_ title: String, id: String, bold: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .fontWeight(bold ? .bold : .regular)
                .foregroundStyle(Color(uiColor: .label))
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .disabled(busy)
        .accessibilityIdentifier(id)
    }

    private func next() async {
        guard let step else { return }
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        await send("answer", step.options.isEmpty ? typed : String(choice))
    }

    // MARK: The end

    @ViewBuilder
    private func done(_ s: WizardStep) -> some View {
        Section {
            Text("Setup finished")
                .font(.headline)
                .foregroundStyle(Color(uiColor: .label))
                .accessibilityAddTraits(.isHeader)
                .accessibilityFocused($questionFocused)
            Text(s.message)
                .foregroundStyle(Color(uiColor: .label))
                .accessibilityIdentifier("wizard note")
        }
        Section {
            Text(s.mapping)
                .font(.system(.body, design: .monospaced))
                .foregroundStyle(Color(uiColor: .label))
                .textSelection(.enabled)
                .accessibilityIdentifier("wizard mapping")
            ShareLink(item: s.mapping) {
                Text("Share the mapping").foregroundStyle(Color(uiColor: .label))
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .accessibilityIdentifier("wizard share")
            actionRow("Copy the mapping", id: "wizard copy") {
                UIPasteboard.general.string = s.mapping
                model.announcer.say("Copied the mapping.")
            }
            actionRow("Set up another surface", id: "wizard again") { Task { await send("start", "") } }
        } header: {
            SectionHeader("The surface, as text")
        }
    }

    @ViewBuilder
    private func stopped(_ s: WizardStep) -> some View {
        Section {
            Text(s.message.isEmpty ? "The setup stopped." : s.message)
                .foregroundStyle(Color(uiColor: .label))
                .accessibilityIdentifier("wizard stopped")
            actionRow("Start again", id: "wizard again") { Task { await send("start", "") } }
        }
    }

    // MARK: Asking the server

    private func send(_ action: String, _ text: String) async {
        guard let client = model.client else { return }
        busy = true
        let r = await client.wizardCommand(action: action, text: text)
        busy = false
        if !r.ok {
            // The same question stays; say what was wrong. A failed start has nothing to keep.
            problem = r.message
            if step == nil { step = r }
            model.announcer.say(r.message, priority: .high)
            return
        }
        problem = ""
        if action == "cancel" {
            model.announcer.say(r.message)
            step = nil
            typed = ""
            choice = 1
            await send("start", "")
            return
        }
        if action != "back" || r.options != step?.options { choice = 1 }
        typed = ""
        step = r
        if r.done { model.announcer.say(r.message) }
        // Move the screen reader to the new question.
        questionFocused = false
        try? await Task.sleep(nanoseconds: 150_000_000)
        questionFocused = true
    }
}
