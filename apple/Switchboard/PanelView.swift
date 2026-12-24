// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Where the sidebar leads.
enum Destination: Hashable {
    case page(String)
    case controls(String)
    case custom(String)
    case dashboard(String)
    case compactList
    case managePanels
    case mappings
    case scenes
    case snapshots
    case wizard
    case settings
}

/// The connected screen: pages in a sidebar, the chosen page beside it.
struct PanelView: View {
    @Environment(AppModel.self) private var model
    @State private var selection: Destination?
    @State private var lockSheet = false
    @State private var importing = false
    @State private var addingLayout = false
    @State private var pasting = false
    @State private var pastedText: String?
    @State private var importProblem: ImportNotice?
    private var store: DashboardStore { DashboardStore.shared }

    private var firstPage: Destination? {
        model.pages.first.map { .page($0.id) } ?? model.controlPages.first.map { .controls($0.id) }
    }

    /// Puts the connected device's parameter list on the clipboard, for pasting to an AI
    /// together with the layout guide.
    private func copyParameterList() {
        guard let client = model.client, let device = model.deviceId else {
            model.announcer.say("Not connected to a device.", priority: .high)
            return
        }
        do {
            UIPasteboard.general.string = try client.parameterList(device: device)
            model.announcer.say("Parameter list copied for \(device). Paste it to the AI along with the layout guide.", priority: .high)
        } catch {
            model.announcer.say(AppModel.message(error), priority: .high)
        }
    }

    /// The report for a layout, with paths checked against the connected device when there is
    /// one. Warnings never reject a layout.
    private func report(_ json: String) -> String {
        if let client = model.client, let device = model.deviceId {
            return client.layoutReportForDevice(json: json, device: device)
        }
        return layoutReport(json: json)
    }

    /// Runs an import. On success the new layout opens. If the check had warnings, the report
    /// is shown too. On failure the problems are spoken and shown in a sheet with a button that
    /// copies them for pasting back to an AI.
    private func importLayout(_ work: (@escaping (String) -> String) throws -> (key: String, warnings: [String], report: String?)) {
        do {
            let (key, warnings, full) = try work { report($0) }
            let name = store.entry(key)?.name ?? "the layout"
            selection = .dashboard(key)
            if let full {
                let n = DashboardStore.warningCount(in: full)
                model.announcer.say("Imported \(name). \(n) \(n == 1 ? "warning" : "warnings"). The details are on screen.", priority: .high)
                importProblem = ImportNotice(report: full, imported: true)
            } else {
                model.announcer.say((["Imported \(name)."] + warnings).joined(separator: " "), priority: .high)
            }
        } catch let failure as LayoutImportFailure {
            importProblem = ImportNotice(report: failure.report, imported: false)
            model.announcer.say("The layout was not imported. The problems are on screen.", priority: .high)
        } catch {
            model.announcer.say(AppModel.message(error), priority: .high)
        }
    }

