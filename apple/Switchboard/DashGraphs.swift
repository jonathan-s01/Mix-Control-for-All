// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

// Drawn graphs for dashboards: the EQ response and the compressor or gate transfer curve.
// The core computes every curve, value and sentence (EqView, DynamicsView); these views only
// draw them and send changes. Each graph is one VoiceOver element that speaks the whole
// picture and adjusts the selected band or the threshold. Every band and setting also has its
// own row, so nothing needs a drag and nothing is shown by colour alone.

// MARK: EQ

struct EqNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    /// Index into the bands of the band the graph adjusts.
    @State private var selected = 0
    @State private var showControls = false
    @State private var entry: EntryTarget?
    @State private var dragging: Int?
    @Namespace private var bandsSpace

    /// "ch/01" for a node bound to "ch/01/eq/on".
    private var strip: String? {
        guard let p = node.path, let r = p.range(of: "/eq") else { return nil }
        return String(p[..<r.lowerBound])
    }

    var body: some View {
        let eq = strip.flatMap(model.eqView)
        PanelCard(node: node) {
            if let eq, !eq.bands.isEmpty {
                let sel = min(selected, eq.bands.count - 1)
                graph(eq, sel)
                ForEach(Array(eq.bands.enumerated()), id: \.element.index) { i, b in
                    bandRow(eq, b, i)
                }
                DashStepButton(title: showControls ? "Hide band controls" : "Edit bands", node: node, enabled: true) {
                    showControls.toggle()
                }
                .accessibilityIdentifier("deq edit \(node.id)")
                if showControls { controls(eq) }
            } else {
                Text("Not available yet").dashText(node.text)
                    .accessibilityIdentifier("deq \(node.id)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityRotor("EQ bands") {
            if let eq {
                ForEach(eq.bands, id: \.index) { b in
                    AccessibilityRotorEntry("Band \(b.index)", id: b.index, in: bandsSpace)
                }
            }
        }
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }

    private func graph(_ eq: EqView, _ sel: Int) -> some View {
        let band = eq.bands[sel]
        return EqCanvas(eq: eq, theme: ctx.theme, text: node.text, selected: sel)
            .frame(height: 240)
            .background(GeometryReader { g in
                Color.clear
                    .onAppear { lastSize = g.size }
                    .onChange(of: g.size) { _, s in lastSize = s }
            })
            .contentShape(Rectangle())
            .gesture(drag(eq))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(node.label ?? "Equaliser")
            .accessibilityValue("\(eq.summary) Adjusting band \(band.index).")
            .accessibilityHint("Swipe up or down to change the gain of band \(band.index). Actions choose another band and change frequency, width and type.")
            .accessibilityAdjustableAction { d in model.adjust(band.gainPath, steps: d == .increment ? 1 : -1) }
            .accessibilityActions {
                Button("Next band") { pick(sel + 1, eq) }
                Button("Previous band") { pick(sel - 1, eq) }
                bandActions(band)
                if !eq.onPath.isEmpty {
                    Button(eq.on ? "Turn EQ off" : "Turn EQ on") { model.toggle(eq.onPath) }
                }
            }
            .accessibilityIdentifier("deq \(node.id)")
    }

    private func pick(_ i: Int, _ eq: EqView) {
        let n = eq.bands.count
        selected = (i % n + n) % n
        model.announcer.say(eq.bands[selected].summary, priority: .high)
    }

    @ViewBuilder
    private func bandActions(_ b: EqBandView) -> some View {
        Button("Frequency up") { model.adjust(b.freqPath, steps: 1) }
        Button("Frequency down") { model.adjust(b.freqPath, steps: -1) }
        if !b.qPath.isEmpty {
            Button("Width Q up") { model.adjust(b.qPath, steps: 1) }
            Button("Width Q down") { model.adjust(b.qPath, steps: -1) }
        }
        if !b.typePath.isEmpty {
            Button("Change type") { model.adjust(b.typePath, steps: 1) }
        }
        Button("Set exact gain") { entry = EntryTarget(path: b.gainPath) }
        Button("Set exact frequency") { entry = EntryTarget(path: b.freqPath) }
        if !b.qPath.isEmpty {
            Button("Set exact width") { entry = EntryTarget(path: b.qPath) }
        }
    }

    /// One row per band: its number and settings in words, adjustable like the graph.
    private func bandRow(_ eq: EqView, _ b: EqBandView, _ i: Int) -> some View {
        Text(b.summary)
            .dashText(node.text, scale: 0.9)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, minHeight: node.minTouch, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { selected = i }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Band \(b.index)")
            .accessibilityValue(b.summary)
            .accessibilityHint("Swipe up or down to change its gain. Actions change frequency, width and type.")
            .accessibilityAdjustableAction { d in model.adjust(b.gainPath, steps: d == .increment ? 1 : -1) }
            .accessibilityActions {
                bandActions(b)
                if !eq.onPath.isEmpty {
                    Button(eq.on ? "Turn EQ off" : "Turn EQ on") { model.toggle(eq.onPath) }
                }
            }
            .accessibilityRotorEntry(id: b.index, in: bandsSpace)
            .accessibilityIdentifier("dband \(node.id) \(b.index)")
    }

    /// The same settings as steppers and typed values, for touch and Switch Control.
    private func controls(_ eq: EqView) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if !eq.onPath.isEmpty {
                StripSettingRow(control: StripControl(path: eq.onPath, label: "EQ", kind: .switch, onText: "on"))
            }
            ForEach(eq.bands, id: \.index) { b in
                Text("Band \(b.index)").dashText(node.text).fontWeight(.bold)
                    .accessibilityAddTraits(.isHeader)
                if !b.typePath.isEmpty {
                    StripSettingRow(control: StripControl(path: b.typePath, label: "Type", kind: .choice, onText: ""))
                }
                StripSettingRow(control: StripControl(path: b.freqPath, label: "Frequency", kind: .number, onText: ""))
                StripSettingRow(control: StripControl(path: b.gainPath, label: "Gain", kind: .number, onText: ""))
                if !b.qPath.isEmpty {
                    StripSettingRow(control: StripControl(path: b.qPath, label: "Width Q", kind: .number, onText: ""))
                }
            }
        }
    }

    /// Dragging a band's dot moves its frequency and gain. An extra: every change also has a
    /// row, an action and a typed value.
    private func drag(_ eq: EqView) -> some Gesture {
        DragGesture(minimumDistance: 6)
            .onChanged { g in
                if dragging == nil {
                    dragging = EqCanvas.nearestBand(eq, to: g.startLocation, size: lastSize)
                    if let d = dragging { selected = d }
                }
                guard let d = dragging, d < eq.bands.count else { return }
                let (fx, db) = EqCanvas.value(at: g.location, size: lastSize)
                let b = eq.bands[d]
                model.setPosition(b.freqPath, fx)
                model.setQuietly(b.gainPath, String(format: "%.1f", db))
            }
            .onEnded { _ in
                if let d = dragging, d < eq.bands.count { model.announcer.say(eq.bands[d].summary) }
                dragging = nil
            }
    }

    @State private var lastSize = CGSize(width: 300, height: 240)
}

