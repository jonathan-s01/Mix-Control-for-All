// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import CryptoKit
import Security
import SwiftUI
import UIKit

// Kiosk mode, for a permanent install: one layout screen full screen, no sidebar and no way
// back without the admin PIN; idle returns to a home view and dims; the screen stays awake;
// the connection comes back by itself. Locking the iPad to this app is iOS's job (Guided
// Access or Single App Mode); the settings screen says so.

/// How the app was connected, so kiosk mode can connect the same way by itself.
struct ConnectionRecipe: Codable, Equatable {
    enum Kind: String, Codable { case server, console, demo, devices }
    var kind: Kind
    var address: String
    /// Direct mode only. Absent in recipes saved before the mixer picker: those mean an X32.
    var mixer: DirectMixer?
    var xairModel: XAirModel?

    var spoken: String {
        switch kind {
        case .server: "the server at \(address)"
        case .console: "the \((mixer ?? .x32).title) at \(address)"
        case .demo: "the demo console"
        case .devices: "the devices you added"
        }
    }
}

/// Kiosk settings, kept in UserDefaults. The PIN is kept in the keychain.
struct KioskSettings: Codable, Equatable {
    var enabled = false
    /// The layout shown, a DashboardStore key.
    var layout = ""
    /// The screen shown; empty means the layout's first.
    var screen = ""
    /// The view idle returns to; empty means the screen's first.
    var homeView = ""
    /// Seconds without a touch before returning home; 0 means never.
    var idleSeconds = 120
    /// Dim the screen when idle.
    var dimWhenIdle = true
    /// How to connect on launch.
    var connection: ConnectionRecipe?

    static let minTouch = 56.0
    private static let key = "kioskSettings"

    static var current: KioskSettings {
        get {
            UserDefaults.standard.data(forKey: key).flatMap { try? JSONDecoder().decode(KioskSettings.self, from: $0) } ?? KioskSettings()
        }
        set { UserDefaults.standard.set(try? JSONEncoder().encode(newValue), forKey: key) }
    }
}

/// The admin PIN, stored only as a salted hash in the keychain.
enum KioskPIN {
    private static let service = "org.switchboard.kiosk"
    private static let account = "admin-pin"

    static var isSet: Bool { stored != nil }

    static func set(_ pin: String) {
        let salt = UUID().uuidString
        save("\(salt):\(hash(pin, salt))")
    }

    static func check(_ pin: String) -> Bool {
        guard let s = stored, let colon = s.firstIndex(of: ":") else { return false }
        let salt = String(s[..<colon])
        return String(s[s.index(after: colon)...]) == hash(pin, salt)
    }

    static func clear() {
        SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                       kSecAttrAccount as String: account] as CFDictionary)
    }

    /// A PIN is 4 to 8 digits.
    static func valid(_ pin: String) -> Bool { (4...8).contains(pin.count) && pin.allSatisfy(\.isNumber) }

    private static func hash(_ pin: String, _ salt: String) -> String {
        SHA256.hash(data: Data((salt + pin).utf8)).map { String(format: "%02x", $0) }.joined()
    }

    private static var stored: String? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                kSecAttrAccount as String: account, kSecReturnData as String: true,
                                kSecMatchLimit as String: kSecMatchLimitOne]
        var item: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &item) == errSecSuccess, let d = item as? Data else { return nil }
        return String(data: d, encoding: .utf8)
    }

    private static func save(_ value: String) {
        clear()
        SecItemAdd([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                    kSecAttrAccount as String: account,
                    kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
                    kSecValueData as String: Data(value.utf8)] as CFDictionary, nil)
    }
}

/// Whether kiosk mode is running now. Leaving it with the PIN stops it until the next launch
/// or until it is started again.
@MainActor
@Observable
final class Kiosk {
    static let shared = Kiosk()
    var running: Bool

    private init() {
        // UI tests start from no kiosk settings and no PIN, unless a test is checking that
        // kiosk mode survives a relaunch.
        if ProcessInfo.processInfo.arguments.contains("-resetKiosk") {
            KioskSettings.current = KioskSettings()
            KioskPIN.clear()
        }
        running = KioskSettings.current.enabled
    }

