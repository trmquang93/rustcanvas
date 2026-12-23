import Foundation
import RustCanvasPluginKit
import Security

/// Swift half of the `secure` plugin: `set {key, value, shared}`, `get {key, shared}`, `delete {key, shared}` in the Keychain.
///
/// Items are generic passwords, readable after the first unlock since a restart, on this device only. `shared` items are
/// in the access group named by the Info.plist key `RustCanvasKeychainGroup`, which a notification service extension
/// with the same group can read.
public final class SecurePlugin: RustCanvasPlugin {
    public let ns = "secure"
    public let api: UInt32 = 1
    private var ctx: RustCanvasContext?

    public init() {}

    public func start(_ ctx: RustCanvasContext) { self.ctx = ctx }

    public func call(_ call: RustCanvasCall) {
        let args = call.args
        guard let key = args["key"] as? String else { ctx?.fail(call.token, "no key"); return }
        let shared = args["shared"] as? Bool ?? false
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: shared ? "rustcanvas.secure.shared" : "rustcanvas.secure",
            kSecAttrAccount as String: key,
        ]
        if shared {
            guard let group = Bundle.main.object(forInfoDictionaryKey: "RustCanvasKeychainGroup") as? String, !group.isEmpty else {
                ctx?.fail(call.token, "no shared keychain group (Info.plist RustCanvasKeychainGroup)")
                return
            }
            query[kSecAttrAccessGroup as String] = group
        }
        switch call.op {
        case "set":
            let data = Data((args["value"] as? String ?? "").utf8)
            var status = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
            if status == errSecItemNotFound {
                var item = query
                item[kSecValueData as String] = data
                item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
                status = SecItemAdd(item as CFDictionary, nil)
            }
            finish(call, key, status)
        case "get":
            query[kSecReturnData as String] = true
            var found: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &found)
            if status == errSecItemNotFound {
                ctx?.reply(call.token, ["key": key, "value": NSNull()])
            } else if status == errSecSuccess, let data = found as? Data {
                ctx?.reply(call.token, ["key": key, "value": String(decoding: data, as: UTF8.self)])
            } else {
                ctx?.fail(call.token, "keychain \(status)")
            }
        case "delete":
            let status = SecItemDelete(query as CFDictionary)
            finish(call, key, status == errSecItemNotFound ? errSecSuccess : status)
        default:
            ctx?.fail(call.token, "unknown op '\(call.op)'")
        }
    }

    private func finish(_ call: RustCanvasCall, _ key: String, _ status: OSStatus) {
        if status == errSecSuccess { ctx?.reply(call.token, ["key": key]) } else { ctx?.fail(call.token, "keychain \(status)") }
    }
}