/// The EQ response: log frequency axis, dB axis, the curve, and a numbered dot per band.
struct EqCanvas: View {
    let eq: EqView
    let theme: DashTheme
    let text: RText
    let selected: Int

    static let range = 18.0
    static let ticks: [(Double, String)] = [(20, "20"), (50, "50"), (100, "100"), (200, "200"), (500, "500"),
                                            (1000, "1k"), (2000, "2k"), (5000, "5k"), (10000, "10k"), (20000, "20k")]

    /// The plotting area inside the axis labels.
    static func plot(in size: CGSize) -> CGRect {
        CGRect(x: 44, y: 10, width: max(size.width - 72, 1), height: max(size.height - 44, 1))
    }

    static func x(_ f: Double, _ r: CGRect) -> CGFloat { r.minX + r.width * CGFloat(log(f / 20) / log(1000)) }
    static func y(_ db: Double, _ r: CGRect) -> CGFloat {
        r.minY + r.height * CGFloat(0.5 - max(-range, min(range, db)) / (2 * range))
    }

    static func point(_ b: EqBandView, _ size: CGSize) -> CGPoint {
        let r = plot(in: size)
        return CGPoint(x: r.minX + r.width * CGFloat(b.x), y: y(b.gainDb, r))
    }

    static func nearestBand(_ eq: EqView, to p: CGPoint, size: CGSize) -> Int? {
        let d = eq.bands.enumerated().map { i, b -> (Int, CGFloat) in
            let q = point(b, size)
            return (i, hypot(q.x - p.x, q.y - p.y))
        }.min { $0.1 < $1.1 }
        return d.flatMap { $0.1 < 48 ? $0.0 : nil }
    }

