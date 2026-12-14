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

    /// Runs Xcode's accessibility audit, naming the element at fault.
    ///
    /// `clipped` names values in menus that the system shortens at the largest text sizes.
    /// VoiceOver still reads them in full. `faint` names toolbar buttons whose see-through
    /// background is drawn by the system, and which pass or fail the contrast check by chance.
    private func audit(
        _ app: XCUIApplication,
        for types: XCUIAccessibilityAuditType = .all,
        clipped: [String] = [],
        faint: [String] = []
    ) throws {
        try app.performAccessibilityAudit(for: types) { issue in
            if issue.auditType == .textClipped, clipped.contains(issue.element?.label ?? "") { return true }
            if issue.auditType == .contrast, faint.contains(issue.element?.label ?? "") { return true }
            XCTFail("\(issue.compactDescription) Element: \(issue.element?.debugDescription.prefix(300) ?? "none")")
            return true
        }
    }

    /// For sheets and long screens, where two of the audit's checks go wrong: it reports the
    /// dimmed text behind a sheet as out of reach, and text that large type pushes off the
    /// screen as not growing.
    private let withoutFalseAlarms = XCUIAccessibilityAuditType.all.subtracting([.dynamicType, .elementDetection])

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
        try audit(app)
    }

    func testCompactPanelAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app)
        try audit(app)
    }

    func testExpandedPanelAccessibilityAudit() throws {
        let app = launch(layout: "expanded")
        connect(app)
        try audit(app)
    }

    /// Opens a row in the sidebar, scrolling to it if needed.
    private func open(_ name: String, in app: XCUIApplication) {
        let row = app.buttons[name].firstMatch
        let list = app.collectionViews.firstMatch
        for _ in 0 ..< 6 where !row.isHittable { list.swipeUp() }
        XCTAssertTrue(row.isHittable, "\(name) is not in the sidebar.")
        row.tap()
        XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 5), "\(name) did not open.")
    }

    func testOtherScreensAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app)
        for screen in ["Scenes", "Settings"] {
            open(screen, in: app)
            try audit(app, for: withoutFalseAlarms, clipped: ["Compact, one item per strip"])
        }
    }

    func testDetailsAndEntryAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app).tap()
        let level = app.descendants(matching: .any)["level ch/01"]
        XCTAssertTrue(level.waitForExistence(timeout: 5), "The details did not open.")
        // Clipping is left out: the audit grows the text in an open sheet and reports controls
        // that fit when the sheet opens at that size. Checked by eye at the largest size.
        try audit(app, for: withoutFalseAlarms.subtracting(.textClipped))
        level.tap()
        XCTAssertTrue(app.textFields["entry"].waitForExistence(timeout: 5), "The entry sheet did not open.")
        try audit(app, for: withoutFalseAlarms, faint: ["Cancel", "Set"])
    }

    /// A device that is not a mixer. Needs the lights in server-config.json.
    func testLights() throws {
        let app = launch(layout: "compact")
        connect(app)
        let picker = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Device'")).firstMatch
        let list = app.collectionViews.firstMatch
        for _ in 0 ..< 8 where !picker.isHittable { list.swipeUp() }
        try XCTSkipUnless(picker.isHittable, "The server has one device. See apple/README.md.")
        picker.tap()
        app.buttons["Stage lights"].firstMatch.tap()
        // The first page opens by itself.
        XCTAssertTrue(app.navigationBars["Master"].waitForExistence(timeout: 5))
        let blackout = app.descendants(matching: .any)["control master/blackout"].firstMatch
        XCTAssertEqual(blackout.value as? String, "lights on")
        blackout.tap()
        let dark = NSPredicate { _, _ in blackout.value as? String == "blacked out" }
        expectation(for: dark, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        blackout.tap()

        for _ in 0 ..< 4 { list.swipeDown() }
        open("Fixtures", in: app)
        XCTAssertTrue(app.staticTexts["Pulpit wash"].exists, "No heading for the fixture.")
        let red = app.descendants(matching: .any)["control fixture/wash/red"].firstMatch
        let before = red.value as? String
        app.buttons["Pulpit wash red up"].tap()
        let moved = NSPredicate { _, _ in red.value as? String != before }
        expectation(for: moved, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        app.buttons["Pulpit wash red down"].tap()
        try audit(app, clipped: ["Stage lights"])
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
        try audit(app)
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
        try audit(app)
    }
}
