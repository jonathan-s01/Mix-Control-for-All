// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import CoreMIDI
import Foundation

/// Connects a USB or network MIDI control surface to the built-in core in direct mode.
///
/// This class only moves bytes. The core (`sb-surface`) decides what every button, fader and
/// light means, and it announces "ready", layer and bank changes and "disconnected" through the
/// normal announcement path, so VoiceOver speaks them like every other announcement.
final class SurfaceManager: @unchecked Sendable {
    private let lock = NSLock()
    private var midi = MIDIClientRef()
    private var inPort = MIDIPortRef()
    private var outPort = MIDIPortRef()
    private var client: SwitchboardClient?
    private var handle: SurfaceHandle?
    private var sourceUID: Int32?
    private var started = false

    private var generation = 0

    /// Speaks a message through the app's announcement path. Set by the app model.
    var announce: (@Sendable (String) -> Void)?

    /// Starts watching for surfaces. Call after connecting in direct mode. Setting up CoreMIDI
    /// can take most of a second, so it runs off the main thread.
    func start(client: SwitchboardClient) {
        lock.lock()
        generation += 1
        let mine = generation
        lock.unlock()
        DispatchQueue.global(qos: .utility).async { [self] in
            lock.lock()
            let current = generation == mine
            lock.unlock()
            if current { startNow(client: client) }
        }
    }

    private func startNow(client: SwitchboardClient) {
        lock.lock()
        self.client = client
        let first = !started
        started = true
        lock.unlock()
        if first {
            MIDIClientCreateWithBlock("Switchboard" as CFString, &midi) { [weak self] note in
                if note.pointee.messageID == .msgSetupChanged { self?.scan() }
            }
            MIDIInputPortCreateWithProtocol(midi, "Surface in" as CFString, ._1_0, &inPort) { [weak self] list, _ in
                self?.receive(list)
            }
            MIDIOutputPortCreate(midi, "Surface out" as CFString, &outPort)
        }
        scan()
    }

    /// Stops using the surface, for example on disconnect.
    func stop() {
        lock.lock()
        generation += 1
        let h = handle
        handle = nil
        sourceUID = nil
        client = nil
        lock.unlock()
        h?.close()
    }

    /// Looks for a surface: an input and an output with the same name. Opens the first one when
    /// none is attached, and closes the attached one when it has gone.
    private func scan() {
        lock.lock()
        defer { lock.unlock() }
        guard let client else { return }
        var pairs: [(name: String, src: MIDIEndpointRef, dst: MIDIEndpointRef, uid: Int32)] = []
        for i in 0..<MIDIGetNumberOfSources() {
            let src = MIDIGetSource(i)
            let name = Self.name(of: src)
            for j in 0..<MIDIGetNumberOfDestinations() {
                let dst = MIDIGetDestination(j)
                if Self.name(of: dst) == name {
                    pairs.append((name, src, dst, Self.uid(of: src)))
                    break
                }
            }
        }
        if let uid = sourceUID, !pairs.contains(where: { $0.uid == uid }) {
            // The surface was unplugged: the core announces that it disconnected.
            handle?.close()
            handle = nil
            sourceUID = nil
        }
        guard handle == nil, let p = pairs.first else { return }
        do {
            let sink = Sink(port: outPort, destination: p.dst)
            let config = loadConfig(name: p.name, client: client)
            handle = try client.attachSurface(configJson: config, sink: sink)
            sourceUID = p.uid
            MIDIPortConnectSource(inPort, p.src, nil)
        } catch {
            // Nothing is attached, so there is nothing to disconnect. The next change retries.
            handle = nil
            sourceUID = nil
        }
    }

    /// The first valid text mapping in Documents/Mappings, by name, else the default. Mappings
    /// that cannot be used, and layouts the core could not read, are spoken, never silent.
    private func loadConfig(name: String, client: SwitchboardClient) -> String {
        do {
            let failed = try client.setSurfaceDashboards(dashboards: MappingStore.dashboardJSONs())
            for sentence in failed { announce?(sentence) }
        } catch {
            announce?(AppModel.message(error))
        }
        for stem in MappingStore.stems() {
            guard let text = try? String(contentsOf: MappingStore.url(stem), encoding: .utf8) else {
                announce?("The mapping \(stem) could not be read, so it was skipped.")
                continue
            }
            do {
                let json = try surfaceConfigFromText(text: text)
                announce?("Using the mapping \(stem).")
                return json
            } catch {
                announce?("The mapping \(stem) was skipped. \(AppModel.message(error))")
            }
        }
        return surfaceConfigJson(id: "midi-surface", name: name)
    }

    /// Surfaces speak MIDI 1.0, delivered as Universal MIDI Packets. The core wants plain bytes.
    private func receive(_ list: UnsafePointer<MIDIEventList>) {
        lock.lock()
        let h = handle
        lock.unlock()
        guard let h else { return }
        var words: [UInt32] = []
        for packet in list.unsafeSequence() {
            words.append(contentsOf: packet.words())
        }
        let bytes = umpToMidi(words: words)
        if !bytes.isEmpty { h.feed(bytes: Data(bytes)) }
    }

    private static func name(of endpoint: MIDIEndpointRef) -> String {
        var cf: Unmanaged<CFString>?
        MIDIObjectGetStringProperty(endpoint, kMIDIPropertyDisplayName, &cf)
        return (cf?.takeRetainedValue() as String?) ?? ""
    }

    private static func uid(of endpoint: MIDIEndpointRef) -> Int32 {
        var uid: Int32 = 0
        MIDIObjectGetIntegerProperty(endpoint, kMIDIPropertyUniqueID, &uid)
        return uid
    }
}

/// Sends the core's bytes to one MIDI destination.
private final class Sink: SurfaceSink, @unchecked Sendable {
    let port: MIDIPortRef
    let destination: MIDIEndpointRef

    init(port: MIDIPortRef, destination: MIDIEndpointRef) {
        self.port = port
        self.destination = destination
    }

    func send(bytes: Data) {
        let words = midiToUmp(bytes: bytes)
        guard !words.isEmpty else { return }
        var buffer = [UInt8](repeating: 0, count: words.count * 4 + 256)
        buffer.withUnsafeMutableBytes { raw in
            let list = raw.baseAddress!.assumingMemoryBound(to: MIDIEventList.self)
            var packet = MIDIEventListInit(list, ._1_0)
            packet = MIDIEventListAdd(list, raw.count, packet, 0, words.count, words)
            // MIDIEventListAdd returns a null pointer when the words do not fit.
            if UInt(bitPattern: packet) != 0 { MIDISendEventList(port, destination, list) }
        }
    }
}
