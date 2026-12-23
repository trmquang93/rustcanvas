#if canImport(UIKit)
import Foundation
import RustCanvasPluginKit
import RustCanvasPushSealed
import UIKit
import UserNotifications

/// The app delegate APNs needs: `@UIApplicationDelegateAdaptor(PushAppDelegate.self) private var push` in the SwiftUI
/// `App`. It listens from launch, so a tap that started the app is not lost. An app with its own delegate calls the
/// same three `PushCenter.shared` methods from it instead.
open class PushAppDelegate: NSObject, UIApplicationDelegate {
    open func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        PushCenter.shared.listen()
        return true
    }

    open func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        PushCenter.shared.registered(deviceToken)
    }

    open func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        PushCenter.shared.failed(error)
    }
}

/// Holds what arrives before the plugin starts, and the calls waiting for a token. Main thread.
public final class PushCenter: NSObject, UNUserNotificationCenterDelegate {
    public static let shared = PushCenter()
    private var listening = false
    private var waiting: [UInt64] = []
    private var early: [(String, [String: Any])] = []
    private var ctx: RustCanvasContext?

    /// Becomes the notification delegate. Call before the app finishes launching.
    public func listen() {
        listening = true
        UNUserNotificationCenter.current().delegate = self
    }

    func start(_ ctx: RustCanvasContext) {
        self.ctx = ctx
        early.forEach { ctx.emit($0.0, $0.1) }
        early = []
    }

    private func emit(_ name: String, _ json: [String: Any]) {
        if let ctx { ctx.emit(name, json) } else { early.append((name, json)) }
    }

    func register(_ token: UInt64, showInFront: Bool) {
        UserDefaults.standard.set(showInFront, forKey: "rustcanvas.push.showInFront")
        guard listening else { ctx?.fail(token, "no push delegate: add @UIApplicationDelegateAdaptor(PushAppDelegate.self) to the App"); return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { granted, _ in
            DispatchQueue.main.async {
                guard granted else { self.ctx?.fail(token, "denied"); return }
                self.waiting.append(token)
                UIApplication.shared.registerForRemoteNotifications()
                DispatchQueue.main.asyncAfter(deadline: .now() + 30) {
                    // APNs gave no answer (no network): do not leave the call pending for ever.
                    guard let i = self.waiting.firstIndex(of: token) else { return }
                    self.waiting.remove(at: i)
                    self.ctx?.fail(token, "timed out")
                }
            }
        }
    }

    public func registered(_ deviceToken: Data) {
        let json: [String: Any] = [
            "device_token": deviceToken.map { String(format: "%02x", $0) }.joined(),
            "environment": PushCenter.environment,
            "platform": "ios",
        ]
        if waiting.isEmpty { return emit("token", json) }
        waiting.forEach { ctx?.reply($0, json) }
        waiting = []
    }

    public func failed(_ error: Error) {
        waiting.forEach { ctx?.fail($0, error.localizedDescription) }
        waiting = []
    }

    /// Which APNs this build's token belongs to: the provisioning profile says; the App Store strips the profile.
    static let environment: String = {
        #if targetEnvironment(simulator)
        return "sandbox"
        #else
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
              let text = try? String(contentsOf: url, encoding: .isoLatin1),
              let key = text.range(of: "<key>aps-environment</key>") else { return "production" }
        return text[key.upperBound...].prefix(80).contains("development") ? "sandbox" : "production"
        #endif
    }()

    private func note(_ content: UNNotificationContent) -> [String: Any] {
        // The extension already opened it; without one (or a push injected with simctl) open it here.
        if let opened = content.userInfo["opened"] as? String, let note = (try? JSONSerialization.jsonObject(with: Data(opened.utf8))) as? [String: Any] {
            return note
        }
        if let sealed = content.userInfo["sealed"] as? String, let key = SealedNote.key(), let note = SealedNote.open(sealed, key: key) {
            return note
        }
        var data: [String: Any] = [:]
        for (k, v) in content.userInfo {
            if let k = k as? String, k != "aps", JSONSerialization.isValidJSONObject([v]) { data[k] = v }
        }
        return ["title": content.title, "body": content.body, "data": data]
    }

    public func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                       withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void) {
        let note = note(notification.request.content)
        DispatchQueue.main.async { self.emit("received", note) }
        done(UserDefaults.standard.bool(forKey: "rustcanvas.push.showInFront") ? [.banner, .list, .sound] : [])
    }

    public func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                       withCompletionHandler done: @escaping () -> Void) {
        if response.actionIdentifier == UNNotificationDefaultActionIdentifier {
            let note = note(response.notification.request.content)
            DispatchQueue.main.async { self.emit("opened", note) }
        }
        done()
    }
}

/// Swift half of the `push` plugin: `status` and `register {show_in_front}`; events `received`, `opened`, `token`.
public final class PushPlugin: RustCanvasPlugin {
    public let ns = "push"
    public let api: UInt32 = 1
    private var ctx: RustCanvasContext?

    public init() {}

    public func start(_ ctx: RustCanvasContext) {
        self.ctx = ctx
        PushCenter.shared.start(ctx)
    }

    public func call(_ call: RustCanvasCall) {
        switch call.op {
        case "status":
            UNUserNotificationCenter.current().getNotificationSettings { [ctx] settings in
                let word: String
                switch settings.authorizationStatus {
                case .notDetermined: word = "undetermined"
                case .denied: word = "denied"
                default: word = "granted"
                }
                ctx?.reply(call.token, ["permission": word])
            }
        case "register":
            PushCenter.shared.register(call.token, showInFront: call.args["show_in_front"] as? Bool ?? false)
        default:
            ctx?.fail(call.token, "unknown op '\(call.op)'")
        }
    }
}
#endif
