# rustcanvas-plugin-secure

Small secrets in the iOS Keychain or under an Android Keystore key. This device only; readable after the first unlock since a restart.

```bash
rustcanvas plugin add <path to rustcanvas>/plugins/secure
rustcanvas plugin check
```

```rust
use rustcanvas_plugin_secure::{set, get, delete, Scope, SecureEvent};

set(cx, "device.key", &value, Scope::App);
get(cx, "device.key", Scope::App);          // on_host: SecureEvent::Value { value: Option<String>, .. }
```

Headless (`cargo test`, `reflex`) a fake plays the native half.

## `Scope::Shared` (iOS)

For items a notification service extension must read. Add to the app and the extension:

* entitlement `keychain-access-groups`: `$(AppIdentifierPrefix)<bundle id>.shared` (the app keeps its own group first);
* `Info.plist` key `RustCanvasKeychainGroup`: the same `$(AppIdentifierPrefix)<bundle id>.shared`.

Android needs nothing.

## Permissions

None.

## License

MIT OR Apache-2.0.
