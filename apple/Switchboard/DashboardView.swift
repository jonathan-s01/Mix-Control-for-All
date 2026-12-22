// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit

// MARK: The resolved tree (mirrors sb_ui::RNode)

/// Any JSON value, for a node's kind-specific props.
enum JSONValue: Decodable, Equatable {
    case null, bool(Bool), number(Double), string(String), array([JSONValue]), object([String: JSONValue])

    init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let n = try? c.decode(Double.self) { self = .number(n) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([JSONValue].self) { self = .array(a) }
        else { self = .object(try c.decode([String: JSONValue].self)) }
    }

    var string: String? { if case let .string(s) = self { s } else { nil } }
    var number: Double? { if case let .number(n) = self { n } else { nil } }
    var array: [JSONValue]? { if case let .array(a) = self { a } else { nil } }
}

/// A size: a named step or exact points.
enum RSize: Decodable, Equatable {
    case named(String), points(Double)

    init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if let n = try? c.decode(Double.self) { self = .points(n) } else { self = .named(try c.decode(String.self)) }
    }

    /// Smallest width for a panel control, before Dynamic Type.
    var width: CGFloat? {
        switch self {
        case let .points(p): CGFloat(p)
        case .named("small"): 140
        case .named("medium"): 180
        case .named("large"): 220
        case .named("huge"): 300
        default: nil
        }
    }
}

struct ROutline: Decodable, Equatable {
    let color: String?
    let width: Double
    let radius: Double
}

struct RText: Decodable, Equatable {
    let size: Double
    let weight: String
    let color: String
}

struct RPart: Decodable, Equatable {
    let color: String?
    let size: RSize?
}

/// One resolved node. Rust has applied the cascade, theme, templates, repeats and visibility.
struct RNode: Decodable, Identifiable, Equatable {
    let id: String
    let kind: String
    let label: String?
    let targets: [String]
    let min: Double?
    let max: Double?
    let fine: Double?
    let coarse: Double?
    let sets: String?
    let background: String?
    let outline: ROutline
    let text: RText
    let parts: [String: RPart]
    let size: RSize?
    var minTouch: Double
    let props: [String: JSONValue]
    let paging: [UInt32]?
    var children: [RNode]

    enum CodingKeys: String, CodingKey {
        case id, kind, label, targets, min, max, fine, coarse, sets, background, outline, text, parts, size
        case minTouch = "min_touch"
        case props, paging, children
    }

    /// The parameter path inside the device: "ch/01/fader" for "x32-main:ch/01/fader".
    var path: String? { targets.first.map { t in t.firstIndex(of: ":").map { String(t[t.index(after: $0)...]) } ?? t } }
    /// The node it was stamped from, for a repeat: "strip" for "strip:ch/09".
    var baseId: String { id.split(separator: ":", maxSplits: 1).first.map(String.init) ?? id }
    /// The repeat item's path, such as "ch/09".
    var itemPath: String? { id.split(separator: ":", maxSplits: 1).dropFirst().first.map(String.init) }
    /// This tree with every touch target at least `m` points, for kiosk mode.
    func atLeast(_ m: Double) -> RNode {
        var n = self
        n.minTouch = Swift.max(n.minTouch, m)
        n.children = n.children.map { $0.atLeast(m) }
        return n
    }

    /// The repeat item's number, such as 9 for "ch/09".
    var itemNumber: Int? { itemPath?.split(separator: "/").last.flatMap { Int($0) } }
}

// MARK: Colours and type

extension Color {
    /// "#RRGGBB" or "#RRGGBBAA".
    init?(hex: String?) {
        guard var h = hex, h.hasPrefix("#") else { return nil }
        h.removeFirst()
        guard h.count == 6 || h.count == 8, let v = UInt64(h, radix: 16) else { return nil }
        let a = h.count == 8 ? Double(v & 0xFF) / 255 : 1
        let rgb = h.count == 8 ? v >> 8 : v
        self.init(.sRGB, red: Double((rgb >> 16) & 0xFF) / 255, green: Double((rgb >> 8) & 0xFF) / 255, blue: Double(rgb & 0xFF) / 255, opacity: a)
    }
}

/// The theme's colours by token.
struct DashTheme {
    let info: ThemeInfo?

    func color(_ token: String, _ fallback: Color) -> Color { Color(hex: info?.colors[token]) ?? fallback }
    var surface: Color { color("surface", .black) }
    var surfaceAlt: Color { color("surface.alt", Color(white: 0.1)) }
    var text: Color { color("text", .white) }
    var muted: Color { color("text.muted", Color(white: 0.9)) }
    var accent: Color { color("accent", .cyan) }
    var danger: Color { color("danger", .red) }
    var warn: Color { color("warn", .yellow) }
    var outline: Color { color("outline", .white) }
    var animations: Bool { info?.animations ?? true }
    var isLight: Bool { info?.appearance == "light" }
}

/// Text at the resolved size or larger, and grown by Dynamic Type. Fonts come from text
/// styles so they scale; the dashboard root stops Dynamic Type from shrinking them below the
/// default, so text is never smaller than the resolved size.
struct DashText: ViewModifier {
    let text: RText
    var scale: Double = 1
    var monospaced = false

    func body(content: Content) -> some View {
        var font = Font.system(Self.style(for: text.size * scale), weight: Self.weight(text.weight))
        if monospaced { font = font.monospacedDigit() }
        return content.font(font).foregroundStyle(Color(hex: text.color) ?? .white)
    }

    /// The smallest text style at least `size` points at the default Dynamic Type size.
    static func style(for size: Double) -> Font.TextStyle {
        switch size {
        case ...17: .body
        case ...20: .title3
        case ...22: .title2
        case ...28: .title
        default: .largeTitle
        }
    }

