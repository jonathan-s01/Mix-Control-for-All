// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

/// A device added for the app's own mode. Everything but the secret is kept in app storage as
/// JSON. The secret (a password or token) is kept only in the keychain, under the device's ID.
struct SavedDevice: Codable, Identifiable, Equatable {
    var id: String
    var name: String
    var driver: String
    var address: String
    var model: String = ""
    /// For the generic drivers: empty, or "builtin:" and a built-in profile's name.
    var profile: String = ""
    /// The device's own controls, for the generic drivers.
    var controls: [SavedControl] = []
    /// Settings for the whole device, for the generic drivers.
    var options = SavedOptions()

    init(id: String, name: String, driver: String, address: String, model: String = "", profile: String = "", controls: [SavedControl] = [], options: SavedOptions = SavedOptions()) {
        self.id = id; self.name = name; self.driver = driver; self.address = address
        self.model = model; self.profile = profile; self.controls = controls; self.options = options
    }

    enum CodingKeys: String, CodingKey { case id, name, driver, address, model, profile, controls, options }

    // Lists saved before controls existed have no controls key.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        driver = try c.decode(String.self, forKey: .driver)
        address = try c.decode(String.self, forKey: .address)
        model = try c.decodeIfPresent(String.self, forKey: .model) ?? ""
        profile = try c.decodeIfPresent(String.self, forKey: .profile) ?? ""
        controls = try c.decodeIfPresent([SavedControl].self, forKey: .controls) ?? []
        options = try c.decodeIfPresent(SavedOptions.self, forKey: .options) ?? SavedOptions()
    }

    /// The record the Rust core takes.
    func core(secret: String) -> DirectDevice {
        var json = ""
        if DirectDriverInfo.usesProfile(driver), case let .success(text) = DirectControls.jsonText(controls) { json = text }
        var opts = ""
        if DirectDriverInfo.usesProfile(driver),
           case let .success(text) = options.jsonText(driver: driver, certPath: DirectCerts.path(id), hasSecret: !secret.isEmpty) {
            opts = text
        }
        return DirectDevice(id: id, name: name, driver: driver, address: address, model: model,
                            profile: profile, optionsJson: opts, controlsJson: json, secret: secret)
    }

    var spoken: String {
        let d = DirectDriverInfo.title(driver)
        return address.isEmpty ? "\(name), \(d)" : "\(name), \(d), \(address)"
    }
}

enum DirectDeviceStore {
    private static let key = "directDevices"
    /// The list as it was when part of it could not be read, so nothing is lost for good.
    private static let unreadableKey = "directDevices.unreadable"

    /// One entry that may be unreadable, so a bad one does not hide the others.
    private struct Lossy: Decodable {
        let device: SavedDevice?
        init(from decoder: Decoder) throws { device = try? SavedDevice(from: decoder) }
    }

    /// "-resetDirectDevices" on the launch line starts a test run with no saved devices.
    private static var resetDone = false

    static func load() -> [SavedDevice] {
        if !resetDone {
            resetDone = true
            if ProcessInfo.processInfo.arguments.contains("-resetDirectDevices") {
                for d in (UserDefaults.standard.data(forKey: key).flatMap { try? JSONDecoder().decode([SavedDevice].self, from: $0) } ?? []) {
                    Keychain.removeDeviceSecret(for: d.id)
                }
                UserDefaults.standard.removeObject(forKey: key)
            }
        }
        guard let data = UserDefaults.standard.data(forKey: key) else { return [] }
        let entries = try? JSONDecoder().decode([Lossy].self, from: data)
        let devices = (entries ?? []).compactMap(\.device)
        if entries == nil || devices.count != entries?.count {
            UserDefaults.standard.set(data, forKey: unreadableKey)
        }
        return devices
    }

    static func save(_ devices: [SavedDevice]) {
        UserDefaults.standard.set(try? JSONEncoder().encode(devices), forKey: key)
    }

