import CryptoKit
import Foundation
import Security
import UserNotifications

/// A note the server could not read: `sealed` = base64(nonce 12 || ChaCha20-Poly1305 ciphertext || tag 16) over
/// `{"title":..,"body":..,"data":..}`, opened with the 32-byte key the app stored with the `secure` plugin
/// (`push.key`, base64, shared scope). Safe to use in an app extension.
public enum SealedNote {
    public static func open(_ sealed: String, key: Data) -> [String: Any]? {
        guard key.count == 32, let bytes = Data(base64Encoded: sealed), let box = try? ChaChaPoly.SealedBox(combined: bytes),
              let plain = try? ChaChaPoly.open(box, using: SymmetricKey(data: key)) else { return nil }
        return (try? JSONSerialization.jsonObject(with: plain)) as? [String: Any]
    }

    /// The key from the shared keychain group (`Info.plist` `RustCanvasKeychainGroup`).
    public static func key() -> Data? {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "RustCanvasKeychainGroup") as? String, !group.isEmpty else { return nil }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "rustcanvas.secure.shared",
            kSecAttrAccount as String: "push.key",
            kSecAttrAccessGroup as String: group,
            kSecReturnData as String: true,
        ]
        var found: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess, let data = found as? Data else { return nil }
        return Data(base64Encoded: String(decoding: data, as: UTF8.self))
    }
}

/// The notification service extension's whole job: open the sealed note so the lock screen shows what it says. The
/// app's extension target holds one file: `final class NotificationService: SealedNotificationService {}`.
/// Without the key, or for a note it cannot open, the sender's plain title and body stay.
open class SealedNotificationService: UNNotificationServiceExtension {
    override open func didReceive(_ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void) {
        guard let content = request.content.mutableCopy() as? UNMutableNotificationContent,
              let sealed = content.userInfo["sealed"] as? String, let key = SealedNote.key(),
              let note = SealedNote.open(sealed, key: key) else { return contentHandler(request.content) }
        content.title = note["title"] as? String ?? content.title
        content.body = note["body"] as? String ?? ""
        if let json = try? JSONSerialization.data(withJSONObject: note) {
            content.userInfo["opened"] = String(decoding: json, as: UTF8.self)
        }
        contentHandler(content)
    }
}