    static func weight(_ w: String) -> Font.Weight {
        switch w {
        case "light": .light
        case "medium": .medium
        case "semibold": .semibold
        case "bold": .bold
        case "heavy", "black": .heavy
        default: .regular
        }
    }
}

extension View {
    func dashText(_ t: RText, scale: Double = 1, monospaced: Bool = false) -> some View {
        modifier(DashText(text: t, scale: scale, monospaced: monospaced))
    }

    /// A node's background and outline.
    func dashBox(_ n: RNode, _ theme: DashTheme, selected: Bool = false) -> some View {
        let r = CGFloat(n.outline.radius)
        return self
            .background(RoundedRectangle(cornerRadius: r).fill(Color(hex: n.background) ?? theme.surfaceAlt))
            .overlay(
                RoundedRectangle(cornerRadius: r)
                    .strokeBorder(selected ? theme.accent : (Color(hex: n.outline.color) ?? theme.outline),
                                  lineWidth: CGFloat(n.outline.width) + (selected ? 4 : 0))
            )
    }
}

// MARK: State shared by the tree

/// What the drawn tree needs from the screen: the theme, variables and pages.
@MainActor
final class DashContext: ObservableObject {
    @Published var variables: [String: String] = ["sel.channel": "1"]
    @Published var pages: [String: UInt32] = [:]
    var theme = DashTheme(info: nil)
}

// MARK: The screen

/// A layout drawn from the tree the core resolves. Swift only draws and operates.
struct DashboardView: View {
    @Environment(AppModel.self) private var model
    let key: String
    /// Opens another layout, such as a new copy, in the sidebar.
    var onOpen: (String) -> Void = { _ in }
    /// Leaves this layout after it is deleted.
    var onDeleted: () -> Void = {}
    @StateObject private var ctx = DashContext()
    /// The theme chosen on this device for this layout; empty means the layout's own theme.
    @AppStorage private var themeOverride: String
    @State private var themePicker = false
    /// The resolved tree. Re-resolved only when its inputs change (selection, page, theme,
    /// device, pages of the device, the file), not on every value change: leaves read live
    /// values themselves, so the tree stays stable for VoiceOver and for drawing.
    @State private var resolved: Resolved = .failure("Loading.")
    @State private var meta: DashboardMeta?
    @State private var screenId = ""
    @State private var viewId = ""
    @State private var askName = false
    @State private var copyName = ""
    @State private var editing = false
    @State private var confirmDelete = false

    /// Kiosk mode: one fixed screen, no layout buttons, large touch targets.
    var kiosk: KioskSettings?
    /// Changes when kiosk idle should return to the home view.
    var homeToken = 0
    @State private var kioskSettings = false
    /// The layout file, kept for the rule runner, and whether it has any rules.
    @State private var layoutJSON = ""
    @State private var runner = RuleRunner()
    /// The styles the rules hold now, as the core gave them.
    @State private var ruleStyles = "{}"
    /// A theme a rule switched to, until the layout is opened again.
    @State private var ruleTheme: String?
    /// Variables the layout declares, and screen-scope values per screen.
    @State private var declared: [DeclaredVariable] = []
    @State private var screenValues: [String: [String: String]] = [:]

    init(key: String, onOpen: @escaping (String) -> Void = { _ in }, onDeleted: @escaping () -> Void = {},
         kiosk: KioskSettings? = nil, homeToken: Int = 0) {
        self.key = key
        self.onOpen = onOpen
        self.onDeleted = onDeleted
        self.kiosk = kiosk
        self.homeToken = homeToken
        _themeOverride = AppStorage(wrappedValue: "", "dashboardTheme.\(key)")
    }

    private var store: DashboardStore { DashboardStore.shared }
    private static let showRuleState = ProcessInfo.processInfo.arguments.contains("-showRuleState")
    private var themes: [ThemeInfo] { dashboardThemes() }
    private var entry: DashboardStore.Entry? { store.entry(key) }
    private var screen: DashboardMeta.ScreenMeta? { meta?.screens.first { $0.id == screenId } ?? meta?.screens.first }

    /// The theme in use: this device's choice, else the screen's, else the layout's.
    private var themeId: String {
        if let ruleTheme { return ruleTheme }
        if !themeOverride.isEmpty { return themeOverride }
        return screen?.theme ?? meta?.theme ?? "system-dark"
    }

    var body: some View {
        let theme = DashTheme(info: themes.first { $0.id == themeId })
        return decorated(content(theme), theme)
    }

