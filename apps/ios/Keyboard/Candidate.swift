import Foundation
import Security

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

    private static func query(_ id: UUID? = nil) -> [String: Any] {
        var result: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "com.chimein.ios.keyboard.candidate.v1",
            kSecAttrAccessGroup as String: Bundle.main.object(forInfoDictionaryKey: "CandidateGroup") as! String,
            kSecAttrSynchronizable as String: false
        ]
        if let id { result[kSecAttrAccount as String] = id.uuidString }
        return result
    }

    static func revoke() -> Bool {
        let status = SecItemDelete(query() as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }

    static func publish(_ text: String) -> Bool {
        guard revoke(), valid(text) else { return false }
        let item = Candidate(id: UUID(), text: text, created: Date().timeIntervalSince1970,
                             uptime: ProcessInfo.processInfo.systemUptime)
        guard let data = try? JSONEncoder().encode(item) else { return false }
        var add = query(item.id)
        add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        add[kSecValueData as String] = data
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    static func read() throws -> Candidate? {
        var search = query()
        search[kSecReturnData as String] = true
        var value: CFTypeRef?
        let status = SecItemCopyMatching(search as CFDictionary, &value)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = value as? Data else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
        let item = try JSONDecoder().decode(Candidate.self, from: data)
        guard item.remaining > 0, valid(item.text) else {
            SecItemDelete(query(item.id) as CFDictionary)
            return nil
        }
        return item
    }

    func claim() -> Bool {
        // A UUID-scoped delete elects one consumer without removing a replacement.
        (try? Self.read()) == self && remaining > 0 &&
            SecItemDelete(Self.query(id) as CFDictionary) == errSecSuccess && remaining > 0
    }
}
