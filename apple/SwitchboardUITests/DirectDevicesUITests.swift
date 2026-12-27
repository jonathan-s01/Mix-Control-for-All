// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import XCTest

/// "Devices without a server": add several devices of different drivers, connect to all of them,
/// and hear which one failed. None of these tests needs a server; the devices are pretend
/// addresses on this Mac (UDP accepts anything, nothing listens on TCP port 1).
final class DirectDevicesUITests: XCTestCase {
    override func setUp() {
        // A time limit, not a retry: a test stuck waiting for the app to go idle stops after this long.
        // Enforced when test timeouts are on: xcodebuild ... -test-timeouts-enabled YES (see the README).
        executionTimeAllowance = 360
        continueAfterFailure = false
    }

    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments += ["-layout", "compact", "-resetKiosk", "-resetDirectDevices"]
        app.launch()
        return app
    }

    /// Xcode's accessibility audit, naming the element at fault. Two checks that misfire on long
    /// forms are left out, as in the main UI tests.
    private func audit(_ app: XCUIApplication) throws {
        // Contrast runs on its own: in one pass with the text-size checks, which resize the text
        // while they run, it sometimes flags plain buttons that measure well above the limit.
        // The keyboard covers part of the form, and the audit measures its pixels, not the
        // button's: it flags the button under it. Put the keyboard away, as a person would to read.
        var tries = 0
        while app.keyboards.count > 0, tries < 3 {
            let hide = app.keyboards.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'hide keyboard' OR label CONTAINS[c] 'dismiss'")).firstMatch
            if hide.exists { hide.tap() } else { app.keyboards.buttons["return"].firstMatch.tap() }
            sleep(1)
            tries += 1
        }
        XCTAssertEqual(app.keyboards.count, 0, "The keyboard would not go away.")
        let rest = XCUIAccessibilityAuditType.all.subtracting([.dynamicType, .elementDetection, .contrast])
        for types in [XCUIAccessibilityAuditType.contrast, rest] {
            try app.performAccessibilityAudit(for: types) { issue in
                // A row only partly on screen has too few pixels to judge; it passes once scrolled to.
                if issue.auditType == .contrast, let frame = issue.element?.frame,
                   frame.maxY > app.windows.firstMatch.frame.maxY { return true }
                XCTFail("\(issue.compactDescription) Element: \(issue.element?.debugDescription.prefix(300) ?? "none")")
                return true
            }
        }
    }

    private func any(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    private func openList(_ app: XCUIApplication) {
        let link = any(app, "directDevices")
        XCTAssertTrue(link.waitForExistence(timeout: 10), "The Devices without a server row did not appear.")
        link.tap()
        XCTAssertTrue(any(app, "addDevice").waitForExistence(timeout: 5))
    }

    private func choose(_ app: XCUIApplication, picker: String, option: String) {
        let p = any(app, picker)
        XCTAssertTrue(p.waitForExistence(timeout: 5), "No \(picker) picker.")
        p.tap()
        let item = app.buttons[option].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5), "No option \(option).")
        item.tap()
    }

    /// Long forms draw only the rows near the screen, so scroll until the element exists.
    @discardableResult
    private func reveal(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        let e = any(app, id)
        for i in 0..<14 where !e.exists || !e.isHittable {
            if i < 7 { app.swipeUp() } else { app.swipeDown() }
        }
        return e
    }

    private func fill(_ app: XCUIApplication, _ id: String, _ text: String) {
        let f = reveal(app, id)
        XCTAssertTrue(f.waitForExistence(timeout: 5), "No field \(id).")
        f.tap()
        f.typeText(text)
    }

    private func add(_ app: XCUIApplication, driver: String, name: String, address: String, profile: String? = nil, secret: String? = nil) {
        any(app, "addDevice").tap()
        XCTAssertTrue(any(app, "deviceName").waitForExistence(timeout: 5))
        choose(app, picker: "driver", option: driver)
        fill(app, "deviceName", name)
        fill(app, "deviceAddress", address)
        if let profile { choose(app, picker: "deviceProfile", option: profile) }
        if let secret { fill(app, "deviceSecret", secret) }
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "addDevice").waitForExistence(timeout: 5), "Did not return to the list after saving.")
    }

    func testNameIsRequiredAndRemoveWorks() throws {
        let app = launch()
        openList(app)
        XCTAssertTrue(any(app, "noDevices").exists)
        any(app, "addDevice").tap()
        XCTAssertTrue(any(app, "saveDevice").waitForExistence(timeout: 5))
        reveal(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5), "No message about the missing name.")
        XCTAssertTrue(problem.label.contains("name"), problem.label)

        fill(app, "deviceName", "Stage lights")
        fill(app, "deviceAddress", "127.0.0.1:9000")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device stage-lights").waitForExistence(timeout: 5))
        XCTAssertFalse(any(app, "noDevices").exists)
        XCTAssertTrue(any(app, "device stage-lights").label.contains("Stage lights"))

        any(app, "device stage-lights").tap()
        XCTAssertTrue(any(app, "removeDevice").waitForExistence(timeout: 5))
        any(app, "removeDevice").tap()
        let confirm = app.buttons["Remove"].firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5))
        confirm.tap()
        XCTAssertTrue(any(app, "noDevices").waitForExistence(timeout: 5), "The device was not removed.")
    }

    func testSeveralDevicesConnectAndTheDeadOneIsNamed() throws {
        let app = launch()
        openList(app)
        add(app, driver: "Open Sound Control", name: "Cue lights", address: "127.0.0.1:9000", profile: "qlab")
        add(app, driver: "Raw TCP", name: "Dead projector", address: "127.0.0.1:1", profile: "pjlink-projector", secret: "projector-password")
        XCTAssertTrue(any(app, "device cue-lights").exists)
        XCTAssertTrue(any(app, "device dead-projector").exists)
        let connect = any(app, "connectDevices")
        XCTAssertTrue(connect.label.contains("2 devices"), connect.label)
        // The list and the edit screen pass the accessibility audit.
        try audit(app)
        connect.tap()

        let problem = any(app, "directProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 30), "The sidebar did not name the device that failed.")
        XCTAssertTrue(problem.label.contains("Dead projector"), problem.label)
        let status = any(app, "deviceStatus")
        XCTAssertTrue(status.waitForExistence(timeout: 5), "The reachable device is missing.")
        XCTAssertTrue(status.label.contains("Cue lights"), status.label)
    }

    func testNothingReachableSaysSo() throws {
        let app = launch()
        openList(app)
        add(app, driver: "Raw TCP", name: "Dead projector", address: "127.0.0.1:1", profile: "pjlink-projector")
        any(app, "connectDevices").tap()
        let error = any(app, "error")
        XCTAssertTrue(error.waitForExistence(timeout: 30), "No message when no device could be reached.")
        XCTAssertTrue(error.label.contains("Dead projector"), error.label)
    }

    private func startDevice(_ app: XCUIApplication, driver: String, name: String, address: String) {
        any(app, "addDevice").tap()
        XCTAssertTrue(any(app, "deviceName").waitForExistence(timeout: 5))
        choose(app, picker: "driver", option: driver)
        fill(app, "deviceName", name)
        fill(app, "deviceAddress", address)
    }

    private func addControl(_ app: XCUIApplication, name: String, kind: String? = nil, fields: [(String, String)] = []) {
        let add = any(app, "addControl")
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        add.tap()
        XCTAssertTrue(any(app, "controlName").waitForExistence(timeout: 5))
        fill(app, "controlName", name)
        if let kind { choose(app, picker: "controlKind", option: kind) }
        for (id, text) in fields { fill(app, id, text) }
        any(app, "doneControl").tap()
        XCTAssertTrue(any(app, "addControl").waitForExistence(timeout: 5), "Did not return to the device after Done.")
    }

    // MARK: Pasting a profile

    private func exampleProfile() throws -> String {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: root.appendingPathComponent("docs/ai-profiles/examples/simple-osc-player.json"), encoding: .utf8)
    }

    /// Starts an OSC device and pastes `text` through the Paste sheet.
    private func pasteProfile(_ app: XCUIApplication, _ text: String) {
        UIPasteboard.general.string = text
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Pasted player", address: "127.0.0.1")
        let button = any(app, "pasteProfile")
        var tries = 0
        while tries < 8, !(button.exists && button.isHittable) { app.swipeUp(); tries += 1 }
        XCTAssertTrue(button.isHittable, "Paste a profile is not reachable.")
        button.tap()
        let paste = app.buttons["pasteFromClipboard"]
        XCTAssertTrue(paste.waitForExistence(timeout: 5), "The paste sheet did not appear.")
        paste.tap()
    }

    func testPasteAGoodProfileFillsInTheControls() throws {
        let app = launch()
        pasteProfile(app, try exampleProfile())
        let volume = any(app, "control Volume")
        XCTAssertTrue(volume.waitForExistence(timeout: 10), "The profile's controls did not appear.")
        for name in ["Mute", "Play", "Stop"] { XCTAssertTrue(any(app, "control \(name)").exists, "No \(name) control.") }
        XCTAssertFalse(any(app, "noControls").exists)
        // Warnings, if any, are shown but do not stop it.
        let done = app.buttons["importProblemDone"]
        if done.waitForExistence(timeout: 2) { done.tap() }
        // The port came across, and Save keeps the controls.
        XCTAssertEqual(any(app, "deviceAddress").value as? String, "127.0.0.1:8000")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device pasted-player").waitForExistence(timeout: 5))
        any(app, "device pasted-player").tap()
        XCTAssertTrue(any(app, "control Volume").waitForExistence(timeout: 5), "The controls were not saved.")
    }

    func testPasteABrokenProfileShowsAndCopiesTheErrors() throws {
        let app = launch()
        let broken = try exampleProfile().replacingOccurrences(of: "\"kind\": \"toggle\"", with: "\"kind\": \"togglee\"")
        XCTAssertNotEqual(broken, try exampleProfile(), "The example no longer has a toggle; update this test.")
        pasteProfile(app, broken)
        let text = app.staticTexts["importProblemText"]
        XCTAssertTrue(text.waitForExistence(timeout: 10), "The error sheet did not appear.")
        XCTAssertTrue(text.label.contains("togglee"), "The errors do not name the problem: \(text.label)")
        XCTAssertTrue(app.staticTexts["Profile not imported"].exists, "The sheet has the wrong title.")
        let copy = app.buttons["copyImportErrors"]
        XCTAssertEqual(copy.label, "Copy errors")
        XCTAssertGreaterThanOrEqual(copy.frame.height, 44)
        copy.tap()
        // The copied report, pasted into the device name.
        app.buttons["importProblemDone"].tap()
        XCTAssertTrue(text.waitForNonExistence(timeout: 5))
        XCTAssertFalse(any(app, "control Volume").exists, "A broken profile filled in controls.")
        XCTAssertTrue(any(app, "noControls").exists)
        let name = any(app, "deviceName")
        name.tap()
        app.typeKey("a", modifierFlags: .command)
        app.typeKey(XCUIKeyboardKey.delete.rawValue, modifierFlags: [])
        app.typeKey("v", modifierFlags: .command)
        let pasted = (name.value as? String) ?? ""
        XCTAssertTrue(pasted.hasPrefix("Switchboard did not accept the profile."), "Copied: \(pasted.prefix(200))")
        XCTAssertTrue(pasted.contains("togglee"), "The copied report does not name the problem.")
    }

    /// Receives UDP datagrams on 127.0.0.1 for a test, with a plain BSD socket.
    private final class UDPListener {
        let fd: Int32
        let port: UInt16
        init?() {
            let fd = socket(AF_INET, SOCK_DGRAM, 0)
            guard fd >= 0 else { return nil }
            var addr = sockaddr_in()
            addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
            addr.sin_family = sa_family_t(AF_INET)
            addr.sin_port = 0
            addr.sin_addr.s_addr = inet_addr("127.0.0.1")
            let bound = withUnsafePointer(to: &addr) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
            }
            guard bound == 0 else { close(fd); return nil }
            var len = socklen_t(MemoryLayout<sockaddr_in>.size)
            var got = sockaddr_in()
            _ = withUnsafeMutablePointer(to: &got) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &len) }
            }
            self.fd = fd
            port = UInt16(bigEndian: got.sin_port)
            var tv = timeval(tv_sec: 0, tv_usec: 200_000)
            setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        }
        deinit { close(fd) }
        /// Every datagram that arrives within `seconds`.
        func collect(for seconds: TimeInterval) -> [[UInt8]] {
            var out: [[UInt8]] = []
            let end = Date().addingTimeInterval(seconds)
            var buf = [UInt8](repeating: 0, count: 2048)
            while Date() < end {
                let n = recv(fd, &buf, buf.count, 0)
                if n > 0 { out.append(Array(buf[0 ..< n])) }
            }
            return out
        }
    }

    /// A pasted number control with scale 0.01 and osc_type f sends the scaled value. The edit
    /// screen shows neither field, so they travel in the control's `extra`; without it the
    /// device would get 50, not 0.5.
    func testPastedScaleAndOscTypeReachTheDevice() throws {
        let udp = try XCTUnwrap(UDPListener(), "Could not open a UDP port.")
        let profile = """
        {"name": "Scaled", "driver": "osc", "port": \(udp.port), "controls": [
          {"id": "pct", "name": "Percent", "kind": "number", "send": "/pct",
           "min": 0, "max": 100, "step": 50, "scale": 0.01, "osc_type": "f"}]}
        """
        let app = launch()
        pasteProfile(app, profile)
        let done = app.buttons["importProblemDone"]
        if done.waitForExistence(timeout: 2) { done.tap() }
        XCTAssertTrue(any(app, "control Percent").waitForExistence(timeout: 10), "The control did not come across.")
        reveal(app, "saveDevice").tap()
        let connect = any(app, "connectDevices")
        XCTAssertTrue(connect.waitForExistence(timeout: 5))
        connect.tap()
        // A new device has no value to step from, so enter one: 50 percent, which the profile's
        // scale of 0.01 turns into 0.5 on the wire.
        let row = any(app, "control c/pct")
        XCTAssertTrue(row.waitForExistence(timeout: 30), "The connected control did not appear.")
        _ = udp.collect(for: 0.5)
        row.tap()
        let entry = app.textFields["entry"]
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "The entry sheet did not open.")
        entry.tap()
        entry.typeText("50")
        app.buttons["Set"].tap()
        let all = udp.collect(for: 3)
        let packets = all.filter { $0.starts(with: Array("/pct".utf8)) }
        let packet = try XCTUnwrap(packets.last, "No /pct packet arrived. Got \(all.count) packets: \(all.map { String(decoding: $0.prefix(16), as: UTF8.self) })")
        // "/pct" padded to 8 bytes, ",f" padded to 4, then a big-endian float.
        XCTAssertEqual(Array(packet[8 ..< 12]), Array(",f\0\0".utf8), "Not sent as a float: \(packet)")
        let bits = packet[12 ..< 16].reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
        let value = Float(bitPattern: bits)
        XCTAssertEqual(value, 0.5, accuracy: 0.0001, "The value was not scaled: \(value)")
    }

    /// A choice control on a control page: long choices, picking one goes back to the page, the
    /// row says the choice, the device gets the choice's value, and reopening marks it selected.
    func testChoiceControlOnAControlPageSetsTheDeviceAndMarksTheChoice() throws {
        let udp = try XCTUnwrap(UDPListener(), "Could not open a UDP port.")
        let first = "First source, the long name of the first input"
        let second = "Second source, the even longer name of the second input"
        let profile = """
        {"name": "Switcher", "driver": "osc", "port": \(udp.port), "controls": [
          {"id": "src", "name": "Source", "kind": "enum", "send": "/src",
           "options": [{"key": "a", "name": "\(first)", "value": "1"}, {"key": "b", "name": "\(second)", "value": "2"}]}]}
        """
        let app = launch()
        pasteProfile(app, profile)
        let done = app.buttons["importProblemDone"]
        if done.waitForExistence(timeout: 2) { done.tap() }
        XCTAssertTrue(any(app, "control Source").waitForExistence(timeout: 10), "The control did not come across.")
        reveal(app, "saveDevice").tap()
        let connect = any(app, "connectDevices")
        XCTAssertTrue(connect.waitForExistence(timeout: 5))
        connect.tap()
        let row = any(app, "control c/src")
        XCTAssertTrue(row.waitForExistence(timeout: 30), "The connected control did not appear.")
        _ = udp.collect(for: 0.5)

        // No value from the device yet: the row says so, not nothing.
        let before = row.value as? String ?? ""
        XCTAssertFalse(before.isEmpty, "A choice with no value reads as empty to VoiceOver.")
        XCTAssertFalse(before == first || before == second, "No choice was made yet: \(before)")
        row.tap()
        // "unknown" is not something to choose: only the two choices are listed.
        XCTAssertTrue(app.buttons[first].waitForExistence(timeout: 5), "The first choice is not listed.")
        XCTAssertTrue(app.buttons[second].exists, "The second choice is not listed.")
        XCTAssertFalse(app.buttons["unknown"].exists, "A value that is not a choice is listed.")
        XCTAssertFalse(app.buttons[first].isSelected || app.buttons[second].isSelected, "A choice is marked before any was made.")
        XCTAssertGreaterThanOrEqual(app.buttons[second].frame.height, 44)
        app.buttons[second].tap()

        // Back on the page, saying the choice, and the device was told its value (2, as an integer).
        XCTAssertTrue(row.waitForExistence(timeout: 5), "Did not return to the page.")
        XCTAssertTrue(app.buttons[second].waitForNonExistence(timeout: 5), "The list is still open.")
        let after = NSPredicate(format: "value == %@", second)
        expectation(for: after, evaluatedWith: row)
        waitForExpectations(timeout: 10)
        let all = udp.collect(for: 3)
        let packet = try XCTUnwrap(all.last { $0.starts(with: Array("/src".utf8)) }, "No /src packet arrived. Got \(all.count) packets.")
        XCTAssertEqual(Array(packet[8 ..< 12]), Array(",i\0\0".utf8), "Not sent as an integer: \(packet)")
        XCTAssertEqual(Array(packet[12 ..< 16]), [0, 0, 0, 2], "The wrong value arrived: \(packet)")

        // Opened again, the chosen row is marked and the other is not.
        row.tap()
        XCTAssertTrue(app.buttons[second].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons[second].isSelected, "The chosen row is not marked selected.")
        XCTAssertFalse(app.buttons[first].isSelected, "The other row is marked selected.")
        app.buttons[second].tap()
        XCTAssertTrue(row.waitForExistence(timeout: 5))
    }

    func testControlsAreSavedWithTheDeviceAndAppearWhenConnected() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Desk lamp", address: "127.0.0.1:9000")
        XCTAssertTrue(any(app, "noControls").waitForExistence(timeout: 5))
        addControl(app, name: "Lamp", kind: "Switch, on or off", fields: [("controlSendOn", "/lamp/on"), ("controlSendOff", "/lamp/off")])
        addControl(app, name: "Cue go", fields: [("controlSend", "/cue/go")])
        addControl(app, name: "Brightness", kind: "Number", fields: [("controlSend", "/lamp/level"), ("controlMin", "0"), ("controlMax", "100")])
        XCTAssertTrue(any(app, "control Lamp").exists)
        XCTAssertFalse(any(app, "noControls").exists)
        try audit(app)
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device desk-lamp").waitForExistence(timeout: 5))

        // Open it again: the controls were saved.
        any(app, "device desk-lamp").tap()
        XCTAssertTrue(any(app, "control Lamp").waitForExistence(timeout: 5), "The saved control is missing.")
        XCTAssertTrue(any(app, "control Brightness").exists)
        // Open a control: its fields hold what was typed.
        any(app, "control Brightness").tap()
        let max = any(app, "controlMax")
        XCTAssertTrue(max.waitForExistence(timeout: 5))
        XCTAssertEqual(max.value as? String, "100")
        any(app, "doneControl").tap()
        // Remove one.
        any(app, "control Cue go").tap()
        any(app, "removeControl").tap()
        app.buttons["Remove"].firstMatch.tap()
        XCTAssertTrue(any(app, "addControl").waitForExistence(timeout: 5))
        XCTAssertFalse(any(app, "control Cue go").exists, "The control was not removed.")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "connectDevices").waitForExistence(timeout: 5))
        any(app, "connectDevices").tap()
        let lamp = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS[c] 'Lamp'")).firstMatch
        XCTAssertTrue(lamp.waitForExistence(timeout: 30), "The device's own controls did not appear once connected.")
    }

    func testControlProblemsAreSpokenBeforeSaving() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Desk lamp", address: "127.0.0.1:9000")
        addControl(app, name: "Brightness", kind: "Number", fields: [("controlSend", "/lamp/level"), ("controlMin", "low")])
        reveal(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5), "No message about the bad number.")
        XCTAssertTrue(problem.label.contains("not a number"), problem.label)
        XCTAssertTrue(problem.label.contains("Brightness"), problem.label)
    }

    /// "inf" reads as a number but cannot be written as JSON. It crashed the app.
    func testEndlessNumberIsRefusedNotACrash() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Desk lamp", address: "127.0.0.1:9000")
        addControl(app, name: "Brightness", kind: "Number", fields: [("controlSend", "/lamp/level"), ("controlMax", "inf")])
        reveal(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5), "No message about the endless number.")
        XCTAssertTrue(problem.label.contains("not a number"), problem.label)
    }

    func testChoiceControlNeedsChoices() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "HTTP", name: "Box", address: "127.0.0.1:8080")
        addControl(app, name: "Input", kind: "Choice from a list", fields: [("controlSend", "POST /input")])
        reveal(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5))
        XCTAssertTrue(problem.label.contains("choice"), problem.label)
        any(app, "control Input").tap()
        any(app, "addOption").tap()
        fill(app, "optionName 1", "Input 2")
        fill(app, "optionValue 1", "2")
        any(app, "doneControl").tap()
        reveal(app, "saveDevice").tap()
        // The core needs two, so one is refused here and not later, when connecting.
        XCTAssertTrue(problem.waitForExistence(timeout: 5))
        XCTAssertTrue(problem.label.contains("two choices"), problem.label)
        any(app, "control Input").tap()
        any(app, "addOption").tap()
        fill(app, "optionName 2", "Input 3")
        any(app, "doneControl").tap()
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device box").waitForExistence(timeout: 5), "A control with two choices should save.")
    }

    // MARK: Settings for the whole device

    private func problemText(_ app: XCUIApplication) -> String {
        let p = any(app, "deviceProblem")
        XCTAssertTrue(p.waitForExistence(timeout: 5), "No message was spoken or shown.")
        return p.label
    }

    func testOptionsShowOnlyWhatAppliesAndAreChecked() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Lamp", address: "127.0.0.1:9000")
        XCTAssertTrue(any(app, "optListen").waitForExistence(timeout: 5), "OSC has a port to listen on.")
        XCTAssertTrue(any(app, "optFraming").exists)
        XCTAssertFalse(any(app, "optPath").exists, "OSC has no path.")
        XCTAssertFalse(any(app, "optDelimiter").exists, "OSC has no delimiter.")
        fill(app, "optPoll", "50")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(problemText(app).contains("100"), "The poll rate has a minimum.")
        let poll = any(app, "optPoll")
        poll.tap()
        poll.clearAndType("500")
        fill(app, "optListen", "70000")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(problemText(app).contains("65535"))
        let listen = any(app, "optListen")
        listen.tap()
        listen.clearAndType("9001")
        choose(app, picker: "optFraming", option: "OSC over TCP, SLIP (OSC 1.1)")
        try audit(app)
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device lamp").waitForExistence(timeout: 5))

        // Saved with the device.
        any(app, "device lamp").tap()
        XCTAssertEqual(any(app, "optPoll").value as? String, "500")
        XCTAssertEqual(any(app, "optListen").value as? String, "9001")
        app.navigationBars.buttons.firstMatch.tap()

        // A TCP device has a delimiter and binary mode but no port to listen on.
        startDevice(app, driver: "Raw TCP", name: "Box", address: "127.0.0.1:1")
        XCTAssertTrue(any(app, "optDelimiter").waitForExistence(timeout: 5))
        XCTAssertTrue(any(app, "optBinary").exists)
        XCTAssertFalse(any(app, "optListen").exists)
        XCTAssertFalse(any(app, "optFraming").exists)
    }

    func testSigningInAndCertificateAreChecked() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "HTTP", name: "Panel", address: "127.0.0.1:8080")
        XCTAssertTrue(any(app, "optAuth").waitForExistence(timeout: 5))
        XCTAssertTrue(any(app, "optPath").exists)
        any(app, "addHeader").tap()
        fill(app, "headerName 1", "X-Room")
        fill(app, "headerValue 1", "Studio")
        choose(app, picker: "optAuth", option: "User name and password")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(problemText(app).lowercased().contains("user name"))
        fill(app, "optUsername", "jonathan")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(problemText(app).contains("password"), "Sign-in needs the password filled in.")
        fill(app, "deviceSecret", "hunter2")
        // Encryption with a certificate that is not one.
        let tls = reveal(app, "optTls")
        // The switch is at the right end of the row.
        tls.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
        XCTAssertEqual(tls.value as? String, "1", "Encryption did not switch on.")
        fill(app, "optCert", "this is not a certificate")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(problemText(app).contains("BEGIN CERTIFICATE"))
        let cert = any(app, "optCert")
        cert.tap()
        cert.clearAndType("-----BEGIN CERTIFICATE-----\nMIIBtest\n-----END CERTIFICATE-----")
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device panel").waitForExistence(timeout: 5), "A certificate in PEM form should save.")
        any(app, "device panel").tap()
        let saved = any(app, "optCert")
        XCTAssertTrue(saved.waitForExistence(timeout: 5))
        XCTAssertTrue((saved.value as? String ?? "").contains("BEGIN CERTIFICATE"), "The certificate was not kept.")
        XCTAssertEqual((any(app, "optUsername").value as? String), "jonathan")
    }

    func testBuiltInProfileSettingsAreShown() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Cues", address: "127.0.0.1:9000")
        choose(app, picker: "deviceProfile", option: "qlab")
        let shown = any(app, "profileOptions")
        XCTAssertTrue(shown.waitForExistence(timeout: 5), "The profile's own settings are not shown.")
        XCTAssertTrue(shown.label.contains("53001"), shown.label)
    }

    // MARK: A number with no value yet

    func testNumberWithNoValueStartsFromTheEndOfItsRange() throws {
        let app = XCUIApplication()
        app.launchArguments += ["-layout", "compact", "-resetKiosk", "-resetDirectDevices", "-showRuleState"]
        app.launch()
        openList(app)
        startDevice(app, driver: "Open Sound Control", name: "Amp", address: "127.0.0.1:9000")
        addControl(app, name: "Volume", kind: "Number", fields: [("controlSend", "/vol"), ("controlMin", "0"), ("controlMax", "10"), ("controlStep", "1")])
        addControl(app, name: "Free", kind: "Number", fields: [("controlSend", "/free")])
        reveal(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device amp").waitForExistence(timeout: 5))
        any(app, "connectDevices").tap()
        let volume = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'control ' AND label CONTAINS 'Volume'")).firstMatch
        if !volume.waitForExistence(timeout: 30) {
            // The device's page is not the one shown: open it from the sidebar.
            let page = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS[c] 'Amp' OR label CONTAINS[c] 'Volume'")).firstMatch
            XCTAssertTrue(page.waitForExistence(timeout: 10), "The device's controls did not appear.")
            page.tap()
        }
        XCTAssertTrue(volume.waitForExistence(timeout: 10), "The Volume control is missing.")
        // The step button runs the same action as the adjustable gesture.
        app.buttons["Volume up"].tap()
        let said = any(app, "said")
        XCTAssertTrue(said.waitForExistence(timeout: 5))
        let first = NSPredicate(format: "label CONTAINS 'No value yet. Starting from the lowest'")
        expectation(for: first, evaluatedWith: said)
        waitForExpectations(timeout: 5)
        let free = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'control ' AND label CONTAINS 'Free'")).firstMatch
        XCTAssertTrue(free.waitForExistence(timeout: 5))
        app.buttons["Free up"].tap()
        expectation(for: NSPredicate(format: "label CONTAINS 'No value yet. Type a value first.'"), evaluatedWith: said)
        waitForExpectations(timeout: 5)
    }

    // MARK: Finding AES70 devices

    func testFindingAes70DevicesSaysWhatItFound() throws {
        let app = launch()
        openList(app)
        any(app, "addDevice").tap()
        XCTAssertTrue(any(app, "deviceName").waitForExistence(timeout: 5))
        XCTAssertFalse(any(app, "findDevices").exists, "Only AES70 has the find button.")
        choose(app, picker: "driver", option: "AES70 device")
        let find = any(app, "findDevices")
        XCTAssertTrue(find.waitForExistence(timeout: 5))
        find.tap()
        // Either some are listed or, after a few seconds, it says none were found.
        let none = any(app, "noneFound")
        let listed = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'found '")).firstMatch
        let deadline = Date().addingTimeInterval(20)
        while Date() < deadline, !none.exists, !listed.exists { usleep(300_000) }
        XCTAssertTrue(none.exists || listed.exists, "Neither a list nor the message that none were found.")
        if none.exists { XCTAssertTrue(none.label.contains("No AES70 devices")) }
    }

    /// With a pretend device advertised on this Mac:
    ///   dns-sd -R "Test OCA" _oca._tcp local 55555   and   nc -l 55555
    /// Run with SWITCHBOARD_TEST_OCA="Test OCA".
    func testChoosingAFoundAes70DeviceFillsInTheAddress() throws {
        guard let name = ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_OCA"] else {
            throw XCTSkip("Set SWITCHBOARD_TEST_OCA to the name of an advertised _oca._tcp service.")
        }
        let app = launch()
        openList(app)
        any(app, "addDevice").tap()
        choose(app, picker: "driver", option: "AES70 device")
        any(app, "findDevices").tap()
        let row = any(app, "found \(name)")
        XCTAssertTrue(row.waitForExistence(timeout: 20), "The advertised device was not found.")
        row.tap()
        // Choosing resolves the service to an address. It either fills it in, or says it could not
        // reach the device after a few seconds. (The pretend device here may only answer on a network
        // interface the simulator cannot use, so both count.)
        let deadline = Date().addingTimeInterval(20)
        var outcome = ""
        while Date() < deadline, outcome.isEmpty {
            let a = any(app, "deviceAddress")
            if a.exists, (a.value as? String ?? "").contains(":55555") { outcome = "filled"; break }
            let p = any(app, "deviceProblem")
            if p.exists { outcome = p.label; break }
            usleep(500_000)
            if Date() > deadline.addingTimeInterval(-8) { reveal(app, "saveDevice") }
        }
        XCTAssertFalse(outcome.isEmpty, "Choosing a found device neither filled in the address nor said it could not be reached.")
        if outcome != "filled" { XCTAssertTrue(outcome.contains("Could not reach"), outcome) }
        XCTAssertEqual(reveal(app, "deviceName").value as? String, name, "Choosing should fill in the name.")
    }
}

private extension XCUIElement {
    /// Replaces the text in a field.
    func clearAndType(_ text: String) {
        guard let current = value as? String, !current.isEmpty else { typeText(text); return }
        typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: current.count))
        typeText(text)
    }
}
