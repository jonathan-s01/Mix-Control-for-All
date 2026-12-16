// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

// Declared dashboard variables and how far each reaches. The file declares them (the core's
// VarDecl); the app keeps their values:
//   screen: separate on each screen, in memory while the layout is open.
//   client: separate on each device, kept on this device across screens and launches.
//   shared: the same on every screen and surface, kept by the server.
// A variable nobody declared, such as sel.channel in an older layout, is kept while the
// layout is open.

struct DeclaredVariable: Identifiable, Equatable {
    let name: String
    let label: String
    /// "shared", "screen" or "client".
    let scope: String
    /// The starting value, as text.
    let initial: String
    var id: String { name }

    /// All declared variables of a layout file.
    static func of(_ json: String) -> [DeclaredVariable] {
        guard let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let vars = o["variables"] as? [[String: Any]] else { return [] }
        return vars.compactMap { v in
            guard let name = v["name"] as? String else { return nil }
            return DeclaredVariable(name: name, label: v["label"] as? String ?? name,
                                    scope: v["scope"] as? String ?? "screen", initial: Self.text(v["default"]))
        }
    }

    /// A JSON value as variables carry it: "3", "true", "show".
    static func text(_ v: Any?) -> String {
        switch v {
        // JSONSerialization gives NSNumber for both numbers and booleans, and 1 casts to
        // Bool, so ask which it really is.
        case let n as NSNumber where CFGetTypeID(n) == CFBooleanGetTypeID(): return n.boolValue ? "true" : "false"
        case let n as NSNumber:
            let d = n.doubleValue
            return d == d.rounded() && abs(d) < 1e15 ? String(Int(d)) : String(d)
        case let s as String: return s
        default: return ""
        }
    }

    static func reachWords(_ scope: String) -> String {
        switch scope {
        case "shared": "shared by every screen and surface"
        case "client": "separate on each device"
        default: "separate on each screen"
        }
    }

    /// "Selected channel, sel.channel, separate on each screen, starts at 1."
    var sentence: String {
        "\(label), \(name), \(Self.reachWords(scope)), starts at \(initial.isEmpty ? "nothing" : initial)."
    }
}

/// Values of client-scope variables, kept on this device per layout.
enum DeviceVariables {
    private static func key(_ layout: String) -> String { "dashboardVariables.\(layout)" }

    static func all(_ layout: String) -> [String: String] {
        UserDefaults.standard.dictionary(forKey: key(layout)) as? [String: String] ?? [:]
    }

    static func set(_ layout: String, _ name: String, _ value: String) {
        var d = all(layout)
        d[name] = value
        UserDefaults.standard.set(d, forKey: key(layout))
    }
}

// MARK: Editor

/// The Variables section of the layout editor: each variable as a sentence, its reach as
/// three buttons, and Remove.
struct VariablesSection: View {
    let editing: LayoutEditing
    let add: () -> Void
    static let reaches = [("screen", "Per screen"), ("client", "Per device"), ("shared", "Shared")]

    var body: some View {
        Section {
            SectionHeader("Variables")
            Text("A variable holds a value that controls and rules can read and change, such as the selected channel or a mode. Reach says where it is kept: separate on each screen, separate on each device, or shared by every screen and surface.")
                .fixedSize(horizontal: false, vertical: true)
            ForEach(editing.variables) { v in
                Text(v.sentence)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("variable \(v.name)")
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) { buttons(v) }
                    VStack(alignment: .leading, spacing: 8) { buttons(v) }
                }
            }
            Button("Add a variable", action: add)
                .accessibilityIdentifier("editor add variable")
            Text("Controls set a variable with Sets in their details, and rules with Set a variable.")
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

extension VariablesSection {
    @ViewBuilder
    func buttons(_ v: DeclaredVariable) -> some View {
        ForEach(Self.reaches, id: \.0) { scope, title in
            let on = v.scope == scope
            Button {
                if !on { editing.apply(["op": "set_variable_scope", "name": v.name, "scope": scope]) }
            } label: {
                Text(on ? "\(title), chosen" : title).fixedSize(horizontal: false, vertical: true)
            }
            .buttonStyle(.bordered)
            .accessibilityLabel("\(v.label): \(title)")
            .accessibilityAddTraits(on ? .isSelected : [])
            .accessibilityIdentifier("variable reach \(v.name) \(scope)")
        }
        Button(role: .destructive) {
            editing.apply(["op": "remove_variable", "name": v.name])
        } label: {
            Text("Remove").fixedSize(horizontal: false, vertical: true)
        }
        .buttonStyle(.bordered)
        .accessibilityLabel("Remove \(v.label)")
        .accessibilityIdentifier("variable remove \(v.name)")
    }
}

/// A new variable: name, spoken label, starting value and reach.
struct VariableForm: View {
    let add: ([String: Any]) -> Void
    @State private var name = ""
    @State private var label = ""
    @State private var initial = ""
    @State private var scope = "screen"

    var body: some View {
        Form {
            Section {
                SectionHeader("New variable")
                TextField("Name, such as mode or sel.channel", text: $name, axis: .vertical)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("variable name")
                TextField("Spoken label, such as Mode", text: $label, axis: .vertical)
                    .accessibilityIdentifier("variable label")
                TextField("Starting value, such as setup or 1", text: $initial, axis: .vertical)
                    .textInputAutocapitalization(.never)
                    .accessibilityIdentifier("variable initial")
            }
            Section {
                SectionHeader("Reach")
                ForEach(VariablesSection.reaches, id: \.0) { s, title in
                    Button {
                        scope = s
                    } label: {
                        Text("\(title): \(DeclaredVariable.reachWords(s))" + (s == scope ? ", chosen" : ""))
                            .foregroundStyle(Color(uiColor: .label))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityAddTraits(s == scope ? .isSelected : [])
                    .accessibilityIdentifier("variable new reach \(s)")
                }
            }
            Section {
                Button("Add variable") { make() }
                    .accessibilityIdentifier("variable add")
                Text("Shared values are kept by the server, so every screen and surface sees the same one.")
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .navigationTitle("New variable")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func make() {
        let n = name.trimmingCharacters(in: .whitespaces)
        let l = label.trimmingCharacters(in: .whitespaces)
        add(["name": n, "label": l.isEmpty ? n : l, "scope": scope, "default": RuleForm.typed(initial)])
    }
}