    private func content(_ theme: DashTheme) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if kiosk == nil { chrome(theme) }
                if let meta, meta.screens.count > 1, kiosk == nil {
                    picker(title: "Screen", items: meta.screens.map { ($0.id, $0.name) }, current: screen?.id ?? "", theme: theme) { id in
                        screenId = id
                        viewId = meta.screens.first { $0.id == id }?.views.first?.id ?? ""
                    }
                }
                if let views = screen?.views, views.count > 1 {
                    picker(title: "View", items: views.map { ($0.id, $0.title) }, current: currentView, theme: theme) { viewId = $0 }
                }
                if Self.showRuleState {
                    // UI tests only: they can neither hear announcements nor see colours.
                    Text("Rule styles \(ruleStyles). Said: \(model.announcer.last)")
                        .font(.caption)
                        .foregroundStyle(theme.text)
                        .accessibilityIdentifier("ruleState")
                }
                switch resolved {
                case let .success(root):
                    NodeView(node: root)
                case let .failure(text):
                    Text(text).font(.title3).foregroundStyle(theme.text).padding()
                        .accessibilityIdentifier("layoutProblem")
                }
            }
            .padding(12)
        }
    }

    private func decorated(_ v: some View, _ theme: DashTheme) -> some View {
        v
        .background(theme.surface.ignoresSafeArea())
        .preferredColorScheme(theme.isLight ? .light : .dark)
        .environmentObject(ctx)
        .onAppear { load() }
        .onChange(of: themeOverride) { _, _ in refresh() }
        .onChange(of: screenId) { _, _ in
            applyVariables()
            refresh()
        }
        .onChange(of: model.sharedVariables) { _, _ in applyVariables() }
        .onChange(of: viewId) { _, _ in refresh() }
        .onChange(of: ctx.variables) { _, new in
            keepVariables(new)
            runRules()
            resolved = resolve()
        }
        .onAnyValueChange { runRules() }
        .task(id: layoutJSON) {
            guard layoutJSON.contains("\"rules\"") else { return }
            while !Task.isCancelled {
                runRules()
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
        .onChange(of: ctx.pages) { _, _ in resolved = resolve() }
        .onChange(of: model.deviceId) { _, _ in load() }
        .onChange(of: model.pages.map(\.id)) { _, _ in resolved = resolve() }
        .onChange(of: store.revision) { _, _ in load() }
        .modifier(DashboardChrome(title: entry?.name ?? meta?.name ?? "Layout", theme: theme))
        .sheet(isPresented: $themePicker) {
            ThemePicker(themes: themes, current: $themeOverride, ownName: ownThemeName)
        }
        .alert("Name the copy", isPresented: $askName) {
            TextField("Name", text: $copyName)
                .accessibilityIdentifier("copyName")
            Button("Save copy") { duplicate() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The copy is saved on this device, and you can edit it.")
        }
        .navigationDestination(isPresented: $editing) { DashboardEditorView(key: key) }
        .navigationDestination(isPresented: $kioskSettings) { KioskSettingsView(key: key) }
        .onChange(of: homeToken) { _, _ in
            guard let k = kiosk else { return }
            viewId = k.homeView
        }
        .confirmationDialog("Delete this layout?", isPresented: $confirmDelete) {
            Button("Delete layout", role: .destructive) { deleteLayout() }
            Button("Keep it", role: .cancel) {}
        } message: {
            Text("The file moves to the Deleted folder inside Dashboards, so you can bring it back with the Files app.")
        }
    }

    private func chrome(_ theme: DashTheme) -> some View {
        FlowLayout(spacing: 10) {
            ChromeButton(title: "Theme: \(theme.info?.name ?? themeId)", theme: theme, id: "themeButton") { themePicker = true }
                .accessibilityHint("Choose colours and text size for this layout on this device.")
            if entry?.isBuiltin == false {
                ChromeButton(title: "Edit layout", theme: theme, id: "editLayout") { editing = true }
                    .accessibilityHint("Change what is on this layout, item by item, in a list.")
            }
            ChromeButton(title: "Duplicate to edit", theme: theme, id: "duplicateLayout") {
                copyName = "\(entry?.name ?? "Layout") copy"
                askName = true
            }
            .accessibilityHint("Saves a copy under a new name that you can change.")
            if let u = store.url(key) {
                ShareLink(item: u) {
                    ChromeLabel(title: "Export file", theme: theme)
                }
                .accessibilityIdentifier("exportLayout")
                ChromeButton(title: "Delete layout", theme: theme, id: "deleteLayout") { confirmDelete = true }
                    .accessibilityHint("Moves the file to the Deleted folder inside Dashboards, in the Files app.")
            }
            ChromeButton(title: "Kiosk settings", theme: theme, id: "kioskSettings") { kioskSettings = true }
                .accessibilityHint("Shows this layout alone, full screen, for a permanent install.")
        }
    }

    private var ownThemeName: String? {
        guard let id = screen?.theme ?? meta?.theme else { return nil }
        return themes.first { $0.id == id }?.name
    }

    private var currentView: String {
        guard let screen else { return "" }
        return screen.views.contains { $0.id == viewId } ? viewId : screen.views.first?.id ?? ""
    }

    /// A row of buttons, one per screen or view, the current one marked in words.
    private func picker(title: String, items: [(String, String)], current: String, theme: DashTheme, pick: @escaping (String) -> Void) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.headline).foregroundStyle(theme.text).accessibilityAddTraits(.isHeader)
            FlowLayout(spacing: 8) {
                ForEach(items, id: \.0) { id, name in
                    ChromeButton(title: id == current ? "\(name), showing" : name, theme: theme, id: "\(title.lowercased()) \(id)") {
                        pick(id)
                        model.announcer.say("Showing \(title.lowercased()) \(name).")
                    }
                    .accessibilityAddTraits(id == current ? .isSelected : [])
                }
            }
        }
    }

    private func load() {
        guard let device = model.deviceId, let json = try? store.json(key, device: device) else {
            resolved = resolve()
            return
        }
        meta = DashboardMeta.of(json)
        if json != layoutJSON {
            layoutJSON = json
            declared = DeclaredVariable.of(json)
            runner = RuleRunner()
            ruleStyles = "{}"
        }
        if let k = kiosk, screenId.isEmpty {
            screenId = k.screen
            viewId = k.homeView
        }
        if !(meta?.screens.contains { $0.id == screenId } ?? false) { screenId = meta?.screens.first?.id ?? "" }
        applyVariables()
        refresh()
    }

    private func refresh() {
        ctx.theme = DashTheme(info: themes.first { $0.id == themeId })
        resolved = resolve()
    }

    private func deleteLayout() {
        let name = entry?.name ?? "The layout"
        do {
            try store.delete(key)
            model.announcer.say("Deleted \(name). It is in the Deleted folder in Files.", priority: .high)
            onDeleted()
        } catch {
            model.announcer.say(AppModel.message(error), priority: .high)
        }
    }

    private func duplicate() {
        guard let device = model.deviceId else { return }
        do {
            let newKey = try store.duplicate(key, name: copyName, device: device)
            model.announcer.say("Saved a copy called \(copyName). It is open now; choose Edit layout to change it.", priority: .high)
            onOpen(newKey)
        } catch {
            model.announcer.say(AppModel.message(error), priority: .high)
        }
    }

    enum Resolved: Equatable { case success(RNode), failure(String) }

    // MARK: Variables

    /// What a declared variable holds now, from where its reach keeps it.
    private func stored(_ v: DeclaredVariable) -> String {
        switch v.scope {
        case "shared": model.sharedVariables[v.name] ?? v.initial
        case "client": DeviceVariables.all(key)[v.name] ?? v.initial
        default: screenValues[screenId]?[v.name] ?? v.initial
        }
    }

    /// Puts each declared variable's kept value into the tree's variables.
    private func applyVariables() {
        guard !declared.isEmpty else { return }
        var vars = ctx.variables
        for v in declared { vars[v.name] = stored(v) }
        if vars != ctx.variables { ctx.variables = vars }
    }

    /// A control or rule changed variables: keep each declared one where its reach says.
    private func keepVariables(_ vars: [String: String]) {
        for v in declared {
            guard let value = vars[v.name], value != stored(v) else { continue }
            switch v.scope {
            case "shared":
                model.sharedVariables[v.name] = value
                do {
                    try model.client?.setSharedVariable(name: v.name, value: value)
                } catch {
                    model.announcer.say(AppModel.message(error), priority: .high)
                }
            case "client":
                DeviceVariables.set(key, v.name, value)
            default:
                screenValues[screenId, default: [:]][v.name] = value
            }
        }
    }

    // MARK: Rules

    /// One rule tick: new styles re-resolve the tree, and each effect is carried out once.
    /// The core decides; this only acts. A parameter goes through the same checks as a
    /// person's change, so confirm mode still asks.
    private func runRules() {
        guard layoutJSON.contains("\"rules\""), let client = model.client else { return }
        let now = UInt64(ProcessInfo.processInfo.systemUptime * 1000)
        guard let tick = try? runner.tick(client: client, json: layoutJSON, variables: ctx.variables, nowMs: now) else { return }
        if tick.stylesJson != ruleStyles {
            ruleStyles = tick.stylesJson
            resolved = resolve()
        }
        for e in tick.effects { carryOut(e) }
    }

    private func carryOut(_ e: RuleEffect) {
        switch e.kind {
        case "announce":
            model.announcer.say(e.value, priority: .high)
        case "set":
            if ctx.variables[e.name] != e.value { ctx.variables[e.name] = e.value }
        case "go_to_view":
            if screen?.views.contains(where: { $0.id == e.value }) == true { viewId = e.value }
        case "set_theme":
            ruleTheme = e.value
            refresh()
        case "set_param":
            let parts = e.name.split(separator: ":", maxSplits: 1).map(String.init)
            guard parts.count == 2, parts[0] == model.deviceId else {
                model.announcer.say("A rule tried to set \(e.name), which is not on this device.", priority: .high)
                return
            }
            let path = parts[1]
            let value = e.value
            model.perform(key: "rule \(path)") { c, d in try await c.setText(device: d, path: path, text: value) }
        default:
            break
        }
    }

    private func resolve() -> Resolved {
        guard let client = model.client, let device = model.deviceId else { return .failure("Not connected.") }
        do {
            let json = try store.json(key, device: device)
            guard let screen else { return .failure("This layout has no screens. Choose Edit layout to add one.") }
            let theme = ruleTheme ?? (themeOverride.isEmpty ? nil : themeOverride)
            let out = try client.resolveDashboardWithRules(json: json, theme: theme, screen: screen.id, view: currentView,
                                                           variables: ctx.variables, pages: ctx.pages, stylesJson: ruleStyles)
            let root = try JSONDecoder().decode(RNode.self, from: Data(out.utf8))
            return .success(kiosk == nil ? root : root.atLeast(KioskSettings.minTouch))
        } catch {
            return .failure(AppModel.message(error))
        }
    }
}

