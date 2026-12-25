// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import XCTest

/// Snapshots and the surface setup wizard, against a local server that has a data folder:
///   sb-server --mock --no-mdns --test-pairing-code 246810 --data-dir <a temporary folder>
/// Set SWITCHBOARD_TEST_ADDRESS (for example 127.0.0.1:8660) and SWITCHBOARD_TEST_CODE to override
/// the defaults. Through xcodebuild, prefix them with TEST_RUNNER_.
final class SnapshotWizardUITests: XCTestCase {
    private var address: String { ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_ADDRESS"] ?? "127.0.0.1" }
    private var code: String { ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_CODE"] ?? "246810" }

    override func setUp() {
        // A time limit, not a retry: a test stuck waiting for the app to go idle stops after this long.
        // Enforced when test timeouts are on: xcodebuild ... -test-timeouts-enabled YES (see the README).
        executionTimeAllowance = 360
        continueAfterFailure = false
    }

    private func launchConnected(textSize: String? = nil) -> XCUIApplication {
        let app = XCUIApplication()
        if let textSize { app.launchArguments += ["-UIPreferredContentSizeCategoryName", textSize] }
        app.launchArguments += ["-layout", "compact", "-lastAddress", address, "-resetKiosk"]
        app.launch()
        XCTAssertTrue(app.textFields["address"].waitForExistence(timeout: 10), "The address field did not appear.")
        app.buttons["connect"].tap()
        let strip = app.descendants(matching: .any)["strip ch/01"]
        let codeField = app.textFields["pairingCode"]
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline, !strip.exists, !codeField.exists { usleep(200_000) }
        if codeField.exists {
            codeField.tap()
            codeField.typeText(code)
            app.buttons["pair"].tap()
        }
        XCTAssertTrue(strip.waitForExistence(timeout: 15), "The first channel strip did not appear. Is sb-server running with --mock --test-pairing-code \(code)?")
        return app
    }

    /// Opens a sidebar row by its text. On iPhone the sidebar is behind a Back button.
    private func open(_ app: XCUIApplication, row title: String) {
        let row = app.buttons[title]
        // At the largest text size on iPad the sidebar can start hidden behind Show Sidebar, and
        // it may still be sliding in or out when the app first looks idle. Look for sidebar
        // content, and press Show Sidebar again if it is not there a couple of seconds after the
        // last press. Pressing it while the sidebar is already in view would hide it, so a press
        // is only repeated when no sidebar row exists at all.
        let sidebarContent = app.buttons["Add a layout"]
        let deadline = Date().addingTimeInterval(25)
        var lastPress = Date.distantPast
        while Date() < deadline, !row.isHittable, !sidebarContent.isHittable {
            let show = app.buttons["Show Sidebar"]
            if show.exists, show.isHittable {
                if Date().timeIntervalSince(lastPress) > 3 { show.tap(); lastPress = Date() }
            } else if app.buttons["Hide Sidebar"].exists {
                break // The sidebar is open and scrolled; the loops below find the row.
            } else {
                // On iPhone the sidebar is behind a Back button.
                let back = app.navigationBars.buttons.firstMatch
                if back.exists, back.isHittable { back.tap() }
            }
            usleep(300_000)
        }
        // At large text sizes the sidebar is long: scroll it until the row is in view.
        // Drag up in the sidebar column, which is the left edge of the screen on iPad.
        var swipes = 0
        while !row.isHittable, swipes < 12 {
            let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.75))
            from.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.3)))
            swipes += 1
        }
        // The row may be above where the sidebar was left, so scroll back the other way too.
        swipes = 0
        while !row.isHittable, swipes < 12 {
            let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.3))
            from.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.75)))
            swipes += 1
        }
        XCTAssertTrue(row.isHittable, "The \(title) row did not appear.")
        row.tap()
    }

    /// The audit with the same two exclusions the other tests use for long screens
    /// (withoutFalseAlarms in SwitchboardUITests): the live Dynamic Type check flags every
    /// element lower on a long list, plain buttons included, so large text is tested for real by
    /// testAtTheLargestTextSize, which launches at the largest size and still runs the other checks,
    /// clipping among them.
    private func audit(_ app: XCUIApplication, name: String = "") throws {
        continueAfterFailure = true
        defer { continueAfterFailure = false }
        // The test scrolled the sidebar to reach its row, which leaves rows half under the
        // navigation bar. Scroll it back to the top so every row is whole before it is measured.
        // Drag inside the sidebar column (the left 30 percent of the window) until its first row,
        // Traditional faders, is on screen.
        let firstRow = app.buttons["Traditional faders"]
        var drags = 0
        while !firstRow.isHittable, drags < 12, app.windows.firstMatch.frame.width > 700 {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.3))
                .press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.9)))
            drags += 1
        }
        if !name.isEmpty, let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_SHOTS"] {
            try? app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/\(name).png"))
        }
        try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting([.dynamicType, .elementDetection])) { issue in
            // Contrast and clipping reports with no element to name come from rows scrolled half
            // under a bar or off the edge. The existing audit helper logs those too; every named
            // element is still checked.
            if issue.element == nil, [.textClipped, .contrast].contains(issue.auditType) { return true }
            if issue.auditType == .contrast, let frame = issue.element?.frame,
               (frame.maxY > app.windows.firstMatch.frame.maxY || frame.minY < 0) { return true }
            if let dir = ProcessInfo.processInfo.environment["SWITCHBOARD_AUDIT_DIR"] {
                try? app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/wizard-\(issue.element?.label ?? "none").png"))
            }
            XCTFail("\(issue.compactDescription) Element: \(issue.element?.debugDescription.prefix(300) ?? "none")")
            return true
        }
    }

    /// Scrolls the screen until the element can be tapped. At the largest text size a form is
    /// several screens long. Any scroll gesture works, so VoiceOver and Switch Control are unaffected.
    private func reveal(_ app: XCUIApplication, _ element: XCUIElement, from: XCUIElement) {
        var tries = 0
        while !element.isHittable, tries < 15 {
            if from.isHittable { from.swipeUp() } else { app.swipeUp() }
            tries += 1
        }
        XCTAssertTrue(element.isHittable, "Could not scroll to \(element).")
    }

    private func status(_ app: XCUIApplication) -> XCUIElement { app.staticTexts["snapshot status"] }

    private func waitForStatus(_ app: XCUIApplication, beginsWith prefix: String, timeout: TimeInterval = 10) {
        let match = NSPredicate(format: "label BEGINSWITH %@", prefix)
        let e = expectation(for: match, evaluatedWith: status(app))
        wait(for: [e], timeout: timeout)
    }

    func testSaveHearRecallAndDeleteASnapshot() throws {
        let app = launchConnected()
        open(app, row: "Snapshots")
        XCTAssertTrue(app.textFields["snapshot name"].waitForExistence(timeout: 10), "The save form did not appear.")

        // Saving without a name says so.
        app.buttons["snapshot save"].tap()
        XCTAssertTrue(app.staticTexts["Give the snapshot a name."].waitForExistence(timeout: 5))

        let name = app.textFields["snapshot name"]
        name.tap()
        name.typeText("Sunday")
        app.buttons["snapshot save"].tap()
        waitForStatus(app, beginsWith: "Saved Sunday")
        XCTAssertTrue(app.buttons["Hear what Sunday would change"].waitForExistence(timeout: 5))

        app.buttons["Hear what Sunday would change"].tap()
        let heard = NSPredicate(format: "NOT (label BEGINSWITH %@)", "Saved Sunday")
        wait(for: [expectation(for: heard, evaluatedWith: status(app))], timeout: 10)
        XCTAssertFalse(status(app).label.isEmpty)

        try audit(app, name: "snapshots")

        // Recall asks first, and the question includes what would change.
        app.buttons["Recall Sunday"].tap()
        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 10), "No confirmation appeared before recalling.")
        XCTAssertTrue(alert.staticTexts.matching(NSPredicate(format: "label CONTAINS 'need confirmation'")).firstMatch.exists)
        alert.buttons["Cancel"].tap()
        app.buttons["Recall Sunday"].tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 10))
        app.alerts.firstMatch.buttons["Recall Sunday"].tap()
        waitForStatus(app, beginsWith: "Recalled Sunday")

        // Delete asks first too.
        app.buttons["Delete Sunday"].tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 10))
        app.alerts.firstMatch.buttons["Delete Sunday"].tap()
        waitForStatus(app, beginsWith: "Deleted Sunday")
        XCTAssertFalse(app.buttons["Recall Sunday"].exists)
    }

    /// Picks the numbered option and presses Next. Waits for the question to change from `old`.
    private func answer(_ app: XCUIApplication, option: Int, then next: String) {
        let row = app.buttons["wizard option \(option)"]
        XCTAssertTrue(row.waitForExistence(timeout: 10), "Option \(option) did not appear.")
        row.tap()
        XCTAssertTrue(row.isSelected, "Option \(option) is not marked as selected.")
        advance(app, to: next)
    }

    private func advance(_ app: XCUIApplication, to next: String) {
        app.buttons["wizard next"].tap()
        let question = app.staticTexts["wizard question"]
        let predicate = NSPredicate(format: "label CONTAINS %@", next)
        wait(for: [expectation(for: predicate, evaluatedWith: question)], timeout: 10)
    }

    func testSetUpAOneFaderMackieSurface() throws {
        let app = launchConnected()
        open(app, row: "Set up a control surface")
        let question = app.staticTexts["wizard question"]
        XCTAssertTrue(question.waitForExistence(timeout: 10))
        XCTAssertEqual(question.label, "What should this surface be called?")

        // A wrong answer shows the server's message in text, and the question stays.
        app.buttons["wizard next"].tap()
        let error = app.staticTexts["wizard error"]
        XCTAssertTrue(error.waitForExistence(timeout: 10))
        XCTAssertEqual(error.label, "Give the surface a name.")
        XCTAssertEqual(question.label, "What should this surface be called?")

        // Back at the first question says so rather than leaving.
        app.buttons["wizard back"].tap()
        wait(for: [expectation(for: NSPredicate(format: "label == %@", "This is the first question."), evaluatedWith: error)], timeout: 10)

        let field = app.textFields["wizard text"]
        field.tap()
        field.typeText("Desk")
        advance(app, to: "What kind of surface")
        try audit(app, name: "wizard-first")
        answer(app, option: 1, then: "How many faders")
        let faders = app.textFields["wizard text"]
        faders.tap()
        faders.typeText("1")
        advance(app, to: "sense touch")
        answer(app, option: 1, then: "master fader")
        answer(app, option: 2, then: "Which device")
        answer(app, option: 1, then: "Where should it speak")
        answer(app, option: 1, then: "Is that right")
        app.buttons["wizard option 1"].tap()
        app.buttons["wizard next"].tap()

        let mapping = app.staticTexts["wizard mapping"]
        XCTAssertTrue(mapping.waitForExistence(timeout: 10), "The mapping did not appear.")
        XCTAssertTrue(mapping.label.contains("surface desk"), "Unexpected mapping: \(mapping.label)")
        XCTAssertTrue(app.staticTexts["wizard note"].exists)
        XCTAssertTrue(app.buttons["wizard copy"].exists)
        XCTAssertTrue(app.buttons["wizard share"].exists || app.otherElements["wizard share"].exists)
        try audit(app, name: "wizard-done")
    }

    /// At the largest accessibility text size every row still reads in full: nothing is clipped,
    /// and the form can still be reached and used.
    func testAtTheLargestTextSize() throws {
        let app = launchConnected(textSize: "UICTContentSizeCategoryAccessibilityXXXL")
        open(app, row: "Snapshots")
        let name = app.textFields["snapshot name"]
        XCTAssertTrue(name.waitForExistence(timeout: 10))
        name.tap()
        name.typeText("Large")
        reveal(app, app.buttons["snapshot save"], from: name)
        app.buttons["snapshot save"].tap()
        waitForStatus(app, beginsWith: "Saved Large")
        // Back to the top, so no row sits half under the navigation bar while it is audited.
        for _ in 0..<12 { app.staticTexts["snapshot status"].exists ? app.swipeDown() : () }
        // The sidebar's own rows are not ours and hyphenate at this size; audit our screen alone.
        if app.buttons["Hide Sidebar"].exists { app.buttons["Hide Sidebar"].tap() }
        try audit(app, name: "snapshots-large")
        reveal(app, app.buttons["Delete Large"], from: app.staticTexts["snapshot status"])
        app.buttons["Delete Large"].tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 10))
        app.alerts.firstMatch.buttons["Delete Large"].tap()
        waitForStatus(app, beginsWith: "Deleted Large")
        open(app, row: "Set up a control surface")
        XCTAssertTrue(app.staticTexts["wizard question"].waitForExistence(timeout: 10))
        try audit(app, name: "wizard-large")
    }

    // MARK: Adding layouts from the clipboard

    /// The vocal monitor example from the AI layout guide, read from the repository.
    private func exampleLayout() throws -> String {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: root.appendingPathComponent("docs/ai-layouts/examples/vocal-monitor.json"), encoding: .utf8)
    }

    /// iOS asks whether this app may read what another app copied. Allow it, wherever the
    /// prompt is drawn.
    private func allowPasteIfAsked(_ app: XCUIApplication) {
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let deadline = Date().addingTimeInterval(4)
        while Date() < deadline {
            for place in [springboard, app] {
                let allow = place.buttons["Allow Paste"]
                if allow.exists { allow.tap(); return }
            }
            usleep(200_000)
        }
    }

    /// What the app put on the pasteboard. The test runner may not read it, which iOS refuses to
    /// an app that did not write it, so paste it into a text field in the app and read that.
    /// (The runner can write the pasteboard, and the app reads it through the Paste button.)
    /// Opens Snapshots, whose name field takes any text.
    private func pasteboardAsTheAppSeesIt(_ app: XCUIApplication) -> String {
        open(app, row: "Snapshots")
        let field = app.textFields["snapshot name"]
        XCTAssertTrue(field.waitForExistence(timeout: 10), "The snapshot name field did not appear.")
        field.tap()
        app.typeKey("a", modifierFlags: .command)
        app.typeKey(XCUIKeyboardKey.delete.rawValue, modifierFlags: [])
        app.typeKey("v", modifierFlags: .command)
        allowPasteIfAsked(app)
        usleep(500_000)
        return (field.value as? String) ?? ""
    }

    /// Chooses an option in the Add a layout dialog.
    private func addALayout(_ app: XCUIApplication, option: String) {
        open(app, row: "Add a layout")
        let choice = app.buttons[option]
        XCTAssertTrue(choice.waitForExistence(timeout: 5), "The dialog has no \(option) option.")
        choice.tap()
        if option == "From the clipboard" {
            // The system Paste button reads the clipboard without iOS's Allow Paste prompt.
            let paste = app.buttons["pasteFromClipboard"]
            XCTAssertTrue(paste.waitForExistence(timeout: 5), "The paste sheet did not appear.")
            // iOS draws this button at its own fixed size (34.5 points), which no frame changes.
            XCTAssertGreaterThanOrEqual(paste.frame.height, 34)
            paste.tap()
            allowPasteIfAsked(app)
        }

    }

    /// Deletes the layout that is open, so the app's layouts folder is as it was.
    private func deleteOpenLayout(_ app: XCUIApplication) {
        let delete = app.buttons["deleteLayout"]
        reveal(app, delete, from: app.scrollViews.firstMatch.exists ? app.scrollViews.firstMatch : app.windows.firstMatch)
        delete.tap()
        let confirm = app.buttons.matching(NSPredicate(format: "label == 'Delete layout' AND NOT (identifier == 'deleteLayout')")).firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5), "The delete confirmation did not appear.")
        confirm.tap()
    }

    func testPasteAGoodLayoutFromTheClipboard() throws {
        let app = launchConnected()
        UIPasteboard.general.string = try exampleLayout()
        addALayout(app, option: "From the clipboard")
        XCTAssertFalse(app.buttons["importProblemDone"].waitForExistence(timeout: 3), "A good layout was refused.")
        // The new layout opens, and is listed in the sidebar as the user's own.
        XCTAssertTrue(app.buttons["deleteLayout"].waitForExistence(timeout: 10) || app.buttons["Vocal monitor, yours"].waitForExistence(timeout: 10),
                      "The imported layout did not open.")
        deleteOpenLayout(app)
        XCTAssertTrue(app.buttons["deleteLayout"].waitForNonExistence(timeout: 10), "The layout did not close after it was deleted.")
    }

    func testPasteABrokenLayoutShowsAndCopiesTheErrors() throws {
        let app = launchConnected()
        // Valid JSON with a kind of control that does not exist.
        let broken = try exampleLayout().replacingOccurrences(of: "\"kind\": \"fader\"", with: "\"kind\": \"sliderr\"")
        XCTAssertNotEqual(broken, try exampleLayout(), "The example no longer has a fader; update this test.")
        UIPasteboard.general.string = broken
        addALayout(app, option: "From the clipboard")
        let text = app.staticTexts["importProblemText"]
        XCTAssertTrue(text.waitForExistence(timeout: 10), "The error sheet did not appear.")
        XCTAssertTrue(text.label.contains("sliderr"), "The errors do not name the problem: \(text.label)")

        let copy = app.buttons["copyImportErrors"]
        XCTAssertTrue(copy.isHittable)
        XCTAssertGreaterThanOrEqual(copy.frame.height, 44)
        copy.tap()
        app.buttons["importProblemDone"].tap()
        XCTAssertTrue(text.waitForNonExistence(timeout: 5))
        let copied = pasteboardAsTheAppSeesIt(app)
        XCTAssertTrue(copied.hasPrefix("Switchboard did not accept the layout."), "Copied: \(copied.prefix(200))")
        XCTAssertTrue(copied.contains("sliderr"), "The copied report does not name the problem: \(copied.prefix(300))")
    }

    func testPasteSomethingThatIsNotALayoutShowsTheSheet() throws {
        let app = launchConnected()
        UIPasteboard.general.string = "{}"
        addALayout(app, option: "From the clipboard")
        XCTAssertTrue(app.staticTexts["importProblemText"].waitForExistence(timeout: 10), "The error sheet did not appear.")
        app.buttons["importProblemDone"].tap()
    }

    func testCopyTheParameterListForAnAI() throws {
        let app = launchConnected()
        UIPasteboard.general.string = "before"
        addALayout(app, option: "Copy parameter list for an AI")
        let copied = pasteboardAsTheAppSeesIt(app)
        XCTAssertTrue(copied.contains("ch/{01-32}/fader"), "The list has no channel faders: \(copied.prefix(300))")
        XCTAssertTrue(copied.contains("main/st/fader"), "The list has no main fader.")
    }

    func testPasteALayoutWithAMadeUpPathOpensItAndShowsTheWarning() throws {
        let app = launchConnected()
        // The mock server's device is x32-mock. ch/01/level is not one of its paths.
        let layout = try exampleLayout()
            .replacingOccurrences(of: "x32-main", with: "x32-mock")
            .replacingOccurrences(of: "ch/01/fader", with: "ch/01/level")
        XCTAssertTrue(layout.contains("ch/01/level"), "The example no longer mentions ch/01/fader; update this test.")
        UIPasteboard.general.string = layout
        addALayout(app, option: "From the clipboard")
        // The layout opens, and the sheet says what is wrong with it.
        let text = app.staticTexts["importProblemText"]
        XCTAssertTrue(text.waitForExistence(timeout: 10), "The warnings sheet did not appear.")
        XCTAssertTrue(text.label.contains("ch/01/level"), "The warning does not name the path: \(text.label)")
        XCTAssertTrue(text.label.contains("closest real path"), "No suggestion: \(text.label)")
        XCTAssertTrue(app.staticTexts["Layout imported with warnings"].exists, "The sheet has the wrong title.")
        let copy = app.buttons["copyImportErrors"]
        XCTAssertEqual(copy.label, "Copy warnings")
        XCTAssertGreaterThanOrEqual(copy.frame.height, 44)
        copy.tap()
        app.buttons["importProblemDone"].tap()
        XCTAssertTrue(text.waitForNonExistence(timeout: 5))
        // The layout is open behind the sheet: delete it, so the app's layouts are as they were.
        deleteOpenLayout(app)
        XCTAssertTrue(app.buttons["deleteLayout"].waitForNonExistence(timeout: 10), "The layout did not close after it was deleted.")
        let copied = pasteboardAsTheAppSeesIt(app)
        XCTAssertTrue(copied.hasPrefix("Switchboard imported the layout with warnings."), "Copied: \(copied.prefix(200))")
        XCTAssertTrue(copied.contains("ch/01/level"), "The copied report does not name the path.")
    }
}
