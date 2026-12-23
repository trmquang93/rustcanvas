# rustcanvas-plugin-biometric

Face ID, Touch ID and Android's `BiometricPrompt`, with the passcode as the way in when biometrics cannot.

```bash
rustcanvas plugin add <path to rustcanvas>/plugins/biometric
rustcanvas plugin check
```

```rust
use rustcanvas_plugin_biometric::{authenticate, status, BiometricEvent};

authenticate(cx, "Confirm it is you to send", true); // true: the passcode also passes
// on_host: Passed { token } | Refused { why: Cancelled | Failed | Lockout | Unavailable }
```

Headless (`cargo test`, `reflex`) a fake plays the native half (`plugin biometric set {"fail":"cancelled"}` makes it refuse).

Android 9 and later; older phones answer `Unavailable`.

## Permissions

`NSFaceIDUsageDescription`, `android.permission.USE_BIOMETRIC`.

## License

MIT OR Apache-2.0.