/// The navigation bar in the theme's colours.
struct DashboardChrome: ViewModifier {
    let title: String
    let theme: DashTheme

    func body(content: Content) -> some View {
        content
            .navigationTitle(title)
            .toolbarBackground(theme.surface, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            .toolbarColorScheme(theme.isLight ? .light : .dark, for: .navigationBar)
    }
}

/// A bordered button in the theme's colours, for the controls above a layout.
struct ChromeButton: View {
    let title: String
    let theme: DashTheme
    let id: String
    let action: () -> Void

    var body: some View {
        Button(action: action) { ChromeLabel(title: title, theme: theme) }
            .buttonStyle(.plain)
            .accessibilityIdentifier(id)
    }
}

struct ChromeLabel: View {
    let title: String
    let theme: DashTheme

    var body: some View {
        Text(title)
            .font(.title3.weight(.semibold))
            .foregroundStyle(theme.text)
            .fixedSize(horizontal: false, vertical: true)
            .frame(minHeight: 56)
            .padding(.horizontal, 14)
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(theme.outline, lineWidth: 2))
    }
}

/// A list of the built-in themes. Picking one closes it; swipe down or the VoiceOver escape
/// gesture closes it without a change. An empty choice means the layout's own theme.
struct ThemePicker: View {
    let themes: [ThemeInfo]
    @Binding var current: String
    var ownName: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                row(id: "", name: "The layout's own theme" + (ownName.map { ", \($0)" } ?? ""))
                ForEach(themes, id: \.id) { t in row(id: t.id, name: t.name) }
            }
            .navigationTitle("Theme")
        }
    }

    private func row(id: String, name: String) -> some View {
        Button {
            current = id
            dismiss()
        } label: {
            HStack {
                Text(name)
                Spacer(minLength: 12)
                if id == current { Text("Current").font(.body.weight(.semibold)) }
            }
            .foregroundStyle(Color(uiColor: .label))
            .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityAddTraits(id == current ? .isSelected : [])
        .accessibilityIdentifier(id.isEmpty ? "theme own" : "theme \(id)")
    }
}