    var body: some View {
        NavigationSplitView {
            List(selection: $selection) {
                // Headings are ordinary rows, and every row has an opaque background: over the
                // translucent sidebar, the contrast audit fails whatever colour the text is.
                Section {
                    SidebarHeading("Layouts").sidebarRow(selected: false)
                    ForEach(store.all) { e in
                        NavigationLink(value: Destination.dashboard(e.key)) {
                            Text(e.isBuiltin ? e.name : "\(e.name), yours")
                        }
                        .sidebarRow(selected: selection == .dashboard(e.key))
                        .accessibilityIdentifier(e.isBuiltin ? "layout \(e.stem)" : "userlayout \(e.stem)")
                        .accessibilityHint(e.about)
                    }
                    NavigationLink(value: Destination.compactList) {
                        Text("Compact list")
                    }
                    .sidebarRow(selected: selection == .compactList)
                    .accessibilityIdentifier("layout compact-list")
                    Button {
                        addingLayout = true
                    } label: {
                        Text("Add a layout").foregroundStyle(Color(uiColor: .label))
                    }
                    .sidebarRow(selected: false)
                    .accessibilityHint("Adds a layout from a file or from the clipboard, for example one written by an AI. It is checked before it is added. Also copies the device parameter list for an AI.")
                    .accessibilityIdentifier("importLayout")
                }
                Section {
                    SidebarHeading("Custom panels").sidebarRow(selected: false)
                    ForEach(model.customPanels) { p in
                        NavigationLink(value: Destination.custom(p.id)) {
                            Text(p.name)
                        }
                        .sidebarRow(selected: selection == .custom(p.id))
                    }
                    NavigationLink(value: Destination.managePanels) {
                        Label("Manage panels", systemImage: "square.and.pencil")
                    }
                    .sidebarRow(selected: selection == .managePanels)
                }
                Section {
                    Button {
                        lockSheet = true
                    } label: {
                        Label(model.locked ? "Locked. Unlock" : "Lock controls", systemImage: model.locked ? "lock.fill" : "lock.open")
                    }
                    .sidebarRow(selected: false)
                    NavigationLink(value: Destination.scenes) {
                        Text("Scenes")
                    }
                    .sidebarRow(selected: selection == .scenes)
                    NavigationLink(value: Destination.settings) {
                        Text("Settings")
                    }
                    .sidebarRow(selected: selection == .settings)
                }
                Section {
                    SidebarHeading("Pages").sidebarRow(selected: false)
                    ForEach(model.pages, id: \.id) { page in
                        NavigationLink(value: Destination.page(page.id)) {
                            Text(page.title)
                        }
                        .sidebarRow(selected: selection == .page(page.id))
                    }
                    ForEach(model.controlPages, id: \.id) { page in
                        NavigationLink(value: Destination.controls(page.id)) {
                            Text(page.title)
                        }
                        .sidebarRow(selected: selection == .controls(page.id))
                    }
                }
                if !model.isDirect {
                    // Both need a server: it keeps the snapshots and asks the setup questions.
                    Section {
                        NavigationLink(value: Destination.snapshots) {
                            Text("Snapshots")
                        }
                        .sidebarRow(selected: selection == .snapshots)
                        NavigationLink(value: Destination.wizard) {
                            Text("Set up a control surface")
                        }
                        .sidebarRow(selected: selection == .wizard)
                    }
                }
                if !model.directProblems.isEmpty {
                    Section {
                        SidebarHeading("Devices that did not connect").sidebarRow(selected: false)
                        ForEach(Array(model.directProblems.enumerated()), id: \.offset) { _, problem in
                            Text(problem)
                                .sidebarRow(selected: false)
                                .accessibilityIdentifier("directProblem")
                        }
                    }
                }
                Section {
                    SidebarHeading("Server").sidebarRow(selected: false)
                    // With several devices each row chooses one. Plain wrapping text: a system
                    // picker or menu label here ignored Dynamic Type.
                    ForEach(model.devices, id: \.id) { d in
                        if model.devices.count > 1 {
                            let current = d.id == model.deviceId
                            Button {
                                model.selectDevice(d.id)
                            } label: {
                                Text("\(d.name), \(d.status)")
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .buttonStyle(.plain)
                            .sidebarRow(selected: current)
                            .accessibilityAddTraits(current ? .isSelected : [])
                            .accessibilityHint("Shows this device's controls.")
                            .accessibilityIdentifier("device \(d.id)")
                        } else {
                            Text("\(d.name), \(d.status)")
                                .accessibilityIdentifier("deviceStatus")
                                .sidebarRow(selected: false)
                        }
                    }
                    Button {
                        selection = .mappings
                    } label: {
                        Text("Surface mappings").foregroundStyle(Color(uiColor: .label))
                    }
                    .sidebarRow(selected: selection == .mappings)
                    .accessibilityHint("Edit surface mapping files.")
                    .accessibilityIdentifier("mappings")
                    Button("Disconnect", role: .destructive) { model.disconnect() }
                        .sidebarRow(selected: false)
                }
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: .systemGroupedBackground))
            .navigationTitle("Switchboard")
            .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
                switch result {
                case let .success(url):
                    importLayout { try store.importFile(url, report: $0) }
                case let .failure(error):
                    model.announcer.say("The file could not be opened. \(error.localizedDescription)", priority: .high)
                }
            }
            .confirmationDialog("Add a layout", isPresented: $addingLayout, titleVisibility: .visible) {
                Button("From a file") { importing = true }
                Button("From the clipboard") { pasting = true }
                Button("Copy parameter list for an AI") { copyParameterList() }
                Button("Cancel", role: .cancel) {}
            }
            .sheet(isPresented: $pasting, onDismiss: {
                // Import once this sheet has closed, so the problems sheet is not dropped.
                if let text = pastedText {
                    pastedText = nil
                    importLayout { try store.importText(text, report: $0) }
                }
            }) {
                PasteLayoutSheet { pastedText = $0 }
            }
            .sheet(item: $importProblem) { problem in
                ImportProblemSheet(report: problem.report, imported: problem.imported, noun: problem.noun)
            }
        } detail: {
            NavigationStack {
                switch selection {
                case let .page(id):
                    if let page = model.pages.first(where: { $0.id == id }) {
                        PageView(page: page)
                    } else {
                        ContentUnavailableView("This page is no longer available", systemImage: "questionmark")
                    }
                case let .controls(id):
                    if let page = model.controlPages.first(where: { $0.id == id }) {
                        ControlPageView(page: page)
                    } else {
                        ContentUnavailableView("This page is no longer available", systemImage: "questionmark")
                    }
                case let .custom(id):
                    CustomPanelView(panelId: id)
                case let .dashboard(id):
                    DashboardView(key: id, onOpen: { selection = .dashboard($0) }, onDeleted: { selection = nil })
                        .id(id)
                case .compactList:
                    if let page = model.pages.first {
                        PageView(page: page)
                    } else {
                        ContentUnavailableView("No channels yet", systemImage: "questionmark")
                    }
                case .managePanels:
                    PanelManagerView()
                case .mappings:
                    MappingsView()
                case .scenes:
                    ScenesView()
                case .snapshots:
                    SnapshotsView()
                case .wizard:
                    WizardView()
                case .settings:
                    SettingsView()
                case nil:
                    ContentUnavailableView(
                        "Choose a page",
                        systemImage: "slider.vertical.3",
                        description: Text(model.pages.isEmpty && model.controlPages.isEmpty ? "The server has no pages for this device yet." : "Pick Inputs, Buses or another page from the list.")
                    )
                }
            }
        }
        .onAppear {
            if selection == nil { selection = firstPage }
            UIApplication.shared.isIdleTimerDisabled = Settings.keepAwake
        }
        .onDisappear { UIApplication.shared.isIdleTimerDisabled = false }
        .sheet(isPresented: $lockSheet) { LockSheet() }
        .onChange(of: model.deviceId) { _, _ in
            // The old device's page means nothing on the new one.
            switch selection {
            case .page, .controls, nil: selection = firstPage
            default: break
            }
        }
        .onChange(of: model.locked) { _, locked in
            model.announcer.say(locked ? "The controls are locked." : "The controls are unlocked.", priority: .high)
        }
    }
}

