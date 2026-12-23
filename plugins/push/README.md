# rustcanvas-plugin-push

Push notifications: APNs on iOS, Firebase Cloud Messaging on Android. The server can seal a note so that Apple and Google do not read it.

```bash
rustcanvas plugin add <path to rustcanvas>/plugins/push
rustcanvas plugin check
```

```rust
use rustcanvas_plugin_push::{register, PushEvent};

register(cx, true); // true: banners also while the app is open
// on_host: Registered { device } | Failed | TokenChanged | Received(note) | Opened(note)
```

Headless (`cargo test`, `reflex`) a fake plays the native half (`plugin push opened {"title":..}` plays a notification).

## iOS

1. In the SwiftUI `App`: `@UIApplicationDelegateAdaptor(PushAppDelegate.self) private var push` (`import RustCanvasPush`).
2. Entitlement `aps-environment`. `device.environment` says which APNs host and key to send with.
3. For sealed notes: a Notification Service Extension target linking the `RustCanvasPushSealed` product, with one file
   `final class NotificationService: SealedNotificationService {}`, and the shared keychain group of the `secure` plugin
   (entitlement and `RustCanvasKeychainGroup`) on the app and the extension.

## Android

Add `app/google-services.json` (keep it out of git) and the Gradle plugin `com.google.gms.google-services`. Send
**data** messages only (no `notification` block), priority `high`: the service shows the notification itself.

## Sealed notes

`sealed` = base64(nonce 12 || ChaCha20-Poly1305 ciphertext || tag 16) over `{"title":"..","body":"..","data":{..}}`,
with a 32-byte key the app stored: `secure::set(cx, push::SEALED_KEY, base64_key, Scope::Shared)`.

* APNs: `{"aps":{"alert":{"title":"App","body":"Something needs you"},"mutable-content":1},"sealed":".."}`: the alert
  is what shows if the phone cannot open it.
* FCM: `"data":{"sealed":"..","title":"App","body":"Something needs you"}`.

## Permissions

`android.permission.POST_NOTIFICATIONS`, `android.permission.INTERNET`. iOS asks the person at `register`.

## License

MIT OR Apache-2.0.
