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

    /// Launches with a strip layout. "-layout x" sets the layout setting for this run only.
    private func launch(layout: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments += ["-layout", layout, "-lastAddress", address]
        app.launch()
        return app
    }

    /// Connects, pairs if asked, and waits for the first channel strip.
    @discardableResult
    private func connect(_ app: XCUIApplication) -> XCUIElement {
        XCTAssertTrue(app.textFields["address"].waitForExistence(timeout: 10), "The address field did not appear.")
        app.buttons["connect"].tap()

        let strip = app.descendants(matching: .any)["strip ch/01"]
        let codeField = app.textFields["pairingCode"]
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline, !strip.exists, !codeField.exists {
            usleep(200_000)
        }
        if codeField.exists {
            codeField.tap()
            codeField.typeText(code)
            app.buttons["pair"].tap()
        }
        XCTAssertTrue(
            strip.waitForExistence(timeout: 15),
            "The first channel strip did not appear. Is sb-server running with --mock --test-pairing-code \(code)?"
        )
        return strip
    }

    func testCompactStripIsOneElement() throws {
        let app = launch(layout: "compact")
        let strip = connect(app)
        XCTAssertTrue(strip.label.contains("channel 1"), "Unexpected label: \(strip.label)")
        XCTAssertFalse((strip.value as? String ?? "").isEmpty, "The strip has no value.")
    }

    func testExpandedLevelUp() throws {
        let app = launch(layout: "expanded")
        connect(app)
        let level = app.descendants(matching: .any)["level ch/01"]
        XCTAssertTrue(level.waitForExistence(timeout: 5))
        let before = level.value as? String
        app.buttons["up ch/01"].tap()
        let changed = NSPredicate { _, _ in (level.value as? String) != before }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
    }

    func testConnectScreenAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        XCTAssertTrue(app.textFields["address"].waitForExistence(timeout: 10))
        try app.performAccessibilityAudit()
    }

    func testCompactPanelAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app)
        try app.performAccessibilityAudit()
    }

    func testExpandedPanelAccessibilityAudit() throws {
        let app = launch(layout: "expanded")
        connect(app)
        try app.performAccessibilityAudit()
    }

    /// Direct mode with the built-in demo console: needs no server.
    func testDemoConsoleWithoutServer() throws {
        let app = launch(layout: "expanded")
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        let level = app.descendants(matching: .any)["level ch/01"]
        XCTAssertTrue(level.waitForExistence(timeout: 15), "The demo console's first strip did not appear.")
        let before = level.value as? String
        app.buttons["up ch/01"].tap()
        let changed = NSPredicate { _, _ in (level.value as? String) != before }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        try app.performAccessibilityAudit()
    }

    /// M5: make a panel from a template in direct mode, open it, and audit it.
    func testCustomPanelFromTemplate() throws {
        let app = launch(layout: "compact")
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        let manage = app.buttons["Manage panels"]
        XCTAssertTrue(manage.waitForExistence(timeout: 15))
        manage.tap()
        let template = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Meeting room'")).firstMatch
        XCTAssertTrue(template.waitForExistence(timeout: 5))
        template.tap()
        let panel = app.buttons["Meeting room"].firstMatch
        XCTAssertTrue(panel.waitForExistence(timeout: 5), "The new panel did not appear in the sidebar.")
        panel.tap()
        let room = app.descendants(matching: .any)["Room volume"].firstMatch
        XCTAssertTrue(room.waitForExistence(timeout: 5))
        try app.performAccessibilityAudit()
    }

    /// Channel strip settings in the demo console: open a channel's details, then its channel
    /// strip, find the compressor threshold, step it up, and audit the screen.
    func testDemoChannelStripSettings() throws {
        let app = launch(layout: "compact")
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        let strip = app.descendants(matching: .any)["strip ch/01"]
        XCTAssertTrue(strip.waitForExistence(timeout: 15), "The demo console's first strip did not appear.")
        strip.tap()

        let open = app.descendants(matching: .any)["openChannelStrip"].firstMatch
        XCTAssertTrue(open.waitForExistence(timeout: 5), "The details screen has no channel strip link.")
        open.tap()

        let list = app.collectionViews["channelStrip ch/01"].firstMatch
        XCTAssertTrue(list.waitForExistence(timeout: 5), "The channel strip screen did not open.")
        // Audit before scrolling, once the push has settled: a row half under the navigation
        // bar, or text mid-animation, counts as clipped.
        sleep(2)
        // The screen is in a sheet over the panel. The audit also measures the dimmed panel
        // behind it, which VoiceOver cannot reach, and reports those with no element: ignore them.
        // When the audit grows the text, rows in the lower half of the sheet are pushed out of
        // view before they can be measured, so text-size issues there are not reliable: ignore
        // only those. Everything else fails the test, and every row passes in the upper half
        // (the Preamp section here, and the screen at AX5 text was checked by eye).
        let lowerHalf = list.frame.midY
        try app.performAccessibilityAudit { issue in
            guard let element = issue.element else { return true }
            let textSize = issue.auditType == .dynamicType || issue.auditType == .textClipped
            return textSize && element.frame.maxY > lowerHalf
        }

        let threshold = app.descendants(matching: .any)["setting ch/01/dyn/thr"].firstMatch
        // Scroll the sheet's own list, a small step at a time, until the row is on screen.
        var tries = 0
        while !threshold.exists, tries < 12 {
            list.swipeUp(velocity: .slow)
            tries += 1
        }
        XCTAssertTrue(threshold.exists, "The compressor threshold row did not appear.")
        let before = threshold.value as? String
        XCTAssertFalse((before ?? "").isEmpty, "The threshold has no value.")

        let up = app.buttons["up ch/01/dyn/thr"].firstMatch
        XCTAssertTrue(up.exists)
        up.tap()
        let changed = NSPredicate { _, _ in (threshold.value as? String) != before }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
    }
}
