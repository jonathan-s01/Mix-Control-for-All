// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit

// The layout editor. It is a list, not a canvas: every item of the layout is one row that
// reads the core's sentence, and everything that changes the layout is an action on a row,
// offered both as a VoiceOver action and in a visible Actions menu. The core does every edit
// (DashboardEditor.apply) and says what it did; this file only gathers choices and speaks.

/// One editing session over a saved layout.
@MainActor
@Observable
final class LayoutEditing {
    let key: String
    private(set) var editor: DashboardEditor?
    private(set) var rows: [OutlineRow] = []
    private(set) var canUndo = false
    private(set) var canRedo = false
    private(set) var problem: String?
    /// The variables the layout declares.
    private(set) var variables: [DeclaredVariable] = []
    /// Bumped after every change, so open detail screens reload.
    private(set) var revision = 0
    /// The row VoiceOver should land on after a change.
    var focus: String?
    let announcer: Announcer

    init(key: String, json: String, announcer: Announcer) {
        self.key = key
        self.announcer = announcer
        do {
            editor = try DashboardEditor.open(json: json)
        } catch {
            problem = AppModel.message(error)
        }
        refresh()
    }

    var name: String { editor?.name() ?? "Layout" }
    /// The theme the layout itself uses, for measuring contrast.
    var themeId: String {
        guard let json = try? editor?.toJson() else { return "system-dark" }
        return DashboardMeta.of(json)?.theme ?? "system-dark"
    }

    private func refresh() {
        rows = editor?.outline() ?? []
        canUndo = editor?.canUndo() ?? false
        canRedo = editor?.canRedo() ?? false
        variables = (try? editor?.toJson()).map(DeclaredVariable.of) ?? []
        revision += 1
    }

    static func rowKey(_ r: OutlineRow) -> String {
        switch r.row {
        case "screen": "screen:\(r.screen)"
        case "view": "view:\(r.screen)/\(r.view)"
        default: "node:\(r.id)"
        }
    }

    /// Applies one operation. Speaks the core's sentence (or its error), saves, and moves
    /// VoiceOver to the changed row. Returns whether it worked.
    @discardableResult
    func apply(_ op: [String: Any], focusOn: String? = nil) -> Bool {
        guard let editor else { return false }
        let before = Set(rows.map(Self.rowKey))
        let index = focusOn.flatMap { k in rows.firstIndex { Self.rowKey($0) == k } }
        do {
            let data = try JSONSerialization.data(withJSONObject: op)
            let sentence = try editor.apply(opJson: String(decoding: data, as: UTF8.self))
            refresh()
            let added = rows.map(Self.rowKey).first { !before.contains($0) }
            if let added {
                focus = added
            } else if let focusOn, rows.contains(where: { Self.rowKey($0) == focusOn }) {
                focus = focusOn
            } else if let index, !rows.isEmpty {
                focus = Self.rowKey(rows[max(0, min(index - 1, rows.count - 1))])
            }
            finish(sentence)
            return true
        } catch {
            announcer.say(AppModel.message(error), priority: .high)
            return false
        }
    }

    func undo() {
        guard let s = editor?.undo() else { return announcer.say("Nothing to undo.", priority: .high) }
        refresh()
        finish(s)
    }

    func redo() {
        guard let s = editor?.redo() else { return announcer.say("Nothing to redo.", priority: .high) }
        refresh()
        finish(s)
    }

    /// Speaks after VoiceOver has moved, so the move does not cut the sentence off.
    private func finish(_ sentence: String) {
        let note = save()
        let text = [sentence, note].compactMap { $0 }.joined(separator: " ")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [announcer] in
            announcer.say(text, priority: .high)
        }
    }

    /// Saves when there are no errors; returns a sentence when it could not.
    @discardableResult
    func save() -> String? {
        guard let editor else { return nil }
        if editor.hasErrors() {
            let first = editor.check().first { !$0.hasPrefix("Warning") } ?? ""
            return "Not saved until this is fixed: \(first)"
        }
        do {
            try DashboardStore.shared.write(try editor.toJson(), key: key)
            return nil
        } catch {
            return AppModel.message(error)
        }
    }

    func check() -> String {
        let issues = editor?.check() ?? []
        return issues.isEmpty ? "No problems found." : issues.joined(separator: " ")
    }

    func nodeJSON(_ id: String) -> [String: Any] {
        guard let s = editor?.nodeJson(id: id),
              let o = try? JSONSerialization.jsonObject(with: Data(s.utf8)) as? [String: Any] else { return [:] }
        return o
    }

    func newView(_ title: String) -> Any? { Self.object(editor?.newView(title: title)) }
    func newScreen(_ name: String) -> Any? { Self.object(editor?.newScreen(name: name)) }

    static func object(_ json: String?) -> Any? {
        json.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) }
    }

    // MARK: Outline helpers

    func row(_ key: String) -> OutlineRow? { rows.first { Self.rowKey($0) == key } }

    /// The rows inside `r`, not counting `r`.
    func descendants(of r: OutlineRow) -> [OutlineRow] {
        guard let i = rows.firstIndex(of: r) else { return [] }
        var out: [OutlineRow] = []
        for x in rows[(i + 1)...] {
            if x.depth <= r.depth { break }
            out.append(x)
        }
        return out
    }

    /// The node holding `r`, and `r`'s place among its siblings (from 0).
    func parent(of r: OutlineRow) -> (id: String, index: Int)? {
        guard let i = rows.firstIndex(of: r), r.row == "node" else { return nil }
        var index = 0
        for x in rows[..<i].reversed() {
            if x.depth == r.depth { index += 1 }
            if x.depth < r.depth {
                return x.row == "node" ? (x.id, index) : nil
            }
        }
        return nil
    }

    /// The top item of a view, where new items go.
    func root(of view: OutlineRow) -> OutlineRow? {
        descendants(of: view).first { $0.row == "node" }
    }

    /// Item rows that can hold others and are not `r` or inside it.
    func containers(besides r: OutlineRow) -> [OutlineRow] {
        let inside = Set(descendants(of: r).map(\.id))
        return rows.filter { $0.row == "node" && $0.container && $0.id != r.id && !inside.contains($0.id) }
    }

    /// The name of a screen or view as the outline speaks it.
    func title(of r: OutlineRow) -> String {
        guard let json = try? editor?.toJson(), let meta = DashboardMeta.of(json),
              let s = meta.screens.first(where: { $0.id == r.screen }) else { return r.spoken }
        if r.row == "screen" { return s.name }
        return s.views.first { $0.id == r.view }?.title ?? r.spoken
    }

    func screenTheme(_ screen: String) -> String? {
        guard let json = try? editor?.toJson() else { return nil }
        return DashboardMeta.of(json)?.screens.first { $0.id == screen }?.theme
    }
}

