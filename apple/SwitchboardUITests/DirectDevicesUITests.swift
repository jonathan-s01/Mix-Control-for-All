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
        try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting([.dynamicType, .elementDetection]))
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
}