    /// Position 0 to 1 along the frequency axis, and gain in dB, at a point.
    static func value(at p: CGPoint, size: CGSize) -> (Double, Double) {
        let r = plot(in: size)
        let fx = Double(max(0, min(1, (p.x - r.minX) / r.width)))
        let db = (0.5 - Double((p.y - r.minY) / r.height)) * 2 * range
        return (fx, (max(-range, min(range, db)) * 2).rounded() / 2)
    }

    var body: some View {
        let label = Font.system(DashText.style(for: max(text.size * 0.8, 15)), weight: .semibold)
        Canvas { ctx, size in
            let r = Self.plot(in: size)
            var grid = Path()
            for (f, _) in Self.ticks {
                grid.move(to: CGPoint(x: Self.x(f, r), y: r.minY))
                grid.addLine(to: CGPoint(x: Self.x(f, r), y: r.maxY))
            }
            for db in [-12.0, -6, 6, 12] {
                grid.move(to: CGPoint(x: r.minX, y: Self.y(db, r)))
                grid.addLine(to: CGPoint(x: r.maxX, y: Self.y(db, r)))
            }
            ctx.stroke(grid, with: .color(theme.muted.opacity(0.45)), lineWidth: 1)
            var zero = Path()
            zero.move(to: CGPoint(x: r.minX, y: Self.y(0, r)))
            zero.addLine(to: CGPoint(x: r.maxX, y: Self.y(0, r)))
            ctx.stroke(zero, with: .color(theme.outline), lineWidth: 2)
            ctx.stroke(Path(r), with: .color(theme.outline), lineWidth: 2)

            // Axis labels: every frequency when there is room, else 100, 1k and 10k.
            let wide = r.width > 420
            for (f, name) in Self.ticks where wide || [100, 1000, 10000].contains(f) {
                ctx.draw(Text(name).font(label).foregroundColor(theme.text), at: CGPoint(x: Self.x(f, r), y: r.maxY + 6), anchor: .top)
            }
            for db in [-12.0, 0, 12] {
                let s = db > 0 ? "+\(Int(db))" : "\(Int(db))"
                ctx.draw(Text(s).font(label).foregroundColor(theme.text), at: CGPoint(x: r.minX - 6, y: Self.y(db, r)), anchor: .trailing)
            }

            var curve = Path()
            let n = eq.curve.count
            for (i, db) in eq.curve.enumerated() {
                let p = CGPoint(x: r.minX + r.width * CGFloat(i) / CGFloat(max(n - 1, 1)), y: Self.y(db, r))
                if i == 0 { curve.move(to: p) } else { curve.addLine(to: p) }
            }
            ctx.stroke(curve, with: .color(theme.accent),
                       style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round, dash: eq.on ? [] : [10, 8]))
            if !eq.on {
                ctx.draw(Text("EQ OFF").font(label.weight(.heavy)).foregroundColor(theme.text), at: CGPoint(x: r.midX, y: r.minY + 6), anchor: .top)
            }

            // Bands: a dot in the text colour with its number in the background colour, and a
            // thick ring on the selected one. Numbers, not colours, tell the bands apart.
            for (i, b) in eq.bands.enumerated() {
                let p = Self.point(b, size)
                let rad: CGFloat = 15
                ctx.fill(Path(ellipseIn: CGRect(x: p.x - rad, y: p.y - rad, width: rad * 2, height: rad * 2)), with: .color(theme.text))
                if i == selected {
                    ctx.stroke(Path(ellipseIn: CGRect(x: p.x - rad - 5, y: p.y - rad - 5, width: (rad + 5) * 2, height: (rad + 5) * 2)),
                               with: .color(theme.accent), lineWidth: 4)
                }
                ctx.draw(Text("\(b.index)").font(label.weight(.heavy)).foregroundColor(theme.surface), at: p)
            }
        }
        .accessibilityHidden(true)
    }
}