    /// A short ID the core accepts (lowercase letters, digits, hyphens) that no other device uses.
    static func slug(_ name: String) -> String {
        var base = String(name.lowercased().map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "-" })
        while base.contains("--") { base = base.replacingOccurrences(of: "--", with: "-") }
        base = base.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
        return base.isEmpty ? "control" : base
    }

    static func newId(for name: String, among devices: [SavedDevice]) -> String {
        var base = slug(name)
        if base == "control" { base = "device" }
        var id = base
        var n = 2
        while devices.contains(where: { $0.id == id }) {
            id = "\(base)-\(n)"
            n += 1
        }
        return id
    }
}

/// Plain-language names for the core's driver and profile names.
enum DirectDriverInfo {
    static func title(_ driver: String) -> String {
        switch driver {
        case "x32": "Behringer or Midas X32 and M32"
        case "xair": "Behringer X Air or Midas MR"
        case "wing": "Behringer WING"
        case "sq": "Allen and Heath SQ"
        case "dlive": "Allen and Heath dLive"
        case "soundcraft": "Soundcraft Ui"
        case "aes70": "AES70 device"
        case "osc": "Open Sound Control"
        case "udp": "Raw UDP"
        case "tcp": "Raw TCP"
        case "http": "HTTP"
        case "mqtt": "MQTT"
        case "websocket": "WebSocket"
        case "artnet": "Art-Net lighting"
        case "sacn": "sACN lighting"
        case "home_assistant": "Home Assistant"
        case "companion": "Bitfocus Companion"
        default: driver
        }
    }

    /// Drivers that take a device profile.
    static func usesProfile(_ driver: String) -> Bool {
        ["osc", "udp", "tcp", "http", "mqtt", "websocket"].contains(driver)
    }

    static func profileTitle(_ profile: String) -> String {
        profile.hasPrefix("builtin:") ? String(profile.dropFirst("builtin:".count)) : profile
    }
}

/// The devices added for the app's own mode, and the Connect action.
struct DirectDevicesView: View {
    @Environment(AppModel.self) private var model
    @State private var devices = DirectDeviceStore.load()

    private var busy: Bool {
        if case .connecting = model.phase { return true }
        return false
    }

    var body: some View {
        Form {
            Section {
                if devices.isEmpty {
                    Text("No devices added yet.")
                        .accessibilityIdentifier("noDevices")
                }
                ForEach(devices) { d in
                    NavigationLink {
                        DirectDeviceEditView(device: d, isNew: false) { devices = DirectDeviceStore.load() }
                    } label: {
                        Text(d.spoken)
                    }
                    .accessibilityHint("Edit or remove this device.")
                    .accessibilityIdentifier("device \(d.id)")
                }
                NavigationLink {
                    DirectDeviceEditView(device: SavedDevice(id: "", name: "", driver: "x32", address: ""), isNew: true) {
                        devices = DirectDeviceStore.load()
                    }
                } label: {
                    Text("Add a device")
                }
                .accessibilityIdentifier("addDevice")
            } header: {
                SectionHeader("Devices")
            }
            Section {
                // Not dimmed when empty: selecting it then says what is missing.
                Button(devices.count == 1 ? "Connect to 1 device" : "Connect to \(devices.count) devices") {
                    Task { await model.connectSavedDevices() }
                }
                .disabled(busy)
                .accessibilityIdentifier("connectDevices")
            }
            Section {
                SectionNote("Connects to all of them at once, with no server. A device that cannot be reached is skipped and named once you are connected. Other apps will not see your changes as they happen.")
            }
            if busy || model.error != nil {
                Section {
                    if busy {
                        Text(model.status)
                    }
                    if let e = model.error {
                        Text(e)
                            .foregroundStyle(Color(uiColor: .label))
                            .accessibilityIdentifier("error")
                    }
                }
            }
        }
        .navigationTitle("Devices without a server")
        .onAppear { devices = DirectDeviceStore.load() }
    }
}