/// A page of strips, with rotors for channels and muted channels (spec 13.4).
struct PageView: View {
    @Environment(AppModel.self) private var model
    let page: Page
    @Namespace private var rotor

    var body: some View {
        let _ = Perf.count("pageBody")
        List {
            ForEach(page.strips, id: \.id) { strip in
                StripRow(strip: strip)
                    .accessibilityRotorEntry(id: strip.id, in: rotor)
            }
        }
        .navigationTitle(page.title)
        .accessibilityRotor("Channels") {
            ForEach(page.strips, id: \.id) { strip in
                AccessibilityRotorEntry(Text(strip.name), id: strip.id, in: rotor)
            }
        }
        .accessibilityRotor("Muted channels") {
            ForEach(model.strips(page.strips, soloed: false), id: \.id) { strip in
                AccessibilityRotorEntry(Text(strip.name), id: strip.id, in: rotor)
            }
        }
        .accessibilityRotor("Soloed channels") {
            ForEach(model.strips(page.strips, soloed: true), id: \.id) { strip in
                AccessibilityRotorEntry(Text(strip.name), id: strip.id, in: rotor)
            }
        }
    }
}

/// Chooses the strip layout from settings.
struct StripRow: View {
    @Environment(AppModel.self) private var model
    let strip: Strip

    var body: some View {
        switch model.layout {
        case .compact: CompactStripRow(strip: strip)
        case .expanded: ExpandedStripRow(strip: strip)
        }
    }
}

