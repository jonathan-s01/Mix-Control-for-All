// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation
import Observation
import SwiftUI
import UIKit

/// App state: connection, pages, and every action. Views stay thin.
@MainActor
@Observable
final class AppModel {
    enum Phase {
        case disconnected
        case connecting
        case pairing(PendingPairing, prompt: String, url: String)
        case connected
    }

    struct Confirmation {
        let token: String
        let text: String
        let key: String
        let at: Date
    }

    var phase: Phase = .disconnected
    var status = ""
    var error: String?
    var client: SwitchboardClient?
    var devices: [DeviceSummary] = []
    var deviceId: String?
    var pages: [Page] = []
    /// Pages of controls that are not strips, for devices such as Home Assistant.
    var controlPages: [ControlPage] = []
    /// Bumped once per frame while values change. Only code that must hear about any change
    /// (dashboard rules, the kiosk idle timer) reads it, through `onAnyValueChange`. Views read
    /// the value they show through `watch`, so a change redraws only the views that show it.
    var revision = 0
    /// Bumped on rare events that can change anything: a user action finishing, the tree or a
    /// device's health changing. Every `watch` reader depends on it.
    var epoch = 0
    /// One counter per parameter path and per group path, created when a view first watches it.
    @ObservationIgnored private var ticks: [String: Tick] = [:]
    @ObservationIgnored private var pendingPaths = Set<String>()
    /// How the app last connected, for kiosk mode to connect the same way.
    var lastConnection: ConnectionRecipe?
    var confirmation: Confirmation?
    /// Devices that could not be reached when connecting to several without a server.
    var directProblems: [String] = []
    /// The performance lock is on.
    var locked = false
    /// Shared dashboard variables from the server (the "shared" scope), as text. Merge them
    /// over the screen's own variables when resolving a dashboard.
    var sharedVariables: [String: String] = [:]
    /// Bumped when custom panels change.
    var panelsRevision = 0
    /// The last parameter caught by learn mode.
    var learned: (path: String, name: String)?
    var layout: StripLayout = Settings.layout ?? (UIAccessibility.isVoiceOverRunning ? .compact : .expanded)

    let announcer = Announcer()
    /// MIDI control surfaces, used in direct mode only.
    private let surfaces = SurfaceManager()
    private var direct = false
    /// True when talking to the console itself, without a server.
    var isDirect: Bool { direct }
    private var listener: Listener?
    @ObservationIgnored private var revisionPending = false

    // MARK: Connecting

    func connect(address: String) async {
        let address = address.trimmingCharacters(in: .whitespaces)
        guard !address.isEmpty else {
            error = "Enter the server's address, for example 192.168.1.20."
            return
        }
        Settings.lastAddress = address
        lastConnection = ConnectionRecipe(kind: .server, address: address)
        error = nil
        phase = .connecting
        status = "Connecting to \(address)."
        announcer.say(status)
        let url = serverUrl(address: address)
        let options = ConnectOptions(
            address: address,
            clientId: Settings.clientId,
            deviceName: "Switchboard on \(UIDevice.current.model)",
            token: Keychain.token(for: url),
            screenReaderActive: UIAccessibility.isVoiceOverRunning,
            platform: "ipados"
        )
        do {
            switch try await Switchboard.connect(options: options) {
            case let .ready(client, _):
                attach(client)
            case let .needsPairing(pairing, text, url):
                phase = .pairing(pairing, prompt: text, url: url)
                status = text
                announcer.say(text)
            }
        } catch {
            fail(error)
        }
    }

    /// Connects straight to a console with the core built in (spec 4.2, M4), or to the demo
    /// console when `demo` is true. No server is needed.
    func connectDirect(address: String, demo: Bool, mixer: DirectMixer = Settings.directMixer, xairModel: XAirModel = Settings.xairModel) async {
        let address = address.trimmingCharacters(in: .whitespaces)
        if !demo && address.isEmpty {
            error = "Enter the console's address, for example 192.168.1.50."
            return
        }
        // The demo console is always an X32.
        let mixer = demo ? DirectMixer.x32 : mixer
        if !demo { Settings.lastConsoleAddress = address }
        lastConnection = ConnectionRecipe(kind: demo ? .demo : .console, address: address,
                                          mixer: demo ? nil : mixer,
                                          xairModel: mixer == .xair ? xairModel : nil)
        error = nil
        phase = .connecting
        status = demo ? "Starting the demo console." : "Connecting to the \(mixer.title) at \(address)."
        announcer.say(status)
        let options = DirectOptions(
            consoleAddress: address,
            demo: demo,
            deviceName: "Switchboard on \(UIDevice.current.model)",
            screenReaderActive: UIAccessibility.isVoiceOverRunning
        )
        do {
            let t0 = CFAbsoluteTimeGetCurrent()
            let client = try await Switchboard.connectDirectMixer(options: options, mixer: mixer.rawValue, model: mixer == .xair ? xairModel.rawValue : "")
            if Perf.enabled { NSLog("SBTIME connectDirect %.0f ms", (CFAbsoluteTimeGetCurrent() - t0) * 1000) }
            direct = true
            attach(client)
        } catch {
            fail(error)
        }
    }

