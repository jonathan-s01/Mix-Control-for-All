// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

/// Find or type a server, then connect.
struct ConnectView: View {
    @Environment(AppModel.self) private var model
    @State private var discovery = Discovery()
    @State private var address = Settings.lastAddress
    @State private var console = Settings.lastConsoleAddress
    @State private var mixer = Settings.directMixer
    @State private var xairModel = Settings.xairModel
    @FocusState private var addressFocused: Bool

    private var busy: Bool {
        if case .connecting = model.phase { return true }
        return false
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    if discovery.servers.isEmpty {
                        Text(discovery.searching ? "Looking for servers on this network. None found yet." : "Not looking.")
                    }
                    ForEach(discovery.servers) { server in
                        Button {
                            Task {
                                if let a = await Discovery.resolve(server.endpoint) {
                                    address = a
                                    await model.connect(address: a)
                                } else {
                                    model.error = "Could not reach \(server.name)."
                                }
                            }
                        } label: {
                            Label("Connect to \(server.name)", systemImage: "server.rack")
                        }
                        .disabled(busy)
                    }
                } header: {
                    SectionHeader("Servers on this network")
                }

                Section {
                    // Vertical so long addresses wrap at large text sizes instead of being clipped.
                    TextField("Server address", text: $address, prompt: Text("For example 192.168.1.20"), axis: .vertical)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .textContentType(.URL)
                        .focused($addressFocused)
                        .submitLabel(.go)
                        .onSubmit { Task { await model.connect(address: address) } }
                        .onChange(of: address) { _, new in
                            // A vertical field takes Return as a new line: treat it as Go.
                            guard new.contains("\n") else { return }
                            address = new.replacingOccurrences(of: "\n", with: "")
                            Task { await model.connect(address: address) }
                        }
                        .accessibilityIdentifier("address")
                    Button("Connect") {
                        Task { await model.connect(address: address) }
                    }
                    .disabled(busy)
                    .accessibilityIdentifier("connect")
                } header: {
                    SectionHeader("Address")
                }
                // Its own section: as a footer, or in the section with the address field, the
                // Dynamic Type audit said the note could not change size.
                Section {
                    SectionNote("The address of the computer or Raspberry Pi running the Switchboard server.")
                }

                Section {
                    Picker("Mixer type", selection: $mixer) {
                        ForEach(DirectMixer.allCases) { Text($0.title).tag($0) }
                    }
                    .accessibilityIdentifier("mixerType")
                    .onChange(of: mixer) { _, new in Settings.directMixer = new }
                    if mixer == .xair {
                        Picker("X Air model", selection: $xairModel) {
                            ForEach(XAirModel.allCases) { Text($0.title).tag($0) }
                        }
                        .accessibilityIdentifier("xairModel")
                        .onChange(of: xairModel) { _, new in Settings.xairModel = new }
                    }
                } header: {
                    SectionHeader("Without a server")
                }
                if !mixer.testedOnHardware {
                    // Its own section, for the same Dynamic Type audit reason as the notes above.
                    Section {
                        SectionNote("\(mixer.title) is not yet tested on real hardware.")
                    }
                }
                Section {
                    TextField("Console address", text: $console, prompt: Text("For example 192.168.1.50"), axis: .vertical)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onChange(of: console) { _, new in
                            guard new.contains("\n") else { return }
                            console = new.replacingOccurrences(of: "\n", with: "")
                            Task { await model.connectDirect(address: console, demo: false, mixer: mixer, xairModel: xairModel) }
                        }
                        .accessibilityIdentifier("consoleAddress")
                    Button("Connect to console") {
                        Task { await model.connectDirect(address: console, demo: false, mixer: mixer, xairModel: xairModel) }
                    }
                    // Not dimmed when empty: a dimmed button says nothing, and fails the contrast
                    // audit. Selecting it with no address explains what is missing.
                    .disabled(busy)
                    .accessibilityIdentifier("connectConsole")
                    Button("Try the demo console") {
                        Task { await model.connectDirect(address: "", demo: true) }
                    }
                    .disabled(busy)
                    .accessibilityIdentifier("demo")
                }
                Section {
                    SectionNote("Connect this device straight to the mixer you chose, with no server. Other apps will not see your changes as they happen. The demo console is an X32 and lets you try everything without a mixer.")
                }

                Section {
                    NavigationLink {
                        DirectDevicesView()
                    } label: {
                        Text("Devices without a server")
                    }
                    .accessibilityIdentifier("directDevices")
                } header: {
                    SectionHeader("Several devices")
                }
                Section {
                    SectionNote("Add mixers, lights, projectors and other devices of any kind, then connect to all of them at once from this device, with no server.")
                }

                if busy || model.error != nil {
                    Section {
                        if busy {
                            HStack {
                                ProgressView()
                                Text(model.status)
                            }
                            .accessibilityElement(children: .combine)
                        }
                        if let e = model.error {
                            Label(e, systemImage: "exclamationmark.triangle")
                                .foregroundStyle(.red)
                                .accessibilityIdentifier("error")
                        }
                    }
                }
            }
            .navigationTitle("Switchboard")
        }
        .onAppear { discovery.start() }
        .onDisappear { discovery.stop() }
    }
}

/// Enter the 6-digit code the server shows.
struct PairingView: View {
    @Environment(AppModel.self) private var model
    @State private var code = ""
    @State private var sending = false
    @FocusState private var focused: Bool

    private var prompt: String {
        if case let .pairing(_, prompt, _) = model.phase { return prompt }
        return ""
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(prompt)
                    TextField("Pairing code", text: $code)
                        .keyboardType(.numberPad)
                        .textContentType(.oneTimeCode)
                        .focused($focused)
                        .onSubmit(send)
                        .accessibilityIdentifier("pairingCode")
                    Button("Pair", action: send)
                        .disabled(sending)
                        .accessibilityIdentifier("pair")
                    if let e = model.error {
                        Label(e, systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
                    }
                }
                Section {
                    Button("Cancel", role: .cancel) { model.cancelPairing() }
                }
            }
            .navigationTitle("Pair with server")
            .onAppear { focused = true }
        }
    }

    private func send() {
        guard code.filter(\.isNumber).count == 6 else {
            model.error = "Enter all 6 digits of the code."
            model.announcer.say(model.error ?? "", priority: .high)
            return
        }
        sending = true
        Task {
            await model.pair(code: code)
            sending = false
            code = ""
        }
    }
}
