// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

/// The one EQ screen, the same for every mixer: the response curve, a spoken summary, the
/// on switch, and each band with its type, frequency, gain and width. It is built from the
/// neutral channel strip parameters, so a new mixer driver gets it without any app work.
struct EqScreen: View {
    @Environment(AppModel.self) private var model
    let strip: Strip

    var body: some View {
        if let eq = model.eqView(of: strip.id) {
            List {
                Section {
                    EqGraph(eq: eq)
                        .frame(height: 180)
                        .listRowInsets(EdgeInsets(top: 12, leading: 16, bottom: 12, trailing: 16))
                        // The graph is only a picture. This row says the same thing in words.
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel("EQ response")
                        .accessibilityValue(eq.summary)
                        .accessibilityIdentifier("eqGraph")
                } header: {
                    SectionHeader("Response")
                }
                if !eq.onPath.isEmpty {
                    Section {
                        StripSettingRow(control: StripControl(path: eq.onPath, label: "EQ", kind: .switch, onText: "on"))
                    }
                }
                ForEach(eq.bands, id: \.index) { band in
                    Section {
                        if !band.typePath.isEmpty {
                            StripSettingRow(control: StripControl(path: band.typePath, label: "Type", kind: .choice, onText: ""))
                        }
                        StripSettingRow(control: StripControl(path: band.freqPath, label: "Frequency", kind: .number, onText: ""))
                        StripSettingRow(control: StripControl(path: band.gainPath, label: "Gain", kind: .number, onText: ""))
                        if !band.qPath.isEmpty {
                            StripSettingRow(control: StripControl(path: band.qPath, label: "Width Q", kind: .number, onText: ""))
                        }
                    } header: {
                        SectionHeader("Band \(band.index)")
                    }
                }
            }
            .navigationTitle("\(strip.name) EQ")
            .navigationBarTitleDisplayMode(.inline)
        } else {
            ContentUnavailableView("This strip has no EQ", systemImage: "slider.horizontal.3")
        }
    }
}

/// The combined response and a dot per band, drawn in high contrast.
struct EqGraph: View {
    let eq: EqView
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        Canvas { ctx, size in
            let ink = Color(uiColor: .label)
            let range = 18.0 // dB shown above and below the middle line
            func y(_ db: Double) -> CGFloat {
                size.height * (0.5 - CGFloat(max(-range, min(range, db)) / (2 * range)))
            }
            var grid = Path()
            for db in stride(from: -12.0, through: 12.0, by: 12.0) {
                grid.move(to: CGPoint(x: 0, y: y(db)))
                grid.addLine(to: CGPoint(x: size.width, y: y(db)))
            }
            ctx.stroke(grid, with: .color(ink.opacity(contrast == .increased ? 0.6 : 0.3)), lineWidth: 1)
            var curve = Path()
            let n = eq.curve.count
            for (i, db) in eq.curve.enumerated() {
                let p = CGPoint(x: size.width * CGFloat(i) / CGFloat(max(n - 1, 1)), y: y(db))
                if i == 0 { curve.move(to: p) } else { curve.addLine(to: p) }
            }
            ctx.stroke(curve, with: .color(Color.accentColor), lineWidth: 3)
            for b in eq.bands {
                let p = CGPoint(x: size.width * CGFloat(b.x), y: y(b.gainDb))
                let dot = Path(ellipseIn: CGRect(x: p.x - 7, y: p.y - 7, width: 14, height: 14))
                ctx.fill(dot, with: .color(ink))
                ctx.draw(Text("\(b.index)").font(.caption.bold()), at: CGPoint(x: p.x, y: p.y - 16))
            }
        }
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color(uiColor: .label), lineWidth: 1))
        .accessibilityHidden(true)
    }
}