/// Add a device, or change or remove one.
struct DirectDeviceEditView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var model
    @State var device: SavedDevice
    let isNew: Bool
    let changed: () -> Void
    @State private var secret = ""
    @State private var problem: String?
    @State private var confirmRemove = false
    @State private var openControl: UUID?
    @State private var certText = ""
    @State private var finder = OcaFinder()
    @State private var pastingProfile = false
    @State private var pastedProfile: String?
    @State private var notice: ImportNotice?
    private let drivers = directDriverTypes()
    private let profiles = directBuiltinProfiles()

    var body: some View {
        Form {
            // No heading: the screen's title says the same, and a heading scrolled under the
            // navigation bar failed the contrast audit.
            Section {
                Picker("Driver", selection: $device.driver) {
                    ForEach(drivers, id: \.self) { Text(DirectDriverInfo.title($0)).tag($0) }
                }
                .accessibilityIdentifier("driver")
                TextField("Name", text: $device.name, prompt: Text("For example Front of house"), axis: .vertical)
                    .accessibilityIdentifier("deviceName")
                TextField("Address and port", text: $device.address, prompt: Text("For example 192.168.1.50 or 192.168.1.50:8000"), axis: .vertical)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("deviceAddress")
                if device.driver == "xair" {
                    Picker("X Air model", selection: $device.model) {
                        Text("XR18 or MR18").tag("xr18")
                        Text("XR16").tag("xr16")
                        Text("XR12").tag("xr12")
                    }
                    .accessibilityIdentifier("deviceModel")
                }
                if DirectDriverInfo.usesProfile(device.driver) {
                    Picker("Built-in profile", selection: $device.profile) {
                        Text("None").tag("")
                        ForEach(profiles, id: \.self) { Text($0).tag("builtin:\($0)") }
                    }
                    .accessibilityIdentifier("deviceProfile")
                }
                SecureField("Password or token, if it needs one", text: $secret)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("deviceSecret")
            }
            Section {
                SectionNote("A password or token is kept in the keychain on this device, never in the saved list.")
            }
            if device.driver == "aes70" {
                Section {
                    Button(finder.searching ? "Looking for devices" : "Find devices on the network") { finder.start() }
                        .disabled(finder.searching)
                        .accessibilityIdentifier("findDevices")
                    ForEach(finder.found) { f in
                        Button {
                            choose(f)
                        } label: {
                            Text(f.name)
                        }
                        .accessibilityHint("Fills in the name and address.")
                        .accessibilityIdentifier("found \(f.name)")
                    }
                    if finder.noneFound {
                        Text("No AES70 devices were found on this network. Type the address instead.")
                            .accessibilityIdentifier("noneFound")
                    }
                } header: {
                    SectionHeader("Find a device")
                }
            }
            if DirectDriverInfo.usesProfile(device.driver) {
                DirectOptionsSection(device: $device, certText: $certText, hasSecret: !secret.isEmpty, profileOptions: profileOptions)
            }
            if DirectDriverInfo.usesProfile(device.driver) {
                Section {
                    if device.controls.isEmpty {
                        Text("No controls of your own. The built-in profile's controls, if you chose one, are still used.")
                            .accessibilityIdentifier("noControls")
                    }
                    ForEach($device.controls) { $c in
                        NavigationLink {
                            DirectControlEditView(control: $c, driver: device.driver) {
                                device.controls.removeAll { $0.uid == c.uid }
                            }
                        } label: {
                            Text(c.spoken)
                        }
                        .accessibilityHint("Edit or remove this control.")
                        .accessibilityIdentifier("control \(c.name)")
                    }
                    Button("Add a control") {
                        let c = SavedControl()
                        device.controls.append(c)
                        openControl = c.uid
                    }
                    .accessibilityIdentifier("addControl")
                    Button("Paste a profile") { pastingProfile = true }
                        .accessibilityIdentifier("pasteProfile")
                        .accessibilityHint("Fills in the controls from a profile copied from somewhere else, for example one written by an AI. It is checked first, and replaces the controls listed here.")
                } header: {
                    SectionHeader("Controls")
                }
                Section {
                    SectionNote("What this device can do: each control says what to send, and optionally how to ask for its value and find it in the answer. A control with the same name as one in the profile replaces it. Saved with the device when you choose Save.")
                }
            }
            if let problem {
                Section {
                    Text(problem)
                        .foregroundStyle(Color(uiColor: .label))
                        .accessibilityIdentifier("deviceProblem")
                }
            }
            Section {
                Button(isNew ? "Add device" : "Save changes", action: save)
                    .accessibilityIdentifier("saveDevice")
                if !isNew {
                    Button("Remove this device", role: .destructive) { confirmRemove = true }
                        .accessibilityIdentifier("removeDevice")
                }
            }
        }
        .navigationTitle(isNew ? "Add a device" : "Edit device")
        .navigationDestination(item: $openControl) { uid in
            if let i = device.controls.firstIndex(where: { $0.uid == uid }) {
                DirectControlEditView(control: $device.controls[i], driver: device.driver) {
                    device.controls.removeAll { $0.uid == uid }
                }
            }
        }
        .onAppear {
            if !isNew {
                secret = Keychain.deviceSecret(for: device.id) ?? ""
                certText = DirectCerts.read(device.id)
            }
            if device.driver == "xair", device.model.isEmpty { device.model = "xr18" }
        }
        .onDisappear { finder.stop() }
        .onChange(of: finder.searching) { _, now in
            if !now {
                let n = finder.found.count
                model.announcer.say(n == 0 ? "No AES70 devices were found on this network." : n == 1 ? "Found 1 device." : "Found \(n) devices.")
            }
        }
        .onChange(of: device.driver) { _, new in
            device.model = new == "xair" ? "xr18" : ""
            if !DirectDriverInfo.usesProfile(new) { device.profile = "" }
        }
        .sheet(isPresented: $pastingProfile, onDismiss: {
            // Apply once the paste sheet has closed, so the problems sheet is not dropped.
            if let text = pastedProfile {
                pastedProfile = nil
                applyProfile(text)
            }
        }) {
            PasteLayoutSheet(noun: "profile") { pastedProfile = $0 }
        }
        .sheet(item: $notice) { n in
            ImportProblemSheet(report: n.report, imported: n.imported, noun: n.noun)
        }
        .confirmationDialog("Remove \(device.name)?", isPresented: $confirmRemove, titleVisibility: .visible) {
            Button("Remove", role: .destructive, action: remove)
            Button("Cancel", role: .cancel) {}
        }
    }

    /// Checks pasted profile JSON with the core, and when it has no errors fills this screen in
    /// from it: the controls are replaced by the profile's, the driver and port are taken from it,
    /// and the name too when still empty. Nothing is saved until the person chooses Save.
    /// Driver options in a profile are not kept by this screen and are said to be skipped.
    private func applyProfile(_ raw: String) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let full = profileReport(text: text)
        guard DashboardStore.count("Error", in: full) == 0,
              let data = text.data(using: .utf8),
              let dict = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            notice = ImportNotice(report: full, imported: false, noun: "profile")
            model.announcer.say("The profile was not applied. The problems are on screen.", priority: .high)
            return
        }
        if let driver = dict["driver"] as? String, drivers.contains(driver) { device.driver = driver }
        if device.name.trimmingCharacters(in: .whitespaces).isEmpty, let name = dict["name"] as? String { device.name = name }
        if let port = dict["port"] as? Int, !device.address.isEmpty, !device.address.contains(":") {
            device.address += ":\(port)"
        }
        let list = (dict["controls"] as? [[String: Any]]) ?? []
        device.controls = list.map { SavedControl(profile: $0) }
        var said = "Profile applied: \(list.count) \(list.count == 1 ? "control" : "controls"). Choose \(isNew ? "Add device" : "Save changes") to keep it."
        if let options = dict["options"] as? [String: Any], !options.isEmpty {
            device.options = SavedOptions(profile: options)
            said += " Its settings for the whole device were filled in below."
        }
        let warnings = DashboardStore.warningCount(in: full)
        if warnings > 0 {
            said += " \(warnings) \(warnings == 1 ? "warning" : "warnings"). The details are on screen."
            notice = ImportNotice(report: full, imported: true, noun: "profile")
        }
        model.announcer.say(said, priority: .high)
    }

    /// What the chosen profile sets for the device, as sentences.
    private var profileOptions: [String] {
        device.profile.isEmpty ? [] : ProfileOptionsText.sentences(directProfileOptions(profile: device.profile))
    }

    private func choose(_ found: Discovery.Server) {
        device.name = found.name
        Task {
            // Resolving can wait for ever when the device does not answer, so give up after a while.
            let endpoint = found.endpoint
            let address: String? = await withCheckedContinuation { cont in
                let once = OnceFlag()
                Task {
                    let a = await Discovery.resolve(endpoint)
                    if once.set() { cont.resume(returning: a) }
                }
                Task {
                    try? await Task.sleep(for: .seconds(8))
                    if once.set() { cont.resume(returning: nil) }
                }
            }
            if let a = address {
                device.address = a
                problem = nil
                model.announcer.say("\(found.name) at \(a).")
            } else {
                fail("Could not reach \(found.name). Check that it is on and on this network, or type its address.")
            }
        }
    }

    private func save() {
        device.name = device.name.trimmingCharacters(in: .whitespacesAndNewlines)
        device.address = device.address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !device.name.isEmpty else {
            fail("Give the device a name.")
            return
        }
        if DirectDriverInfo.usesProfile(device.driver) {
            let usesTls = SavedOptions.applies(device.driver).tls && device.options.tls
            if usesTls, let e = DirectCerts.problem(certText) {
                fail(e)
                return
            }
            if case let .failure(e) = device.options.jsonText(driver: device.driver, certPath: nil, hasSecret: !secret.isEmpty) {
                fail(e.text)
                return
            }
            device.controls = DirectControls.withIds(device.controls)
            if case let .failure(e) = DirectControls.jsonText(device.controls) {
                fail(e.text)
                return
            }
        } else {
            device.controls = []
            device.options = SavedOptions()
        }
        var all = DirectDeviceStore.load()
        if isNew {
            device.id = DirectDeviceStore.newId(for: device.name, among: all)
        }
        // The secret first: a device saved without its password would fail to connect later
        // with no hint why.
        if secret.isEmpty {
            Keychain.removeDeviceSecret(for: device.id)
        } else if !Keychain.saveDeviceSecret(secret, for: device.id) {
            fail("The password could not be saved in the keychain, so nothing was saved. Try again.")
            return
        }
        if isNew {
            all.append(device)
        } else if let i = all.firstIndex(where: { $0.id == device.id }) {
            all[i] = device
        }
        DirectDeviceStore.save(all)
        let pem = certText.trimmingCharacters(in: .whitespacesAndNewlines)
        if DirectDriverInfo.usesProfile(device.driver), SavedOptions.applies(device.driver).tls, device.options.tls, !pem.isEmpty {
            do {
                try DirectCerts.write(pem + "\n", for: device.id)
            } catch {
                fail("The device was saved, but its certificate could not be. \(error.localizedDescription)")
                return
            }
        } else {
            DirectCerts.remove(device.id)
        }
        model.announcer.say(isNew ? "Added \(device.name)." : "Saved \(device.name).")
        changed()
        dismiss()
    }

    private func remove() {
        var all = DirectDeviceStore.load()
        all.removeAll { $0.id == device.id }
        DirectDeviceStore.save(all)
        Keychain.removeDeviceSecret(for: device.id)
        DirectCerts.remove(device.id)
        model.announcer.say("Removed \(device.name).")
        changed()
        dismiss()
    }

    private func fail(_ text: String) {
        problem = text
        model.announcer.say(text, priority: .high)
    }
}
