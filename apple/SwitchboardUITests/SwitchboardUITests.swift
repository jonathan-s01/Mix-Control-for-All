// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import XCTest

/// End-to-end tests against a local server:
///   sb-server --mock --no-mdns --test-pairing-code 246810
/// Set SWITCHBOARD_TEST_ADDRESS and SWITCHBOARD_TEST_CODE to override the defaults.
final class SwitchboardUITests: XCTestCase {
    private var address: String { ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_ADDRESS"] ?? "127.0.0.1" }
    private var code: String { ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_CODE"] ?? "246810" }

    override func setUp() {
        continueAfterFailure = false
    }

    /// Connects, pairs if asked, and waits for the first channel strip.
    @discardableResult
    private func connect(_ app: XCUIApplication) -> XCUIElement {
        let field = app.textFields["address"]
        XCTAssertTrue(field.waitForExistence(timeout: 10), "The address field did not appear.")
        field.tap()
        if let current = field.value as? String, !current.isEmpty, current != "For example 192.168.1.20" {
            field.press(forDuration: 1.0)
            if app.menuItems["Select All"].waitForExistence(timeout: 2) {
                app.menuItems["Select All"].tap()
            }
            field.typeText(XCUIKeyboardKey.delete.rawValue)
        }
        field.typeText(address)
        app.buttons["connect"].tap()

        let strip = app.descendants(matching: .any)["strip ch/01"]
        let codeField = app.textFields["pairingCode"]
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline, !strip.exists, !codeField.exists {
            if app.staticTexts["error"].exists || app.otherElements["error"].exists {
                XCTFail("Connecting failed. Is sb-server running with --mock --test-pairing-code \(code)?")
            }
            usleep(200_000)
        }
        if codeField.exists {
            codeField.tap()
            codeField.typeText(code)
            app.buttons["pair"].tap()
        }
        XCTAssertTrue(strip.waitForExistence(timeout: 15), "The first channel strip did not appear.")
        return strip
    }

    func testConnectPairAndAdjust() throws {
        let app = XCUIApplication()
        app.launch()
        let strip = connect(app)
        XCTAssertTrue(strip.label.contains("channel 1"), "Unexpected label: \(strip.label)")
        let before = strip.value as? String
        strip.increment()
        let changed = NSPredicate { _, _ in (strip.value as? String) != before }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
    }

    func testConnectScreenAccessibilityAudit() throws {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.textFields["address"].waitForExistence(timeout: 10))
        try app.performAccessibilityAudit()
    }

    func testPanelAccessibilityAudit() throws {
        let app = XCUIApplication()
        app.launch()
        connect(app)
        try app.performAccessibilityAudit()
    }
}