    func start() {
        running = true
        UIApplication.shared.isIdleTimerDisabled = true
    }

    func leave() {
        running = false
        UIApplication.shared.isIdleTimerDisabled = Settings.keepAwake
    }
}

// MARK: Running

/// Shown instead of everything else while kiosk mode runs and the app is not connected: it
/// connects by itself, and tries again every few seconds.
struct KioskConnectingView: View {
    @Environment(AppModel.self) private var model
    @State private var admin = false
    private let settings = KioskSettings.current

    var body: some View {
        VStack(spacing: 24) {
            Text("Connecting to \(settings.connection?.spoken ?? "the last connection").")
                .font(.title.weight(.bold))
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            if let e = model.error {
                Text(e).font(.title3).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            }
            Text("Trying again every 5 seconds.").font(.title3)
            KioskAdminButton { admin = true }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task { await keepTrying() }
        .sheet(isPresented: $admin) { KioskPINSheet { Kiosk.shared.leave() } }
        .accessibilityIdentifier("kioskConnecting")
    }

    private func keepTrying() async {
        UIApplication.shared.isIdleTimerDisabled = true
        while !Task.isCancelled, Kiosk.shared.running {
            if case .disconnected = model.phase, let c = settings.connection {
                switch c.kind {
                case .server: await model.connect(address: c.address)
                case .console: await model.connectDirect(address: c.address, demo: false, mixer: c.mixer ?? .x32, xairModel: c.xairModel ?? .xr18)
                case .demo: await model.connectDirect(address: "", demo: true)
                case .devices: await model.connectSavedDevices()
                }
            }
            if case .connected = model.phase { return }
            try? await Task.sleep(for: .seconds(5))
        }
    }
}

/// The kiosk itself: one layout screen, full screen, with an Admin button.
struct KioskView: View {
    @Environment(AppModel.self) private var model
    @State private var admin = false
    @State private var lastTouch = Date()
    @State private var dimmed = false
    @State private var homeToken = 0
    @State private var offlineSaid = false
    private let settings = KioskSettings.current

    private var device: DeviceSummary? { model.devices.first { $0.id == model.deviceId } }
    private var offline: Bool { device.map { !$0.connected } ?? false }

    var body: some View {
        ZStack(alignment: .top) {
            DashboardView(key: settings.layout, kiosk: settings, homeToken: homeToken)
                .safeAreaInset(edge: .top) { topBar }
            if dimmed {
                Color.black.opacity(0.7)
                    .ignoresSafeArea()
                    .onTapGesture { wake() }
                    .accessibilityLabel("Screen dimmed")
                    .accessibilityHint("Double tap to wake it.")
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { wake() }
                    .accessibilityIdentifier("kioskDimmed")
            }
        }
        .simultaneousGesture(DragGesture(minimumDistance: 0).onChanged { _ in wake() })
        .onAnyValueChange { lastTouch = Date() }
        .onAppear {
            Kiosk.shared.start()
            lastTouch = Date()
        }
        .onChange(of: offline) { _, off in
            if off {
                model.announcer.say("\(device?.name ?? "The device") is offline. Reconnecting.", priority: .critical)
            } else {
                model.announcer.say("\(device?.name ?? "The device") is back online.", priority: .high)
            }
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                checkIdle()
            }
        }
        .sheet(isPresented: $admin) { KioskPINSheet { Kiosk.shared.leave() } }
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
    }

    private var topBar: some View {
        HStack(alignment: .center, spacing: 12) {
            if offline {
                Text("\(device?.name ?? "Device") offline. Reconnecting.")
                    .font(.title3.weight(.bold))
                    .foregroundStyle(.black)
                    .padding(.horizontal, 14)
                    .frame(minHeight: KioskSettings.minTouch)
                    .background(RoundedRectangle(cornerRadius: 10).fill(Color.yellow))
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("kioskOffline")
            }
            Spacer(minLength: 0)
            KioskAdminButton { admin = true }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.background)
    }

    private func wake() {
        lastTouch = Date()
        if dimmed {
            dimmed = false
            model.announcer.say("Awake.")
        }
    }