    /// Connects straight to the devices added under "Devices without a server", of any driver.
    func connectSavedDevices() async {
        let saved = DirectDeviceStore.load()
        guard !saved.isEmpty else {
            error = "Add at least one device first."
            announcer.say(error ?? "", priority: .high)
            return
        }
        lastConnection = ConnectionRecipe(kind: .devices, address: "")
        error = nil
        directProblems = []
        phase = .connecting
        status = saved.count == 1 ? "Connecting to 1 device." : "Connecting to \(saved.count) devices."
        announcer.say(status)
        let options = DirectOptions(
            consoleAddress: "",
            demo: false,
            deviceName: "Switchboard on \(UIDevice.current.model)",
            screenReaderActive: UIAccessibility.isVoiceOverRunning
        )
        let devices = saved.map { $0.core(secret: Keychain.deviceSecret(for: $0.id) ?? "") }
        do {
            let client = try await Switchboard.connectDirectDevices(options: options, devices: devices)
            direct = true
            directProblems = client.directProblems()
            attach(client)
            if !directProblems.isEmpty {
                let n = directProblems.count
                announcer.say("\(n == 1 ? "1 device" : "\(n) devices") did not connect. " + directProblems.joined(separator: " "), priority: .high)
            }
        } catch {
            fail(error)
        }
    }

    func pair(code: String) async {
        guard case let .pairing(pairing, prompt, url) = phase else { return }
        error = nil
        do {
            switch try await pairing.pair(code: code) {
            case let .paired(client, token, role):
                Keychain.save(token, for: url)
                announcer.say("Paired as \(role).")
                attach(client)
            case let .wrongCode(text):
                error = text
                phase = .pairing(pairing, prompt: prompt, url: url)
                announcer.say(text, priority: .high)
            }
        } catch {
            fail(error)
        }
    }

    func cancelPairing() {
        phase = .disconnected
        status = ""
    }

    func disconnect() {
        surfaces.stop()
        direct = false
        directProblems = []
        client = nil
        listener = nil
        pages = []
        controlPages = []
        devices = []
        deviceId = nil
        phase = .disconnected
        status = "Disconnected."
        announcer.say(status)
    }

    private func attach(_ client: SwitchboardClient) {
        Perf.time("attach") { attachNow(client) }
    }

    private func attachNow(_ client: SwitchboardClient) {
        Perf.time("setShortForm") { client.setShortForm(enabled: Settings.shortForm) }
        let l = Listener(model: self)
        Perf.time("setListener") { client.setListener(listener: l) }
        self.listener = l
        self.client = client
        devices = Perf.time("devices") { client.devices() }
        if deviceId == nil || !devices.contains(where: { $0.id == deviceId }) {
            // A mixer first, if there is one: the server lists devices by ID.
            deviceId = (devices.first { !client.pages(device: $0.id).isEmpty } ?? devices.first)?.id
        }
        reloadPages()
        phase = .connected
        Perf.startStress(model: self)
        surfaces.announce = { [weak self] text in
            Task { @MainActor in self?.announcer.say(text, priority: .high) }
        }
        if direct { Perf.time("surfaces.start") { surfaces.start(client: client) } }
        if let d = devices.first(where: { $0.id == deviceId }) {
            status = "Connected. \(d.name), \(d.status)."
        } else {
            status = "Connected. The server has no devices yet."
        }
        Perf.time("announce") { announcer.say(status) }
    }

    func reloadPages() {
        guard let client, let deviceId else {
            pages = []
            controlPages = []
            return
        }
        pages = Perf.time("pages") { client.pages(device: deviceId) }
        controlPages = Perf.time("controlPages") { client.controlPages(device: deviceId) }
        bump()
    }

    func selectDevice(_ id: String) {
        deviceId = id
        reloadPages()
    }

