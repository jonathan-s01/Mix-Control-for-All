// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation
import Observation

/// Layouts (dashboards): the built-in ones, read-only, and the person's own, kept as pretty
/// JSON files in Documents/Dashboards so they show in the Files app. The core checks and
/// edits what is in them; this only reads and writes files.
@MainActor
@Observable
final class DashboardStore {
    static let shared = DashboardStore()

    struct Entry: Identifiable, Hashable {
        /// "builtin:traditional-faders" or "file:my-foh-mix".
        let key: String
        let name: String
        /// One sentence about a built-in.
        var about = ""
        var id: String { key }
        var isBuiltin: Bool { key.hasPrefix("builtin:") }
        var stem: String { String(key.split(separator: ":", maxSplits: 1).last ?? "") }
    }

    /// Built-in layouts, from the core. Read-only: Duplicate to edit.
    let builtins = builtinDashboards().map { Entry(key: "builtin:\($0.id)", name: $0.name, about: $0.about) }
    private(set) var files: [Entry] = []
    /// Bumped on every save, so open layouts reload.
    private(set) var revision = 0

    var all: [Entry] { builtins + files }

    var folder: URL {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        return docs.appendingPathComponent("Dashboards", isDirectory: true)
    }

    private init() {
        // UI tests hand the app a layout to open, since they cannot write into its folder.
        // It is removed again on the next test launch without one.
        let env = ProcessInfo.processInfo.environment
        let testFile = folder.appendingPathComponent("ui-test-layout.json")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        if let json = env["SWITCHBOARD_TEST_LAYOUT"] {
            try? json.write(to: testFile, atomically: true, encoding: .utf8)
        } else if ProcessInfo.processInfo.arguments.contains("-showRuleState") {
            try? FileManager.default.removeItem(at: testFile)
        }
        reload()
    }

    func reload() {
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let urls = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        files = urls.filter { $0.pathExtension.lowercased() == "json" }
            .map { u in
                let stem = u.deletingPathExtension().lastPathComponent
                return Entry(key: "file:\(stem)", name: Self.name(of: u) ?? stem)
            }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        revision += 1
    }

    func entry(_ key: String) -> Entry? { all.first { $0.key == key } }

    func url(_ key: String) -> URL? {
        guard key.hasPrefix("file:") else { return nil }
        return folder.appendingPathComponent(String(key.dropFirst(5)) + ".json")
    }

    /// The layout's JSON. Built-ins are bound to `device`.
    func json(_ key: String, device: String) throws -> String {
        if key.hasPrefix("builtin:") {
            return try builtinDashboard(id: String(key.dropFirst(8)), device: device)
        }
        guard let u = url(key) else { throw SwitchboardError.Failed(text: "There is no layout called \(key).") }
        do {
            return try String(contentsOf: u, encoding: .utf8)
        } catch {
            throw SwitchboardError.Failed(text: "The layout file could not be read.")
        }
    }

    /// Saves a layout as a new file and returns its key. The file name comes from the layout's
    /// ID, made safe by the core and made free if it is taken.
    func saveNew(_ json: String) throws -> String {
        let id = layoutFileStem(json: json)
        var stem = id
        var k = 2
        while FileManager.default.fileExists(atPath: folder.appendingPathComponent(stem + ".json").path) {
            stem = "\(id)-\(k)"
            k += 1
        }
        try write(json, key: "file:\(stem)")
        return "file:\(stem)"
    }

    /// Overwrites a saved layout. Built-ins cannot be saved.
    func write(_ json: String, key: String) throws {
        guard let u = url(key) else { throw SwitchboardError.Failed(text: "Built-in layouts cannot be changed. Duplicate it to edit.") }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // Keep the last version as a backup beside it, so a bad save can be undone by hand.
        if FileManager.default.fileExists(atPath: u.path) {
            let backup = u.deletingPathExtension().appendingPathExtension("json.bak")
            try? FileManager.default.removeItem(at: backup)
            try? FileManager.default.copyItem(at: u, to: backup)
        }
        do {
            try json.write(to: u, atomically: true, encoding: .utf8)
        } catch {
            throw SwitchboardError.Failed(text: "The layout could not be saved: \(error.localizedDescription)")
        }
        reload()
    }