    private func checkIdle() {
        guard settings.idleSeconds > 0, !dimmed, !admin,
              Date().timeIntervalSince(lastTouch) >= Double(settings.idleSeconds) else { return }
        homeToken += 1
        if settings.dimWhenIdle { dimmed = true }
    }
}

/// The clearly labelled way out. It asks for the PIN.
struct KioskAdminButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text("Admin")
                .font(.title3.weight(.semibold))
                .foregroundStyle(Color(uiColor: .label))
                .frame(minWidth: KioskSettings.minTouch + 24, minHeight: KioskSettings.minTouch)
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color(uiColor: .label), lineWidth: 2))
        }
        .buttonStyle(.plain)
        .accessibilityHint("Asks for the admin PIN to leave kiosk mode.")
        .accessibilityIdentifier("kioskAdmin")
    }
}

/// Asks for the PIN. With no PIN set, anyone can leave, and the sheet says so.
struct KioskPINSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let unlocked: () -> Void
    @State private var pin = ""
    @State private var problem: String?
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text("Leave kiosk mode")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    if KioskPIN.isSet {
                        SecureField("Admin PIN", text: $pin)
                            .keyboardType(.numberPad)
                            .textContentType(.oneTimeCode)
                            .focused($focused)
                            .accessibilityIdentifier("kioskPIN")
                    } else {
                        Text("No admin PIN is set, so anyone can leave. Set one in Kiosk settings.")
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let problem {
                        Text(problem).accessibilityIdentifier("kioskPINProblem")
                    }
                    Button("Leave kiosk mode") { tryLeave() }
                        .accessibilityIdentifier("kioskLeave")
                    Button("Stay in kiosk mode") { dismiss() }
                        .accessibilityIdentifier("kioskStay")
                }
            }
            .navigationTitle("Admin")
            .onAppear { focused = true }
        }
    }

    private func tryLeave() {
        if !KioskPIN.isSet || KioskPIN.check(pin) {
            dismiss()
            unlocked()
            model.announcer.say("Left kiosk mode.", priority: .high)
        } else {
            pin = ""
            problem = "That PIN is not right. Try again."
            model.announcer.say(problem ?? "", priority: .high)
        }
    }
}

// MARK: Settings

