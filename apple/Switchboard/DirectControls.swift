// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import SwiftUI

// A device's own list of controls, for the generic drivers (osc, udp, tcp, http, mqtt,
// websocket). Fields follow spec/generic-drivers.md. The list is saved with the device and
// handed to the core as JSON; the core checks it and names any mistake when connecting.

/// One choice of a "choice from a list" control.
struct SavedOption: Codable, Identifiable, Equatable {
    let uid = UUID()
    var name = ""
    /// What {value} becomes for this choice. Empty means the choice's key.
    var value = ""
    /// A whole message for this choice, used instead of the control's own.
    var send = ""

    enum CodingKeys: String, CodingKey { case name, value, send }
    var id: UUID { uid }
}

struct SavedControl: Codable, Identifiable, Equatable {
    let uid = UUID()
    var id: UUID { uid }
    /// Lowercase letters, digits and hyphens. Made from the name when the device is saved.
    var slugId = ""
    var name = ""
    var kind = "trigger"
    var send = ""
    var sendOn = ""
    var sendOff = ""
    var request = ""
    var read = ""
    var pattern = ""
    var body = ""
    var unit = ""
    var min = ""
    var max = ""
    var step = ""
    var on = ""
    var off = ""
    var readonly = false
    var confirm = false
    var options: [SavedOption] = []
    /// Fields of a pasted profile that the edit screen does not show, such as scale, offset and
    /// osc_type, as a JSON object. Without them the control would send the wrong values.
    var extra = ""

    enum CodingKeys: String, CodingKey {
        case slugId = "id", name, kind, send, sendOn, sendOff, request, read, pattern, body, unit, min, max, step, on, off, readonly, confirm, options, extra
    }

    static let kinds = ["trigger", "toggle", "level", "number", "enum", "text"]
    static let units = ["", "db", "percent", "hz", "ms", "pan", "none"]

    static func kindTitle(_ k: String) -> String {
        switch k {
        case "trigger": "Button, an action"
        case "toggle": "Switch, on or off"
        case "level": "Level in decibels"
        case "number": "Number"
        case "enum": "Choice from a list"
        case "text": "Text"
        default: k
        }
    }

    static func unitTitle(_ u: String) -> String {
        switch u {
        case "": "Not set"
        case "db": "Decibels"
        case "percent": "Percent"
        case "hz": "Hertz"
        case "ms": "Milliseconds"
        case "pan": "Pan"
        case "none": "No unit"
        default: u
        }
    }

    /// What a row reads: the name, then the kind.
    var spoken: String { "\(name.isEmpty ? "Unnamed control" : name), \(Self.kindTitle(kind))" }

    /// The control as the core's JSON, or the first thing wrong with it, in plain words.
    func json() -> Result<[String: Any], ControlProblem> {
        let n = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if n.isEmpty { return .failure(ControlProblem("Give every control a name.")) }
        var d = (try? JSONSerialization.jsonObject(with: Data(extra.utf8)) as? [String: Any]) ?? [:]
        d["id"] = slugId
        d["name"] = n
        d["kind"] = kind
        let text: [(String, String)] = [
            ("send", send), ("send_on", sendOn), ("send_off", sendOff), ("request", request),
            ("read", read), ("pattern", pattern), ("body", body),
        ]
        for (k, v) in text where !v.trimmingCharacters(in: .whitespaces).isEmpty { d[k] = v }
        if kind == "level" || kind == "number", !unit.isEmpty { d["unit"] = unit }
        if kind == "toggle" {
            if !on.isEmpty { d["on"] = on }
            if !off.isEmpty { d["off"] = off }
        }
        if kind == "level" || kind == "number" {
            for (k, v) in [("min", min), ("max", max), ("step", step)] {
                let t = v.trimmingCharacters(in: .whitespaces)
                if t.isEmpty { continue }
                // Double also reads "inf" and "nan", which JSON cannot hold and would crash on.
                guard let x = Double(t), x.isFinite else {
                    return .failure(ControlProblem("\(n): the \(k) is not a number."))
                }
                d[k] = x
            }
        }
        if kind == "enum" {
            if options.count < 2 { return .failure(ControlProblem("\(n): add at least two choices.")) }
            var seen = Set<String>()
            var list: [[String: Any]] = []
            for o in options {
                let on = o.name.trimmingCharacters(in: .whitespacesAndNewlines)
                if on.isEmpty { return .failure(ControlProblem("\(n): give every choice a name.")) }
                var key = DirectDeviceStore.slug(on)
                var i = 2
                while seen.contains(key) { key = "\(DirectDeviceStore.slug(on))-\(i)"; i += 1 }
                seen.insert(key)
                var e: [String: Any] = ["key": key, "name": on]
                if !o.value.isEmpty { e["value"] = o.value }
                if !o.send.isEmpty { e["send"] = o.send }
                list.append(e)
            }
            d["options"] = list
        }
        if readonly { d["readonly"] = true }
        if confirm { d["confirm"] = true }
        return .success(d)
    }
}

