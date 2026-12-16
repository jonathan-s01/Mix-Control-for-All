// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

// Selector and XY pad. The core says what a control is and where it stands (control_info);
// Swift draws it and sends changes through the same paths as every other control, so
// confirmation still applies.
//
// Properties (props) they read:
//   selector: bound to an enum parameter (targets), or to a local variable (sets) with
//             "options": [{"value": "show", "label": "Show"}, ...], or with min and max
//             for a number, and "noun" to name each ("bus" gives "Bus 1" to "Bus 16").
//   xy_pad:   two targets, X then Y. "x_label" and "y_label" name the axes (default: the
//             parameters' own names).

extension AppModel {
    /// What a control is and where it stands now.
    func controlInfo(_ path: String) -> ControlInfo? {
        _ = revision
        guard let client, let deviceId else { return nil }
        return client.controlInfo(device: deviceId, path: path)
    }

    /// Sets a parameter from typed text, with confirmation where it needs it.
    func setEntry(_ path: String, _ text: String) {
        perform(key: "set \(path) \(text)") { c, d in try await c.setText(device: d, path: path, text: text) }
    }
}

extension RNode {
    /// A target with no device, such as "3" from "{sel.channel}": a value to show as it is.
    var literal: String? { targets.first.flatMap { $0.contains(":") ? nil : $0 } }

    /// Every target's path inside the device, in order.
    var paths: [String] {
        targets.map { t in t.firstIndex(of: ":").map { String(t[t.index(after: $0)...]) } ?? t }
    }
}

/// One choice of many, as a row of buttons. The chosen one says so in words, not only colour.
struct SelectorNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    private struct Choice: Identifiable {
        let id: String
        let label: String
    }

    var body: some View {
        let theme = ctx.theme
        let (choices, current, available) = state
        let chosenLabel = choices.first { $0.id == current }?.label ?? "none"
        VStack(alignment: .leading, spacing: 8) {
            Text(node.label ?? "").dashText(node.text).fontWeight(.semibold)
                .accessibilityAddTraits(.isHeader)
            if !available {
                Text("Not available yet.").dashText(node.text)
            }
            FlowLayout(spacing: 8) {
                ForEach(choices) { c in
                    let on = c.id == current
                    Button { choose(c) } label: {
                        Text(on ? "\(c.label), chosen" : c.label)
                            .dashText(node.text)
                            .fontWeight(on ? .heavy : .regular)
                            .foregroundStyle(on ? theme.surface : theme.text)
                            .padding(.horizontal, 12)
                            .frame(minHeight: node.minTouch)
                            .background(RoundedRectangle(cornerRadius: 8).fill(on ? theme.accent : theme.surface))
                            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(theme.outline, lineWidth: 2))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(c.label)
                    .accessibilityValue(on ? "chosen" : "")
                    .accessibilityAddTraits(on ? [.isSelected, .isButton] : .isButton)
                    .accessibilityIdentifier("dchoice \(node.id) \(c.id)")
                }
            }
        }
        .padding(12)
        .frame(minWidth: node.size?.width ?? 180, alignment: .leading)
        .dashBox(node, theme)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(node.label ?? "Choice"), \(chosenLabel)")
        .accessibilityIdentifier("dselector \(node.id)")
    }

    /// The choices, the current one, and whether it can be used.
    private var state: ([Choice], String?, Bool) {
        if let path = node.path, let info = model.controlInfo(path) {
            return (info.choices.map { Choice(id: $0.key, label: $0.label) }, info.current, !info.readonly)
        }
        if let name = node.sets, let opts = node.props["options"]?.array {
            let choices = opts.compactMap { o -> Choice? in
                guard case let .object(m) = o, let v = m["value"]?.string ?? m["value"]?.number.map({ String(Int($0)) }) else { return nil }
                return Choice(id: v, label: m["label"]?.string ?? v)
            }
            return (choices, ctx.variables[name], true)
        }
        // A number from min to max, such as a bus from 1 to 16: "Bus 1" to "Bus 16".
        if let name = node.sets, let lo = node.min, let hi = node.max, hi >= lo, hi - lo <= 200 {
            let noun = (node.props["noun"]?.string ?? "").capitalized
            let choices = (Int(lo)...Int(hi)).map { n in Choice(id: String(n), label: noun.isEmpty ? String(n) : "\(noun) \(n)") }
            return (choices, ctx.variables[name], true)
        }
        return ([], nil, false)
    }

    private func choose(_ c: Choice) {
        if let path = node.path {
            model.setEntry(path, c.id)
        } else if let name = node.sets {
            ctx.variables[name] = c.id
            model.announcer.say("\(c.label), chosen.")
        }
    }
}

