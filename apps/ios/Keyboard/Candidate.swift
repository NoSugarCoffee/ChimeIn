import Foundation
import Darwin

struct Candidate: Codable, Equatable {
    let id: UUID
    let text: String
    let created: TimeInterval
    let uptime: TimeInterval

    var remaining: Int32 {
        remaining_seconds(Date().timeIntervalSince1970 - created,
                          ProcessInfo.processInfo.systemUptime - uptime)
    }

    private static func valid(_ text: String) -> Bool {
        Array(text.utf8).withUnsafeBufferPointer { candidate_allowed($0.baseAddress, $0.count) }
    }

    private static func file() throws -> URL {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "CandidateGroup") as? String,
              let root = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) else {
            throw CocoaError(.fileReadNoPermission)
        }
        return root.appendingPathComponent("Library/Caches/chimein-offer-v1")
    }

    #if !KEYBOARD
    static func revoke() -> Bool {
        do {
            let url = try file()
            return unlink(url.path) == 0 || errno == ENOENT
        } catch { return false }
    }

    static func publish(_ text: String) -> Bool {
        guard revoke(), valid(text) else { return false }
        let item = Candidate(id: UUID(), text: text, created: Date().timeIntervalSince1970,
                             uptime: ProcessInfo.processInfo.systemUptime)
        do {
            let url = try file()
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(),
                                                    withIntermediateDirectories: true)
            try JSONEncoder().encode(item).write(to: url, options: [.atomic, .completeFileProtection])
            return true
        } catch { return false }
    }
    #endif

    static func read() throws -> Candidate? {
        let url = try file()
        let data: Data
        do {
            data = try Data(contentsOf: url)
        } catch CocoaError.fileReadNoSuchFile {
            return nil
        }
        let item = try JSONDecoder().decode(Candidate.self, from: data)
        guard item.remaining > 0, valid(item.text) else {
            #if !KEYBOARD
            _ = revoke()
            #endif
            return nil
        }
        #if KEYBOARD || FIXTURE
        if FileManager.default.fileExists(atPath: try item.receipt().path) { return nil }
        #endif
        return item
    }

    #if KEYBOARD || FIXTURE
    private func receipt() throws -> URL {
        // This directory belongs to the extension, never to the shared group.
        let files = FileManager.default
        var directory = try files.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                      appropriateFor: nil, create: true)
            .appendingPathComponent("ChimeInClaims", isDirectory: true)
        if !files.fileExists(atPath: directory.path) {
            try files.createDirectory(at: directory, withIntermediateDirectories: true)
            var flags = URLResourceValues()
            flags.isExcludedFromBackup = true
            try directory.setResourceValues(flags)
        }
        return directory.appendingPathComponent(id.uuidString)
    }

    func claim() -> Bool {
        guard (try? Self.read()) == self, let url = try? receipt() else { return false }
        let descriptor = open(url.path, O_CREAT | O_EXCL | O_WRONLY, S_IRUSR | S_IWUSR)
        guard descriptor >= 0 else { return false }
        close(descriptor)
        // Fail closed if the app changed or withdrew the offer during this press.
        guard let source = try? Self.file(), let data = try? Data(contentsOf: source),
              (try? JSONDecoder().decode(Candidate.self, from: data)) == self, remaining > 0 else {
            return false
        }
        let directory = url.deletingLastPathComponent()
        let old = (try? FileManager.default.contentsOfDirectory(at: directory,
                    includingPropertiesForKeys: [.creationDateKey])) ?? []
        for entry in old where entry != url {
            if let date = try? entry.resourceValues(forKeys: [.creationDateKey]).creationDate,
               date.timeIntervalSinceNow < -86400 {
                try? FileManager.default.removeItem(at: entry)
            }
        }
        return remaining > 0
    }
    #endif
}
