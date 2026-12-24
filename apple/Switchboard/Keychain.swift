// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import Foundation
import Security

/// Stores pairing tokens in the keychain, one per server URL.
enum Keychain {
    private static let service = "org.switchboard.pairing"
    /// Passwords and tokens for devices added in the app's own mode, one per device ID.
    private static let deviceService = "org.switchboard.devices"

    static func deviceSecret(for id: String) -> String? { token(for: id, service: deviceService) }
    /// False if the keychain refused it.
    static func saveDeviceSecret(_ secret: String, for id: String) -> Bool { save(secret, for: id, service: deviceService) }
    static func removeDeviceSecret(for id: String) { remove(for: id, service: deviceService) }

    static func token(for url: String) -> String? { token(for: url, service: service) }

    private static func token(for url: String, service: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: url,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func save(_ token: String, for url: String) { save(token, for: url, service: service) }

    @discardableResult
    private static func save(_ token: String, for url: String, service: String) -> Bool {
        remove(for: url, service: service)
        let attrs: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: url,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlock,
            kSecValueData as String: Data(token.utf8),
        ]
        return SecItemAdd(attrs as CFDictionary, nil) == errSecSuccess
    }

    static func remove(for url: String) { remove(for: url, service: service) }

    private static func remove(for url: String, service: String) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: url,
        ]
        SecItemDelete(query as CFDictionary)
    }
}