    private func fail(_ e: Error) {
        let text = Self.message(e)
        error = text
        phase = .disconnected
        status = ""
        announcer.say(text, priority: .high)
    }

    nonisolated static func message(_ e: Error) -> String {
        if case let SwitchboardError.Failed(text) = e { return text }
        return e.localizedDescription
    }

    // MARK: Watching values

    /// A counter that changes whenever `key`, a parameter path or a group such as ch/01, or
    /// anything under it, changes.
    private func tick(_ key: String) -> Tick {
        if let t = ticks[key] { return t }
        let t = Tick()
        ticks[key] = t
        return t
    }

    /// Makes the calling view depend on these paths only. Call from a view's body, directly or
    /// through a read function.
    func watch(_ keys: String?...) {
        _ = epoch
        for k in keys {
            if let k, !k.isEmpty { _ = tick(k).n }
        }
    }

    /// Marks a path changed now: its own counter and those of the groups above it.
    func touch(_ path: String) {
        guard !ticks.isEmpty else { return }
        var end = path.endIndex
        while true {
            ticks[String(path[path.startIndex..<end])]?.n += 1
            guard let slash = path[path.startIndex..<end].lastIndex(of: "/") else { break }
            end = slash
        }
    }

    // MARK: Reading

    func state(_ strip: Strip) -> StripState? {
        // The strip's group covers its fader, switch and name; solo may live elsewhere.
        watch(strip.id, strip.fader, strip.toggle, strip.solo, strip.pan, strip.nameParam)
        return peekState(strip)
    }

    private func peekState(_ strip: Strip) -> StripState? {
        Perf.count("stripState")
        guard let client, let deviceId else { return nil }
        return client.stripState(device: deviceId, strip: strip)
    }

    /// The strips that are muted (or have their send off), or soloed. Depends only on those
    /// switches, so moving a fader does not recompute it.
    func strips(_ strips: [Strip], soloed: Bool) -> [Strip] {
        for s in strips { watch(soloed ? s.solo : s.toggle) }
        return strips.filter { s in
            guard let st = peekState(s) else { return false }
            return soloed ? st.soloed : st.attention
        }
    }

    func valueText(_ path: String) -> String {
        watch(path)
        Perf.count("valueText")
        guard let client, let deviceId else { return "" }
        return client.valueText(device: deviceId, path: path) ?? "unknown"
    }

    func name(_ path: String) -> String {
        guard let client, let deviceId else { return path }
        return client.paramName(device: deviceId, path: path) ?? path
    }

    func entryHint(_ path: String) -> String {
        guard let client, let deviceId else { return "" }
        return client.entryHint(device: deviceId, path: path)
    }

    func scenes() -> [SceneEntry] {
        watch("scene")
        guard let client, let deviceId else { return [] }
        return client.scenes(device: deviceId)
    }

    func channelStrip(of strip: String) -> [StripSection] {
        watch(strip)
        guard let client, let deviceId else { return [] }
        return client.channelStrip(device: deviceId, strip: strip)
    }

    func eqView(of strip: String) -> EqView? {
        watch(strip)
        guard let client, let deviceId else { return nil }
        return client.eqView(device: deviceId, strip: strip)
    }

    func hasChannelStrip(_ strip: String) -> Bool {
        guard let client, let deviceId else { return false }
        return !client.channelStrip(device: deviceId, strip: strip).isEmpty
    }

    func sends(of channel: String) -> Page? {
        guard let client, let deviceId else { return nil }
        return client.channelSends(device: deviceId, channel: channel)
    }

    /// Speaks a strip's peak over the last second (spec 7.4). Takes about a second the first time.
    func speakMeter(_ strip: Strip) {
        guard let client, let deviceId else { return }
        Task {
            do {
                announcer.say(try await client.speakMeter(device: deviceId, strip: strip), priority: .high)
            } catch {
                announcer.say(Self.message(error), priority: .high)
            }
        }
    }