// Saved lists outlive app versions, so a missing key means the default, not an unreadable list.
// In extensions, so the plain initialisers stay.
extension SavedOption {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init()
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? name
        value = try c.decodeIfPresent(String.self, forKey: .value) ?? value
        send = try c.decodeIfPresent(String.self, forKey: .send) ?? send
    }
}

extension SavedControl {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init()
        func text(_ key: CodingKeys, _ fallback: String) throws -> String {
            try c.decodeIfPresent(String.self, forKey: key) ?? fallback
        }
        slugId = try text(.slugId, slugId)
        name = try text(.name, name)
        kind = try text(.kind, kind)
        send = try text(.send, send)
        sendOn = try text(.sendOn, sendOn)
        sendOff = try text(.sendOff, sendOff)
        request = try text(.request, request)
        read = try text(.read, read)
        pattern = try text(.pattern, pattern)
        body = try text(.body, body)
        unit = try text(.unit, unit)
        min = try text(.min, min)
        max = try text(.max, max)
        step = try text(.step, step)
        on = try text(.on, on)
        off = try text(.off, off)
        readonly = try c.decodeIfPresent(Bool.self, forKey: .readonly) ?? readonly
        confirm = try c.decodeIfPresent(Bool.self, forKey: .confirm) ?? confirm
        options = try c.decodeIfPresent([SavedOption].self, forKey: .options) ?? options
        extra = try text(.extra, extra)
    }
}

extension SavedControl {
    /// A control from one entry of a profile's "controls" list, the same fields the core reads.
    /// Numbers become the text the edit screen shows, and fields it does not show are kept in
    /// `extra`. Nothing here checks values: the core's profile report has already done that.
    init(profile d: [String: Any]) {
        func text(_ key: String) -> String {
            switch d[key] {
            case let s as String: return s
            case let n as NSNumber: return n === kCFBooleanTrue || n === kCFBooleanFalse ? "" : n.stringValue
            default: return ""
            }
        }
        let shown: Set = ["id", "name", "kind", "send", "send_on", "send_off", "request", "read", "pattern", "body",
                          "unit", "min", "max", "step", "on", "off", "readonly", "confirm", "options"]
        let rest = d.filter { !shown.contains($0.key) && !($0.value is NSNull) }
        if !rest.isEmpty, let data = try? JSONSerialization.data(withJSONObject: rest, options: [.sortedKeys]) {
            extra = String(decoding: data, as: UTF8.self)
        }
        slugId = text("id")
        name = text("name")
        kind = text("kind").isEmpty ? "trigger" : text("kind")
        send = text("send"); sendOn = text("send_on"); sendOff = text("send_off")
        request = text("request"); read = text("read"); pattern = text("pattern"); body = text("body")
        unit = text("unit"); min = text("min"); max = text("max"); step = text("step")
        on = text("on"); off = text("off")
        readonly = (d["readonly"] as? Bool) ?? false
        confirm = (d["confirm"] as? Bool) ?? false
        options = ((d["options"] as? [[String: Any]]) ?? []).map { o in
            var option = SavedOption()
            option.name = (o["name"] as? String) ?? (o["key"] as? String) ?? ""
            if let v = o["value"] { option.value = v is String ? (v as! String) : "\(v)" }
            option.send = (o["send"] as? String) ?? ""
            return option
        }
    }
}