// MARK: Nodes

/// Draws one node and its children, in tree order (which is the reading order).
struct NodeView: View {
    let node: RNode

    var body: some View {
        switch node.kind {
        case "stack", "canvas": StackNode(node: node)
        case "flow": FlowNode(node: node)
        case "scroll": ScrollNode(node: node)
        case "pager": PagerNode(node: node)
        case "tabs": TabsNode(node: node)
        case "layer": LayerNode(node: node)
        case "selector": SelectorNode(node: node)
        case "grid": GridNode(node: node)
        case "group": GroupNode(node: node)
        case "strip": StripNode(node: node)
        case "fader": FaderNode(node: node)
        case "knob": KnobNode(node: node)
        case "toggle": ToggleNode(node: node)
        case "button": ButtonNode(node: node)
        case "indicator": IndicatorNode(node: node)
        case "display", "meter", "label": DisplayNode(node: node)
        case "scene_list": SceneListNode(node: node)
        case "eq_graph": EqNode(node: node)
        case "dynamics_curve": DynamicsNode(node: node)
        case "xy_pad": XyPadNode(node: node)
        case "spacer", "divider": Color.clear.frame(width: 8, height: 8).accessibilityHidden(true)
        default: DisplayNode(node: node)
        }
    }
}

struct StackNode: View {
    let node: RNode

    var body: some View {
        if node.props["direction"]?.string == "row" {
            // A row that does not fit the width, as on a phone or with large text, becomes a
            // column instead of running off both edges of the screen.
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .top, spacing: 12) {
                    ForEach(node.children) { NodeView(node: $0) }
                }
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(node.children) { NodeView(node: $0) }
                }
            }
        } else {
            VStack(alignment: .leading, spacing: 16) {
                ForEach(node.children) { NodeView(node: $0) }
            }
        }
    }
}

/// A labelled group: a heading, then its children wrapped across the width.
struct GroupNode: View {
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let label = node.label {
                Text(label)
                    .dashText(node.text, scale: 1.2)
                    .fontWeight(.bold)
                    .accessibilityAddTraits(.isHeader)
            }
            FlowLayout(spacing: 10) {
                ForEach(node.children) { NodeView(node: $0) }
            }
        }
        .accessibilityElement(children: .contain)
    }
}

/// Columns of children. Strips that come from a paged repeat get a banks control first.
struct GridNode: View {
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        let cols = Int(node.props["columns"]?.number ?? 1)
        let rows = stride(from: 0, to: node.children.count, by: Swift.max(cols, 1)).map {
            Array(node.children[$0 ..< Swift.min($0 + cols, node.children.count)])
        }
        VStack(alignment: .leading, spacing: 10) {
            if let label = node.label {
                Text(label).dashText(node.text, scale: 1.2).fontWeight(.bold).accessibilityAddTraits(.isHeader)
            }
            if let first = node.children.first, first.paging != nil {
                BanksBar(strips: node.children)
            }
            ViewThatFits(in: .horizontal) {
                grid(rows)
                ScrollView(.horizontal) { grid(rows) }.fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func grid(_ rows: [[RNode]]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(alignment: .top, spacing: 8) {
                    ForEach(row) { NodeView(node: $0).frame(minWidth: 118, maxWidth: .infinity) }
                }
            }
        }
    }
}

/// Previous and next bank, speaking which channels are shown.
struct BanksBar: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let strips: [RNode]

    var body: some View {
        let theme = ctx.theme
        let page = Int(strips.first?.paging?.first ?? 1)
        let total = Int(strips.first?.paging?.last ?? 1)
        let key = strips.first?.baseId ?? ""
        let label = Text(Self.words(strips))
            .font(.title2.weight(.bold))
            .foregroundStyle(theme.text)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("bank label")
        let prev = bankButton("Previous bank", enabled: page > 1, id: "bank previous") { go(key, page - 2) }
        let next = bankButton("Next bank", enabled: page < total, id: "bank next") { go(key, page) }
        // The channels shown, then the two buttons, wrapping when there is no room. One
        // arrangement, so reading order and large text never swap the layout.
        VStack(alignment: .leading, spacing: 8) {
            label
            FlowLayout(spacing: 10) { prev; next }
        }
    }

    /// "Channels 9 to 16".
    static func words(_ strips: [RNode]) -> String {
        let n = strips.compactMap(\.itemNumber)
        guard let lo = n.min(), let hi = n.max() else { return "No channels" }
        return lo == hi ? "Channel \(lo)" : "Channels \(lo) to \(hi)"
    }

    private func go(_ key: String, _ page: Int) {
        ctx.pages[key] = UInt32(Swift.max(page, 0))
        // Speak after the tree re-resolves, from the new strips.
        DispatchQueue.main.async {
            let per = strips.count
            let first = page * per + 1
            model.announcer.say("Channels \(first) to \(first + per - 1)", priority: .high)
        }
    }

    private func bankButton(_ title: String, enabled: Bool, id: String, action: @escaping () -> Void) -> some View {
        let theme = ctx.theme
        return Button(action: action) {
            Text(title)
                .font(.title3.weight(.semibold))
                .frame(minWidth: 140, minHeight: 56)
                .padding(.horizontal, 12)
                .foregroundStyle(enabled ? theme.text : theme.muted)
                .background(RoundedRectangle(cornerRadius: 10).fill(theme.surfaceAlt))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(enabled ? theme.outline : theme.muted, lineWidth: 3))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityIdentifier(id)
    }
}

// MARK: Strip