/// Words for the strip's switch: mute or send on.
extension Strip {
    var toggleName: String {
        switch switchKind {
        case .mute: "mute"
        case .sendOn: "send on"
        }
    }
}

/// The whole strip as one element (spec 8.2, compact).
struct CompactStripRow: View {
    @Environment(AppModel.self) private var model
    let strip: Strip
    @State private var entry: EntryTarget?
    @State private var details = false
    @State private var sends: Page?
    @State private var channelStrip = false

    var body: some View {
        let _ = Perf.count("compactBody")
        let s = model.state(strip)
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(strip.name).font(.headline)
                Text(strip.numberLabel).font(.subheadline)
            }
            Spacer(minLength: 8)
            LevelBar(position: s?.levelPosition)
                .frame(width: 120, height: 10)
            Text(s?.value ?? "unknown")
                .font(.body.monospacedDigit())
                .multilineTextAlignment(.trailing)
            if s?.attention == true {
                Image(systemName: strip.switchKind == .mute ? "speaker.slash.fill" : "speaker.slash")
                    .foregroundStyle(.red)
            }
            if s?.soloed == true {
                Text("S").font(.headline).foregroundStyle(.yellow)
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .onTapGesture { details = true }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(s?.label ?? strip.name)
        .accessibilityValue(s?.value ?? "unknown")
        .accessibilityIdentifier("strip \(strip.id)")
        .accessibilityAddTraits(.isButton)
        .accessibilityHint("Swipe up or down to adjust. Double tap for details.")
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: model.adjust(strip.fader, steps: 1)
            case .decrement: model.adjust(strip.fader, steps: -1)
            @unknown default: break
            }
        }
        .accessibilityAction { details = true }
        .modifier(StripActions(strip: strip, entry: $entry, details: $details, sends: $sends, channelStrip: $channelStrip))
        .sheet(item: $entry) { EntrySheet(target: $0) }
        .sheet(isPresented: $details) { StripDetails(strip: strip) }
        .sheet(isPresented: $channelStrip) {
            NavigationStack {
                ChannelStripView(strip: strip)
            }
            .doneHeader { channelStrip = false }
        }
        .sheet(item: $sends) { page in
            NavigationStack {
                PageView(page: page)
            }
            .doneHeader { sends = nil }
        }
    }
}

/// The custom actions for a strip (spec 8.1 and 8.2). They also work from Full Keyboard Access.
struct StripActions: ViewModifier {
    @Environment(AppModel.self) private var model
    let strip: Strip
    @Binding var entry: EntryTarget?
    @Binding var details: Bool
    @Binding var sends: Page?
    @Binding var channelStrip: Bool

    func body(content: Content) -> some View {
        content
            .accessibilityAction(named: "Toggle \(strip.toggleName)") { model.toggle(strip.toggle) }
            .accessibilityAction(named: "Toggle solo") { model.toggle(strip.solo) }
            .accessibilityAction(named: "Set exact level") {
                if let f = strip.fader { entry = EntryTarget(path: f) }
            }
            .accessibilityAction(named: "Coarse step up") { model.adjust(strip.fader, steps: 1, coarse: true) }
            .accessibilityAction(named: "Coarse step down") { model.adjust(strip.fader, steps: -1, coarse: true) }
            .accessibilityAction(named: "Pan left") { model.nudge(strip.pan, steps: -1, coarse: true) }
            .accessibilityAction(named: "Pan right") { model.nudge(strip.pan, steps: 1, coarse: true) }
            .accessibilityAction(named: "Speak pan") {
                model.announcer.say(model.state(strip)?.pan.map { "Pan \($0)." } ?? "This strip has no pan.")
            }
            .accessibilityAction(named: "Speak meter") { model.speakMeter(strip) }
            .accessibilityAction(named: "Open sends") {
                if let p = model.sends(of: strip.id) {
                    sends = p
                } else {
                    model.announcer.say("This strip has no sends.")
                }
            }
            .accessibilityAction(named: "Open details") { details = true }
            .accessibilityAction(named: "Open channel strip") {
                if model.hasChannelStrip(strip.id) {
                    channelStrip = true
                } else {
                    model.announcer.say("This strip has no channel strip settings.")
                }
            }
            .accessibilityAction(named: "Reset to 0 dB") {
                if let f = strip.fader { Task { _ = await model.setText(f, "0") } }
            }
    }
}