struct ControlProblem: Error {
    let text: String
    init(_ text: String) { self.text = text }
}

enum DirectControls {
    /// Gives every control without an ID one made from its name, unique in the list.
    static func withIds(_ list: [SavedControl]) -> [SavedControl] {
        var out = list
        var used = Set(list.map(\.slugId).filter { !$0.isEmpty })
        for i in out.indices where out[i].slugId.isEmpty {
            let base = DirectDeviceStore.slug(out[i].name)
            var id = base
            var n = 2
            while used.contains(id) { id = "\(base)-\(n)"; n += 1 }
            used.insert(id)
            out[i].slugId = id
        }
        return out
    }

    /// The list as JSON text for the core, empty for none. The first mistake is returned instead.
    static func jsonText(_ list: [SavedControl]) -> Result<String, ControlProblem> {
        if list.isEmpty { return .success("") }
        var items: [[String: Any]] = []
        for c in withIds(list) {
            switch c.json() {
            case let .success(d): items.append(d)
            case let .failure(e): return .failure(e)
            }
        }
        guard let data = try? JSONSerialization.data(withJSONObject: items, options: [.sortedKeys]),
              let text = String(data: data, encoding: .utf8) else {
            return .failure(ControlProblem("The controls could not be written."))
        }
        return .success(text)
    }

    /// What the send and request fields are called for a driver.
    static func sendTitle(_ driver: String) -> (send: String, example: String) {
        switch driver {
        case "osc": ("OSC address to send to", "For example /light/1/on")
        case "http": ("Method and path to send", "For example POST /api/volume")
        case "mqtt": ("Topic to send to", "For example home/lamp/set")
        default: ("Message to send", "For example POWR 1")
        }
    }

    static func requestTitle(_ driver: String) -> (title: String, example: String) {
        switch driver {
        case "osc": ("OSC address that asks for the value", "For example /light/1/get")
        case "http": ("Method and path that asks for the value", "For example GET /api/volume")
        case "mqtt": ("Topic that asks for the value", "For example home/lamp/get")
        default: ("Message that asks for the value", "For example POWR ?")
        }
    }
}