/// A whole channel strip: one accessibility element, like the compact strip.
struct StripNode: View {
    @Environment(AppModel.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var entry: EntryTarget?
    @State private var details = false
    @State private var sends: Page?
    @State private var channelStrip = false

    var body: some View {
        let theme = ctx.theme
        let strip = node.itemPath.flatMap { g in model.deviceId.flatMap { model.client?.stripForGroup(device: $0, group: g) } }
        let s = strip.flatMap { model.state($0) }
        let selected = node.sets.flatMap { ctx.variables[$0] } == node.itemNumber.map(String.init)
        let muted = s?.attention == true
        let soloed = s?.soloed == true
        VStack(spacing: 8) {
            Button { select() } label: {
                VStack(spacing: 2) {
                    Text(selected ? "SELECTED" : "Select")
                        .dashText(node.text, scale: 0.8)
                        .fontWeight(.heavy)
                        .foregroundStyle(selected ? theme.accent : theme.text)
                    Text(node.itemNumber.map { "\($0)" } ?? "").dashText(node.text, scale: 1.3).fontWeight(.heavy)
                    Text(strip?.name ?? node.label ?? "").dashText(node.text).fontWeight(.semibold)
                        .lineLimit(2).multilineTextAlignment(.center).minimumScaleFactor(1)
                }
                .frame(maxWidth: .infinity, minHeight: node.minTouch)
            }
            .buttonStyle(.plain)
            VStack(spacing: 6) {
                switchButton(muted ? "MUTED" : "Mute", on: muted, fill: theme.danger) { model.toggle(strip?.toggle) }
                switchButton(soloed ? "SOLO" : "Solo", on: soloed, fill: theme.warn) { model.toggle(strip?.solo) }
            }
            FaderTrack(node: node, position: s?.levelPosition, path: strip?.fader)
                .frame(height: 320)
            Readout(node: node, db: s?.levelDb)
            if let pan = s?.pan {
                Text("Pan \(pan)").dashText(node.text, scale: 0.85)
            }
        }
        .padding(14)
        .fixedSize(horizontal: false, vertical: true)
        .dashBox(node, theme, selected: selected)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(node.label ?? strip?.name ?? "Strip")
        .accessibilityValue(s?.value ?? "unknown")
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityHint("Swipe up or down to adjust. Double tap to select it for the control panel.")
        .accessibilityIdentifier("dstrip \(node.itemPath ?? node.id)")
        .accessibilityAdjustableAction { d in
            model.adjust(strip?.fader, steps: d == .increment ? 1 : -1)
        }
        .accessibilityAction { select() }
        .modifier(OptionalStripActions(strip: strip, entry: $entry, details: $details, sends: $sends, channelStrip: $channelStrip))
        .sheet(item: $entry) { EntrySheet(target: $0) }
        .sheet(isPresented: $details) { if let strip { StripDetails(strip: strip) } }
        .sheet(isPresented: $channelStrip) {
            if let strip {
                NavigationStack {
                    ChannelStripView(strip: strip)
                        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Done") { channelStrip = false } } }
                }
            }
        }
        .sheet(item: $sends) { page in
            NavigationStack {
                PageView(page: page)
                    .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Done") { sends = nil } } }
            }
        }
    }

    /// "-6.0", "OFF" or "--".
    static func db(_ v: Double?) -> String {
        guard let v else { return "--" }
        if v == -.infinity || v <= -90 { return "OFF" }
        return String(format: "%+.1f", v)
    }

    private func select() {
        guard let key = node.sets, let n = node.itemNumber else { return }
        let change = { ctx.variables[key] = String(n) }
        if reduceMotion || !ctx.theme.animations { change() } else { withAnimation(.easeOut(duration: 0.15)) { change() } }
        model.announcer.say("\(node.label ?? "Channel \(n)") selected. The control panel shows it.")
    }

    private func switchButton(_ title: String, on: Bool, fill: Color, action: @escaping () -> Void) -> some View {
        let theme = ctx.theme
        return Button(action: action) {
            Text(title)
                .font(.headline.weight(.heavy))
                .frame(maxWidth: .infinity, minHeight: node.minTouch)
                .padding(.horizontal, 8)
                .foregroundStyle(on ? theme.surface : theme.text)
                .background(RoundedRectangle(cornerRadius: 8).fill(on ? fill : theme.surface))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(on ? fill : theme.outline, lineWidth: 2))
        }
        .buttonStyle(.plain)
    }
}

/// A big level number with its unit under it, so it fits a narrow strip.
struct Readout: View {
    let node: RNode
    let db: Double?

    var body: some View {
        VStack(spacing: 0) {
            Text(StripNode.db(db)).dashText(node.text, scale: 1.3, monospaced: true).fontWeight(.bold)
            if let db, db > -90 { Text("dB").dashText(node.text, scale: 0.85) }
        }
        .fixedSize()
    }
}

/// StripActions when the strip is known.
struct OptionalStripActions: ViewModifier {
    let strip: Strip?
    @Binding var entry: EntryTarget?
    @Binding var details: Bool
    @Binding var sends: Page?
    @Binding var channelStrip: Bool

    func body(content: Content) -> some View {
        if let strip {
            content.modifier(StripActions(strip: strip, entry: $entry, details: $details, sends: $sends, channelStrip: $channelStrip))
        } else {
            content
        }
    }
}

/// Where the track runs: right of the scale, centred in the space left.
private func trackX(_ width: CGFloat) -> CGFloat { 58 + Swift.max(width - 58, 0) / 2 }