/// What an editor sheet is for.
enum EditorSheet: Identifiable {
    case add(parent: String, index: Int?, place: String)
    case moveInto(OutlineRow)
    case screenTheme(String)
    case addVariable

    var id: String {
        switch self {
        case let .add(p, i, _): "add \(p) \(i ?? -1)"
        case let .moveInto(r): "move \(r.id)"
        case let .screenTheme(s): "theme \(s)"
        case .addVariable: "add variable"
        }
    }
}

/// A question that asks for a name.
struct NameAsk: Identifiable {
    let id = UUID()
    let title: String
    let message: String
    var text: String
    let done: (String) -> Void
}

/// The editor screen for one saved layout.
struct DashboardEditorView: View {
    @Environment(AppModel.self) private var model
    let key: String
    @State private var editing: LayoutEditing?
    @State private var sheet: EditorSheet?
    @State private var ask: NameAsk?
    @State private var askText = ""
    @State private var confirmDelete: OutlineRow?
    @State private var details: String?
    @AccessibilityFocusState private var focused: String?

    var body: some View {
        Group {
            if let editing {
                list(editing)
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Edit \(editing?.name ?? "layout")")
        .onAppear(perform: open)
    }

    private func open() {
        guard editing == nil, let device = model.deviceId else { return }
        do {
            editing = LayoutEditing(key: key, json: try DashboardStore.shared.json(key, device: device), announcer: model.announcer)
        } catch {
            model.announcer.say(AppModel.message(error), priority: .high)
        }
    }

    private func list(_ e: LayoutEditing) -> some View {
        List {
            if let p = e.problem {
                Text(p)
            }
            Section {
                // Never dimmed: dimmed text is hard to read. When there is nothing to undo, the
                // row says so and pressing it says so too.
                Button(e.canUndo ? "Undo" : "Undo, nothing to undo yet") { e.undo() }
                    .accessibilityIdentifier("editor undo")
                Button(e.canRedo ? "Redo" : "Redo, nothing to redo") { e.redo() }
                    .accessibilityIdentifier("editor redo")
                Button("Check for problems") { model.announcer.say(e.check(), priority: .high) }
                    .accessibilityIdentifier("editor check")
                Button("Save now") {
                    model.announcer.say(e.save() ?? "Saved \(e.name).", priority: .high)
                }
                .accessibilityIdentifier("editor save")
                Text("Every change is saved as you make it, unless the layout has an error. Undo and Redo step through your changes.")
                    .fixedSize(horizontal: false, vertical: true)
            }
            Section {
                SectionHeader("Screens, views and items")
                ForEach(e.rows, id: \.self) { r in
                    row(r, e)
                }
                Button("Add a screen") {
                    askName("New screen", "Name the screen.", "Screen") { name in
                        if let s = e.newScreen(name) { e.apply(["op": "add_screen", "screen": s]) }
                    }
                }
                .accessibilityIdentifier("editor add screen")
                Text("Each row has actions. With VoiceOver, swipe up or down on a row to hear them. Or choose the row's Actions button.")
                    .fixedSize(horizontal: false, vertical: true)
            }
            VariablesSection(editing: e) { sheet = .addVariable }
        }
        .onChange(of: e.focus) { _, f in
            guard let f else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { focused = f }
        }
        .navigationDestination(item: $details) { id in
            NodeDetailsView(editing: e, id: id)
        }
        .sheet(item: $sheet) { s in
            NavigationStack { sheetView(s, e) }
        }
        .alert(ask?.title ?? "", isPresented: Binding(get: { ask != nil }, set: { if !$0 { ask = nil } })) {
            TextField("Name", text: $askText)
                .accessibilityIdentifier("editor name field")
            Button("OK") {
                let t = askText.trimmingCharacters(in: .whitespaces)
                if let ask, !t.isEmpty { ask.done(t) }
                ask = nil
            }
            Button("Cancel", role: .cancel) { ask = nil }
        } message: {
            Text(ask?.message ?? "")
        }
        .confirmationDialog("Delete?", isPresented: Binding(get: { confirmDelete != nil }, set: { if !$0 { confirmDelete = nil } }), presenting: confirmDelete) { r in
            Button("Delete \(r.row == "node" ? "item" : r.row)", role: .destructive) { delete(r, e) }
            Button("Keep it", role: .cancel) {}
        } message: { r in
            Text("Delete \(r.spoken)? Undo brings it back.")
        }
    }

    private func askName(_ title: String, _ message: String, _ start: String, done: @escaping (String) -> Void) {
        askText = start
        ask = NameAsk(title: title, message: message, text: start, done: done)
    }

    // MARK: Rows

    private struct RowAction {
        let name: String
        let id: String
        var destructive = false
        let run: () -> Void
    }

    private func actions(_ r: OutlineRow, _ e: LayoutEditing) -> [RowAction] {
        switch r.row {
        case "screen":
            return [
                RowAction(name: "Add a view", id: "add view") {
                    askName("New view", "Name the view.", "View") { t in
                        if let v = e.newView(t) { e.apply(["op": "add_view", "screen": r.screen, "view": v]) }
                    }
                },
                RowAction(name: "Rename", id: "rename") {
                    askName("Rename screen", "A new name for the screen.", e.title(of: r)) { t in
                        e.apply(["op": "rename", "screen": r.screen, "name": t], focusOn: LayoutEditing.rowKey(r))
                    }
                },
                RowAction(name: "Theme", id: "theme") { sheet = .screenTheme(r.screen) },
                RowAction(name: "Delete", id: "delete", destructive: true) { confirmDelete = r },
            ]
        case "view":
            var list: [RowAction] = []
            if let root = e.root(of: r) {
                list.append(RowAction(name: "Add item", id: "add") { sheet = .add(parent: root.id, index: nil, place: "in \(e.title(of: r))") })
            }
            list += [
                RowAction(name: "Rename", id: "rename") {
                    askName("Rename view", "A new name for the view.", e.title(of: r)) { t in
                        e.apply(["op": "rename", "screen": r.screen, "view": r.view, "name": t], focusOn: LayoutEditing.rowKey(r))
                    }
                },
                RowAction(name: "Delete", id: "delete", destructive: true) { confirmDelete = r },
            ]
            return list
        default:
            let me = LayoutEditing.rowKey(r)
            var list = [RowAction(name: "Edit details", id: "details") { details = r.id }]
            if r.container {
                list.append(RowAction(name: "Add inside", id: "add inside") { sheet = .add(parent: r.id, index: nil, place: "inside \(r.spoken)") })
            }
            if let p = e.parent(of: r) {
                list.append(RowAction(name: "Add after", id: "add after") { sheet = .add(parent: p.id, index: p.index + 1, place: "after \(r.spoken)") })
                list += [
                    RowAction(name: "Move up", id: "move up") { e.apply(["op": "nudge", "id": r.id, "by": -1], focusOn: me) },
                    RowAction(name: "Move down", id: "move down") { e.apply(["op": "nudge", "id": r.id, "by": 1], focusOn: me) },
                    RowAction(name: "Move into another group", id: "move into") { sheet = .moveInto(r) },
                    RowAction(name: "Duplicate", id: "duplicate") { e.apply(["op": "duplicate", "id": r.id]) },
                    RowAction(name: "Delete", id: "delete", destructive: true) { confirmDelete = r },
                ]
            }
            return list
        }
    }

    private func row(_ r: OutlineRow, _ e: LayoutEditing) -> some View {
        let acts = actions(r, e)
        let key = LayoutEditing.rowKey(r)
        let ident = r.row == "node" ? r.id : key
        return HStack(alignment: .center, spacing: 12) {
            Button {
                if r.row == "node" { details = r.id } else { acts.first?.run() }
            } label: {
                Text(r.spoken)
                    .font(r.row == "node" ? .body : .headline)
                    .foregroundStyle(Color(uiColor: .label))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(r.spoken)
            .accessibilityAddTraits(r.row == "node" ? [] : .isHeader)
            .accessibilityHint(r.row == "node" ? "Opens its details. Actions are available." : "Actions are available.")
            .accessibilityActions {
                ForEach(acts, id: \.id) { a in
                    Button(a.name, action: a.run)
                }
            }
            .accessibilityFocused($focused, equals: key)
            .accessibilityIdentifier("outline \(ident)")
            Menu {
                ForEach(acts, id: \.id) { a in
                    Button(a.name, role: a.destructive ? .destructive : nil, action: a.run)
                        .accessibilityIdentifier("action \(a.id)")
                }
            } label: {
                Text("Actions")
                    .font(.body.weight(.semibold))
                    .frame(minWidth: 44, minHeight: 44)
            }
            .menuStyle(.button)
            .buttonStyle(.borderless)
            .accessibilityLabel("Actions for \(r.spoken)")
            .accessibilityIdentifier("actions \(ident)")
        }
        .padding(.leading, CGFloat(r.depth) * 16)
    }

    private func delete(_ r: OutlineRow, _ e: LayoutEditing) {
        switch r.row {
        case "screen": e.apply(["op": "remove_screen", "id": r.screen], focusOn: LayoutEditing.rowKey(r))
        case "view": e.apply(["op": "remove_view", "screen": r.screen, "view": r.view], focusOn: LayoutEditing.rowKey(r))
        default: e.apply(["op": "remove", "id": r.id], focusOn: LayoutEditing.rowKey(r))
        }
    }

    // MARK: Sheets

    @ViewBuilder
    private func sheetView(_ s: EditorSheet, _ e: LayoutEditing) -> some View {
        switch s {
        case .addVariable:
            VariableForm { decl in
                if e.apply(["op": "add_variable", "decl": decl]) { sheet = nil }
            }
        case let .add(parent, index, place):
            AddItemView(place: place) { node in
                var op: [String: Any] = ["op": "add_node", "parent": parent, "node": node]
                if let index { op["index"] = index }
                if e.apply(op) { sheet = nil }
            }
        case let .moveInto(r):
            List {
                ForEach(e.containers(besides: r), id: \.self) { c in
                    Button {
                        sheet = nil
                        e.apply(["op": "move_node", "id": r.id, "parent": c.id], focusOn: LayoutEditing.rowKey(r))
                    } label: {
                        Text(c.spoken).foregroundStyle(Color(uiColor: .label))
                    }
                    .accessibilityIdentifier("into \(c.id)")
                }
            }
            .navigationTitle("Move into")
            .navigationBarTitleDisplayMode(.inline)
        case let .screenTheme(screen):
            ScreenThemeList(current: e.screenTheme(screen)) { t in
                sheet = nil
                var op: [String: Any] = ["op": "set_theme", "screen": screen]
                if let t { op["theme"] = t }
                e.apply(op, focusOn: "screen:\(screen)")
            }
        }
    }
}

/// Picks a theme for one screen, or none to use the layout's.
struct ScreenThemeList: View {
    let current: String?
    let pick: (String?) -> Void

    var body: some View {
        List {
            row(nil, "The layout's theme")
            ForEach(dashboardThemes(), id: \.id) { t in row(t.id, t.name) }
        }
        .navigationTitle("Screen theme")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func row(_ id: String?, _ name: String) -> some View {
        Button { pick(id) } label: {
            Text(id == current ? "\(name), current" : name).foregroundStyle(Color(uiColor: .label))
        }
        .accessibilityAddTraits(id == current ? .isSelected : [])
        .accessibilityIdentifier("screen theme \(id ?? "none")")
    }
}

// MARK: Adding

/// Pick a kind of item, then name it, then (for controls) what it controls.
struct AddItemView: View {
    let place: String
    let add: ([String: Any]) -> Void
    @State private var search = ""

    var body: some View {
        List {
            ForEach(kinds(), id: \.kind) { k in
                NavigationLink {
                    NewItemForm(kind: k, add: add)
                } label: {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(k.name.capitalized).font(.headline)
                        Text(k.about)
                    }
                    .foregroundStyle(Color(uiColor: .label))
                    .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("kind \(k.kind)")
            }
        }
        .searchable(text: $search, prompt: "Search kinds")
        .navigationTitle("Add \(place)")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func kinds() -> [KindInfo] {
        let q = search.trimmingCharacters(in: .whitespaces).lowercased()
        let all = dashboardKinds()
        return q.isEmpty ? all : all.filter { $0.name.lowercased().contains(q) || $0.about.lowercased().contains(q) }
    }
}

/// The label, and for controls the target, of a new item.
struct NewItemForm: View {
    @Environment(AppModel.self) private var model
    let kind: KindInfo
    let add: ([String: Any]) -> Void
    @State private var label = ""
    @State private var target: String?
    @State private var follows = false
    @State private var picking = false

    var body: some View {
        Form {
            Section {
                SectionHeader("Label")
                TextField("Label", text: $label)
                    .accessibilityIdentifier("new label")
                Text(kind.interactive ? "What VoiceOver says for it, such as Vocal." : "Optional.")
                    .fixedSize(horizontal: false, vertical: true)
            }
            if kind.interactive {
                Section {
                    SectionHeader("Controls")
                    Button {
                        picking = true
                    } label: {
                        Text(target.map { "Controls \(model.name($0))" } ?? "Choose what it controls")
                            .foregroundStyle(Color(uiColor: .label))
                    }
                    .accessibilityIdentifier("new target")
                    if let t = target, TargetPicker.template(t) != nil {
                        Toggle("Follows the selected channel", isOn: $follows)
                            .accessibilityHint("When on, it controls whichever channel is selected instead of this one.")
                            .accessibilityIdentifier("new follows")
                    }
                }
            }
            Section {
                Button("Add \(kind.name)") { make() }
                    .accessibilityIdentifier("new add")
            }
        }
        .navigationTitle("New \(kind.name)")
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(isPresented: $picking) {
            TargetPicker { path in
                target = path
                if label.isEmpty { label = model.name(path) }
                picking = false
            }
        }
    }

    private func make() {
        guard let json = try? dashboardNewNode(kind: kind.kind, label: label.trimmingCharacters(in: .whitespaces)),
              var node = LayoutEditing.object(json) as? [String: Any] else {
            model.announcer.say("That item could not be made.", priority: .high)
            return
        }
        if let t = target, let device = model.deviceId {
            let path = follows ? (TargetPicker.template(t) ?? t) : t
            node["bind"] = ["targets": ["\(device):\(path)"]]
        }
        add(node)
    }
}

/// Choose a parameter: a strip, then one of its controls.
struct TargetPicker: View {
    @Environment(AppModel.self) private var model
    /// Called with the chosen path; the caller closes the picker.
    let pick: (String) -> Void
    @State private var search = ""

    /// A channel path with its number replaced by the selected channel, such as
    /// ch/{sel.channel:02}/mix/fader, or nil when it is not a channel path.
    static func template(_ path: String) -> String? {
        let parts = path.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count > 2, parts[0] == "ch", Int(parts[1]) != nil else { return nil }
        return (["ch", "{sel.channel:02}"] + parts.dropFirst(2).map(String.init)).joined(separator: "/")
    }

    var body: some View {
        List {
            ForEach(strips(), id: \.id) { strip in
                NavigationLink {
                    List {
                        ForEach(options(strip), id: \.0) { path, title in
                            Button {
                                pick(path)
                            } label: {
                                Text(title).foregroundStyle(Color(uiColor: .label))
                            }
                            .accessibilityIdentifier("param \(path)")
                        }
                    }
                    .navigationTitle(strip.name)
                } label: {
                    Text("\(strip.name), \(strip.numberLabel)").foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityIdentifier("pick strip \(strip.id)")
            }
        }
        .searchable(text: $search, prompt: "Search channels")
        .navigationTitle("What it controls")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func strips() -> [Strip] {
        let all = model.pages.filter { !$0.id.hasPrefix("sends-") }.flatMap(\.strips)
        let q = search.trimmingCharacters(in: .whitespaces).lowercased()
        return q.isEmpty ? all : all.filter { $0.name.lowercased().contains(q) || $0.numberLabel.lowercased().contains(q) }
    }

    private func options(_ strip: Strip) -> [(String, String)] {
        [strip.fader, strip.toggle, strip.solo, strip.pan].compactMap { $0 }.map { ($0, model.name($0)) }
    }
}

// MARK: Details

/// Everything about one item, each field changed through an operation.
struct NodeDetailsView: View {
    @Environment(AppModel.self) private var model
    let editing: LayoutEditing
    let id: String
    @State private var node: [String: Any] = [:]
    @State private var label = ""
    @State private var visible = ""
    @State private var visibleProblem: String?
    @State private var tags = ""
    @State private var exact = ""
    @State private var numbers: [String: String] = [:]
    @State private var sets = ""
    @State private var addingRule = false
    @State private var pickingTarget = false
    @State private var colourEditing: String?
    /// What Test rule said, by rule number.
    @State private var tested: [Int: String] = [:]

    private static let sizes = ["small", "medium", "large", "huge", "fill"]
    private static let weights = ["regular", "medium", "semibold", "bold", "heavy", "black"]
    private static let parts = ["thumb", "track", "scale", "mute", "solo", "select", "meter", "value"]

    private var kind: String { node["kind"] as? String ?? "" }
    private var style: [String: Any] { node["style"] as? [String: Any] ?? [:] }
    private var bind: [String: Any]? { node["bind"] as? [String: Any] }
    private var props: [String: Any] { node["props"] as? [String: Any] ?? [:] }
    private var rules: [[String: Any]] { node["rules"] as? [[String: Any]] ?? [] }
    private var isControl: Bool { dashboardKinds().first { $0.kind == kind }?.interactive ?? false }

    var body: some View {
        Form {
            Section {
                SectionHeader("Label")
                TextField("Label", text: $label)
                    .onSubmit { apply(["op": "set_label", "id": id, "label": label.isEmpty ? NSNull() : label]) }
                    .accessibilityIdentifier("detail label")
                Button("Apply label") { apply(["op": "set_label", "id": id, "label": label.isEmpty ? NSNull() : label]) }
                    .accessibilityIdentifier("detail apply label")
            }
            sizeSection
            Section {
                SectionHeader("Visible when")
                TextField("Visible when, such as sel.channel == 1", text: $visible)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .accessibilityIdentifier("detail visible")
                Button("Apply condition") { applyVisible() }
                if let visibleProblem {
                    Text(visibleProblem).accessibilityIdentifier("detail visible problem")
                }
                Text("Leave it empty to always show the item.")
            }
            Section {
                SectionHeader("Tags")
                TextField("Tags, separated by commas", text: $tags)
                    .textInputAutocapitalization(.never)
                    .onSubmit(applyTags)
                    .accessibilityIdentifier("detail tags")
                Button("Apply tags", action: applyTags)
            }
            if isControl || bind != nil { bindingSection }
            styleSection
            kindSection
            rulesSection
        }
        .navigationTitle(label.isEmpty ? kind.capitalized : label)
        .onAppear(perform: load)
        .onChange(of: editing.revision) { _, _ in reload() }
        .navigationDestination(item: $colourEditing) { cid in
            let spec = colourSpec(cid)
            ColourChoice(title: spec.title, current: spec.value, against: spec.against, isText: spec.isText, theme: editing.themeId) { c in
                colourEditing = nil
                setStyle(spec.path, c)
            }
        }
        .navigationDestination(isPresented: $pickingTarget) {
            TargetPicker { path in
                pickingTarget = false
                guard let device = model.deviceId else { return }
                setBind(targets: (bind?["targets"] as? [String] ?? []) + ["\(device):\(path)"])
            }
        }
        .sheet(isPresented: $addingRule) {
            NavigationStack { RuleForm { rule in addingRule = false; apply(["op": "add_rule", "id": id, "rule": rule]) } }
        }
    }

    // MARK: Loading and applying

    private func load() {
        reload()
        label = node["label"] as? String ?? ""
        visible = node["visible"] as? String ?? ""
        tags = (node["tags"] as? [String] ?? []).joined(separator: ", ")
        sets = bind?["sets"] as? String ?? ""
        if let n = node["size"] as? Double { exact = Self.format(n) }
        for k in ["min", "max", "fine", "coarse"] { numbers["bind.\(k)"] = (bind?[k] as? Double).map(Self.format) ?? "" }
        if let o = style["outline"] as? [String: Any] {
            numbers["outline.width"] = (o["width"] as? Double).map(Self.format) ?? ""
            numbers["outline.radius"] = (o["radius"] as? Double).map(Self.format) ?? ""
        }
        numbers["text.size"] = ((style["text"] as? [String: Any])?["size"] as? Double).map(Self.format) ?? ""
        for k in ["columns", "rows"] { numbers["prop.\(k)"] = (props[k] as? Double).map(Self.format) ?? "" }
    }

    private func reload() { node = editing.nodeJSON(id) }

    static func format(_ d: Double) -> String { d == d.rounded() ? String(Int(d)) : String(d) }

    private func number(_ key: String) -> Double? {
        Double((numbers[key] ?? "").trimmingCharacters(in: .whitespaces).replacingOccurrences(of: ",", with: "."))
    }

    @discardableResult
    private func apply(_ op: [String: Any]) -> Bool {
        let ok = editing.apply(op, focusOn: "node:\(id)")
        reload()
        return ok
    }

    private func applyVisible() {
        let v = visible.trimmingCharacters(in: .whitespaces)
        guard let editor = editing.editor else { return }
        do {
            let op: [String: Any] = ["op": "set_visible", "id": id, "expr": v.isEmpty ? NSNull() : v]
            _ = try editor.apply(opJson: String(decoding: try JSONSerialization.data(withJSONObject: op), as: UTF8.self))
            _ = editor.undo()
            visibleProblem = nil
            apply(op)
        } catch {
            visibleProblem = AppModel.message(error)
            model.announcer.say(visibleProblem ?? "", priority: .high)
        }
    }

    private func applyTags() {
        let list = tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        apply(["op": "set_tags", "id": id, "tags": list])
    }

    // MARK: Size

    private var sizeSection: some View {
        let current: String = (node["size"] as? String) ?? ((node["size"] as? Double) != nil ? "points" : "theme")
        return Section {
            SectionHeader("Size")
            ForEach(["theme"] + Self.sizes + ["points"], id: \.self) { s in
                Button {
                    switch s {
                    case "theme": apply(["op": "set_size", "id": id, "size": NSNull()])
                    case "points":
                        if let n = Double(exact) { apply(["op": "set_size", "id": id, "size": n]) } else {
                            model.announcer.say("Type a number of points first, then choose Exact points.", priority: .high)
                        }
                    default: apply(["op": "set_size", "id": id, "size": s])
                    }
                } label: {
                    Text(Self.sizeName(s) + (s == current ? ", current" : "")).foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityAddTraits(s == current ? .isSelected : [])
                .accessibilityIdentifier("size \(s)")
            }
            TextField("Exact points", text: $exact)
                .keyboardType(.numbersAndPunctuation)
                .accessibilityIdentifier("detail points")
        }
    }

    static func sizeName(_ s: String) -> String {
        switch s {
        case "theme": "The theme's size"
        case "points": "Exact points"
        default: s.capitalized
        }
    }

    // MARK: Binding

    private var bindingSection: some View {
        let targets = bind?["targets"] as? [String] ?? []
        return Section {
            SectionHeader("Controls")
            ForEach(targets, id: \.self) { t in
                HStack {
                    Text(spokenTarget(t)).frame(maxWidth: .infinity, alignment: .leading)
                    Button("Remove") { setBind(targets: targets.filter { $0 != t }) }
                        .accessibilityLabel("Remove \(spokenTarget(t))")
                }
            }
            Button {
                pickingTarget = true
            } label: {
                Text(targets.isEmpty ? "Choose what it controls" : "Add another target").foregroundStyle(Color(uiColor: .label))
            }
            .accessibilityIdentifier("detail add target")
            if let first = targets.first, let colon = first.firstIndex(of: ":") {
                let path = String(first[first.index(after: colon)...])
                if let tpl = TargetPicker.template(path) {
                    Button("Follow the selected channel") {
                        setBind(targets: targets.map { t in
                            guard let c = t.firstIndex(of: ":") else { return t }
                            return String(t[..<c]) + ":" + (TargetPicker.template(String(t[t.index(after: c)...])) ?? String(t[t.index(after: c)...]))
                        })
                    }
                    .accessibilityHint("Makes it control \(tpl), whichever channel is selected.")
                }
            }
            ForEach(["min", "max", "fine", "coarse"], id: \.self) { k in
                numberField(Self.bindName(k), key: "bind.\(k)") { setBind(targets: targets) }
            }
            TextField("Sets variable, such as sel.channel", text: $sets)
                .textInputAutocapitalization(.never)
                .onSubmit { setBind(targets: targets) }
            Button("Apply binding") { setBind(targets: targets) }
            if bind != nil {
                Button("Remove binding", role: .destructive) { apply(["op": "set_bind", "id": id, "bind": NSNull()]) }
            }
        }
    }

    static func bindName(_ k: String) -> String {
        switch k {
        case "min": "Lowest value"
        case "max": "Highest value"
        case "fine": "Fine step"
        default: "Coarse step"
        }
    }

    private func spokenTarget(_ t: String) -> String {
        guard let c = t.firstIndex(of: ":") else { return t }
        let path = String(t[t.index(after: c)...])
        return path.contains("{") ? "\(path), follows the selection" : model.name(path)
    }

    private func setBind(targets: [String]) {
        var b: [String: Any] = ["targets": targets]
        for k in ["min", "max", "fine", "coarse"] { if let n = number("bind.\(k)") { b[k] = n } }
        let s = sets.trimmingCharacters(in: .whitespaces)
        if !s.isEmpty { b["sets"] = s }
        apply(["op": "set_bind", "id": id, "bind": b])
    }

    private func numberField(_ title: String, key: String, commit: @escaping () -> Void) -> some View {
        TextField(title, text: Binding(get: { numbers[key] ?? "" }, set: { numbers[key] = $0 }))
            .keyboardType(.numbersAndPunctuation)
            .onSubmit(commit)
            .accessibilityLabel(title)
            .accessibilityIdentifier("detail \(key)")
    }

    // MARK: Style

    private var textStyle: [String: Any] { style["text"] as? [String: Any] ?? [:] }
    private var outline: [String: Any] { style["outline"] as? [String: Any] ?? [:] }
    private var partsStyle: [String: [String: Any]] { style["parts"] as? [String: [String: Any]] ?? [:] }

    private var styleSection: some View {
        let bg = style["background"] as? String
        let fg = textStyle["color"] as? String
        return Group {
        Section {
            SectionHeader("Style")
            colourLink("Background", value: bg, id: "background", against: fg ?? "text", isText: false) { setStyle(["background"], $0) }
            colourLink("Text colour", value: fg, id: "text", against: bg ?? "surface", isText: true) { setStyle(["text", "color"], $0) }
            colourLink("Outline colour", value: outline["color"] as? String, id: "outline", against: bg ?? "surface", isText: false) { setStyle(["outline", "color"], $0) }
            numberField("Outline width in points", key: "outline.width") { setStyle(["outline", "width"], number("outline.width")) }
            numberField("Corner radius in points", key: "outline.radius") { setStyle(["outline", "radius"], number("outline.radius")) }
            numberField("Text size in points", key: "text.size") { setStyle(["text", "size"], number("text.size")) }
            let weight = textStyle["weight"] as? String
            ForEach([String?.none] + Self.weights.map(Optional.some), id: \.self) { w in
                Button {
                    setStyle(["text", "weight"], w)
                } label: {
                    Text("Text weight: \(w?.capitalized ?? "the theme's")" + (w == weight ? ", current" : ""))
                        .foregroundStyle(Color(uiColor: .label))
                }
                .accessibilityAddTraits(w == weight ? .isSelected : [])
                .accessibilityIdentifier("weight \(w ?? "theme")")
            }
            ForEach(Self.parts, id: \.self) { p in
                colourLink("\(p.capitalized) colour", value: partsStyle[p]?["color"] as? String, id: "part \(p)", against: bg ?? "surface", isText: false) {
                    setStyle(["parts", p, "color"], $0)
                }
            }
        }
        Section {
            SectionHeader("Revert style")
            Text("Each colour row has Revert to theme inside it. Parts a kind does not have are ignored.")
                .fixedSize(horizontal: false, vertical: true)
            Button { apply(["op": "clear_style", "id": id]) } label: {
                Text("Revert all style to the theme")
                    .foregroundStyle(Color(uiColor: .label))
            }
            .accessibilityHint("Removes every colour, size and text setting from this item.")
        }
        }
    }

    private func colourLink(_ title: String, value: String?, id cid: String, against: String, isText: Bool, set: @escaping (String?) -> Void) -> some View {
        Button {
            colourEditing = cid
        } label: {
            Text("\(title): \(value.map(ColourChoice.spoken) ?? "theme")").foregroundStyle(Color(uiColor: .label))
        }
        .accessibilityIdentifier("colour \(cid)")
    }

    /// What a colour row edits: its title, value, the colour it is measured against, and where
    /// it sits in the style.
    private func colourSpec(_ cid: String) -> (title: String, value: String?, against: String, isText: Bool, path: [String]) {
        let bg = style["background"] as? String
        let fg = textStyle["color"] as? String
        switch cid {
        case "background": return ("Background", bg, fg ?? "text", false, ["background"])
        case "text": return ("Text colour", fg, bg ?? "surface", true, ["text", "color"])
        case "outline": return ("Outline colour", outline["color"] as? String, bg ?? "surface", false, ["outline", "color"])
        default:
            let p = String(cid.dropFirst(5))
            return ("\(p.capitalized) colour", partsStyle[p]?["color"] as? String, bg ?? "surface", false, ["parts", p, "color"])
        }
    }

    /// Sets (or with nil clears) one property inside the style, then replaces the whole style.
    private func setStyle(_ path: [String], _ value: Any?) {
        var s = style
        Self.put(&s, path[...], value)
        apply(["op": "replace_style", "id": id, "style": s])
    }

    private static func put(_ dict: inout [String: Any], _ path: ArraySlice<String>, _ value: Any?) {
        guard let k = path.first else { return }
        if path.count == 1 {
            dict[k] = value
            return
        }
        var inner = dict[k] as? [String: Any] ?? [:]
        put(&inner, path.dropFirst(), value)
        dict[k] = inner.isEmpty ? nil : inner
    }

    // MARK: Kind settings

    @ViewBuilder
    private var kindSection: some View {
        if ["grid", "stack", "flow", "group", "scroll"].contains(kind) {
            Section {
                SectionHeader("Arrangement")
                if kind == "grid" {
                    numberField("Columns", key: "prop.columns") { setProp("columns", number("prop.columns")) }
                    numberField("Rows", key: "prop.rows") { setProp("rows", number("prop.rows")) }
                } else {
                    let dir = props["direction"] as? String ?? "column"
                    ForEach(["column", "row"], id: \.self) { d in
                        Button {
                            setProp("direction", d)
                        } label: {
                            Text((d == "row" ? "Side by side" : "One above another") + (d == dir ? ", current" : ""))
                                .foregroundStyle(Color(uiColor: .label))
                        }
                        .accessibilityAddTraits(d == dir ? .isSelected : [])
                    }
                }
            }
        }
    }

    private func setProp(_ key: String, _ value: Any?) {
        apply(["op": "set_prop", "id": id, "key": key, "value": value ?? NSNull()])
    }

    // MARK: Rules

    private var rulesSection: some View {
        Section {
            SectionHeader("Rules")
            ForEach(Array(rules.enumerated()), id: \.offset) { i, r in
                VStack(alignment: .leading, spacing: 8) {
                    Text(Self.sentence(r))
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityLabel("Rule \(i + 1). \(Self.sentence(r))")
                        .accessibilityIdentifier("rule \(i + 1)")
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) { ruleButtons(i + 1) }
                        VStack(alignment: .leading, spacing: 8) { ruleButtons(i + 1) }
                    }
                    if let t = tested[i + 1] {
                        Text(t)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("rule result \(i + 1)")
                    }
                }
            }
            Button("Add a rule") { addingRule = true }
                .accessibilityIdentifier("detail add rule")
            Text("A rule does something when its condition becomes true, such as speaking, setting a variable, changing a style, showing a view or setting a control. Test rule says what it would do now without doing it.")
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private func ruleButtons(_ n: Int) -> some View {
                        Button { testRule(n) } label: { Text("Test rule").fixedSize(horizontal: false, vertical: true) }
                            .buttonStyle(.bordered)
                            .accessibilityLabel("Test rule \(n)")
                            .accessibilityHint("Says what it would do now, without doing it.")
                            .accessibilityIdentifier("rule test \(n)")
                        Button(role: .destructive) { apply(["op": "remove_rule", "id": id, "number": n]) } label: {
                            Text("Delete").fixedSize(horizontal: false, vertical: true)
                        }
                            .buttonStyle(.bordered)
                            .accessibilityLabel("Delete rule \(n)")
                            .accessibilityIdentifier("rule delete \(n)")
    }

    /// The core's sentence for a rule.
    static func sentence(_ r: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: r) else { return "This rule cannot be read." }
        return ruleSentence(ruleJson: String(decoding: data, as: UTF8.self))
    }

    private func testRule(_ number: Int) {
        guard let client = model.client, let json = try? editing.editor?.toJson() else { return }
        let text: String
        do {
            text = try client.testRule(json: json, nodeId: id, number: UInt32(number), variables: ["sel.channel": "1"])
        } catch {
            text = AppModel.message(error)
        }
        tested[number] = text
        model.announcer.say(text, priority: .high)
    }
}

/// A new rule: a condition and one action.
struct RuleForm: View {
    let add: ([String: Any]) -> Void
    @State private var when = ""
    @State private var action = "announce"
    @State private var text = ""
    @State private var value = ""
    @State private var hold = ""
    @State private var colour = "danger"

    static let actions = [("announce", "Announce a sentence"), ("set", "Set a variable"), ("style", "Change the background colour"),
                          ("go_to_view", "Go to a view"), ("set_theme", "Switch theme"), ("set_param", "Set a control")]

    var body: some View {
        Form {
            Section {
                SectionHeader("When")
                TextField("Condition, such as {sel.channel} == 3", text: $when)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("rule when")
                Text("Put variable and control names in braces, for example {sel.channel} == 3 or {x32-main:ch/01/mix/on} == false.")
                    .fixedSize(horizontal: false, vertical: true)
                TextField("Hold time in milliseconds, optional", text: $hold)
                    .keyboardType(.numbersAndPunctuation)
                    .accessibilityIdentifier("rule hold")
            }
            Section {
                SectionHeader("Then")
                ForEach(Self.actions, id: \.0) { id, name in
                    Button {
                        action = id
                    } label: {
                        Text(name + (id == action ? ", chosen" : "")).foregroundStyle(Color(uiColor: .label))
                    }
                    .accessibilityAddTraits(id == action ? .isSelected : [])
                    .accessibilityIdentifier("rule action \(id)")
                }
                switch action {
                case "announce":
                    TextField("Sentence to speak", text: $text).accessibilityIdentifier("rule text")
                case "set":
                    TextField("Variable name, such as mode", text: $text).textInputAutocapitalization(.never)
                        .accessibilityIdentifier("rule text")
                    TextField("Value", text: $value).textInputAutocapitalization(.never)
                        .accessibilityIdentifier("rule value")
                case "style":
                    ForEach(ColourChoice.tokens, id: \.self) { t in
                        Button {
                            colour = t
                        } label: {
                            Text(ColourChoice.spoken(t).capitalized + (t == colour ? ", chosen" : "")).foregroundStyle(Color(uiColor: .label))
                        }
                        .accessibilityAddTraits(t == colour ? .isSelected : [])
                        .accessibilityIdentifier("rule colour \(t)")
                    }
                case "go_to_view":
                    TextField("View ID", text: $text).textInputAutocapitalization(.never)
                        .accessibilityIdentifier("rule text")
                case "set_theme":
                    ForEach(dashboardThemes(), id: \.id) { t in
                        Button {
                            text = t.id
                        } label: {
                            Text(t.name + (t.id == text ? ", chosen" : "")).foregroundStyle(Color(uiColor: .label))
                        }
                        .accessibilityAddTraits(t.id == text ? .isSelected : [])
                    }
                default:
                    TextField("Control, such as x32-main:ch/01/mix/on", text: $text).textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("rule text")
                    TextField("Value, such as -10 or false", text: $value).textInputAutocapitalization(.never)
                        .accessibilityIdentifier("rule value")
                    Text("It goes through the same checks as when you change it, so confirm mode still asks first.")
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Section {
                Button("Add rule") { make() }.accessibilityIdentifier("rule add")
            }
        }
        .navigationTitle("New rule")
        .navigationBarTitleDisplayMode(.inline)
    }

    /// A typed value as the file keeps it: true, false, a number, or text.
    static func typed(_ s: String) -> Any {
        let t = s.trimmingCharacters(in: .whitespaces)
        if t == "true" { return true }
        if t == "false" { return false }
        if let d = Double(t) { return d }
        return t
    }

    private func make() {
        let t = text.trimmingCharacters(in: .whitespaces)
        let then: [String: Any] = switch action {
        case "announce": ["announce": t]
        case "set": ["set": [t: Self.typed(value)]]
        case "style": ["style": ["background": colour]]
        case "go_to_view": ["go_to_view": t]
        case "set_theme": ["set_theme": t]
        default: ["set_param": ["target": t, "value": Self.typed(value)]]
        }
        var rule: [String: Any] = ["when": when.trimmingCharacters(in: .whitespaces), "then": [then]]
        if let ms = Int(hold) { rule["for_ms"] = ms }
        add(rule)
    }
}

/// A colour: a theme token by name, or a custom colour, each with its contrast spoken.
struct ColourChoice: View {
    let title: String
    let current: String?
    /// The other colour of the pair, for the contrast sentence.
    let against: String
    /// Whether this colour is the text (so `against` is the background).
    let isText: Bool
    let theme: String
    let pick: (String?) -> Void
    @State private var custom = Color.white
    @State private var hex = ""

    static let tokens = ["surface", "surface.alt", "text", "text.muted", "accent", "danger", "ok", "warn", "outline"]

    static func spoken(_ c: String) -> String {
        switch c {
        case "surface": "background"
        case "surface.alt": "raised background"
        case "text": "text"
        case "text.muted": "quiet text"
        case "accent": "accent"
        case "danger": "danger"
        case "ok": "OK"
        case "warn": "warning"
        case "outline": "outline"
        default: "custom \(c)"
        }
    }

    private func contrast(_ c: String) -> String {
        isText ? colorContrast(foreground: c, background: against, theme: theme) : colorContrast(foreground: against, background: c, theme: theme)
    }

    var body: some View {
        let info = dashboardThemes().first { $0.id == theme }
        List {
            Section {
                SectionHeader("Theme colours")
                ForEach(Self.tokens, id: \.self) { t in
                    Button {
                        choose(t)
                    } label: {
                        HStack(spacing: 12) {
                            RoundedRectangle(cornerRadius: 6)
                                .fill(Color(hex: info?.colors[t]) ?? .gray)
                                .frame(width: 32, height: 32)
                                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color(uiColor: .label), lineWidth: 1))
                                .accessibilityHidden(true)
                            VStack(alignment: .leading) {
                                Text(Self.spoken(t).capitalized + (t == current ? ", current" : "")).font(.headline)
                                Text(contrast(t))
                            }
                            .foregroundStyle(Color(uiColor: .label))
                            .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(t == current ? .isSelected : [])
                    .accessibilityIdentifier("token \(t)")
                }
                Text("Theme colours change when the theme changes. Contrast is measured against the \(isText ? "background" : "text").")
                    .fixedSize(horizontal: false, vertical: true)
            }
            Section {
                SectionHeader("Custom colour")
                ColorPicker("Custom colour", selection: $custom, supportsOpacity: false)
                    .onChange(of: custom) { _, c in hex = Self.hex(c) }
                TextField("Hex, such as #FFD60A", text: $hex)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("colour hex")
                if Color(hex: hex) != nil {
                    Text(contrast(hex))
                    Button("Use \(hex)") { choose(hex) }
                        .accessibilityIdentifier("colour use custom")
                }
            }
            Section {
                Button("Revert to theme") { choose(nil) }
                    .accessibilityIdentifier("colour revert")
            }
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            if let c = current, c.hasPrefix("#") { hex = c }
        }
    }

    private func choose(_ c: String?) { pick(c) }

    static func hex(_ c: Color) -> String {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        UIColor(c).getRed(&r, green: &g, blue: &b, alpha: &a)
        let v = [r, g, b].map { Int((max(0, min(1, $0)) * 255).rounded()) }
        return String(format: "#%02X%02X%02X", v[0], v[1], v[2])
    }
}