    /// Records a change to `path` (or to everything, with nil). Bursts coalesce into one
    /// redraw per frame, and only the views that watch a changed path redraw.
    func bump(_ path: String? = nil) {
        if let path { pendingPaths.insert(path) } else { epochPending = true }
        guard !revisionPending else { return }
        revisionPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            revisionPending = false
            let paths = pendingPaths
            pendingPaths = []
            if epochPending {
                epochPending = false
                epoch += 1
            }
            for p in paths { touch(p) }
            revision += 1
            Perf.count("flush")
        }
    }
    @ObservationIgnored private var epochPending = false

    // MARK: Acting

    /// Steps a level straight away. VoiceOver reads the new value when this returns.
    func adjust(_ path: String?, steps: Int32, coarse: Bool = false) {
        guard let path, let client, let deviceId else { return }
        do {
            // The core says something only when there was no value to step from.
            let said = try client.adjust(device: deviceId, path: path, steps: steps, coarse: coarse)
            if !said.isEmpty { announcer.say(said, priority: .high) }
            touch(path)
            revision += 1
        } catch {
            announcer.say(Self.message(error), priority: .high)
        }
    }

    /// Runs an action that may need confirmation. `key` identifies it so a second
    /// activation within 3 seconds confirms it (spec 12).
    func perform(key: String, speakResult: Bool = true, _ action: @escaping (SwitchboardClient, String) async throws -> ActionResult) {
        guard let client, let deviceId else { return }
        if let c = confirmation, c.key == key, Date().timeIntervalSince(c.at) <= 3 {
            confirmPending()
            return
        }
        Task {
            do {
                handle(try await action(client, deviceId), key: key, speak: speakResult)
            } catch {
                announcer.say(Self.message(error), priority: .high)
            }
        }
    }

    func toggle(_ path: String?) {
        guard let path else { return }
        perform(key: "toggle \(path)") { c, d in try await c.toggle(device: d, path: path) }
    }

    func nudge(_ path: String?, steps: Int32, coarse: Bool) {
        guard let path else { return }
        perform(key: "nudge \(path) \(steps) \(coarse)") { c, d in
            try await c.nudge(device: d, path: path, steps: steps, coarse: coarse)
        }
    }

    func setText(_ path: String, _ text: String) async -> String? {
        guard let client, let deviceId else { return "Not connected." }
        do {
            handle(try await client.setText(device: deviceId, path: path, text: text), key: "set \(path)", speak: true)
            return nil
        } catch {
            return Self.message(error)
        }
    }

    func trigger(_ path: String) {
        perform(key: "trigger \(path)") { c, d in try await c.trigger(device: d, path: path) }
    }

    func confirmPending() {
        guard let c = confirmation, let client else { return }
        confirmation = nil
        Task {
            do {
                handle(try await client.confirm(token: c.token), key: c.key, speak: true)
            } catch {
                announcer.say(Self.message(error), priority: .high)
            }
        }
    }

    private func handle(_ r: ActionResult, key: String, speak: Bool) {
        switch r {
        case let .done(spoken):
            epoch += 1
            revision += 1
            if speak { announcer.say(spoken) }
        case let .needsConfirmation(token, text):
            confirmation = Confirmation(token: token, text: text, key: key, at: Date())
            announcer.say(text, priority: .high)
        }
    }

    // MARK: Events from the core (called on the main actor by Listener)

    func onValue(path: String, spoken: String, fromElsewhere: Bool) {
        bump(path)
        if fromElsewhere && Settings.announceElsewhere {
            // A fader moved on the console sends a value per step. Say only where it settles,
            // so VoiceOver's queue does not fill up and lag behind.
            speechDebounce[path]?.cancel()
            speechDebounce[path] = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(350))
                guard !Task.isCancelled, let self else { return }
                speechDebounce[path] = nil
                announcer.say(spoken, priority: .low)
            }
        }
    }
    @ObservationIgnored private var speechDebounce: [String: Task<Void, Never>] = [:]

    func onTreeChanged() {
        // The tree arrives in several pieces while connecting; rebuild the pages once per burst.
        guard !reloadPending else { return }
        reloadPending = true
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(50))
            self?.reloadPending = false
            self?.reloadPages()
        }
    }
    @ObservationIgnored private var reloadPending = false

    func onHealth(device: String, connected: Bool, text: String) {
        devices = client?.devices() ?? []
        bump()  // anything may have changed
    }

    func onLockState(_ locked: Bool) {
        self.locked = locked
    }

    func onVariables(_ values: [String: String]) {
        // Whole numbers come back from the server as "3.0"; keep them as "3", as controls
        // write them, so a selected channel still matches its strip.
        let tidy = values.mapValues { v in
            if let d = Double(v), d == d.rounded(), abs(d) < 1e15, v.contains(".") { return String(Int(d)) }
            return v
        }
        sharedVariables.merge(tidy) { _, new in new }
        panelsRevision += 1
    }

    func onPanelsChanged() {
        panelsRevision += 1
    }

    func onLearned(path: String, name: String) {
        learned = (path, name)
        if let target = learnTarget, let deviceId {
            learnTarget = nil
            tryEdit { try $0.addControl(panel: target.panel, section: target.section, device: deviceId, path: path) }
        }
    }

    // MARK: Custom panels (M5)

    /// Where a learned parameter goes: a panel and section, while learning.
    var learnTarget: (panel: String, section: String)?
    /// Test mode: actions say what they would do instead (spec 9.2).
    var testMode = false {
        didSet { client?.setTestMode(on: testMode) }
    }

    var customPanels: [CustomPanel] {
        _ = panelsRevision
        return client?.customPanels() ?? []
    }

    func controlValue(_ c: CustomControl) -> String {
        for t in c.targets { watch(t.split(separator: ":", maxSplits: 1).last.map(String.init)) }
        watch(c.strip?.id)
        return client?.controlValue(control: c) ?? ""
    }

    func controlAdjust(_ c: CustomControl, steps: Int32, coarse: Bool = false) {
        guard let client else { return }
        do {
            try client.controlAdjust(control: c, steps: steps, coarse: coarse)
            epoch += 1
            revision += 1
        } catch {
            announcer.say(Self.message(error), priority: .high)
        }
    }

    func controlActivate(_ c: CustomControl) {
        perform(key: "control \(c.id)") { client, _ in try await client.controlActivate(control: c) }
    }

    /// Runs an edit; the server speaks the result.
    func tryEdit(_ f: (SwitchboardClient) throws -> Void) {
        guard let client else { return }
        do {
            try f(client)
        } catch {
            announcer.say(Self.message(error), priority: .high)
        }
    }

    func startLearn(panel: String, section: String) {
        learnTarget = (panel, section)
        tryEdit { try $0.learn(on: true) }
    }

    func stopLearn() {
        learnTarget = nil
        tryEdit { try $0.learn(on: false) }
    }

    func onDisconnected() {
        guard client != nil else { return }
        surfaces.stop()
        direct = false
        client = nil
        listener = nil
        pages = []
        controlPages = []
        phase = .disconnected
        error = "The connection to the server closed."
        announcer.say(error ?? "", priority: .critical, interrupt: true)
    }
}

