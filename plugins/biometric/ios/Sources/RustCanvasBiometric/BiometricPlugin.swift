import Foundation
import LocalAuthentication
import RustCanvasPluginKit

/// Swift half of the `biometric` plugin: `status` and `authenticate {reason, passcode}` with LocalAuthentication.
public final class BiometricPlugin: RustCanvasPlugin {
    public let ns = "biometric"
    public let api: UInt32 = 1
    private var ctx: RustCanvasContext?

    public init() {}

    public func start(_ ctx: RustCanvasContext) { self.ctx = ctx }

    public func call(_ call: RustCanvasCall) {
        let context = LAContext()
        switch call.op {
        case "status":
            let ready = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
            let kind: String
            switch context.biometryType {  // set by canEvaluatePolicy
            case .faceID: kind = "faceID"
            case .touchID: kind = "touchID"
            case .none: kind = "none"
            default: kind = "opticID"
            }
            let passcode = LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
            ctx?.reply(call.token, ["kind": kind, "ready": ready, "passcode": passcode])
        case "authenticate":
            let passcode = call.args["passcode"] as? Bool ?? true
            let policy: LAPolicy = passcode ? .deviceOwnerAuthentication : .deviceOwnerAuthenticationWithBiometrics
            var error: NSError?
            guard context.canEvaluatePolicy(policy, error: &error) else {
                ctx?.fail(call.token, BiometricPlugin.word(error))
                return
            }
            let reason = call.args["reason"] as? String ?? ""
            context.evaluatePolicy(policy, localizedReason: reason.isEmpty ? " " : reason) { [ctx] ok, error in
                _ = context  // alive until the answer
                if ok { ctx?.reply(call.token) } else { ctx?.fail(call.token, BiometricPlugin.word(error)) }
            }
        default:
            ctx?.fail(call.token, "unknown op '\(call.op)'")
        }
    }

    private static func word(_ error: Error?) -> String {
        guard let code = (error as? LAError)?.code else { return "failed" }
        switch code {
        case .userCancel, .appCancel, .systemCancel, .userFallback: return "cancelled"
        case .biometryLockout: return "lockout"
        case .biometryNotAvailable, .biometryNotEnrolled, .passcodeNotSet: return "unavailable"
        default: return "failed"
        }
    }
}