    /// Copies a layout under a new name and returns the new key.
    func duplicate(_ key: String, name: String, device: String) throws -> String {
        let json = try dashboardRenamed(json: try self.json(key, device: device), name: name)
        return try saveNew(json)
    }

    /// Imports a file. Errors stop it; warnings are returned to be spoken.
    func importFile(_ url: URL, report: (String) -> String = { layoutReport(json: $0) }) throws -> (key: String, warnings: [String], report: String?) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let json = try? String(contentsOf: url, encoding: .utf8) else {
            throw SwitchboardError.Failed(text: "The file could not be read as text.")
        }
        return try importText(json, report: report)
    }

    /// Imports layout JSON given as text, from a file or the clipboard. A layout with errors
    /// is not added: `LayoutImportFailure` carries a report to show, read aloud and paste back
    /// to the AI that wrote the layout.
    ///
    /// `report` makes the report text. Pass one that checks paths against the connected device;
    /// the default checks the layout alone. The result carries the report when it has warnings,
    /// so they can be shown after the layout opens.
    func importText(_ json: String, report: (String) -> String = { layoutReport(json: $0) })
        throws -> (key: String, warnings: [String], report: String?)
    {
        let text = json.trimmingCharacters(in: .whitespacesAndNewlines)
        let issues = checkDashboard(json: text)
        let errors = issues.filter { !$0.hasPrefix("Warning") }
        let full = report(text)
        if !errors.isEmpty {
            throw LayoutImportFailure(report: full)
        }
        let hasWarnings = Self.warningCount(in: full) > 0
        return (try saveNew(text), issues, hasWarnings ? full : nil)
    }

    /// How many numbered lines of a report are warnings, such as "2. Warning: ...".
    static func warningCount(in report: String) -> Int { count("Warning", in: report) }

    /// How many numbered lines of a report start with `kind`, such as "1. Error: ...".
    static func count(_ kind: String, in report: String) -> Int {
        report.split(separator: "\n").filter { line in
            guard let dot = line.firstIndex(of: "."), !line[..<dot].isEmpty, line[..<dot].allSatisfy(\.isNumber) else { return false }
            return line[line.index(after: dot)...].drop(while: { $0 == " " }).hasPrefix(kind)
        }.count
    }

    /// Moves a saved layout to the trash folder inside Dashboards, where the Files app can
    /// bring it back.
    func delete(_ key: String) throws {
        guard let u = url(key) else { return }
        let trash = folder.appendingPathComponent("Deleted", isDirectory: true)
        try? FileManager.default.createDirectory(at: trash, withIntermediateDirectories: true)
        let dest = trash.appendingPathComponent(u.lastPathComponent)
        try? FileManager.default.removeItem(at: dest)
        try FileManager.default.moveItem(at: u, to: dest)
        reload()
    }

    static func name(of url: URL) -> String? {
        guard let s = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return field("name", of: s)
    }

    static func field(_ key: String, of json: String) -> String? {
        guard let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
        return o[key] as? String
    }
}

/// Screens and views of a layout, for choosing what to show.
struct DashboardMeta: Decodable {
    struct ViewMeta: Decodable { let id: String; let title: String }
    struct ScreenMeta: Decodable { let id: String; let name: String; let theme: String?; let views: [ViewMeta] }
    let name: String
    let theme: String?
    let screens: [ScreenMeta]

    static func of(_ json: String) -> DashboardMeta? {
        try? JSONDecoder().decode(DashboardMeta.self, from: Data(json.utf8))
    }
}

/// A layout was not imported. `report` is plain text for a person, a screen reader, or an AI.
struct LayoutImportFailure: Error, Identifiable {
    let id = UUID()
    let report: String
}

/// What the import sheet shows: a layout that was refused, or one that opened with warnings.
struct ImportNotice: Identifiable {
    let id = UUID()
    let report: String
    let imported: Bool
    /// "layout", "mapping" or "profile".
    var noun = "layout"
}
