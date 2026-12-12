// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

/// Find or type a server, then connect.
struct ConnectView: View {
    @Environment(AppModel.self) private var model
    @State private var discovery = Discovery()
    @State private var address = Settings.lastAddress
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
                            .foregroundStyle(.secondary)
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
                    Text("Servers on this network")
                }

                Section {
                    TextField("Server address", text: $address, prompt: Text("For example 192.168.1.20"))
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .textContentType(.URL)
                        .focused($addressFocused)
                        .submitLabel(.go)
                        .onSubmit { Task { await model.connect(address: address) } }
                        .accessibilityIdentifier("address")
                    Button("Connect") {
                        Task { await model.connect(address: address) }
                    }
                    .disabled(busy || address.trimmingCharacters(in: .whitespaces).isEmpty)
                    .accessibilityIdentifier("connect")
                } header: {
                    Text("Address")
                } footer: {
                    Text("The address of the computer or Raspberry Pi running the Switchboard server.")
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
                        .disabled(sending || code.filter(\.isNumber).count != 6)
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
        guard code.filter(\.isNumber).count == 6 else { return }
        sending = true
        Task {
            await model.pair(code: code)
            sending = false
            code = ""
        }
    }
}