/// Receives core events on a background thread and hands them to the model.
final class Listener: EventListener, @unchecked Sendable {
    private weak var model: AppModel?

    init(model: AppModel) {
        self.model = model
    }

    func onValue(device: String, path: String, spoken: String, fromElsewhere: Bool) {
        Task { @MainActor [weak model] in model?.onValue(path: path, spoken: spoken, fromElsewhere: fromElsewhere) }
    }

    func onAnnouncement(text: String, priority: AnnouncementPriority, interrupt: Bool) {
        Task { @MainActor [weak model] in model?.announcer.say(text, priority: priority, interrupt: interrupt) }
    }

    func onTreeChanged(device: String) {
        Task { @MainActor [weak model] in model?.onTreeChanged() }
    }

    func onHealth(device: String, connected: Bool, text: String) {
        Task { @MainActor [weak model] in model?.onHealth(device: device, connected: connected, text: text) }
    }

    func onError(text: String) {
        Task { @MainActor [weak model] in model?.announcer.say(text, priority: .high) }
    }

    func onDisconnected() {
        Task { @MainActor [weak model] in model?.onDisconnected() }
    }

    func onPanelsChanged() {
        Task { @MainActor [weak model] in model?.onPanelsChanged() }
    }

    func onLockState(locked: Bool) {
        Task { @MainActor [weak model] in model?.onLockState(locked) }
    }

    func onVariables(values: [String: String]) {
        Task { @MainActor [weak model] in model?.onVariables(values) }
    }

    func onLearned(device: String, path: String, name: String) {
        Task { @MainActor [weak model] in model?.onLearned(path: path, name: name) }
    }
}

/// A change counter for one path or group, so a view depends on just what it shows.
@MainActor
@Observable
final class Tick {
    var n = 0
}

/// Runs `action` after any value changes, without making the view that uses it redraw.
private struct AnyValueChange: ViewModifier {
    @Environment(AppModel.self) private var model
    let action: () -> Void

    func body(content: Content) -> some View {
        content.onChange(of: model.revision) { _, _ in action() }
    }
}

extension View {
    func onAnyValueChange(_ action: @escaping () -> Void) -> some View {
        modifier(AnyValueChange(action: action))
    }
}
