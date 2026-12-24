// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import XCTest

/// "Devices without a server": add several devices of different drivers, connect to all of them,
/// and hear which one failed. None of these tests needs a server; the devices are pretend
/// addresses on this Mac (UDP accepts anything, nothing listens on TCP port 1).
final class DirectDevicesUITests: XCTestCase {
    override func setUp() {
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
        try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting([.dynamicType, .elementDetection])) { issue in
            // A row only partly on screen has too few pixels to judge; it passes once scrolled to.
            if issue.auditType == .contrast, let frame = issue.element?.frame,
               frame.maxY > app.windows.firstMatch.frame.maxY { return true }
            XCTFail("\(issue.compactDescription) Element: \(issue.element?.debugDescription.prefix(300) ?? "none")")
            return true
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

    private func fill(_ app: XCUIApplication, _ id: String, _ text: String) {
        let f = any(app, id)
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
        any(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "addDevice").waitForExistence(timeout: 5), "Did not return to the list after saving.")
    }

    func testNameIsRequiredAndRemoveWorks() throws {
        let app = launch()
        openList(app)
        XCTAssertTrue(any(app, "noDevices").exists)
        any(app, "addDevice").tap()
        XCTAssertTrue(any(app, "saveDevice").waitForExistence(timeout: 5))
        any(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5), "No message about the missing name.")
        XCTAssertTrue(problem.label.contains("name"), problem.label)

        fill(app, "deviceName", "Stage lights")
        fill(app, "deviceAddress", "127.0.0.1:9000")
        any(app, "saveDevice").tap()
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
        any(app, "saveDevice").tap()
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
        any(app, "saveDevice").tap()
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
        any(app, "saveDevice").tap()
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
        any(app, "saveDevice").tap()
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
        any(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5), "No message about the endless number.")
        XCTAssertTrue(problem.label.contains("not a number"), problem.label)
    }

    func testChoiceControlNeedsChoices() throws {
        let app = launch()
        openList(app)
        startDevice(app, driver: "HTTP", name: "Box", address: "127.0.0.1:8080")
        addControl(app, name: "Input", kind: "Choice from a list", fields: [("controlSend", "POST /input")])
        any(app, "saveDevice").tap()
        let problem = any(app, "deviceProblem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5))
        XCTAssertTrue(problem.label.contains("choice"), problem.label)
        any(app, "control Input").tap()
        any(app, "addOption").tap()
        fill(app, "optionName 1", "Input 2")
        fill(app, "optionValue 1", "2")
        any(app, "doneControl").tap()
        any(app, "saveDevice").tap()
        // The core needs two, so one is refused here and not later, when connecting.
        XCTAssertTrue(problem.waitForExistence(timeout: 5))
        XCTAssertTrue(problem.label.contains("two choices"), problem.label)
        any(app, "control Input").tap()
        any(app, "addOption").tap()
        fill(app, "optionName 2", "Input 3")
        any(app, "doneControl").tap()
        any(app, "saveDevice").tap()
        XCTAssertTrue(any(app, "device box").waitForExistence(timeout: 5), "A control with two choices should save.")
    }
}