/// Each part of the strip as its own control (spec 8.2, expanded).
struct ExpandedStripRow: View {
    @Environment(AppModel.self) private var model
    let strip: Strip
    /// Show the link to the channel strip settings. Off inside the details screen, which has its own.
    var showStripLink = true
    @State private var entry: EntryTarget?
    @State private var channelStrip = false

    var body: some View {
        let s = model.state(strip)
        VStack(alignment: .leading, spacing: 8) {
            Text("\(strip.name), \(strip.numberLabel)")
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            SideBySideOrStacked {
                if let fader = strip.fader {
                    FaderControl(path: fader, name: "Level", position: s?.levelPosition, entry: $entry, testId: strip.id)
                }
                if let t = strip.toggle {
                    if strip.switchKind == .mute {
                        ToggleButton(path: t, title: "Mute", on: s?.attention == true, onText: "muted", offText: "unmuted")
                    } else {
                        ToggleButton(path: t, title: "Send", on: s?.attention == false, onText: "on", offText: "off")
                    }
                }
                if let solo = strip.solo {
                    ToggleButton(path: solo, title: "Solo", on: s?.soloed == true, onText: "soloed", offText: "not soloed")
                }
            }
            SideBySideOrStacked {
                if let pan = strip.pan {
                    KnobControl(path: pan, name: "Pan", down: "Pan left", up: "Pan right")
                }
                if strip.meter != nil {
                    Button {
                        model.speakMeter(strip)
                    } label: {
                        Label("Meter", systemImage: "waveform")
                            .frame(minHeight: 44)
                    }
                    .buttonStyle(.bordered)
                    .accessibilityLabel("Speak meter")
                    .accessibilityHint("Speaks the peak level over the last second.")
                }
            }
            if showStripLink, model.hasChannelStrip(strip.id) {
                // A bordered button like Meter, not a list link: the link's grey chevron
                // failed the contrast audit.
                Button {
                    channelStrip = true
                } label: {
                    Label("Channel strip", systemImage: "slider.vertical.3")
                        .frame(minHeight: 44)
                }
                .buttonStyle(.bordered)
                .accessibilityLabel("\(strip.name) channel strip settings")
                .accessibilityIdentifier("channelStripButton \(strip.id)")
                .sheet(isPresented: $channelStrip) {
                    NavigationStack {
                        ChannelStripView(strip: strip)
                    }
                    .doneHeader { channelStrip = false }
                }
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(s?.label ?? strip.name)
        .accessibilityIdentifier("strip \(strip.id)")
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }
}

/// Puts controls in a row, or one under another when the text is too large for a row.
struct SideBySideOrStacked<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12, content: content)
            VStack(alignment: .leading, spacing: 12, content: content)
        }
    }
}

/// A fader as its own adjustable element, with on-screen buttons for touch.
struct FaderControl: View {
    @Environment(AppModel.self) private var model
    let path: String
    let name: String
    let position: Double?
    @Binding var entry: EntryTarget?
    var testId = ""

    var body: some View {
        HStack(spacing: 6) {
            StepButton(systemImage: "minus", label: "\(name) down") { model.adjust(path, steps: -1) }
                .accessibilityIdentifier("down \(testId)")
            VStack(spacing: 2) {
                LevelBar(position: position).frame(minWidth: 80, maxWidth: 200).frame(height: 10)
                Text(model.valueText(path))
                    .font(.body.monospacedDigit().weight(.semibold))
                    .foregroundStyle(Color(uiColor: .label))
            }
            .contentShape(Rectangle())
            .onTapGesture { entry = EntryTarget(path: path) }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(name)
            .accessibilityValue(model.valueText(path))
            .accessibilityAdjustableAction { d in
                model.adjust(path, steps: d == .increment ? 1 : -1)
            }
            .accessibilityAction(named: "Coarse step up") { model.adjust(path, steps: 1, coarse: true) }
            .accessibilityAction(named: "Coarse step down") { model.adjust(path, steps: -1, coarse: true) }
            .accessibilityAction(named: "Set exact value") { entry = EntryTarget(path: path) }
            .accessibilityAction(named: "Reset to 0 dB") { Task { _ = await model.setText(path, "0") } }
            .accessibilityIdentifier("level \(testId)")
            StepButton(systemImage: "plus", label: "\(name) up") { model.adjust(path, steps: 1) }
                .accessibilityIdentifier("up \(testId)")
        }
    }
}