/// Two parameters at once: drag the dot, or use the four arrow buttons. VoiceOver reads both
/// positions; swiping up and down moves Y, and actions move X or set either exactly.
struct XyPadNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var entry: EntryTarget?
    @State private var size = CGSize(width: 240, height: 240)

    var body: some View {
        let theme = ctx.theme
        let p = node.paths
        let x = p.first
        let y = p.count > 1 ? p[1] : nil
        let xi = x.flatMap(model.controlInfo)
        let yi = y.flatMap(model.controlInfo)
        let xName = node.props["x_label"]?.string ?? xi?.name ?? "X"
        let yName = node.props["y_label"]?.string ?? yi?.name ?? "Y"
        let spoken = "\(xName) \(xi?.value ?? "not available"), \(yName) \(yi?.value ?? "not available")"
        PanelCard(node: node) {
            ZStack {
                RoundedRectangle(cornerRadius: 8).fill(theme.surface)
                Path { path in
                    path.move(to: CGPoint(x: size.width / 2, y: 0))
                    path.addLine(to: CGPoint(x: size.width / 2, y: size.height))
                    path.move(to: CGPoint(x: 0, y: size.height / 2))
                    path.addLine(to: CGPoint(x: size.width, y: size.height / 2))
                }
                .stroke(theme.muted.opacity(0.5), style: StrokeStyle(lineWidth: 1.5, dash: [6, 6]))
                if let px = xi?.position, let py = yi?.position {
                    Circle()
                        .fill(theme.accent)
                        .overlay(Circle().strokeBorder(theme.text, lineWidth: 3))
                        .frame(width: 36, height: 36)
                        .position(x: px * size.width, y: (1 - py) * size.height)
                }
                RoundedRectangle(cornerRadius: 8).strokeBorder(theme.outline, lineWidth: 2)
            }
            .frame(height: 240)
            .background(GeometryReader { g in Color.clear.onAppear { size = g.size }.onChange(of: g.size) { _, s in size = s } })
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { g in
                guard size.width > 0, size.height > 0 else { return }
                let fx = Swift.min(Swift.max(g.location.x / size.width, 0), 1)
                let fy = Swift.min(Swift.max(1 - g.location.y / size.height, 0), 1)
                if let x { model.setPosition(x, fx) }
                if let y { model.setPosition(y, fy) }
            })
            .accessibilityElement()
            .accessibilityLabel(node.label ?? "XY pad")
            .accessibilityValue(spoken)
            .accessibilityAdjustableAction { d in model.adjust(y, steps: d == .increment ? 1 : -1) }
            .accessibilityAction(named: "\(xName) up") { model.adjust(x, steps: 1) }
            .accessibilityAction(named: "\(xName) down") { model.adjust(x, steps: -1) }
            .accessibilityAction(named: "Set exact \(xName)") { if let x { entry = EntryTarget(path: x) } }
            .accessibilityAction(named: "Set exact \(yName)") { if let y { entry = EntryTarget(path: y) } }
            .accessibilityIdentifier("dxy \(node.id)")
            Text(spoken).dashText(node.text).fixedSize(horizontal: false, vertical: true)
                .accessibilityHidden(true)
            FlowLayout(spacing: 8) {
                DashStepButton(title: "\(xName) down", node: node, enabled: x != nil) { model.adjust(x, steps: -1) }
                DashStepButton(title: "\(xName) up", node: node, enabled: x != nil) { model.adjust(x, steps: 1) }
                DashStepButton(title: "\(yName) down", node: node, enabled: y != nil) { model.adjust(y, steps: -1) }
                DashStepButton(title: "\(yName) up", node: node, enabled: y != nil) { model.adjust(y, steps: 1) }
            }
        }
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }
}

/// A large state tile: a word or number, readable across a room. Colour is never the only
/// carrier: the tile always shows the word, such as MUTED or ON.
struct IndicatorNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode

    var body: some View {
        let theme = ctx.theme
        let (word, on) = state
        VStack(alignment: .leading, spacing: 6) {
            Text(node.label ?? "").dashText(node.text).fontWeight(.semibold)
            Text(word.uppercased())
                .dashText(node.text, scale: node.size == .named("huge") ? 2.4 : 1.8)
                .fontWeight(.heavy)
                .foregroundStyle(on == true ? theme.surface : theme.text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(minWidth: node.size?.width ?? 180, maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: CGFloat(node.outline.radius)).fill(on == true ? theme.accent : (Color(hex: node.background) ?? theme.surfaceAlt)))
        .overlay(RoundedRectangle(cornerRadius: CGFloat(node.outline.radius)).strokeBorder(Color(hex: node.outline.color) ?? theme.outline, lineWidth: CGFloat(node.outline.width)))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(node.label ?? "Indicator"), \(word)")
        .accessibilityIdentifier("dindicator \(node.id)")
    }

    /// The word to show, and whether it is an "on" state to fill.
    private var state: (String, Bool?) {
        if let literal = node.literal { return (literal, nil) }
        guard let path = node.path else { return ("nothing", nil) }
        guard model.exists(path) else { return ("not available", nil) }
        return (model.valueText(path), model.switchState(path))
    }
}