/// Kiosk settings for one layout: a list, every choice a row.
struct KioskSettingsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let key: String
    @State private var s = KioskSettings.current
    @State private var pin = ""
    @State private var pinAgain = ""
    @State private var meta: DashboardMeta?
    @FocusState private var typing: Bool
    @State private var pinSet = KioskPIN.isSet

    private var forThis: Bool { s.enabled && s.layout == key }
    private static let idleChoices = [(0, "Never"), (30, "After 30 seconds"), (60, "After 1 minute"), (120, "After 2 minutes"),
                                      (300, "After 5 minutes"), (600, "After 10 minutes")]

    var body: some View {
        List {
            Section {
                Text("Kiosk mode").font(.headline).accessibilityAddTraits(.isHeader)
                Text("Shows one screen of this layout full screen, with no sidebar and no way back without the admin PIN. The screen stays on, the app reconnects by itself, and it opens in kiosk mode when it starts. Controls are at least 56 points.")
                    .fixedSize(horizontal: false, vertical: true)
                Text("To stop people leaving the app itself, turn on Guided Access in the iPad's Settings, under Accessibility, or use Single App Mode with device management. Switchboard cannot do that for you.")
                    .fixedSize(horizontal: false, vertical: true)
                Toggle("Kiosk mode for this layout", isOn: Binding(get: { forThis }, set: { on in
                    s.enabled = on
                    if on { s.layout = key }
                    save()
                }))
                .accessibilityIdentifier("kioskEnabled")
                if s.enabled, s.layout != key {
                    Text("Kiosk mode is set for another layout. Turning it on here moves it to this one.")
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let meta {
                if meta.screens.count > 1 {
                    Section {
                        Text("Screen shown").font(.headline).accessibilityAddTraits(.isHeader)
                        ForEach(meta.screens, id: \.id) { sc in
                            choice(sc.name, chosen: effectiveScreen == sc.id, id: "kioskScreen \(sc.id)") {
                                s.screen = sc.id
                                s.homeView = ""
                            }
                        }
                    }
                }
                if let views = meta.screens.first(where: { $0.id == effectiveScreen })?.views, views.count > 1 {
                    Section {
                        Text("Home view, shown after idle").font(.headline).accessibilityAddTraits(.isHeader)
                        ForEach(views, id: \.id) { v in
                            choice(v.title, chosen: (s.homeView.isEmpty ? views.first?.id : s.homeView) == v.id, id: "kioskHome \(v.id)") {
                                s.homeView = v.id
                            }
                        }
                    }
                }
            }
            Section {
                Text("When nobody touches it").font(.headline).accessibilityAddTraits(.isHeader)
                ForEach(Self.idleChoices, id: \.0) { secs, name in
                    choice(secs == 0 ? "Never return home" : "Return home \(name.lowercased())", chosen: s.idleSeconds == secs, id: "kioskIdle \(secs)") {
                        s.idleSeconds = secs
                    }
                }
                Toggle("Dim the screen when idle", isOn: Binding(get: { s.dimWhenIdle }, set: { s.dimWhenIdle = $0; save() }))
                    .accessibilityIdentifier("kioskDim")
            }
            Section {
                Text("Admin PIN").font(.headline).accessibilityAddTraits(.isHeader)
                Text(pinSet ? "A PIN is set. Type a new one to change it." : "No PIN is set yet. Without one, anyone can leave kiosk mode.")
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("kioskPINState")
                SecureField("New PIN, 4 to 8 digits", text: $pin)
                    .keyboardType(.numberPad)
                    .focused($typing)
                    .accessibilityIdentifier("kioskNewPIN")
                SecureField("The same PIN again", text: $pinAgain)
                    .keyboardType(.numberPad)
                    .focused($typing)
                    .accessibilityIdentifier("kioskNewPINAgain")
            }
            Section {
                Button("Save PIN") { savePIN() }
                    .accessibilityIdentifier("kioskSavePIN")
                Text("The PIN is kept only on this device, in the keychain.")
                    .fixedSize(horizontal: false, vertical: true)
            }
            Section {
                Text("Connection").font(.headline).accessibilityAddTraits(.isHeader)
                Text("On launch, kiosk mode connects to \(s.connection?.spoken ?? model.lastConnection?.spoken ?? "the current connection").")
                    .fixedSize(horizontal: false, vertical: true)
                Button("Start kiosk mode now") { startNow() }
                    .accessibilityIdentifier("kioskStart")
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Kiosk settings")
        .onAppear {
            if let device = model.deviceId, let json = try? DashboardStore.shared.json(key, device: device) {
                meta = DashboardMeta.of(json)
            }
        }
    }

    private var effectiveScreen: String { s.screen.isEmpty ? meta?.screens.first?.id ?? "" : s.screen }

    private func choice(_ title: String, chosen: Bool, id: String, pick: @escaping () -> Void) -> some View {
        Button {
            pick()
            save()
            model.announcer.say("\(title), chosen.")
        } label: {
            Text(title + (chosen ? ", chosen" : "")).foregroundStyle(Color(uiColor: .label))
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .accessibilityIdentifier(id)
    }

    private func save() {
        if s.connection == nil || s.layout == key { s.connection = model.lastConnection ?? s.connection }
        KioskSettings.current = s
    }

    private func savePIN() {
        typing = false
        guard KioskPIN.valid(pin) else {
            return model.announcer.say("A PIN is 4 to 8 digits.", priority: .high)
        }
        guard pin == pinAgain else {
            return model.announcer.say("The two PINs are different. Type them again.", priority: .high)
        }
        KioskPIN.set(pin)
        pinSet = true
        pin = ""
        pinAgain = ""
        model.announcer.say("Saved the admin PIN.", priority: .high)
    }

    private func startNow() {
        if !forThis {
            s.enabled = true
            s.layout = key
        }
        save()
        Kiosk.shared.start()
        model.announcer.say("Kiosk mode started. The Admin button leaves it.", priority: .high)
    }
}