/// A knob such as pan: adjustable, with step buttons for touch.
struct KnobControl: View {
    @Environment(AppModel.self) private var model
    let path: String
    let name: String
    let down: String
    let up: String
    @State private var entry: EntryTarget?

    var body: some View {
        // Arrows either side of the label when they fit; the label above the arrows when the
        // sheet is narrow or the text is large, so the name never wraps a letter at a time.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 6) {
                stepDown
                readout
                stepUp
            }
            VStack(alignment: .leading, spacing: 6) {
                readout
                HStack(spacing: 6) {
                    stepDown
                    stepUp
                }
            }
        }
        .sheet(item: $entry) { EntrySheet(target: $0) }
    }

    private var stepDown: some View {
        StepButton(systemImage: "chevron.left", label: down) { model.nudge(path, steps: -1, coarse: false) }
    }

    private var stepUp: some View {
        StepButton(systemImage: "chevron.right", label: up) { model.nudge(path, steps: 1, coarse: false) }
    }

    private var readout: some View {
        HStack(spacing: 6) {
            Text(name)
                .fixedSize(horizontal: true, vertical: false)
            Text(model.valueText(path))
                .font(.body.monospacedDigit().weight(.semibold))
                .foregroundStyle(Color(uiColor: .label))
                .frame(minWidth: 80)
        }
        .contentShape(Rectangle())
        .onTapGesture { entry = EntryTarget(path: path) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name)
        .accessibilityValue(model.valueText(path))
        .accessibilityAdjustableAction { d in
            model.nudge(path, steps: d == .increment ? 1 : -1, coarse: false)
        }
        .accessibilityAction(named: "Set exact value") { entry = EntryTarget(path: path) }
    }
}

/// A step button for touch and keyboard. VoiceOver users can also swipe up or down on the
/// control beside it, which the compact layout relies on instead.
struct StepButton: View {
    let systemImage: String
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .frame(minWidth: 44, minHeight: 44)
        }
        .buttonStyle(.bordered)
        .accessibilityLabel(label)
    }
}

/// A switch shown as a button with a selected state (spec 8.1).
struct ToggleButton: View {
    @Environment(AppModel.self) private var model
    let path: String
    let title: String
    let on: Bool
    /// Spoken state words, for example "muted" and "unmuted" (spec 5.4).
    let onText: String
    let offText: String

    var body: some View {
        Button {
            model.toggle(path)
        } label: {
            Text(title)
                .font(.body.weight(.semibold))
                .frame(minWidth: 44, minHeight: 44)
                .padding(.horizontal, 10)
                .foregroundStyle(on ? Palette.onText(solo: title == "Solo") : Color(uiColor: .label))
                .background(
                    RoundedRectangle(cornerRadius: 8)
                        .fill(on ? Palette.onFill(solo: title == "Solo") : Color(uiColor: .tertiarySystemFill))
                )
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color(uiColor: .label), lineWidth: on ? 0 : 1))
        }
        .buttonStyle(.plain)
        .accessibilityValue(on ? onText : offText)
    }
}

/// Draws a fader position. Decorative: the value is spoken elsewhere.
struct LevelBar: View {
    let position: Double?
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(Color.secondary.opacity(contrast == .increased ? 0.45 : 0.25))
                    .overlay(Capsule().stroke(Color(uiColor: .label), lineWidth: contrast == .increased ? 1 : 0))
                Capsule()
                    .fill(Color.accentColor)
                    .frame(width: g.size.width * min(max(position ?? 0, 0), 1))
            }
        }
        .accessibilityHidden(true)
    }
}

/// One strip with every control on its own, opened from a compact strip.
struct StripDetails: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let strip: Strip

    var body: some View {
        NavigationStack {
            List {
                ExpandedStripRow(strip: strip, showStripLink: false)
                if model.hasChannelStrip(strip.id) {
                    NavigationLink("Channel strip: preamp, gate, compressor, EQ") { ChannelStripView(strip: strip) }
                        .accessibilityIdentifier("openChannelStrip")
                }
                if let p = strip.nameParam {
                    ValueRow("Name", value: model.valueText(p))
                }
                if let p = model.sends(of: strip.id) {
                    NavigationLink("Sends") { PageView(page: p) }
                }
            }
            .navigationTitle("\(strip.name), \(strip.numberLabel)")
        }
        .doneHeader { dismiss() }
    }
}