/// A tall, wide fader track with a large thumb and a scale. Drag to move it. Decorative for
/// screen readers: the strip or fader element carries the value.
struct FaderTrack: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    let position: Double?
    let path: String?

    var body: some View {
        let theme = ctx.theme
        let marks = (node.props["fader_scale"]?.array ?? [10, 5, 0, -5, -10, -20, -30, -40, -60].map { .number($0) }).compactMap(\.number)
        let track = Color(hex: node.parts["track"]?.color) ?? theme.muted
        let thumb = Color(hex: node.parts["thumb"]?.color) ?? theme.accent
        GeometryReader { g in
            let h = g.size.height - 40
            let y = { (p: Double) in 20 + h * (1 - CGFloat(p)) }
            ZStack(alignment: .topLeading) {
                // Drawn, not views: the marks are decoration, and the value is spoken.
                Canvas { gc, _ in
                    for db in marks {
                        let p = y(faderPosition(db: db))
                        gc.fill(Path(CGRect(x: 44, y: p - (db == 0 ? 1.5 : 0.75), width: 10, height: db == 0 ? 3 : 1.5)), with: .color(theme.text))
                        gc.draw(Text(db > 0 ? "+\(Int(db))" : "\(Int(db))").font(.body.weight(.bold).monospacedDigit()).foregroundStyle(theme.text),
                                at: CGPoint(x: 40, y: p), anchor: .trailing)
                    }
                }
                RoundedRectangle(cornerRadius: 6)
                    .fill(track.opacity(0.35))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(track, lineWidth: 2))
                    .frame(width: 16, height: h)
                    .position(x: trackX(g.size.width), y: 20 + h / 2)
                if let position {
                    RoundedRectangle(cornerRadius: 6)
                        .fill(thumb)
                        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(theme.surface, lineWidth: 3))
                        .overlay(Rectangle().fill(theme.surface).frame(height: 4))
                        .frame(width: Swift.max(44, Swift.min(96, (g.size.width - trackX(g.size.width)) * 2 - 8)), height: 40)
                        .position(x: trackX(g.size.width), y: y(position))
                }
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 2).onChanged { v in
                guard let path, h > 0 else { return }
                let p = Swift.min(Swift.max(1 - Double((v.location.y - 20) / h), 0), 1)
                model.setPosition(path, p)
            })
        }
        .accessibilityHidden(true)
    }
}

// MARK: Single controls

/// A fader on its own, such as main stereo: an adjustable element.
struct FaderNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var entry: EntryTarget?

    var body: some View {
        let theme = ctx.theme
        let path = node.path
        let group = path.map { ($0 as NSString).deletingLastPathComponent }
        let strip = group.flatMap { g in model.deviceId.flatMap { model.client?.stripForGroup(device: $0, group: g) } }
        let s = strip.flatMap { model.state($0) }
        let available = path.map(model.exists) ?? false
        VStack(spacing: 8) {
            Text(node.label ?? "").dashText(node.text).fontWeight(.bold).multilineTextAlignment(.center)
            FaderTrack(node: node, position: s?.levelPosition, path: path).frame(height: 320 + 120)
            Readout(node: node, db: s?.levelDb)
        }
        .padding(14)
        .fixedSize(horizontal: false, vertical: true)
        .frame(minWidth: node.size?.width ?? 140)
        .dashBox(node, theme)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(node.label ?? "Fader")
        .accessibilityValue(available ? path.map(model.valueText) ?? "" : "not available")
        .accessibilityAdjustableAction { d in model.adjust(path, steps: d == .increment ? 1 : -1) }
        .accessibilityAction(named: "Coarse step up") { model.adjust(path, steps: 1, coarse: true) }
        .accessibilityAction(named: "Coarse step down") { model.adjust(path, steps: -1, coarse: true) }
        .accessibilityAction(named: "Set exact value") { if let path { entry = EntryTarget(path: path) } }
        .accessibilityIdentifier("dfader \(node.id)")
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }
}

/// A control-panel card: a label over a large value, with the theme's box.
struct PanelCard<Content: View>: View {
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(node.label ?? "").dashText(node.text).fontWeight(.semibold)
            content()
        }
        .padding(12)
        .frame(minWidth: node.size?.width ?? 180, alignment: .leading)
        .dashBox(node, ctx.theme)
    }
}

/// A rotary control such as gain: adjustable, with step buttons for touch.
struct KnobNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var entry: EntryTarget?

    var body: some View {
        let path = node.path
        let available = path.map(model.exists) ?? false
        let value = available ? path.map(model.valueText) ?? "" : "not available yet"
        PanelCard(node: node) {
            Text(value).dashText(node.text, scale: 1.3, monospaced: true).fontWeight(.bold)
                .fixedSize(horizontal: false, vertical: true)
            if available {
                HStack(spacing: 8) {
                    DashStepButton(title: "Down", node: node, enabled: true) { model.adjust(path, steps: -1) }
                    DashStepButton(title: "Up", node: node, enabled: true) { model.adjust(path, steps: 1) }
                }
            }
        }
        .onTapGesture { if available, let path { entry = EntryTarget(path: path) } }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(node.label ?? "Knob")
        .accessibilityValue(value)
        .accessibilityAdjustableAction { d in model.adjust(path, steps: d == .increment ? 1 : -1) }
        .accessibilityAction(named: "Coarse step up") { model.adjust(path, steps: 1, coarse: true) }
        .accessibilityAction(named: "Coarse step down") { model.adjust(path, steps: -1, coarse: true) }
        .accessibilityAction(named: "Set exact value") { if available, let path { entry = EntryTarget(path: path) } }
        .accessibilityIdentifier("dknob \(node.id)")
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }
}

struct DashStepButton: View {
    @EnvironmentObject private var ctx: DashContext
    let title: String
    let node: RNode
    let enabled: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.headline.weight(.bold))
                .frame(minWidth: node.minTouch + 16, minHeight: node.minTouch)
                .foregroundStyle(enabled ? ctx.theme.text : ctx.theme.muted)
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(ctx.theme.outline, lineWidth: 2))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
    }
}