/// Everything about one control. Changes are kept in the device being edited; they are saved
/// with the device.
struct DirectControlEditView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var model
    @Binding var control: SavedControl
    let driver: String
    let remove: () -> Void
    @State private var confirmRemove = false

    private func field(_ title: String, _ example: String, _ text: Binding<String>, id: String, url: Bool = true) -> some View {
        TextField(title, text: text, prompt: Text(example), axis: .vertical)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .accessibilityIdentifier(id)
    }

    var body: some View {
        let send = DirectControls.sendTitle(driver)
        let req = DirectControls.requestTitle(driver)
        Form {
            Section {
                TextField("Name, as it is spoken", text: $control.name, prompt: Text("For example Stage lights on"), axis: .vertical)
                    .accessibilityIdentifier("controlName")
                Picker("Kind", selection: $control.kind) {
                    ForEach(SavedControl.kinds, id: \.self) { Text(SavedControl.kindTitle($0)).tag($0) }
                }
                .accessibilityIdentifier("controlKind")
            } header: {
                SectionHeader("The control")
            }
            Section {
                if control.kind == "toggle" {
                    field("Message that turns it on", send.example, $control.sendOn, id: "controlSendOn")
                    field("Message that turns it off", send.example, $control.sendOff, id: "controlSendOff")
                    SectionNote("Or leave both empty and fill in the single message below, where {value} becomes the device's word for on or off.")
                }
                field(send.send, send.example, $control.send, id: "controlSend")
                if driver == "http" || driver == "mqtt" {
                    field("Body or payload", "For example {\"volume\": {value}}", $control.body, id: "controlBody")
                }
            } header: {
                SectionHeader("What to send")
            }
            if control.kind == "level" || control.kind == "number" {
                Section {
                    Picker("Unit", selection: $control.unit) {
                        ForEach(SavedControl.units, id: \.self) { Text(SavedControl.unitTitle($0)).tag($0) }
                    }
                    .accessibilityIdentifier("controlUnit")
                    field("Lowest value", "For example 0", $control.min, id: "controlMin")
                        .keyboardType(.numbersAndPunctuation)
                    field("Highest value", "For example 100", $control.max, id: "controlMax")
                        .keyboardType(.numbersAndPunctuation)
                    field("Size of one step", "For example 1", $control.step, id: "controlStep")
                        .keyboardType(.numbersAndPunctuation)
                } header: {
                    SectionHeader("Range")
                }
            }
            if control.kind == "toggle" {
                Section {
                    field("The device's word for on", "For example 1 or ON", $control.on, id: "controlOn")
                    field("The device's word for off", "For example 0 or OFF", $control.off, id: "controlOff")
                } header: {
                    SectionHeader("States")
                }
            }
            if control.kind == "enum" {
                Section {
                    ForEach(Array($control.options.enumerated()), id: \.element.id) { index, $option in
                        VStack(alignment: .leading, spacing: 8) {
                            TextField("Name of choice \(index + 1)", text: $option.name, prompt: Text("For example Input 2"), axis: .vertical)
                                .accessibilityIdentifier("optionName \(index + 1)")
                            field("What {value} becomes", "Leave empty to use the name", $option.value, id: "optionValue \(index + 1)")
                            field("Whole message for this choice", "Leave empty to use the control's message", $option.send, id: "optionSend \(index + 1)")
                            Button("Remove choice \(index + 1)", role: .destructive) {
                                control.options.removeAll { $0.id == option.id }
                            }
                            .accessibilityIdentifier("removeOption \(index + 1)")
                        }
                    }
                    Button("Add a choice") { control.options.append(SavedOption()) }
                        .accessibilityIdentifier("addOption")
                } header: {
                    SectionHeader("Choices")
                }
            }
            if control.kind != "trigger" {
                Section {
                    field(req.title, req.example, $control.request, id: "controlRequest")
                    if driver == "osc" || driver == "mqtt" {
                        field(driver == "osc" ? "OSC address the answer comes from" : "Topic the value comes back on", "Leave empty for the same as the one above", $control.read, id: "controlRead")
                    }
                    field("Pattern that finds the value", "For example ^VOL=(\\d+) or /audio/volume", $control.pattern, id: "controlPattern")
                    SectionNote("Without a request and a pattern, the control only sends. For TCP, UDP and WebSocket a message that does not match the pattern is ignored.")
                } header: {
                    SectionHeader("Reading the value back")
                }
            }
            Section {
                Toggle("Cannot be changed from the app", isOn: $control.readonly)
                    .accessibilityIdentifier("controlReadonly")
                Toggle("Ask before using", isOn: $control.confirm)
                    .accessibilityIdentifier("controlConfirm")
            } header: {
                SectionHeader("Safety")
            }
            Section {
                Button("Done") { dismiss() }
                    .accessibilityIdentifier("doneControl")
                Button("Remove this control", role: .destructive) { confirmRemove = true }
                    .accessibilityIdentifier("removeControl")
            }
        }
        .navigationTitle(control.name.isEmpty ? "New control" : control.name)
        .confirmationDialog("Remove \(control.name.isEmpty ? "this control" : control.name)?", isPresented: $confirmRemove, titleVisibility: .visible) {
            Button("Remove", role: .destructive) {
                model.announcer.say("Removed \(control.name.isEmpty ? "the control" : control.name).")
                remove()
                dismiss()
            }
            Button("Cancel", role: .cancel) {}
        }
    }
}
