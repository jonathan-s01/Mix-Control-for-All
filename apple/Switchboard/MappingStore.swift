// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation
import Observation

/// Surface mappings: plain-text .map files in Documents/Mappings, so they show in the Files app
/// and can be shared. The core reads and writes the text format; this only moves files.
@MainActor
@Observable
final class MappingStore {
    static let shared = MappingStore()

    struct Entry: Identifiable, Hashable {
        /// The file name without ".map".
        let stem: String
        var id: String { stem }
    }

    private(set) var files: [Entry] = []

    private init() { reload() }

    nonisolated static var folder: URL {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        return docs.appendingPathComponent("Mappings", isDirectory: true)
    }

    nonisolated static func url(_ stem: String) -> URL {
        folder.appendingPathComponent(stem).appendingPathExtension("map")
    }

    /// The mapping files, sorted by name. Safe to call from any thread.
    nonisolated static func stems() -> [String] {
        let urls = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return urls.filter { $0.pathExtension.lowercased() == "map" }
            .map { $0.deletingPathExtension().lastPathComponent }
            .sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
    }

    /// The JSON of every layout file the app stores, for surfaces that read dashboard variables.
    nonisolated static func dashboardJSONs() -> [String] {
        let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Dashboards", isDirectory: true)
        let urls = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        return urls.filter { $0.pathExtension.lowercased() == "json" }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
            .compactMap { try? String(contentsOf: $0, encoding: .utf8) }
    }

    func reload() {
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        files = Self.stems().map { Entry(stem: $0) }
    }

    func text(_ stem: String) throws -> String {
        do {
            return try String(contentsOf: Self.url(stem), encoding: .utf8)
        } catch {
            throw SwitchboardError.Failed(text: "The mapping file \(stem) could not be read.")
        }
    }

    func write(_ text: String, stem: String) throws {
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        do {
            try text.write(to: Self.url(stem), atomically: true, encoding: .utf8)
        } catch {
            throw SwitchboardError.Failed(text: "The mapping could not be saved: \(error.localizedDescription)")
        }
        reload()
    }

    /// A file name that is free, based on `base`.
    func freeStem(_ base: String) -> String {
        var stem = base
        var k = 2
        while FileManager.default.fileExists(atPath: Self.url(stem).path) {
            stem = "\(base)-\(k)"
            k += 1
        }
        return stem
    }

    /// Writes the default Mackie mapping as text, as a new file, and returns its name.
    func newFromDefault() throws -> String {
        let json = surfaceConfigJson(id: "my-surface", name: "My surface")
        let text = try surfaceConfigToText(configJson: json)
        let stem = freeStem("new-mapping")
        try write(text, stem: stem)
        return stem
    }

    func duplicate(_ stem: String) throws -> String {
        let copy = freeStem("\(stem)-copy")
        try write(try text(stem), stem: copy)
        return copy
    }

    /// Moves the file into Mappings/Deleted, so the Files app can bring it back.
    func delete(_ stem: String) throws {
        let trash = Self.folder.appendingPathComponent("Deleted", isDirectory: true)
        try? FileManager.default.createDirectory(at: trash, withIntermediateDirectories: true)
        let target = trash.appendingPathComponent("\(stem)-\(Int(Date().timeIntervalSince1970)).map")
        do {
            try FileManager.default.moveItem(at: Self.url(stem), to: target)
        } catch {
            throw SwitchboardError.Failed(text: "The mapping could not be deleted: \(error.localizedDescription)")
        }
        reload()
    }

    /// Adds a mapping from text, for example pasted from an AI. A mapping with errors is not
    /// saved: `LayoutImportFailure` carries the report. Warnings are returned with the new
    /// name, so they can be shown once it opens. `report` makes the report text.
    func importText(_ raw: String, report: (String) -> String = { mappingReport(text: $0) }) throws -> (stem: String, report: String?) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines) + "\n"
        let full = report(text)
        if DashboardStore.count("Error", in: full) > 0 {
            throw LayoutImportFailure(report: full)
        }
        let stem = freeStem(Self.stem(of: text))
        try write(text, stem: stem)
        return (stem, DashboardStore.count("Warning", in: full) > 0 ? full : nil)
    }

    /// A file name from the "surface" line of mapping text, or a default.
    static func stem(of text: String) -> String {
        for line in text.split(separator: "\n") {
            let words = line.split(separator: " ", omittingEmptySubsequences: true)
            if words.first == "surface", words.count > 1 {
                let slug = DirectDeviceStore.slug(String(words[1]))
                if !slug.isEmpty { return slug }
            }
        }
        return "pasted-mapping"
    }

    /// The core's verdict on some mapping text: nil when it is fine, else the spoken problems.
    nonisolated static func problems(in text: String) -> String? {
        do {
            _ = try surfaceConfigFromText(text: text)
            return nil
        } catch {
            return AppModel.message(error)
        }
    }
}