/// An on/off switch with its state as a word, never colour alone.
struct ToggleNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        let theme = ctx.theme
        let path = node.path
        let on = path.flatMap(model.switchState)
        Button { model.toggle(path) } label: {
            VStack(alignment: .leading, spacing: 6) {
                Text(node.label ?? "").dashText(node.text).fontWeight(.semibold)
                Text(on.map { $0 ? "ON" : "OFF" } ?? "not available yet")
                    .dashText(node.text, scale: on == nil ? 1 : 1.3)
                    .fontWeight(.heavy)
                    .foregroundStyle(on == true ? theme.surface : theme.text)
            }
            .padding(12)
            .frame(minWidth: node.size?.width ?? 180, minHeight: node.minTouch, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: CGFloat(node.outline.radius)).fill(on == true ? theme.accent : (Color(hex: node.background) ?? theme.surfaceAlt)))
            .overlay(RoundedRectangle(cornerRadius: CGFloat(node.outline.radius)).strokeBorder(Color(hex: node.outline.color) ?? theme.outline, lineWidth: CGFloat(node.outline.width)))
        }
        .buttonStyle(.plain)
        .disabled(on == nil)
        .accessibilityLabel(node.label ?? "Switch")
        .accessibilityValue(on.map { $0 ? "on" : "off" } ?? "not available")
        .accessibilityIdentifier("dtoggle \(node.id)")
    }
}

struct ButtonNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        Button { if let p = node.path { model.trigger(p) } } label: {
            Text(node.label ?? "").dashText(node.text).fontWeight(.bold)
                .padding(12)
                .frame(minWidth: Swift.max(node.minTouch, node.size?.width ?? 0), minHeight: node.minTouch)
                .dashBox(node, ctx.theme)
        }
        .buttonStyle(.plain)
    }
}

/// A live readout or a label. Large modules speak the value with the label.
struct DisplayNode: View {
    @Environment(AppModel.self) private var model
    let node: RNode

    var body: some View {
        let value = node.literal ?? node.path.map { model.exists($0) ? model.valueText($0) : "not available yet" }
        PanelCard(node: node) {
            if let value {
                Text(value).dashText(node.text, scale: node.size == .named("huge") ? 1.8 : 1.3).fontWeight(.heavy)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(node.label ?? "")
        .accessibilityValue(value ?? "")
        .accessibilityIdentifier("ddisplay \(node.id)")
    }
}

/// Scenes as buttons. Recall asks for confirmation, as everywhere else.
struct SceneListNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        let scenes = model.scenes().filter { !$0.name.isEmpty }
        PanelCard(node: node) {
            if scenes.isEmpty {
                Text("No named scenes.").dashText(node.text)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(scenes, id: \.number) { scene in
                        Button { model.trigger(scene.recall) } label: {
                            Text("\(scene.number). \(scene.name)").dashText(node.text)
                                .frame(maxWidth: .infinity, minHeight: node.minTouch, alignment: .leading)
                                .padding(.horizontal, 8)
                                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(ctx.theme.outline, lineWidth: 1.5))
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(scene.name), scene \(scene.number)")
                        .accessibilityHint("Recalls this scene. You will be asked to confirm.")
                    }
                }
            }
            .frame(maxHeight: 220)
        }
        .accessibilityElement(children: .contain)
    }
}

/// EQ graph, dynamics curve and XY pad until they are drawn: the label, whether it is on, and
/// a switch for it.
struct PlaceholderNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        let path = node.path
        let on = path.flatMap(model.switchState)
        let value = on.map { $0 ? "on" : "off" } ?? "not available yet"
        PanelCard(node: node) {
            Text(value.uppercased()).dashText(node.text, scale: 1.3).fontWeight(.heavy)
            Text("Graph coming soon.").dashText(node.text, scale: 0.85)
            if on != nil {
                DashStepButton(title: on == true ? "Turn off" : "Turn on", node: node, enabled: true) { model.toggle(path) }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(node.label ?? "")
        .accessibilityValue(value)
        .accessibilityAction(named: on == true ? "Turn off" : "Turn on") { if on != nil { model.toggle(path) } }
        .accessibilityIdentifier("dplaceholder \(node.id)")
    }
}

// MARK: Layout

/// Lays children left to right and wraps to the next line. Order is kept, so reading order is
/// the tree order.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, widest: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.init(width: width, height: nil))
            if x > 0, x + s.width > width {
                y += line + spacing
                x = 0
                line = 0
            }
            x += s.width + spacing
            line = Swift.max(line, s.height)
            widest = Swift.max(widest, x - spacing)
        }
        return CGSize(width: proposal.width ?? widest, height: y + line)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        var x = bounds.minX, y = bounds.minY, line: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.init(width: bounds.width, height: nil))
            if x > bounds.minX, x + s.width > bounds.maxX {
                y += line + spacing
                x = bounds.minX
                line = 0
            }
            v.place(at: CGPoint(x: x, y: y), proposal: .init(width: Swift.min(s.width, bounds.width), height: s.height))
            x += s.width + spacing
            line = Swift.max(line, s.height)
        }
    }
}

// MARK: Model helpers for dashboards

extension AppModel {
    /// Whether the device has this parameter. Channel strip settings may not exist yet.
    func exists(_ path: String) -> Bool {
        guard let client, let deviceId else { return false }
        return client.paramName(device: deviceId, path: path) != nil
    }

    /// Whether a switch is on, or nil if it is not known.
    func switchState(_ path: String) -> Bool? {
        watch(path)
        guard let client, let deviceId else { return nil }
        return client.switchState(device: deviceId, path: path)
    }

    /// Moves a control to a position from 0 to 1, as when dragging a fader.
    func setPosition(_ path: String, _ position: Double) {
        guard let client, let deviceId else { return }
        do {
            _ = try client.setPosition(device: deviceId, path: path, position: position)
            touch(path)
            revision += 1
        } catch {
            announcer.say(Self.message(error), priority: .high)
        }
    }
}
