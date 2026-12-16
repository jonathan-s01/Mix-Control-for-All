// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

// Containers beyond stack, grid and group. Reading order is always the tree order: pages and
// tabs show one child at a time, and a hidden child is not in the accessibility tree.
//
// Properties (props) they read:
//   flow:   none.
//   scroll: "axis" = "vertical" (default), "horizontal" or "both"; "height" in points for a
//           vertical scroll inside the page (default 360).
//   pager:  none. Each child is a page; its label names it.
//   tabs:   none. Each child is a tab; its label names it.
//   layer:  none. Children are drawn on top of each other, first at the back.

/// Children left to right, wrapping to the next line.
struct FlowNode: View {
    let node: RNode

    var body: some View {
        FlowLayout(spacing: 10) {
            ForEach(node.children) { NodeView(node: $0) }
        }
    }
}

/// Children in a scrolling area.
struct ScrollNode: View {
    let node: RNode

    var body: some View {
        let axis = node.props["axis"]?.string ?? "vertical"
        switch axis {
        case "horizontal":
            ScrollView(.horizontal) {
                HStack(alignment: .top, spacing: 12) { children }
                    .padding(.bottom, 4)
            }
            .accessibilityIdentifier("dscroll \(node.id)")
        case "both":
            ScrollView([.horizontal, .vertical]) {
                VStack(alignment: .leading, spacing: 12) { children }
            }
            .frame(maxHeight: node.props["height"]?.number ?? 360)
            .accessibilityIdentifier("dscroll \(node.id)")
        default:
            ScrollView {
                VStack(alignment: .leading, spacing: 12) { children }
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: node.props["height"]?.number ?? 360)
            .accessibilityIdentifier("dscroll \(node.id)")
        }
    }

    private var children: some View {
        ForEach(node.children) { NodeView(node: $0) }
    }
}

/// The name of a page or tab: its label, or its number.
private func childName(_ n: RNode, _ i: Int) -> String {
    n.label.flatMap { $0.isEmpty ? nil : $0 } ?? "\(i + 1)"
}

/// One page at a time, with Previous and Next buttons that say where you are. VoiceOver's
/// three-finger swipe also turns the page.
struct PagerNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var page = 0

    var body: some View {
        let count = node.children.count
        let current = Swift.min(page, Swift.max(count - 1, 0))
        VStack(alignment: .leading, spacing: 10) {
            if let label = node.label, !label.isEmpty {
                Text(label).dashText(node.text, scale: 1.2).fontWeight(.bold).accessibilityAddTraits(.isHeader)
            }
            if count > 1 {
                HStack(spacing: 10) {
                    DashStepButton(title: "Previous page", node: node, enabled: true) { turn(-1) }
                        .accessibilityIdentifier("dpager previous \(node.id)")
                    Text("Page \(current + 1) of \(count)")
                        .dashText(node.text)
                        .fontWeight(.semibold)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("dpager page \(node.id)")
                    DashStepButton(title: "Next page", node: node, enabled: true) { turn(1) }
                        .accessibilityIdentifier("dpager next \(node.id)")
                }
                HStack(spacing: 8) {
                    ForEach(0..<count, id: \.self) { i in
                        Circle()
                            .fill(i == current ? ctx.theme.accent : ctx.theme.muted.opacity(0.4))
                            .frame(width: 12, height: 12)
                    }
                }
                .accessibilityHidden(true)
            }
            if count > 0 {
                NodeView(node: node.children[current])
                    .id(node.children[current].id)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityScrollAction { edge in
            switch edge {
            case .trailing, .bottom: turn(1)
            default: turn(-1)
            }
        }
    }

    private func turn(_ by: Int) {
        let count = node.children.count
        guard count > 1 else { return }
        let next = Swift.min(Swift.max(page + by, 0), count - 1)
        if next == page {
            model.announcer.say(by > 0 ? "Last page." : "First page.")
            return
        }
        page = next
        model.announcer.say("Page \(next + 1) of \(count), \(childName(node.children[next], next)).")
    }
}

/// A row of tabs over one visible child. The chosen tab says so in words.
struct TabsNode: View {
    @Environment(AppModel.self) private var model
    @EnvironmentObject private var ctx: DashContext
    let node: RNode
    @State private var chosen = 0

    var body: some View {
        let count = node.children.count
        let current = Swift.min(chosen, Swift.max(count - 1, 0))
        let theme = ctx.theme
        VStack(alignment: .leading, spacing: 10) {
            if let label = node.label, !label.isEmpty {
                Text(label).dashText(node.text, scale: 1.2).fontWeight(.bold).accessibilityAddTraits(.isHeader)
            }
            FlowLayout(spacing: 8) {
                ForEach(Array(node.children.enumerated()), id: \.element.id) { i, child in
                    let on = i == current
                    Button {
                        chosen = i
                        model.announcer.say("\(childName(child, i)) tab, chosen.")
                    } label: {
                        Text(childName(child, i))
                            .dashText(node.text)
                            .fontWeight(on ? .heavy : .semibold)
                            .foregroundStyle(on ? theme.surface : theme.text)
                            .padding(.horizontal, 14)
                            .frame(minHeight: node.minTouch)
                            .background(RoundedRectangle(cornerRadius: 8).fill(on ? theme.accent : theme.surfaceAlt))
                            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(theme.outline, lineWidth: 2))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(childName(child, i)), tab \(i + 1) of \(count)")
                    .accessibilityAddTraits(on ? [.isSelected, .isButton] : .isButton)
                    .accessibilityIdentifier("dtab \(child.id)")
                }
            }
            if count > 0 {
                NodeView(node: node.children[current])
                    .id(node.children[current].id)
            }
        }
        .accessibilityElement(children: .contain)
    }
}

/// Children on top of each other, the first at the back. Read in tree order.
struct LayerNode: View {
    let node: RNode

    var body: some View {
        ZStack(alignment: .topLeading) {
            ForEach(node.children) { NodeView(node: $0) }
        }
    }
}