/// A heading row in the sidebar, announced as a heading.
struct SidebarHeading: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.headline)
            .foregroundStyle(Color(uiColor: .label))
            .accessibilityAddTraits(.isHeader)
            .selectionDisabled()
    }
}

extension View {
    /// An opaque sidebar row: label colour on the system background, or white on the accent
    /// when selected.
    func sidebarRow(selected: Bool) -> some View {
        self
            .font(.body)
            // Let rows grow with the text; the audit flagged a sidebar label as clipped.
            .lineLimit(nil)
            .fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(selected ? Color.white : Color(uiColor: .label))
            .listRowBackground(selected ? Palette.selection : Color(uiColor: .secondarySystemGroupedBackground))
    }
}

/// A title and a value in full label colour. LabeledContent draws the value in grey, which
/// fails the contrast audit.
struct ValueRow: View {
    let title: String
    let value: String
    init(_ title: String, value: String) {
        self.title = title
        self.value = value
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title)
            Spacer(minLength: 12)
            Text(value).multilineTextAlignment(.trailing)
        }
        .foregroundStyle(Color(uiColor: .label))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(value)
    }
}

/// Shows why a layout was not imported, as plain text, with a button that copies it.
struct ImportProblemSheet: View {
    let report: String
    var imported = false
    /// What was pasted: "layout", "mapping" or "profile".
    var noun = "layout"
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var model

    var body: some View {
        List {
            Section {
                Button {
                    dismiss()
                } label: {
                    Text("Done")
                        .foregroundStyle(Color(uiColor: .label))
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                }
                .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                .accessibilityIdentifier("importProblemDone")
            }
            Section {
                Text(imported ? "\(noun.capitalized) imported with warnings" : "\(noun.capitalized) not imported")
                    .font(.headline)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityAddTraits(.isHeader)
                    .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                Text(report)
                    .foregroundStyle(Color(uiColor: .label))
                    .textSelection(.enabled)
                    .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                    .accessibilityIdentifier("importProblemText")
                Button {
                    UIPasteboard.general.string = (imported ? "Switchboard imported the \(noun) with warnings.\n" : "Switchboard did not accept the \(noun).\n") + report
                    model.announcer.say(imported ? "Warnings copied. Paste them to the AI and ask for a corrected file." : "Errors copied. Paste them to the AI and ask for a corrected file.", priority: .high)
                } label: {
                    Text(imported ? "Copy warnings" : "Copy errors").foregroundStyle(Color(uiColor: .label))
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                }
                .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                .accessibilityHint("Copies the problems so you can paste them to the AI that wrote the layout.")
                .accessibilityIdentifier("copyImportErrors")
            }
        }
    }
}


/// Takes a layout from the clipboard through the system Paste button, which iOS allows without
/// the Allow Paste prompt that reading the clipboard from code raises, and which can be refused.
struct PasteLayoutSheet: View {
    /// What is being pasted: "layout", "mapping" or "profile".
    var noun = "layout"
    let onText: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        List {
            Section {
                Button {
                    dismiss()
                } label: {
                    Text("Done")
                        .foregroundStyle(Color(uiColor: .label))
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                }
                .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                .accessibilityIdentifier("pasteLayoutDone")
            }
            Section {
                Text("Paste a \(noun)")
                    .font(.headline)
                    .foregroundStyle(Color(uiColor: .label))
                    .accessibilityAddTraits(.isHeader)
                    .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                Text("Copy the layout first, then choose Paste. It is checked before it is added.")
                    .foregroundStyle(Color(uiColor: .label))
                    .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                PasteButton(payloadType: String.self) { strings in
                    guard let text = strings.first, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
                    onText(text)
                    dismiss()
                }
                .controlSize(.extraLarge)
                .frame(maxWidth: .infinity, minHeight: 44)
                .listRowBackground(Color(uiColor: .secondarySystemGroupedBackground))
                .accessibilityIdentifier("pasteFromClipboard")
            }
        }
    }
}
