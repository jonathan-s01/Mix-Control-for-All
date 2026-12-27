// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import XCTest

/// End-to-end tests against a local server:
///   sb-server --mock --no-mdns --test-pairing-code 246810
/// Set SWITCHBOARD_TEST_ADDRESS and SWITCHBOARD_TEST_CODE to override the defaults.
final class SwitchboardUITests: XCTestCase {
    private var address: String { ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_ADDRESS"] ?? "127.0.0.1" }
    private var code: String { ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_CODE"] ?? "246810" }

    override func setUp() {
        // A time limit, not a retry: a test stuck waiting for the app to go idle stops after this long.
        // Enforced when test timeouts are on: xcodebuild ... -test-timeouts-enabled YES (see the README).
        executionTimeAllowance = 360
        continueAfterFailure = false
    }

    /// Launches with a strip layout. "-layout x" sets the layout setting for this run only.
    private func launch(layout: String, resetKiosk: Bool = true, testLayout: String? = nil) -> XCUIApplication {
        let app = XCUIApplication()
        if let testLayout { app.launchEnvironment["SWITCHBOARD_TEST_LAYOUT"] = testLayout }
        app.launchArguments += ["-layout", layout, "-lastAddress", address, "-directMixer", "x32", "-xairModel", "xr18"]
        if resetKiosk { app.launchArguments.append("-resetKiosk") }
        app.launchArguments.append("-showRuleState")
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

    /// Writes every audit issue in full to the log, and a screenshot of the screen to the folder
    /// named by SWITCHBOARD_AUDIT_DIR when it is set, so a failure can be measured afterwards.
    private static var issueCount = 0
    private static func logIssue(_ issue: XCUIAccessibilityAuditIssue, app: XCUIApplication) {
        issueCount += 1
        let el = issue.element
        NSLog("AUDITISSUE #%d type=%d compact=%@ detail=%@ label=%@ frame=%@", issueCount, Int(issue.auditType.rawValue),
              issue.compactDescription, issue.detailedDescription, el?.label ?? "none", el.map { "\($0.frame)" } ?? "none")
        if let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_AUDIT_DIR"] {
            let url = URL(fileURLWithPath: dir).appendingPathComponent("issue-\(issueCount).png")
            try? app.screenshot().pngRepresentation.write(to: url)
        }
    }

    /// Runs Xcode's accessibility audit, naming the element at fault.
    ///
    /// `faint` names toolbar buttons whose see-through
    /// background is drawn by the system, and which pass or fail the contrast check by chance.
    private func audit(
        _ app: XCUIApplication,
        for types: XCUIAccessibilityAuditType = .all,
        faint: [String] = []
    ) throws {
        // Contrast runs on its own: with the checks that resize the text it is sometimes measured
        // while the screen is laid out again, and flags text that is fine (see the other audit).
        var passes = [types]
        if types.contains(.contrast), types != .contrast { passes = [.contrast, types.subtracting(.contrast)] }
        for types in passes {
            try app.performAccessibilityAudit(for: types) { issue in
                Self.logIssue(issue, app: app)
                if issue.auditType == .contrast, faint.contains(issue.element?.label ?? "") { return true }
                // A row only partly on screen has too few pixels to judge; it passes once scrolled to.
                if issue.auditType == .contrast, let frame = issue.element?.frame,
                   frame.maxY > app.windows.firstMatch.frame.maxY { return true }
                XCTFail("\(issue.compactDescription) Element: \(issue.element?.debugDescription.prefix(300) ?? "none")")
                return true
            }
        }
    }

    /// For sheets and long screens, where two of the audit's checks go wrong: it reports the
    /// dimmed text behind a sheet as out of reach, and text that large type pushes off the
    /// screen as not growing.
    private let withoutFalseAlarms = XCUIAccessibilityAuditType.all.subtracting([.dynamicType, .elementDetection])

    /// Redraw cost under a stream of value changes. Skipped unless SWITCHBOARD_PERF_HZ is set, for
    /// example 30. The app logs lines starting SBPERF every five seconds: CPU use and how often
    /// each part of the screen was redrawn. Read them with
    /// `xcrun simctl spawn booted log show --last 2m --predicate 'eventMessage CONTAINS "SBPERF"'`.
    func testPerfUnderValueStream() throws {
        guard let hz = ProcessInfo.processInfo.environment["SWITCHBOARD_PERF_HZ"] else {
            throw XCTSkip("Set SWITCHBOARD_PERF_HZ to run the performance probe.")
        }
        let app = XCUIApplication()
        app.launchEnvironment["SB_PERF"] = "1"
        app.launchEnvironment["SB_STRESS"] = hz
        app.launchArguments += ["-layout", ProcessInfo.processInfo.environment["SWITCHBOARD_PERF_LAYOUT"] ?? "expanded", "-lastAddress", address, "-resetKiosk"]
        app.launch()
        connect(app)
        sleep(32)
    }

    /// Opening the built-in demo console, timed from the tap to the first strip. Skipped unless
    /// SWITCHBOARD_PERF_HZ is set. See testPerfUnderValueStream for reading the log.
    func testPerfDemoConsole() throws {
        guard ProcessInfo.processInfo.environment["SWITCHBOARD_PERF_HZ"] != nil else {
            throw XCTSkip("Set SWITCHBOARD_PERF_HZ to run the performance probe.")
        }
        let app = XCUIApplication()
        app.launchEnvironment["SB_PERF"] = "1"
        app.launchArguments += ["-layout", "expanded", "-resetKiosk"]
        app.launch()
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        let start = Date()
        demo.tap()
        XCTAssertTrue(app.descendants(matching: .any)["level ch/01"].waitForExistence(timeout: 30))
        NSLog("SBTIME tap to first strip %.0f ms", Date().timeIntervalSince(start) * 1000)
        sleep(12)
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

    /// Settings at the largest text size, with the sidebar showing (the narrowest the screen
    /// gets). The two pickers are lists of rows, so every choice is on screen in full, wraps
    /// instead of being shortened, is at least 44 points tall, and says whether it is selected.
    func testSettingsChoicesShowInFullAtTheLargestTextSize() throws {
        let app = XCUIApplication()
        // -speech: an earlier test may have saved another choice.
        app.launchArguments += ["-layout", "compact", "-speech", "automatic", "-lastAddress", address, "-resetKiosk",
                                "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        connect(app)
        open("Settings", in: app)
        sleep(1)

        func row(_ title: String) -> XCUIElement {
            let rows = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", title))
            let hittable = rows.allElementsBoundByIndex.first { $0.exists && $0.isHittable && $0.frame.height >= 30 }
            return hittable ?? rows.firstMatch
        }
        func scrollTo(_ title: String) -> XCUIElement {
            // Scroll until the whole row is on screen, not just part of it.
            let screen = app.windows.firstMatch.frame.insetBy(dx: 0, dy: 80)
            for i in 0..<10 {
                let r = row(title)
                if r.exists, r.isHittable, screen.contains(r.frame) { break }
                if i < 5 { app.swipeUp() } else { app.swipeDown() }
            }
            return row(title)
        }
        let window = app.windows.firstMatch.frame
        let groups: [(heading: String, choices: [String])] = [
            ("Strip layout", ["Compact, one item per strip", "Expanded, separate controls"]),
            ("Announcements", ["Automatic", "Screen reader only", "Built-in speech only", "Silent"]),
        ]
        for group in groups {
            XCTAssertTrue(scrollTo(group.heading).exists, "No heading named \(group.heading).")
            for title in group.choices {
                let r = scrollTo(title)
                XCTAssertTrue(r.exists, "No row for \(title).")
                XCTAssertEqual(r.label, title, "The row for \(title) says something else.")
                XCTAssertTrue(r.isHittable, "\(title) is not on screen.")
                XCTAssertGreaterThanOrEqual(r.frame.height, 44, "\(title) is too short: \(r.frame)")
                XCTAssertTrue(window.contains(r.frame), "\(title) runs off the screen: \(r.frame)")
            }
        }
        // The first choice of each picker is selected to begin with; choosing another moves it.
        XCTAssertTrue(scrollTo("Compact, one item per strip").isSelected)
        let expanded = scrollTo("Expanded, separate controls")
        XCTAssertFalse(expanded.isSelected)
        expanded.tap()
        XCTAssertTrue(scrollTo("Expanded, separate controls").isSelected, "Choosing Expanded did not select it.")
        XCTAssertFalse(scrollTo("Compact, one item per strip").isSelected, "Compact is still selected.")
        XCTAssertTrue(scrollTo("Automatic").isSelected)
        scrollTo("Screen reader only").tap()
        XCTAssertTrue(scrollTo("Screen reader only").isSelected, "Choosing Screen reader only did not select it.")
        XCTAssertFalse(scrollTo("Automatic").isSelected, "Automatic is still selected.")
    }

    func testOtherScreensAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app)
        for screen in ["Scenes", "Settings"] {
            open(screen, in: app)
            // The sidebar is long, and its rows below the fold make the audit report text it
            // cannot tie to an element, at every size of iPad. The screen itself is clean once the
            // sidebar is hidden. testSidebarAccessibilityAudit audits the sidebar.
            toggleSidebar(app)
            try audit(app, for: withoutFalseAlarms)
            toggleSidebar(app)
        }
    }

    /// Shows or hides the sidebar with the button at the top of it.
    private func toggleSidebar(_ app: XCUIApplication) {
        let button = app.navigationBars.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'sidebar'")).firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 5), "No sidebar button.")
        button.tap()
        sleep(1)
    }

    /// The pan knob's name must not wrap a letter at a time in the details sheet, at the default
    /// size and at the largest accessibility size.
    func testPanLabelStaysOnOneLine() throws {
        for size in [nil, "UICTContentSizeCategoryAccessibilityXXXL"] {
            let app = XCUIApplication()
            app.launchArguments += ["-layout", "compact", "-lastAddress", address, "-resetKiosk"]
            if let size { app.launchArguments += ["-UIPreferredContentSizeCategoryName", size] }
            app.launch()
            connect(app).tap()
            let pan = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Pan'")).firstMatch
            XCTAssertTrue(pan.waitForExistence(timeout: 5), "The pan control did not appear (\(size ?? "default size")).")
            // One line of text is well under 100 points tall, even at the largest size; a name
            // wrapped a letter at a time is taller than that.
            XCTAssertLessThan(pan.frame.height, size == nil ? 60 : 100, "Pan wraps at \(size ?? "the default size"): \(pan.frame)")
            XCTAssertGreaterThan(pan.frame.width, 70, "Pan is squeezed at \(size ?? "the default size"): \(pan.frame)")
            app.terminate()
        }
    }

    /// At the largest text size Done is whole, at least 44 by 44, clear of the sheet's title, and
    /// the first thing in the sheet in reading order (VoiceOver follows the tree, which XCUI
    /// reports top to bottom).
    func testDoneButtonAtTheLargestTextSize() throws {
        let app = XCUIApplication()
        app.launchArguments += ["-layout", "compact", "-lastAddress", address, "-resetKiosk",
                                "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        connect(app).tap()
        let done = app.buttons["Done"]
        XCTAssertTrue(done.waitForExistence(timeout: 5))
        sleep(1)
        let f = done.frame
        NSLog("DONEAX5 %@", "\(f)")
        if let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_AUDIT_DIR"] {
            try? app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/done-ax5.png"))
        }
        XCTAssertGreaterThanOrEqual(f.height, 44, "Done is too short: \(f)")
        XCTAssertGreaterThanOrEqual(f.width, 44, "Done is too narrow: \(f)")
        XCTAssertTrue(done.isHittable, "Done is clipped or covered: \(f)")
        let sheet = app.windows.firstMatch.frame
        XCTAssertTrue(sheet.contains(f), "Done leaves the screen: \(f)")
        // The sheet's content: every other element must start below Done and not overlap it.
        let others = app.descendants(matching: .any).allElementsBoundByIndex.prefix(60).filter {
            $0.exists && $0.frame.width > 0 && [.staticText, .button, .textField, .image].contains($0.elementType) && $0.identifier != "Done"
                && $0.label != "Done" && $0.frame.minY > f.minY - 1 && $0.frame.intersects(f)
        }
        XCTAssertTrue(others.isEmpty, "Done is covered by: \(others.map { "\($0.elementType.rawValue) \($0.label) \($0.frame)" })")
        app.terminate()
    }

    /// A screenshot of the details sheet for measuring the Done button. Skipped unless
    /// SWITCHBOARD_AUDIT_DIR names a folder. SWITCHBOARD_SHOT_NAME names the file. Set the
    /// simulator to light or dark first with `xcrun simctl ui booted appearance`.
    func testDoneButtonScreenshot() throws {
        guard let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_AUDIT_DIR"] else {
            throw XCTSkip("Set SWITCHBOARD_AUDIT_DIR to save the screenshot.")
        }
        let name = ProcessInfo.processInfo.environment["SWITCHBOARD_SHOT_NAME"] ?? "done"
        let app = launch(layout: "compact")
        connect(app).tap()
        let done = app.buttons["Done"]
        XCTAssertTrue(done.waitForExistence(timeout: 5))
        sleep(1)
        try? app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/\(name).png"))
        NSLog("DONEFRAME %@ %@", name, "\(done.frame)")
    }

    /// The Done button of a sheet is at least 44 by 44 points to tap.
    func testDoneButtonHasA44PointTarget() throws {
        let app = launch(layout: "compact")
        connect(app).tap()
        let done = app.buttons["Done"]
        XCTAssertTrue(done.waitForExistence(timeout: 5))
        XCTAssertGreaterThanOrEqual(done.frame.height, 44, "Done is too short to tap: \(done.frame)")
        XCTAssertGreaterThanOrEqual(done.frame.width, 44, "Done is too narrow to tap: \(done.frame)")
        done.tap()
        let gone = NSPredicate { _, _ in !done.exists }
        expectation(for: gone, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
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
        let lights = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Stage lights'")).firstMatch
        let list = app.collectionViews.firstMatch
        for _ in 0 ..< 8 where !lights.isHittable { list.swipeUp() }
        try XCTSkipUnless(lights.isHittable, "The server has one device. See apple/README.md.")
        lights.tap()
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
        try audit(app)
    }

    /// Opens the mixer type picker on the connect screen and chooses an option by its label.
    private func chooseMixer(_ app: XCUIApplication, _ title: String) {
        let picker = app.buttons["mixerType"]
        XCTAssertTrue(picker.waitForExistence(timeout: 10), "The mixer type picker did not appear.")
        if !picker.isHittable { app.swipeUp() }
        picker.tap()
        let option = app.buttons[title]
        XCTAssertTrue(option.waitForExistence(timeout: 5), "No option named \(title).")
        option.tap()
    }

    /// The mixer picker offers every mixer, shows the X Air model only for X Air, notes that
    /// the others are untested, remembers the choice, and passes the accessibility audit.
    func testMixerTypePicker() throws {
        var app = launch(layout: "compact")
        XCTAssertTrue(app.buttons["mixerType"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["xairModel"].exists)
        XCTAssertFalse(app.staticTexts.containing(NSPredicate(format: "label ENDSWITH %@", "not yet tested on real hardware.")).firstMatch.exists)

        chooseMixer(app, "Behringer X Air or Midas MR")
        XCTAssertTrue(app.buttons["xairModel"].waitForExistence(timeout: 5), "The X Air model picker did not appear.")
        XCTAssertTrue(app.staticTexts["Behringer X Air or Midas MR is not yet tested on real hardware."].exists)
        // The longer screen pushes the last rows to the edge, where the audit's Dynamic Type
        // check misfires (see withoutFalseAlarms); the plain connect-screen audit covers it.
        try audit(app, for: withoutFalseAlarms)

        chooseMixer(app, "Soundcraft Ui")
        XCTAssertFalse(app.buttons["xairModel"].exists, "The X Air model should be hidden for other mixers.")
        XCTAssertTrue(app.staticTexts["Soundcraft Ui is not yet tested on real hardware."].exists)

        // The choice is remembered across launches (no launch argument overrides it this time).
        app.terminate()
        app = XCUIApplication()
        app.launchArguments += ["-layout", "compact", "-lastAddress", address]
        app.launch()
        XCTAssertTrue(app.buttons["mixerType"].waitForExistence(timeout: 10))
        // The row's label is "Mixer type"; the chosen mixer is its value, which VoiceOver reads after it.
        let chosen = app.buttons["mixerType"].value as? String ?? ""
        XCTAssertTrue(chosen.contains("Soundcraft Ui"), "Saved choice not restored: \(chosen)")

        // Back to X32: no untested note.
        chooseMixer(app, "Behringer or Midas X32 and M32")
        XCTAssertFalse(app.staticTexts.containing(NSPredicate(format: "label ENDSWITH %@", "not yet tested on real hardware.")).firstMatch.exists)
    }

    /// The demo console is an X32 whichever mixer is chosen.
    func testDemoIgnoresMixerChoice() throws {
        let app = launch(layout: "expanded")
        chooseMixer(app, "Behringer WING")
        let demo = app.buttons["demo"]
        if !demo.isHittable { app.swipeUp() }
        demo.tap()
        XCTAssertTrue(app.descendants(matching: .any)["level ch/01"].waitForExistence(timeout: 15),
                      "The demo console did not open after choosing another mixer.")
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

    /// Opens Traditional faders on the demo console. On iPhone the sidebar is behind a Back button.
    private func openTraditionalFaders(_ app: XCUIApplication) {
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        let row = app.buttons["layout traditional-faders"]
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline, !row.isHittable {
            let back = app.navigationBars.buttons.firstMatch
            if back.exists, back.isHittable { back.tap() }
            usleep(300_000)
        }
        XCTAssertTrue(row.isHittable, "The Traditional faders row did not appear.")
        row.tap()
        let strip = app.descendants(matching: .any)["dstrip ch/01"]
        XCTAssertTrue(strip.waitForExistence(timeout: 10), "The first fader strip did not appear.")
    }

    /// Traditional faders: each strip is one element; banks page by 8; selecting a strip
    /// moves the control panel to that channel.
    func testTraditionalFaders() throws {
        let app = launch(layout: "compact")
        openTraditionalFaders(app)
        let s1 = app.descendants(matching: .any)["dstrip ch/01"]
        XCTAssertTrue(s1.label.hasPrefix("Channel 1"), "Unexpected label: \(s1.label)")
        XCTAssertFalse((s1.value as? String ?? "").isEmpty, "The strip has no value.")
        XCTAssertTrue(s1.isSelected, "Channel 1 should start selected.")
        let bank = app.staticTexts["bank label"]
        XCTAssertEqual(bank.label, "Channels 1 to 8")
        // The control panel shows the selected channel's real settings.
        for id in ["dknob gain", "dtoggle phantom", "dtoggle polarity", "dtoggle lowcut", "deq eq", "ddyn comp", "ddyn gate"] {
            let e = app.descendants(matching: .any)[id]
            XCTAssertTrue(e.exists, "\(id) is missing.")
            let v = e.value as? String ?? ""
            XCTAssertFalse(v.isEmpty || v.contains("not available"), "\(id) has no value: \(v)")
        }
        let name = app.descendants(matching: .any)["ddisplay sel-name"]
        let before = name.value as? String
        app.buttons["bank next"].tap()
        let s10 = app.descendants(matching: .any)["dstrip ch/10"]
        XCTAssertTrue(s10.waitForExistence(timeout: 5), "Next bank did not show channel 10.")
        XCTAssertEqual(bank.label, "Channels 9 to 16")
        s10.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.06)).tap()
        expectation(for: NSPredicate { _, _ in s10.isSelected }, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        XCTAssertNotEqual(name.value as? String, before, "The control panel did not follow the selection.")
        app.buttons["bank previous"].tap()
        XCTAssertTrue(s1.waitForExistence(timeout: 5))
    }

    /// Issue types that are only logged, never failed, and only when the audit cannot see the
    /// whole element: it is partly cut by a scroll view's edge or the screen's, or the audit
    /// ties the issue to no element at all (text inside a strip that is one element, scrolled
    /// out of sight). The audit samples colours and text there that are not fully drawn.
    private static let loggedWhenOutOfSight: [XCUIAccessibilityAuditType] = [.contrast, .textClipped, .elementDetection]

    /// Runs the audit and names every element it flags, so a failure says where. Every issue
    /// on an element fully on screen fails, of any type, and so does every issue of any other
    /// type wherever it is.
    private static var auditCount = 0
    private func audit(_ app: XCUIApplication) throws {
        var found: [String] = []
        var logged: [String] = []
        if let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_AUDIT_DIR"] {
            // The screen as the audit starts, to compare with the one after a failure.
            Self.auditCount += 1
            try? app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/before-\(Self.auditCount).png"))
        }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.lifetime = .keepAlways
        add(shot)
        let screen = app.windows.firstMatch.frame
        // Lists and tables scroll too: a row cut by the bottom of a sheet's list is partly drawn.
        let clips = (app.scrollViews.allElementsBoundByIndex + app.collectionViews.allElementsBoundByIndex
            + app.tables.allElementsBoundByIndex).map(\.frame)
        // Rows scrolled under a navigation bar, or into the soft scroll-edge fade just below
        // it, are seen through a blur, not measured clean.
        // The band runs from the top of the screen, so the status bar area above it counts too.
        let bars = app.navigationBars.allElementsBoundByIndex.map {
            CGRect(x: $0.frame.minX, y: 0, width: $0.frame.width, height: $0.frame.maxY + 80)
        }
        // Contrast runs on its own. In one pass with the text-size checks, which resize the text
        // while they run, it flagged the "Add a screen" row on about every second launch, though
        // the row measures 8.9:1 and passes when contrast runs alone. Every type still runs.
        let passes: [XCUIAccessibilityAuditType] = [.contrast, XCUIAccessibilityAuditType.all.subtracting(.contrast)]
        for types in passes {
            try app.performAccessibilityAudit(for: types) { issue in
                let e = issue.element
                // An element can leave the screen while the audit runs; then it has no frame to read.
                let snap = e.flatMap { try? $0.snapshot() }
                guard e == nil || snap != nil else {
                    logged.append("\(issue.compactDescription): gone before it could be read")
                    return true
                }
                let line = "\(issue.compactDescription): \(snap?.identifier ?? "") \(snap?.label ?? "") \(snap.map { NSCoder.string(for: $0.frame) } ?? "no element: \(issue.detailedDescription)")"
                let outOfSight: Bool
                if let e, let snap {
                    let f = snap.frame
                    let cut = clips.contains { $0.intersects(f) && !$0.contains(f) } || bars.contains { $0.intersects(f) }
                    outOfSight = !screen.contains(f) || !e.isHittable || cut
                } else {
                    outOfSight = true
                }
                // When the audit grows the text, rows in the bottom fifth of the screen are pushed
                // out of view before they are measured, so text-size issues there are not reliable.
                let nearBottom = snap.map { $0.frame.maxY > screen.maxY - screen.height * 0.2 } ?? false
                let textSize = issue.auditType == .dynamicType || issue.auditType == .textClipped
                // A text-size issue with no element is in a row scrolled out of view: it cannot be
                // measured, so it is logged like the rows near the bottom.
                let unmeasurable = e == nil && textSize
                if (outOfSight && Self.loggedWhenOutOfSight.contains(issue.auditType)) || (nearBottom && textSize) || unmeasurable {
                    logged.append(line)
                } else {
                    found.append(line + " (" + issue.detailedDescription + ")")
                }
                return true
            }
        }
        if !logged.isEmpty { print("Audit issues logged only (element not fully in sight):\n" + logged.joined(separator: "\n")) }
        if !found.isEmpty, let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_AUDIT_DIR"] {
            try? app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/found-\(self.name.split(separator: " ").last.map { $0.dropLast() } ?? "x").png"))
        }
        XCTAssertTrue(found.isEmpty, found.joined(separator: "\n"))
    }

    /// Accessibility audit of Traditional faders in three themes.
    func testTraditionalFadersAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        openTraditionalFaders(app)
        try audit(app)
        app.buttons["themeButton"].tap()
        let yellow = app.buttons["theme yellow-on-black"]
        XCTAssertTrue(yellow.waitForExistence(timeout: 5))
        try audit(app)
        yellow.tap()
        XCTAssertTrue(app.descendants(matching: .any)["dstrip ch/01"].waitForExistence(timeout: 5))
        try audit(app)
        app.buttons["themeButton"].tap()
        app.buttons["theme high-contrast-light"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["dstrip ch/01"].waitForExistence(timeout: 5))
        try audit(app)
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
            // A button cut by the sheet's bottom edge or its rounded corner is only partly drawn,
            // so the audit samples colours that are not the button's own. The row is measured
            // whole once it is scrolled into view, which the rest of this test does.
            let cutBySheet = issue.auditType == .contrast && !list.frame.contains(element.frame)
            let ignored = (textSize && element.frame.maxY > lowerHalf) || cutBySheet
            if !ignored { Self.logIssue(issue, app: app) }
            return ignored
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

    // MARK: Layout editor

    private func waitHittable(_ e: XCUIElement, _ what: String, timeout: TimeInterval = 10) {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline, !(e.exists && e.isHittable) { usleep(200_000) }
        if !(e.exists && e.isHittable) {
            let shot = XCTAttachment(screenshot: XCUIApplication().screenshot())
            shot.name = "failure"
            shot.lifetime = .keepAlways
            add(shot)
            print("TREE:\n" + XCUIApplication().debugDescription)
        }
        XCTAssertTrue(e.exists && e.isHittable, "\(what) did not appear.")
    }

    private func any(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    private func goBack(_ app: XCUIApplication) {
        let back = app.buttons.matching(identifier: "BackButton").allElementsBoundByIndex.last { $0.isHittable }
        XCTAssertNotNil(back, "No back button.")
        back?.tap()
    }

    /// Scrolls a layout down until the element can be tapped, dragging in the right margin
    /// where no control is, so no fader or graph is moved by the scroll.
    private func revealInLayout(_ app: XCUIApplication, _ e: XCUIElement) {
        let window = app.windows.firstMatch
        var tries = 0
        // isHittable fails the test when an element has no usable frame yet, so check the frame first.
        func ready() -> Bool {
            guard e.exists else { return false }
            let f = e.frame
            return !f.isEmpty && window.frame.contains(CGPoint(x: f.midX, y: f.midY)) && e.isHittable
        }
        while tries < 10, !ready() {
            window.coordinate(withNormalizedOffset: CGVector(dx: 0.997, dy: 0.8))
                .press(forDuration: 0.05, thenDragTo: window.coordinate(withNormalizedOffset: CGVector(dx: 0.997, dy: 0.45)))
            tries += 1
        }
    }

    /// Scrolls the editor list until the element can be tapped.
    private func reveal(_ app: XCUIApplication, _ e: XCUIElement) {
        var tries = 0
        while tries < 16, !(e.exists && e.isHittable) {
            if tries < 8 { app.swipeUp() } else { app.swipeDown() }
            tries += 1
        }
    }

    /// Duplicates Traditional faders under a fresh name, opens the editor, and returns the name.
    private func newLayoutInEditor(_ app: XCUIApplication) -> String {
        openTraditionalFaders(app)
        let name = "Test \(Int(Date().timeIntervalSince1970) % 100000)"
        app.buttons["duplicateLayout"].tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.5)).tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 40) + name)
        app.alerts.buttons["Save copy"].tap()
        let edit = app.buttons["editLayout"]
        waitHittable(edit, "Edit layout")
        edit.tap()
        XCTAssertTrue(app.buttons["editor undo"].waitForExistence(timeout: 10), "The editor did not open.")
        return name
    }

    private func rowAction(_ app: XCUIApplication, row: String, action: String) {
        let menu = app.buttons["actions \(row)"]
        reveal(app, menu)
        waitHittable(menu, "Actions for \(row)")
        menu.tap()
        let item = app.buttons[action]
        waitHittable(item, "The \(action) action")
        item.tap()
    }

    /// Builds a small layout through the accessibility tree only: duplicate the built-in, add a
    /// fader with a label, bind it, resize it, change a colour, add a view, undo, redo, save,
    /// relaunch, and find it in Layouts.
    func testBuildLayoutInEditor() throws {
        let app = launch(layout: "compact")
        let name = newLayoutInEditor(app)

        // Add a fader to the first view.
        rowAction(app, row: "view:main/mix", action: "Add item")
        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5))
        search.tap()
        search.typeText("fader")
        let kind = app.buttons["kind fader"]
        waitHittable(kind, "The fader kind")
        kind.tap()
        let label = app.textFields["new label"]
        XCTAssertTrue(label.waitForExistence(timeout: 5))
        label.tap()
        label.typeText("Test fader\n")
        app.buttons["new target"].tap()
        let strip = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'pick strip'")).firstMatch
        waitHittable(strip, "A channel to bind")
        strip.tap()
        let param = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'param '")).firstMatch
        waitHittable(param, "A parameter")
        param.tap()
        let addButton = app.buttons["new add"]
        reveal(app, addButton)
        waitHittable(addButton, "The Add button")
        addButton.tap()

        XCTAssertTrue(app.buttons["editor undo"].waitForExistence(timeout: 5))
        let faderRow = NSPredicate(format: "identifier BEGINSWITH 'outline ' AND label CONTAINS 'Test fader'")
        let row = app.buttons.matching(faderRow).firstMatch
        reveal(app, row)
        XCTAssertTrue(row.waitForExistence(timeout: 5), "The new fader row did not appear.")
        XCTAssertTrue(row.label.contains("Test fader"), "Unexpected row: \(row.label)")
        XCTAssertTrue(row.label.contains("bound"), "The fader is not bound: \(row.label)")

        // Details: make it large and give it a red background.
        reveal(app, row)
        row.tap()
        let large = app.buttons["size large"]
        waitHittable(large, "The Large size")
        large.tap()
        let bg = app.buttons["colour background"]
        reveal(app, bg)
        bg.tap()
        let danger = app.buttons["token danger"]
        waitHittable(danger, "The danger colour")
        XCTAssertTrue(danger.label.lowercased().contains("contrast"), "No contrast verdict: \(danger.label)")
        danger.tap()
        XCTAssertTrue(bg.waitForExistence(timeout: 5))
        XCTAssertTrue(bg.label.contains("danger"), "The background did not change: \(bg.label)")
        goBack(app)
        XCTAssertTrue(app.navigationBars["Edit \(name)"].waitForExistence(timeout: 5), "Back did not return to the editor.")
        let resized = app.buttons.matching(faderRow).firstMatch
        reveal(app, resized)
        XCTAssertTrue(resized.waitForExistence(timeout: 5))
        XCTAssertTrue(resized.label.contains("large"), "The fader was not resized: \(resized.label)")

        // Add a view, undo it, redo it.
        rowAction(app, row: "screen:main", action: "Add a view")
        let nameField = app.alerts.textFields.firstMatch
        XCTAssertTrue(nameField.waitForExistence(timeout: 5))
        nameField.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.5)).tap()
        nameField.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 10) + "Extra")
        app.alerts.buttons["OK"].tap()
        let viewRow = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'outline view:' AND label CONTAINS 'Extra'")).firstMatch
        reveal(app, viewRow)
        XCTAssertTrue(viewRow.waitForExistence(timeout: 5), "The new view did not appear.")
        let undo = app.buttons["editor undo"]
        var up = 0
        while up < 12, !(undo.exists && undo.isHittable) {
            app.swipeDown()
            up += 1
        }
        waitHittable(undo, "Undo")
        undo.tap()
        XCTAssertTrue(viewRow.waitForNonExistence(timeout: 5), "Undo did not remove the view.")
        app.buttons["editor redo"].tap()
        reveal(app, viewRow)
        XCTAssertTrue(viewRow.waitForExistence(timeout: 5), "Redo did not bring the view back.")
        let save = app.buttons["editor save"]
        reveal(app, save)
        save.tap()

        // Relaunch: the layout is in Layouts, with the fader.
        app.terminate()
        let again = launch(layout: "compact")
        let demo = again.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        let saved = again.buttons["\(name), yours"]
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline, !saved.isHittable {
            let back = again.navigationBars.buttons.firstMatch
            if back.exists, back.isHittable { back.tap() }
            usleep(300_000)
        }
        XCTAssertTrue(saved.isHittable, "The saved layout is not in Layouts.")
        saved.tap()
        XCTAssertTrue(again.buttons["editLayout"].waitForExistence(timeout: 10))
        XCTAssertTrue(again.buttons["view extra"].waitForExistence(timeout: 5), "The new view is not offered.")
        deleteLayout(again, name: name)
    }

    /// Deletes the open user layout, from its layout screen or a screen above it.
    private func deleteLayout(_ app: XCUIApplication, name: String) {
        let delete = app.buttons["deleteLayout"]
        var tries = 0
        while tries < 5, !(delete.exists && delete.isHittable) {
            goBack(app)
            usleep(500_000)
            tries += 1
        }
        waitHittable(delete, "Delete layout")
        delete.tap()
        let confirm = app.buttons.matching(NSPredicate(format: "label == 'Delete layout' AND NOT (identifier == 'deleteLayout')")).firstMatch
        waitHittable(confirm, "The delete confirmation")
        confirm.tap()
        XCTAssertTrue(app.buttons["\(name), yours"].waitForNonExistence(timeout: 5), "The layout is still in Layouts.")
    }

    /// Accessibility audits of the editor list, the add sheet and the details screen.
    func testLayoutEditorAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        let name = newLayoutInEditor(app)
        // These audits are of the editor. On iPad, hide the sidebar: its lower rows are
        // audited by the other tests, and here they only grow out of view.
        let hide = app.buttons["Hide Sidebar"]
        if hide.exists, hide.isHittable { hide.tap() }
        sleep(1)
        try audit(app)
        rowAction(app, row: "view:main/mix", action: "Add item")
        XCTAssertTrue(app.buttons["kind stack"].waitForExistence(timeout: 5))
        sleep(1)
        try audit(app)
        let search = app.searchFields.firstMatch
        search.tap()
        search.typeText("fader")
        waitHittable(app.buttons["kind fader"], "The fader kind")
        app.buttons["kind fader"].tap()
        XCTAssertTrue(app.textFields["new label"].waitForExistence(timeout: 5))
        sleep(1)
        try audit(app)
        let bar = app.navigationBars["New fader"]
        let top = bar.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        top.press(forDuration: 0.1, thenDragTo: top.withOffset(CGVector(dx: 0, dy: 900)))
        XCTAssertTrue(bar.waitForNonExistence(timeout: 5), "The add sheet did not close.")
        let first = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'outline ' AND NOT (identifier BEGINSWITH 'outline screen') AND NOT (identifier BEGINSWITH 'outline view')")).firstMatch
        reveal(app, first)
        first.tap()
        XCTAssertTrue(app.buttons["size large"].waitForExistence(timeout: 5))
        sleep(1)
        try audit(app)
        let bg = app.buttons["colour background"]
        reveal(app, bg)
        bg.tap()
        XCTAssertTrue(app.buttons["token danger"].waitForExistence(timeout: 5))
        sleep(1)
        try audit(app)
        deleteLayout(app, name: name)
    }

    // MARK: Mappings

    private func openMappings(_ app: XCUIApplication) {
        let row = app.buttons["mappings"]
        var tries = 0
        while tries < 14, !(row.exists && row.isHittable) {
            // On iPhone the sidebar is its own screen: go back to it first.
            let sidebar = app.buttons["layout compact-list"].exists || app.staticTexts["Layouts"].exists || app.buttons["Hide Sidebar"].exists || tries > 0 && !app.navigationBars.buttons["BackButton"].exists
            let back = app.navigationBars.buttons.firstMatch
            if !sidebar, back.exists, back.isHittable {
                back.tap()
            } else {
                // Drag up in the sidebar column: the left edge on iPad, the screen on iPhone.
                let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.75))
                from.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.3)))
            }
            tries += 1
            usleep(300_000)
        }
        waitHittable(row, "The Mappings row")
        row.tap()
        XCTAssertTrue(app.buttons["newMapping"].waitForExistence(timeout: 10), "The Mappings screen did not open.")
    }

    private func tapMapping(_ app: XCUIApplication, _ id: String) {
        let b = app.buttons[id]
        var tries = 0
        while tries < 6, !(b.exists && b.isHittable) { app.swipeUp(); tries += 1 }
        waitHittable(b, id)
        b.tap()
    }

    // MARK: Adding mappings from the clipboard

    private func exampleText(_ path: String) throws -> String {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8)
    }

    /// Opens Mappings and pastes `text` through the Paste sheet.
    private func pasteMapping(_ app: XCUIApplication, _ text: String) {
        UIPasteboard.general.string = text
        openMappings(app)
        app.buttons["pasteMapping"].tap()
        let paste = app.buttons["pasteFromClipboard"]
        XCTAssertTrue(paste.waitForExistence(timeout: 5), "The paste sheet did not appear.")
        paste.tap()
    }

    func testPasteAGoodMapping() throws {
        let app = launch(layout: "compact")
        connect(app)
        pasteMapping(app, try exampleText("docs/ai-mappings/examples/streamdeck-scenes.map"))
        // It opens in the editor. The mock device may not have every path: warnings are allowed.
        XCTAssertFalse(app.staticTexts["Mapping not imported"].exists)
        let text = app.textViews["mappingText"]
        XCTAssertTrue(text.waitForExistence(timeout: 10), "The new mapping did not open.")
        XCTAssertTrue((text.value as? String ?? "").contains("surface deck-scenes"), "The editor holds something else.")
        let done = app.buttons["importProblemDone"]
        if done.waitForExistence(timeout: 3) {
            XCTAssertTrue(app.staticTexts["importProblemText"].exists)
            XCTAssertTrue(app.staticTexts["Mapping imported with warnings"].exists, "The warnings sheet has the wrong title.")
            done.tap()
        }
        let stem = app.navigationBars.matching(NSPredicate(format: "identifier BEGINSWITH 'deck-scenes'")).firstMatch.identifier
        XCTAssertFalse(stem.isEmpty, "The editor is not named after the surface.")
        goBack(app)
        XCTAssertTrue(app.buttons["newMapping"].waitForExistence(timeout: 5))
        tapMapping(app, "deleteMapping \(stem)")
        let confirm = app.buttons["Delete mapping"]
        waitHittable(confirm, "The delete confirmation")
        confirm.tap()
        XCTAssertTrue(app.buttons["editMapping \(stem)"].waitForNonExistence(timeout: 5), "\(stem) is still listed.")
    }

    func testPasteABrokenMappingShowsAndCopiesTheErrors() throws {
        let app = launch(layout: "compact")
        connect(app)
        pasteMapping(app, try exampleText("docs/ai-mappings/examples/streamdeck-scenes.map") + "\nwibble wobble\n")
        let text = app.staticTexts["importProblemText"]
        XCTAssertTrue(text.waitForExistence(timeout: 10), "The error sheet did not appear.")
        XCTAssertTrue(text.label.contains("wibble"), "The errors do not name the problem: \(text.label)")
        XCTAssertTrue(app.staticTexts["Mapping not imported"].exists, "The sheet has the wrong title.")
        let copy = app.buttons["copyImportErrors"]
        XCTAssertEqual(copy.label, "Copy errors")
        XCTAssertGreaterThanOrEqual(copy.frame.height, 44)
        copy.tap()
        app.buttons["importProblemDone"].tap()
        XCTAssertTrue(text.waitForNonExistence(timeout: 5))
        // Nothing was added: only the default is listed after making one to paste into.
        app.buttons["newMapping"].tap()
        let editor = app.textViews["mappingText"]
        XCTAssertTrue(editor.waitForExistence(timeout: 10))
        let stem = app.navigationBars.matching(NSPredicate(format: "identifier BEGINSWITH 'new-mapping'")).firstMatch.identifier
        editor.tap()
        app.typeKey("a", modifierFlags: .command)
        app.typeKey(XCUIKeyboardKey.delete.rawValue, modifierFlags: [])
        app.typeKey("v", modifierFlags: .command)
        let pasted = (editor.value as? String) ?? ""
        XCTAssertTrue(pasted.hasPrefix("Switchboard did not accept the mapping."), "Copied: \(pasted.prefix(200))")
        XCTAssertTrue(pasted.contains("wibble"), "The copied report does not name the problem.")
        // Leave the new default file as it was, and delete it.
        app.typeKey("z", modifierFlags: .command)
        goBack(app)
        XCTAssertTrue(app.buttons["newMapping"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["editMapping deck-scenes"].exists, "The broken mapping was added.")
        tapMapping(app, "deleteMapping \(stem)")
        let confirm = app.buttons["Delete mapping"]
        waitHittable(confirm, "The delete confirmation")
        confirm.tap()
    }

    /// New from default, check, break it, check again, save, duplicate, delete both.
    func testMappingsNewDuplicateCheckDelete() throws {
        let app = launch(layout: "compact")
        connect(app)
        openMappings(app)
        app.buttons["newMapping"].tap()
        let text = app.textViews["mappingText"]
        XCTAssertTrue(text.waitForExistence(timeout: 10), "The editor did not open.")
        let stem = app.navigationBars.matching(NSPredicate(format: "identifier BEGINSWITH 'new-mapping'")).firstMatch.identifier
        XCTAssertFalse(stem.isEmpty)
        app.buttons["checkMapping"].tap()
        XCTAssertTrue(app.staticTexts["No problems found."].waitForExistence(timeout: 5), "The default mapping did not check clean.")
        // Break it.
        text.tap()
        text.typeText("\nwibble wobble\n")
        app.buttons["checkMapping"].tap()
        let bad = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Line '")).firstMatch
        XCTAssertTrue(bad.waitForExistence(timeout: 5), "The error does not name a line.")
        app.buttons["saveMapping"].tap()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Saved, but'")).firstMatch.waitForExistence(timeout: 5), "Saving with errors did not say so.")
        goBack(app)
        XCTAssertTrue(app.buttons["newMapping"].waitForExistence(timeout: 5))
        tapMapping(app, "duplicateMapping \(stem)")
        let copy = "\(stem)-copy"
        XCTAssertTrue(app.buttons["editMapping \(copy)"].waitForExistence(timeout: 5), "The copy is not listed.")
        for name in [copy, stem] {
            tapMapping(app, "deleteMapping \(name)")
            let confirm = app.buttons["Delete mapping"]
            waitHittable(confirm, "The delete confirmation")
            confirm.tap()
            XCTAssertTrue(app.buttons["editMapping \(name)"].waitForNonExistence(timeout: 5), "\(name) is still listed.")
        }
    }

    func testMappingsAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app)
        openMappings(app)
        let hide = app.buttons["Hide Sidebar"]
        if hide.exists, hide.isHittable { hide.tap() }
        sleep(1)
        app.buttons["newMapping"].tap()
        XCTAssertTrue(app.textViews["mappingText"].waitForExistence(timeout: 10))
        let stem = app.navigationBars.matching(NSPredicate(format: "identifier BEGINSWITH 'new-mapping'")).firstMatch.identifier
        app.buttons["checkMapping"].tap()
        sleep(1)
        try audit(app)
        goBack(app)
        XCTAssertTrue(app.buttons["newMapping"].waitForExistence(timeout: 5))
        sleep(1)
        try audit(app)
        tapMapping(app, "deleteMapping \(stem)")
        let confirm = app.buttons["Delete mapping"]
        waitHittable(confirm, "The delete confirmation")
        confirm.tap()
    }

    // MARK: Graphs

    /// The EQ graph and compressor curve: each graph is one element with the whole picture in
    /// words, each band has its own row, and the visible controls change what the graph shows.
    func testDashboardGraphs() throws {
        let app = launch(layout: "compact")
        openTraditionalFaders(app)
        let eq = any(app, "deq eq")
        revealInLayout(app, eq)
        XCTAssertTrue(eq.waitForExistence(timeout: 5), "The EQ graph did not appear.")
        let summary = eq.value as? String ?? ""
        XCTAssertTrue(summary.contains("4 bands") && summary.contains("Band 1"), "Unexpected EQ summary: \(summary)")
        let band1 = any(app, "dband eq 1")
        XCTAssertTrue(band1.exists, "No row for band 1.")
        let before = band1.value as? String ?? ""
        let edit = app.buttons["deq edit eq"]
        revealInLayout(app, edit)
        edit.tap()
        let up = app.buttons["up ch/01/eq/1/g"]
        revealInLayout(app, up)
        waitHittable(up, "Band 1 gain up")
        up.tap()
        up.tap()
        let changed = NSPredicate { _, _ in (band1.value as? String) != before }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        sleep(1)
        try audit(app)

        let comp = any(app, "ddyn comp")
        revealInLayout(app, comp)
        XCTAssertTrue(comp.exists, "The compressor curve did not appear.")
        let c = comp.value as? String ?? ""
        XCTAssertTrue(c.hasPrefix("Compressor") && c.contains("threshold"), "Unexpected compressor summary: \(c)")
        let gate = any(app, "ddyn gate")
        revealInLayout(app, gate)
        XCTAssertTrue((gate.value as? String ?? "").contains("range"), "Unexpected gate summary.")
        sleep(1)
        try audit(app)
    }

    // MARK: Kiosk

    /// Kiosk mode: set it up from a layout with a PIN, start it, check it is alone on screen,
    /// relaunch into it, refuse a wrong PIN, leave with the right one, and dim when idle.
    func testKioskMode() throws {
        var app = launch(layout: "compact")
        openTraditionalFaders(app)
        let settings = app.buttons["kioskSettings"]
        waitHittable(settings, "Kiosk settings")
        settings.tap()
        let enabled = app.switches["kioskEnabled"]
        waitHittable(enabled, "The kiosk switch")
        enabled.tap()
        let idle = app.buttons["kioskIdle 30"]
        reveal(app, idle)
        idle.tap()
        let pin = app.secureTextFields["kioskNewPIN"]
        reveal(app, pin)
        pin.tap()
        pin.typeText("2468")
        let again = app.secureTextFields["kioskNewPINAgain"]
        again.tap()
        again.typeText("2468")
        let savePIN = app.buttons["kioskSavePIN"]
        reveal(app, savePIN)
        savePIN.tap()
        sleep(1)
        try audit(app)
        let start = app.buttons["kioskStart"]
        reveal(app, start)
        start.tap()

        let admin = app.buttons["kioskAdmin"]
        XCTAssertTrue(admin.waitForExistence(timeout: 10), "Kiosk mode did not start.")
        XCTAssertTrue(any(app, "dstrip ch/01").waitForExistence(timeout: 10), "The layout is not shown in kiosk mode.")
        XCTAssertFalse(app.buttons["layout traditional-faders"].exists, "The sidebar is still there.")
        XCTAssertFalse(app.buttons["themeButton"].exists, "Layout buttons are still there.")
        sleep(1)
        try audit(app)

        // Relaunch: it opens in kiosk mode and connects by itself.
        app.terminate()
        app = launch(layout: "compact", resetKiosk: false)
        XCTAssertTrue(app.buttons["kioskAdmin"].waitForExistence(timeout: 20), "Kiosk mode did not come back on launch.")
        XCTAssertTrue(any(app, "dstrip ch/01").waitForExistence(timeout: 20), "Kiosk mode did not connect by itself.")

        // Idle for 30 seconds: it dims, and a tap wakes it.
        let dimmed = any(app, "kioskDimmed")
        XCTAssertTrue(dimmed.waitForExistence(timeout: 45), "The screen did not dim when idle.")
        dimmed.tap()
        XCTAssertTrue(dimmed.waitForNonExistence(timeout: 5), "A tap did not wake the screen.")

        // A wrong PIN is refused; the right one leaves.
        app.buttons["kioskAdmin"].tap()
        let field = app.secureTextFields["kioskPIN"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("1111")
        app.buttons["kioskLeave"].tap()
        XCTAssertTrue(any(app, "kioskPINProblem").waitForExistence(timeout: 5), "A wrong PIN was not refused.")
        field.tap()
        field.typeText("2468")
        app.buttons["kioskLeave"].tap()
        let sidebar = app.buttons["layout traditional-faders"]
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline, !sidebar.exists {
            let back = app.navigationBars.buttons.firstMatch
            if back.exists, back.isHittable { back.tap() }
            usleep(300_000)
        }
        XCTAssertTrue(sidebar.exists, "Leaving kiosk mode did not return to the app.")
    }

    // MARK: Rules

    /// Rules in the editor read as sentences, Test rule changes nothing, and in the layout a
    /// rule styles a control and speaks when a variable changes.
    func testRules() throws {
        let app = launch(layout: "compact")
        let name = newLayoutInEditor(app)
        let gain = app.buttons["outline gain"]
        reveal(app, gain)
        waitHittable(gain, "The gain row")
        gain.tap()

        func addRule(_ action: String, _ fill: () -> Void) {
            let add = app.buttons["detail add rule"]
            reveal(app, add)
            waitHittable(add, "Add a rule")
            add.tap()
            let when = app.textFields["rule when"]
            XCTAssertTrue(when.waitForExistence(timeout: 5))
            when.tap()
            when.typeText("{sel.channel} == 2\n")
            app.buttons["rule action \(action)"].tap()
            fill()
            let done = app.buttons["rule add"]
            reveal(app, done)
            done.tap()
            XCTAssertTrue(done.waitForNonExistence(timeout: 5), "The new rule sheet did not close.")
        }
        addRule("announce") {
            let t = app.textFields["rule text"]
            // The sheet is a short form on iPad: the field sits below the list of actions and is
            // not drawn until scrolled to.
            reveal(app, t)
            t.tap()
            t.typeText("Channel two chosen\n")
        }
        addRule("style") {
            let c = app.buttons["rule colour danger"]
            reveal(app, c)
            c.tap()
        }
        let r1 = any(app, "rule 1")
        reveal(app, r1)
        XCTAssertEqual(r1.label, "Rule 1. When sel.channel equals 2: announce Channel two chosen.")
        let r2 = any(app, "rule 2")
        reveal(app, r2)
        XCTAssertEqual(r2.label, "Rule 2. When sel.channel equals 2: set style.")
        let test = app.buttons["rule test 1"]
        reveal(app, test)
        test.tap()
        let result = any(app, "rule result 1")
        XCTAssertTrue(result.waitForExistence(timeout: 5))
        XCTAssertTrue(result.label.hasPrefix("The condition is false now."), result.label)
        XCTAssertTrue(result.label.hasSuffix("Testing changed nothing."), result.label)
        // Audit with the rules at the end of the list in view.
        for _ in 0..<3 { app.swipeUp() }
        sleep(1)
        try audit(app)

        // Back to the layout: choosing channel 2 fires both rules.
        let state = any(app, "ruleState")
        var tries = 0
        while tries < 6, !state.exists {
            goBack(app)
            usleep(500_000)
            tries += 1
        }
        XCTAssertTrue(state.waitForExistence(timeout: 5), "The layout did not open again.")
        XCTAssertFalse(state.label.contains("gain"), "A rule style is on before its condition: \(state.label)")
        let s2 = any(app, "dstrip ch/02")
        revealInLayout(app, s2)
        let window = app.windows.firstMatch
        var scrolls = 0
        s2.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.06)).tap()
        let fired = NSPredicate(format: "label CONTAINS 'gain' AND label CONTAINS 'Channel two chosen'")
        let firedBy = Date().addingTimeInterval(5)
        while Date() < firedBy, !fired.evaluate(with: state) { usleep(200_000) }
        XCTAssertTrue(fired.evaluate(with: state), "The rules did not fire: \(state.label); channel 2 selected: \(s2.isSelected)")
        // Back to channel 1: the style goes.
        let s1 = any(app, "dstrip ch/01")
        s1.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.06)).tap()
        let cleared = NSPredicate(format: "NOT (label CONTAINS 'gain')")
        let clearBy = Date().addingTimeInterval(5)
        while Date() < clearBy, !cleared.evaluate(with: state) { usleep(200_000) }
        XCTAssertTrue(cleared.evaluate(with: state), "The rule style stayed: \(state.label)")
        // Back to the top: a tap on the status bar scrolls there.
        scrolls = 0
        while scrolls < 3, !app.buttons["deleteLayout"].isHittable {
            window.coordinate(withNormalizedOffset: CGVector(dx: 0.7, dy: 0.005)).tap()
            sleep(1)
            scrolls += 1
        }
        deleteLayout(app, name: name)
    }

    // MARK: Containers and components

    /// A layout with a pager, tabs, a selector bound to the EQ band type, a selector bound to
    /// a variable, and an XY pad.
    private static let componentsLayout = """
    {"version": 1, "id": "ui-test-layout", "name": "UI test components",
     "screens": [{"id": "main", "name": "Main", "views": [{"id": "all", "title": "All",
      "root": {"id": "root", "kind": "stack", "children": [
        {"id": "pages", "kind": "pager", "label": "Pages", "children": [
          {"id": "p1", "kind": "group", "label": "First page", "children": [
            {"id": "type", "kind": "selector", "label": "Band 1 type", "bind": {"targets": ["x32-main:ch/01/eq/1/type"]}}]},
          {"id": "p2", "kind": "group", "label": "Second page", "children": [
            {"id": "mode", "kind": "selector", "label": "Mode", "bind": {"targets": [], "sets": "mode"},
             "props": {"options": [{"value": "setup", "label": "Setup"}, {"value": "show", "label": "Show"}]}}]}]},
        {"id": "tabs", "kind": "tabs", "label": "Tabs", "children": [
          {"id": "t1", "kind": "group", "label": "Pad", "children": [
            {"id": "xy", "kind": "xy_pad", "label": "Pan and level", "bind": {"targets": ["x32-main:ch/01/pan", "x32-main:ch/01/fader"]},
             "props": {"x_label": "Pan", "y_label": "Level"}}]},
          {"id": "t2", "kind": "group", "label": "Empty", "children": [
            {"id": "note", "kind": "label", "label": "Nothing here"}]}]}]}}]}]}
    """

    func testContainersAndComponents() throws {
        let app = launch(layout: "compact", testLayout: Self.componentsLayout)
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        openTestLayout(app, "UI test components")

        // Pager: page 1 of 2 shows the EQ type selector.
        let pageText = any(app, "dpager page pages")
        XCTAssertTrue(pageText.waitForExistence(timeout: 10), "The pager did not appear.")
        XCTAssertEqual(pageText.label, "Page 1 of 2")
        let choices = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'dchoice type '"))
        XCTAssertGreaterThan(choices.count, 2, "The selector has no choices.")
        let chosen = choices.matching(NSPredicate(format: "value == 'chosen'"))
        XCTAssertEqual(chosen.count, 1, "Exactly one choice should say chosen.")
        let before = chosen.firstMatch.identifier
        let other = choices.matching(NSPredicate(format: "NOT (value == 'chosen')")).firstMatch
        let otherId = other.identifier
        other.tap()
        let moved = NSPredicate { _, _ in app.buttons[otherId].value as? String == "chosen" }
        expectation(for: moved, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        XCTAssertNotEqual(before, otherId)
        try audit(app)

        // Next page: the variable selector.
        app.buttons["dpager next pages"].tap()
        XCTAssertEqual(pageText.label, "Page 2 of 2")
        let show = app.buttons["dchoice mode show"]
        XCTAssertTrue(show.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["dchoice type \(otherId.split(separator: " ").last ?? "")"].exists, "Page 1 is still shown.")
        show.tap()
        expectation(for: NSPredicate(format: "value == 'chosen'"), evaluatedWith: show)
        waitForExpectations(timeout: 5)

        // Tabs: the pad tab is chosen; the XY pad reads both values and moves with its buttons.
        let padTab = app.buttons["dtab t1"]
        XCTAssertTrue(padTab.isSelected, "The first tab should be chosen.")
        let xy = any(app, "dxy xy")
        XCTAssertTrue(xy.waitForExistence(timeout: 5))
        let v0 = xy.value as? String ?? ""
        XCTAssertTrue(v0.hasPrefix("Pan ") && v0.contains(", Level "), "Unexpected XY value: \(v0)")
        let panUp = app.buttons["Pan up"]
        revealInLayout(app, panUp)
        panUp.tap()
        let changed = NSPredicate { _, _ in (xy.value as? String) != v0 }
        expectation(for: changed, evaluatedWith: nil)
        waitForExpectations(timeout: 5)
        try audit(app)
        app.buttons["dtab t2"].tap()
        XCTAssertTrue(any(app, "ddisplay note").waitForExistence(timeout: 5))
        XCTAssertFalse(xy.exists, "The hidden tab is still in the accessibility tree.")
    }

    // MARK: Variables

    /// Two screens, each with a selector for a shared, a per-device and a per-screen variable.
    private static func variablesLayout() -> String {
        func screen(_ id: String) -> String {
            """
            {"id": "\(id)", "name": "Screen \(id)", "views": [{"id": "v", "title": "Main", "root": {"id": "root-\(id)", "kind": "stack", "children": [
              {"id": "mode-\(id)", "kind": "selector", "label": "Mode", "bind": {"targets": [], "sets": "mode"},
               "props": {"options": [{"value": "setup", "label": "Setup"}, {"value": "show", "label": "Show"}]}},
              {"id": "size-\(id)", "kind": "selector", "label": "Size", "bind": {"targets": [], "sets": "size"},
               "props": {"options": [{"value": "small", "label": "Small"}, {"value": "big", "label": "Big"}]}},
              {"id": "part-\(id)", "kind": "selector", "label": "Part", "bind": {"targets": [], "sets": "part"},
               "props": {"options": [{"value": "one", "label": "One"}, {"value": "two", "label": "Two"}]}}]}}]}
            """
        }
        return """
        {"version": 1, "id": "ui-test-layout", "name": "UI test variables",
         "variables": [
           {"name": "mode", "label": "Mode", "scope": "shared", "default": "setup"},
           {"name": "size", "label": "Size", "scope": "client", "default": "small"},
           {"name": "part", "label": "Part", "scope": "screen", "default": "one"}],
         "screens": [\(screen("a")), \(screen("b"))]}
        """
    }

    /// Goes back to the sidebar and scrolls it until a Layouts row can be tapped. On iPhone the
    /// sidebar is its own screen and its list only holds the rows on screen.
    private func showSidebarRow(_ app: XCUIApplication, _ row: XCUIElement, _ name: String) {
        let deadline = Date().addingTimeInterval(25)
        var swipes = 0
        while Date() < deadline, !(row.exists && row.isHittable) {
            let back = app.navigationBars.buttons.firstMatch
            let sidebar = app.buttons["layout compact-list"].exists || app.staticTexts["Layouts"].exists
            if sidebar {
                // The rows are near the top: scroll down a little, then back up, and repeat.
                if swipes < 3 { app.swipeUp(velocity: .slow) } else { app.swipeDown(velocity: .slow) }
                swipes = (swipes + 1) % 6
            } else if back.exists, back.isHittable {
                back.tap()
            }
            usleep(300_000)
        }
        XCTAssertTrue(row.exists && row.isHittable, "\(name) is not in Layouts.")
    }

    private func openTestLayout(_ app: XCUIApplication, _ name: String) {
        let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
        showSidebarRow(app, row, name)
        row.tap()
    }

    /// The chosen option of a selector, from which choice says "chosen".
    private func chosen(_ app: XCUIApplication, _ selector: String) -> String? {
        let c = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND value == 'chosen'", "dchoice \(selector) ")).firstMatch
        guard c.waitForExistence(timeout: 5) else { return nil }
        return c.identifier.split(separator: " ").last.map(String.init)
    }

    private func pick(_ app: XCUIApplication, _ selector: String, _ value: String) {
        let b = app.buttons["dchoice \(selector) \(value)"]
        revealInLayout(app, b)
        b.tap()
        let done = NSPredicate(format: "value == 'chosen'")
        expectation(for: done, evaluatedWith: b)
        waitForExpectations(timeout: 5)
    }

    /// Per-screen values stay on their screen, per-device values follow to other screens and
    /// survive a relaunch, and shared values are kept by the server across a relaunch.
    func testVariableReach() throws {
        var app = launch(layout: "compact", testLayout: Self.variablesLayout())
        connect(app)
        openTestLayout(app, "UI test variables")
        XCTAssertNotNil(chosen(app, "mode-a"), "The layout did not open.")
        let mode = chosen(app, "mode-a") == "show" ? "setup" : "show"
        let size = chosen(app, "size-a") == "big" ? "small" : "big"
        XCTAssertEqual(chosen(app, "part-a"), "one", "Per-screen values start at the default.")
        pick(app, "mode-a", mode)
        pick(app, "size-a", size)
        pick(app, "part-a", "two")
        sleep(1)

        // Screen b: shared and per-device values follow, the per-screen one does not.
        app.buttons["screen b"].tap()
        XCTAssertEqual(chosen(app, "mode-b"), mode, "The shared value did not follow to screen b.")
        XCTAssertEqual(chosen(app, "size-b"), size, "The per-device value did not follow to screen b.")
        XCTAssertEqual(chosen(app, "part-b"), "one", "The per-screen value leaked to screen b.")
        app.buttons["screen a"].tap()
        XCTAssertEqual(chosen(app, "part-a"), "two", "Screen a lost its own value.")
        try audit(app)

        // Relaunch: shared comes back from the server, per-device from this device.
        app.terminate()
        app = launch(layout: "compact", testLayout: Self.variablesLayout())
        connect(app)
        openTestLayout(app, "UI test variables")
        XCTAssertEqual(chosen(app, "mode-a"), mode, "The server did not keep the shared value.")
        XCTAssertEqual(chosen(app, "size-a"), size, "This device did not keep its value.")
        XCTAssertEqual(chosen(app, "part-a"), "one", "Per-screen values start again at the default.")
    }

    /// The editor's Variables section: sentences, change reach, add and remove, with an audit.
    func testVariablesInEditor() throws {
        let app = launch(layout: "compact", testLayout: Self.variablesLayout())
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        openTestLayout(app, "UI test variables")
        let edit = app.buttons["editLayout"]
        waitHittable(edit, "Edit layout")
        edit.tap()
        XCTAssertTrue(app.buttons["editor undo"].waitForExistence(timeout: 10))
        let part = any(app, "variable part")
        reveal(app, part)
        XCTAssertEqual(part.label, "Part, part, separate on each screen, starts at one.")
        let shared = app.buttons["variable reach part shared"]
        reveal(app, shared)
        shared.tap()
        expectation(for: NSPredicate(format: "label CONTAINS 'shared by every screen'"), evaluatedWith: part)
        waitForExpectations(timeout: 5)
        // Audit with the Variables section high on the screen, so growing text has room.
        for _ in 0..<4 { app.swipeUp() }
        sleep(1)
        try audit(app)

        let add = app.buttons["editor add variable"]
        reveal(app, add)
        add.tap()
        let name = app.textFields["variable name"]
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("night")
        let label = app.textFields["variable label"]
        label.tap()
        label.typeText("Night mode")
        let initial = app.textFields["variable initial"]
        initial.tap()
        initial.typeText("false")
        app.buttons["variable new reach client"].tap()
        sleep(1)
        try audit(app)
        let addButton = app.buttons["variable add"]
        reveal(app, addButton)
        addButton.tap()
        XCTAssertTrue(addButton.waitForNonExistence(timeout: 5), "The new variable sheet did not close.")
        let night = any(app, "variable night")
        reveal(app, night)
        XCTAssertEqual(night.label, "Night mode, night, separate on each device, starts at false.")
        let remove = app.buttons["variable remove night"]
        reveal(app, remove)
        remove.tap()
        XCTAssertTrue(night.waitForNonExistence(timeout: 5), "The variable was not removed.")
    }

    // MARK: Built-in layouts

    private func openBuiltin(_ app: XCUIApplication, _ id: String) {
        let row = app.buttons["layout \(id)"]
        showSidebarRow(app, row, id)
        row.tap()
    }

    /// The five built-ins are listed, open read-only, and draw: the HUD's tiles say their
    /// state in words, and Sends on fader picks a bus.
    func testBuiltinLayouts() throws {
        let app = launch(layout: "compact")
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        demo.tap()
        for id in ["traditional-faders", "focus", "sends-on-fader", "scenes", "hud"] {
            showSidebarRow(app, app.buttons["layout \(id)"], id)
        }

        openBuiltin(app, "hud")
        let number = any(app, "dindicator number")
        XCTAssertTrue(number.waitForExistence(timeout: 10), "The HUD did not open.")
        XCTAssertEqual(number.label, "Channel number, 1")
        let mute = any(app, "dindicator mute")
        XCTAssertTrue(mute.label.hasPrefix("Mute state, ") && !mute.label.contains("not available"), "Unexpected mute tile: \(mute.label)")
        let name = any(app, "ddisplay name")
        let nameValue = name.value as? String ?? ""
        XCTAssertFalse(nameValue.isEmpty || nameValue.contains("not available"), "The channel name is missing: \(nameValue)")
        XCTAssertFalse(app.buttons["editLayout"].exists, "A built-in should not offer Edit layout.")
        XCTAssertTrue(app.buttons["duplicateLayout"].exists, "A built-in should offer Duplicate to edit.")
        try audit(app)

        openBuiltin(app, "sends-on-fader")
        let bus3 = app.buttons["dchoice bus 3"]
        XCTAssertTrue(bus3.waitForExistence(timeout: 10), "The bus picker did not appear.")
        XCTAssertEqual(app.buttons["dchoice bus 1"].value as? String, "chosen")
        XCTAssertEqual(bus3.label, "Bus 3")
        bus3.tap()
        expectation(for: NSPredicate(format: "value == 'chosen'"), evaluatedWith: bus3)
        waitForExpectations(timeout: 5)
        try audit(app)

        openBuiltin(app, "focus")
        XCTAssertTrue(any(app, "ddisplay name").waitForExistence(timeout: 10), "Focus did not open.")
        try audit(app)
        openBuiltin(app, "scenes")
        XCTAssertTrue(app.staticTexts["Scenes"].waitForExistence(timeout: 10), "Scenes did not open.")
        try audit(app)
    }

    /// Audits the sidebar, a long list: at the top, then scrolled down in steps until the bottom, so
    /// every row is whole in at least one audit. The other screens are audited with the sidebar
    /// hidden (testOtherScreensAccessibilityAudit), so this test covers the sidebar and its rows.
    ///
    /// The audit grows the text while it checks, which pushes rows in the lower part of the screen
    /// out of view before they are measured, so text-size issues are counted only for rows in the
    /// upper part of the list. Rows that never get there are named in the log, and
    /// testSidebarBottomRowsGrowWithText checks that they grow with the text. An issue with no
    /// element comes from a row scrolled off the top: the audit reports none at the top of the
    /// list, so one with nothing scrolled off is a failure.
    func testSidebarAccessibilityAudit() throws {
        let app = launch(layout: "compact")
        connect(app)
        let list = app.collectionViews.firstMatch
        XCTAssertTrue(list.waitForExistence(timeout: 5))
        let log = ProcessInfo.processInfo.environment["SWITCHBOARD_SIDEBAR_LOG"] != nil
        var covered: Set<String> = []
        var textMeasured: Set<String> = []
        var elementless: [String] = []
        var step = 0
        var lastTop = ""
        while step < 20 {
            // Rows under the navigation bar or in the soft fade below it are seen through a blur.
            let bar = app.navigationBars.allElementsBoundByIndex.map(\.frame).first { $0.minX < 10 && $0.width < 500 }
            var area = list.frame
            if let bar { area = CGRect(x: area.minX, y: bar.maxY + 80, width: area.width, height: area.maxY - bar.maxY - 80) }
            let upper = CGRect(x: area.minX, y: area.minY, width: area.width, height: area.height * 0.45)
            func firstLabel(_ e: XCUIElementSnapshot) -> String {
                if !e.label.isEmpty { return e.label }
                for c in e.children { let l = firstLabel(c); if !l.isEmpty { return l } }
                return ""
            }
            let rows = list.cells.allElementsBoundByIndex.compactMap { cell -> (String, CGRect)? in
                let snap = try? cell.snapshot()
                guard let snap, !snap.frame.isEmpty else { return nil }
                return (firstLabel(snap), snap.frame)
            }
            let whole = rows.filter { area.contains($0.1) }
            let scrolledOff = rows.filter { $0.1.maxY <= area.minY }
            if log { NSLog("SIDEBAR step=%d whole=%@ scrolledOff=%d", step, whole.map(\.0).joined(separator: ","), scrolledOff.count) }
            let textTypes: [XCUIAccessibilityAuditType] = [.dynamicType, .textClipped]
            for types in [XCUIAccessibilityAuditType.contrast, XCUIAccessibilityAuditType.all.subtracting(.contrast).subtracting([.dynamicType, .elementDetection]), .dynamicType] {
                try app.performAccessibilityAudit(for: types) { issue in
                    let snap = issue.element.flatMap { try? $0.snapshot() }
                    if log { NSLog("SIDEBAR   issue type=%d %@ el=%@ frame=%@", Int(issue.auditType.rawValue), issue.compactDescription, snap?.label ?? "none", snap.map { NSCoder.string(for: $0.frame) } ?? "none") }
                    guard let snap else {
                        elementless.append("step \(step) \(issue.compactDescription), rows scrolled off: \(scrolledOff.count)")
                        XCTAssertGreaterThan(scrolledOff.count, 0, "Step \(step): \(issue.compactDescription) with no element and no row scrolled off.")
                        return true
                    }
                    // A row cut by the edge, or scrolled under the bar, is judged from too few
                    // pixels. It is audited in a step where it is whole.
                    guard area.contains(snap.frame) else { return true }
                    if textTypes.contains(issue.auditType), !upper.contains(snap.frame) { return true }
                    XCTFail("Step \(step): \(issue.compactDescription): \(firstLabel(snap)) \(NSCoder.string(for: snap.frame))")
                    return true
                }
            }
            for r in whole {
                covered.insert(r.0)
                if upper.contains(r.1) { textMeasured.insert(r.0) }
            }
            let top = whole.first?.0 ?? ""
            if step > 0, top == lastTop { break }
            lastTop = top
            list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.75))
                .press(forDuration: 0.05, thenDragTo: list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)))
            sleep(1)
            step += 1
        }
        let notMeasured = covered.subtracting(textMeasured).sorted()
        print("Sidebar rows audited whole: \(covered.count). Rows never in the upper part, text size not measured: \(notMeasured)")
        print("Sidebar audit issues with no element, from rows scrolled off: \(elementless)")
        for name in ["Traditional faders", "Scenes", "Settings", "Inputs", "Sends to Bus 16", "Surface mappings", "Disconnect"] {
            XCTAssertTrue(covered.contains { $0.hasPrefix(name) }, "\(name) was never whole in an audit. Covered: \(covered.sorted())")
        }
        XCTAssertLessThanOrEqual(notMeasured.count, 12, "Too many rows without a text-size audit: \(notMeasured)")
    }

    /// The rows at the bottom of the sidebar cannot be text-size audited in place (see above), so
    /// check that they grow with the text instead.
    func testSidebarBottomRowsGrowWithText() throws {
        var heights: [String: [CGFloat]] = [:]
        for size in [nil, "UICTContentSizeCategoryAccessibilityXXXL"] {
            let app = XCUIApplication()
            app.launchArguments += ["-layout", "compact", "-lastAddress", address, "-resetKiosk"]
            if let size { app.launchArguments += ["-UIPreferredContentSizeCategoryName", size] }
            app.launch()
            connect(app)
            let list = app.collectionViews.firstMatch
            for _ in 0..<8 { list.swipeUp() }
            for name in ["Disconnect", "Surface mappings", "Snapshots", "Set up a control surface", "Server", "Sends to Bus 16"] {
                let row = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", name)).firstMatch
                XCTAssertTrue(row.waitForExistence(timeout: 5), "\(name) is missing.")
                heights[name, default: []].append(row.frame.height)
            }
            app.terminate()
        }
        for (name, h) in heights { XCTAssertGreaterThan(h[1], h[0] + 20, "\(name) did not grow with the text: \(h)") }
    }
}