// MARK: Compressor and gate

struct DynamicsNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var showControls = false
    @State private var entry: EntryTarget?

    /// The strip and section of a node bound to "ch/01/dyn/on" or "ch/01/gate/on".
    private var place: (strip: String, section: String)? {
        guard let p = node.path else { return nil }
        for s in ["dyn", "gate"] {
            if let r = p.range(of: "/\(s)") { return (String(p[..<r.lowerBound]), s) }
        }
        return nil
    }

    var body: some View {
        let dv = place.flatMap { model.dynamicsView(strip: $0.strip, section: $0.section) }
        PanelCard(node: node) {
            if let dv {
                curve(dv)
                Text(dv.summary).dashText(node.text, scale: 0.9)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityHidden(true)
                DashStepButton(title: showControls ? "Hide settings" : "Edit settings", node: node, enabled: true) {
                    showControls.toggle()
                }
                .accessibilityIdentifier("ddyn edit \(node.id)")
                if showControls {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(dv.controls, id: \.path) { StripSettingRow(control: $0) }
                    }
                }
            } else {
                Text("Not available yet").dashText(node.text)
                    .accessibilityIdentifier("ddyn \(node.id)")
            }
        }
        .accessibilityElement(children: .contain)
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }

    private func path(_ dv: DynamicsView, _ leaf: String) -> String? {
        dv.controls.first { $0.path.hasSuffix("/\(leaf)") }?.path
    }

    private func curve(_ dv: DynamicsView) -> some View {
        let thr = path(dv, "thr")
        let second = dv.kind == "gate" ? ("Range", path(dv, "range")) : ("Ratio", path(dv, "ratio"))
        return DynCanvas(view: dv, theme: ctx.theme, text: node.text)
            .frame(height: 220)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(node.label ?? dv.title)
            .accessibilityValue(dv.summary)
            .accessibilityHint("Swipe up or down to change the threshold.")
            .accessibilityAdjustableAction { d in model.adjust(thr, steps: d == .increment ? 1 : -1) }
            .accessibilityActions {
                if !dv.onPath.isEmpty {
                    Button(dv.on ? "Turn \(dv.title.lowercased()) off" : "Turn \(dv.title.lowercased()) on") { model.toggle(dv.onPath) }
                }
                if let p = second.1 {
                    Button("\(second.0) up") { model.adjust(p, steps: 1) }
                    Button("\(second.0) down") { model.adjust(p, steps: -1) }
                }
                if let thr { Button("Set exact threshold") { entry = EntryTarget(path: thr) } }
                Button(showControls ? "Hide settings" : "Show all settings") { showControls.toggle() }
            }
            .accessibilityIdentifier("ddyn \(node.id)")
    }
}

