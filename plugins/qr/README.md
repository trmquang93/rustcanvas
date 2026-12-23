# rustcanvas-plugin-qr

A full-screen QR scanner with the app's title and numbered hints, a close button and a torch (iOS: AVFoundation + Core Image; Android: CameraX + ZXing).

```bash
rustcanvas plugin add <path to rustcanvas>/plugins/qr
rustcanvas plugin check
```

```rust
use rustcanvas_plugin_qr::{scan, QrEvent, Scan};

// in update()
scan(cx, Scan { title: "Pair a Mac", hints: &["Point this phone at the code"] });
// in on_host()
match QrEvent::parse(&ev) {
    Some(QrEvent::Scanned { text, .. }) => { /* ... */ }
    Some(QrEvent::Refused { why, .. }) => { /* Cancelled, Denied, NoCamera */ }
    None => {}
}
```

Headless (`cargo test`, `reflex`) a fake plays the native half (`plugin qr set {"text":"..."}` or `{"fail":"denied"}` sets what it scans).

The scanned text is redacted from `describe()` and logs. iOS simulator: there is no camera, so launch with `-qrImage <png>` and the file goes through the same reader.

## Permissions

Camera (`NSCameraUsageDescription`, `android.permission.CAMERA`).

## License

MIT OR Apache-2.0.
