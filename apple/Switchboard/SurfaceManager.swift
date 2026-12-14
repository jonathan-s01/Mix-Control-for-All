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

    /// Starts watching for surfaces. Call after connecting in direct mode.
    func start(client: SwitchboardClient) {
        lock.lock()
        self.client = client
        let first = !started
        started = true
        lock.unlock()
        if first {
            MIDIClientCreateWithBlock("Switchboard" as CFString, &midi) { [weak self] note in
                if note.pointee.messageID == .msgSetupChanged { self?.scan() }
            }
            MIDIInputPortCreateWithBlock(midi, "Surface in" as CFString, &inPort) { [weak self] list, _ in
                self?.receive(list)
            }
            MIDIOutputPortCreate(midi, "Surface out" as CFString, &outPort)
        }
        scan()
    }

    /// Stops using the surface, for example on disconnect.
    func stop() {
        lock.lock()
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
            let config = surfaceConfigJson(id: "midi-surface", name: p.name)
            handle = try client.attachSurface(configJson: config, sink: sink)
            sourceUID = p.uid
            MIDIPortConnectSource(inPort, p.src, nil)
        } catch {
            // Nothing is attached, so there is nothing to disconnect. The next change retries.
            handle = nil
            sourceUID = nil
        }
    }

    private func receive(_ list: UnsafePointer<MIDIPacketList>) {
        lock.lock()
        let h = handle
        lock.unlock()
        guard let h else { return }
        var packet = list.pointee.packet
        for _ in 0..<list.pointee.numPackets {
            let length = Int(packet.length)
            let bytes = withUnsafeBytes(of: &packet.data) { Data($0.prefix(length)) }
            h.feed(bytes: bytes)
            packet = MIDIPacketNext(&packet).pointee
        }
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
        guard !bytes.isEmpty else { return }
        var buffer = [UInt8](repeating: 0, count: bytes.count + 256)
        buffer.withUnsafeMutableBytes { raw in
            let list = raw.baseAddress!.assumingMemoryBound(to: MIDIPacketList.self)
            let first = MIDIPacketListInit(list)
            let added = bytes.withUnsafeBytes { src in
                MIDIPacketListAdd(list, raw.count, first, 0, bytes.count, src.baseAddress!.assumingMemoryBound(to: UInt8.self))
            }
            if added != nil { MIDISend(port, destination, list) }
        }
    }
}