/// A transfer curve: input level across, output level up, the unity line, the curve, and the
/// threshold marked with a labelled line.
struct DynCanvas: View {
    let view: DynamicsView
    let theme: DashTheme
    let text: RText

    var body: some View {
        let label = Font.system(DashText.style(for: max(text.size * 0.8, 15)), weight: .semibold)
        Canvas { ctx, size in
            let side = min(size.width - 54, size.height - 44)
            let r = CGRect(x: 44, y: 10, width: max(side, 1), height: max(side, 1))
            let top = max(0, (view.curveOut.max() ?? 0).rounded(.up))
            func x(_ db: Double) -> CGFloat { r.minX + r.width * CGFloat((db + 60) / 60) }
            func y(_ db: Double) -> CGFloat { r.maxY - r.height * CGFloat((max(-60, min(top, db)) + 60) / (60 + top)) }
            var grid = Path()
            for db in [-40.0, -20] {
                grid.move(to: CGPoint(x: x(db), y: r.minY)); grid.addLine(to: CGPoint(x: x(db), y: r.maxY))
                grid.move(to: CGPoint(x: r.minX, y: y(db))); grid.addLine(to: CGPoint(x: r.maxX, y: y(db)))
            }
            ctx.stroke(grid, with: .color(theme.muted.opacity(0.45)), lineWidth: 1)
            ctx.stroke(Path(r), with: .color(theme.outline), lineWidth: 2)
            var unity = Path()
            unity.move(to: CGPoint(x: x(-60), y: y(-60)))
            unity.addLine(to: CGPoint(x: x(0), y: y(0)))
            ctx.stroke(unity, with: .color(theme.muted), style: StrokeStyle(lineWidth: 2, dash: [6, 6]))
            for db in [-60.0, -40, -20, 0] {
                ctx.draw(Text("\(Int(db))").font(label).foregroundColor(theme.text), at: CGPoint(x: x(db), y: r.maxY + 6), anchor: .top)
                ctx.draw(Text("\(Int(db))").font(label).foregroundColor(theme.text), at: CGPoint(x: r.minX - 6, y: y(db)), anchor: .trailing)
            }
            // Threshold: a dashed line with the letter T, so it is not told by colour alone.
            let tx = x(max(-60, min(0, view.thresholdDb)))
            var t = Path()
            t.move(to: CGPoint(x: tx, y: r.minY)); t.addLine(to: CGPoint(x: tx, y: r.maxY))
            ctx.stroke(t, with: .color(theme.warn), style: StrokeStyle(lineWidth: 3, dash: [8, 5]))
            ctx.draw(Text("T").font(label.weight(.heavy)).foregroundColor(theme.text), at: CGPoint(x: tx + 6, y: r.minY + 4), anchor: .topLeading)
            var c = Path()
            for (i, inp) in view.curveIn.enumerated() where i < view.curveOut.count {
                let p = CGPoint(x: x(inp), y: y(view.curveOut[i]))
                if i == 0 { c.move(to: p) } else { c.addLine(to: p) }
            }
            ctx.stroke(c, with: .color(theme.accent),
                       style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round, dash: view.on ? [] : [10, 8]))
            if !view.on {
                ctx.draw(Text("OFF").font(label.weight(.heavy)).foregroundColor(theme.text), at: CGPoint(x: r.midX, y: r.minY + 6), anchor: .top)
            }
        }
        .accessibilityHidden(true)
    }
}

extension AppModel {
    func dynamicsView(strip: String, section: String) -> DynamicsView? {
        watch(strip)
        guard let client, let deviceId else { return nil }
        return client.dynamicsView(device: deviceId, strip: strip, section: section)
    }

    /// Sets a value from text without speaking, for continuous changes such as a drag.
    func setQuietly(_ path: String, _ text: String) {
        guard let client, let deviceId else { return }
        Task {
            _ = try? await client.setText(device: deviceId, path: path, text: text)
            touch(path)
            revision += 1
        }
    }
}
