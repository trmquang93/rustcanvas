# Changelog

Changes to the `rustcanvas` crate. The `rustcanvas-cli` crate is versioned independently (see [docs/publishing.md](docs/publishing.md)). Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow [SemVer](https://semver.org/) (below 1.0 a breaking change is a minor bump).

## [Unreleased]

### Added
- Pasting pictures into a multi-line text field (iOS, opt-in by the host: `RustCanvasFieldLayer.takesImages`, `onPasteImages`): the field's Paste (edit menu, keyboard, ⌘V) is offered for a picture on the pasteboard and hands it to the host.
- Fix (Android plugin kit): a native view that swaps its own children later (a banner's refresh) is measured again; it went blank. Apps made before this: copy the `onLayout` lines into their `android/rustcanvas-plugin-kit/.../Widgets.kt`.
- Selecting painted text with the system's own selection (iOS, opt-in: `UiApp::set_native_text`, `native_text`, `end_native_text`, plugin kit `RustCanvasTextLayer`). `Ui::selectable_since(mark, id, rect, source)` marks a block; a long press selects a word there, with handles and Copy / Select All, and runs no tap.
- Platform text views for text fields (iOS, opt-in by the host: `UiApp::set_native_fields`, `text_fields`, plugin kit `RustCanvasFieldLayer`): QuickType and autocorrect, cursor drag and loupe, space-bar trackpad, selection handles, edit menu, dictation. `App::input_traits`, `focus_field`, `blur_field`. The reference iOS host turns it on; existing apps keep the canvas fields until their host does.
- Plugins `plugins/qr`, `plugins/secure`, `plugins/biometric`, `plugins/push`: QR scanning, Keychain / Keystore, Face ID and fingerprint, APNs / FCM with notes the server cannot read (ChaCha20-Poly1305, opened by the notification service extension on iOS).
- Images made at run time: `Cx::put_image` / `remove_image`, `HostStatus.images_rev`, `UiApp::images_changed`.
- `Ui::follow_end(id)` (an area that stays at its end, as a chat does), `Cx::scroll_to_end(id)` and `Cx::scroll_by(id, dy)`.
- Fix (iOS host): a frame asked for while nothing moves (a plugin's answer, a waker) is painted at once, not at the next touch. Apps made before this: copy the `revision` lines into their `ContentView.swift`.
- A code font: `Ui::code`, `Ui::code_paragraph`, `FontSource::with_mono`, `UiApp::set_mono_fonts`; a bundled `*Mono*` font file is it.
- Emoji are measured as wide as the phone draws them.
- `Ui::path(points, PathOpts { closed, fill, stroke, width })` and `DrawCmd::Path`: a polygon or polyline of any length as one command, filled and / or stroked with round joins and caps. `Ui::line` draws one segment, so a translucent stroke made of many darkened at every joint and a filled concave shape was not possible at all. Example: `examples/sprites`.

- `Env::mailbox` (`Mailbox::post(PluginEvent)`): a thread of the app (a socket, a download) sends the app events; they reach `App::on_host` at the next frame, and the host is woken to draw it. Nothing but a touch, a timer or a plugin could cause a repaint before. Hosts register with `UiApp::set_waker`.
- `Runtime::editor()`, `editor_rev()` and `edit_text(field, text, selection)` (`UiApp::editor`, `edit_text`, `HostStatus.editor_rev`): the platform keyboard sees the focused field's text and selection and edits it in place.
- Plugin kits: `RustCanvasTextModel` + `RustCanvasTextInputView` (iOS, `UITextInput` with marked text) and `RustCanvasTextInput` (Android, a real `Editable`).

- `Runtime::screenshot_now(scale)` (feature `render`): a picture of this very moment. `screenshot` first skips 10 s so that animations are over, which a real-time app cannot use (its game runs on).

### Fixed
- Agent touch commands (`tap`, `drag`, `longpress`, `hold`, `pinch`) no longer depend on how fast the machine runs them: a millisecond passing inside a `drag` turned it into a full-speed fling (a flaky `dragging_the_list_with_a_finger_scrolls_it` on CI). The app clock stands still while a command touches the screen, so a scripted touch never flings.
- With a screen reader on, a tap stays a tap and animations run: building the accessibility tree for the host (`UiApp::accessibility`) moved the app clock 10 s at every draw, so a finger that was still down became a long press. New `Runtime::accessibility_now`; `Runtime::accessibility` (tests, agents) still settles first.
- Typing Vietnamese (and any other composed text). Android: Gboard's Telex lost every accent ("được" came out "duoc") and `deleteSurroundingText` removed characters it was not asked to. iOS: after the caret moved, the keyboard went on composing the word it had left ("được" + s gave "đớng"). Both keyboards now edit the field's real text, also in the middle of it; a field the app clears while a word is being composed stays clear.
- Hosts: an animation that `view()` declares while it is drawn (`animate_until`) starts by itself and survives a stalled main thread, whatever its horizon. The hosts read the status before that draw, so an app that always moves stood still until the next touch: from its first frame (Android), or after a stall longer than its horizon (both). Two parts: the status the hosts ask (`UiApp::status` / `is_animating`, `Runtime::wants_frame`) stays true until a frame has been built at or after the declared time, whatever the clock says, and a host at rest asks again after each draw instead of after a delay. `Runtime::is_animating` (tests, agents) is unchanged. Copy the hosts from this release.
- iOS plugin kit: a widget whose view already has a size (an ad banner) fills its slot instead of keeping that size as an offset.
- A button drawn on top of a `Kinds::GRAB` region keeps its touch. The region claimed every touch-down inside it, so a full-screen drawing surface made every button over it dead. A `GRAB` region still wins over widgets drawn before it.

### Changed
- The agent inbox (`agent-in.txt` / `agent-out.txt`) exists in debug builds only. In a release build (no `debug_assertions`) `Runtime::pump` / `UiApp::agent_pump` read nothing and return false, so a release app can no longer be driven through the file. Apps made before this: the Rust side changes with the crate; to drop the file name from the host too, copy the `if (BuildConfig.DEBUG)` block into `MainActivity.kt` and add `buildFeatures { buildConfig = true }` to `app/build.gradle.kts`, and copy the `#if DEBUG` lines into `ContentView.swift`. `rustcanvas dev --release --then` is now refused.
- The UniFFI `DrawCmd` has the `Path` variant and `HostStatus` has `editor_rev` and `images_rev`: use the hosts and plugin kits from this release together (the hosts use the kits' text input). Code that builds a `HostStatus` literal (tests) needs the new fields.
- Hosts forward every touch sample, not only the newest per frame (iOS `coalescedTouches`, Android `historical`), so a fast freehand stroke stays a curve instead of a few straight segments. More `touch` calls while a finger moves; the ABI is unchanged.

## [0.2.0]

### Added
- `Kinds::HORIZONTAL`: a drag region (implies `DRAG`) that claims a touch only when its first decisive move is mostly horizontal, so a swipe row inside a vertical list leaves vertical drags to the list. `describe()` lists it as `horizontal`.
- `Ui::snap_scroll(id, range)`: a scroll area whose release would come to rest strictly inside `(0, range)` settles at 0 or at `range`, whichever half the projected rest point is in (UIKit `targetContentOffset`, e.g. a header that collapses fully or not at all).
- `App::tick(now, cx)`: runs at the start of every frame with the app clock, for work due at a time (SwiftUI `asyncAfter`). Schedule it in an action with `cx.animate(ms)` so hosts keep drawing until it is due. Default does nothing.
- `Ui::hscroll_area_bare` and `Ui::scroll_area_padded_bare`: the same areas without the scroll indicator line.
- The soft keyboard apart from the system insets: `Runtime::set_keyboard_height` / `UiApp::set_keyboard_height`. Hosts pass `resize` the insets without the keyboard and report the keyboard here. It grows `Ui::safe` and `insets.bottom` (content and fields stay above it), while `Ui::bar_inset()` stays the home-indicator inset, so a tab bar stays behind the keyboard. `Ui::keyboard` is the height.
- A focused field that the keyboard covers (or that gets focus with the keyboard up) is scrolled just above it, in the innermost vertical scroll area around it (what a SwiftUI `ScrollView` does).
- `Ui::scroll_dismisses_keyboard(id)`: dragging that scroll area down onto the keyboard drops focus (`.scrollDismissesKeyboard(.interactively)`).
- `Cx::dismiss_keyboard`, `Cx::focus_field(id)` and `Cx::insert_newline` for updates and input handlers. `Edit::apply` keeps `\n` and still drops every other control character.
- `App::return_key(field) -> ReturnKey { Return, Done, Search }`: the Return key the soft keyboard shows for that field (`HostStatus.return_key` / `HostReturnKey` for hosts).
- `Ui::text_field_styled` with `FieldStyle { size, pad_x, chrome }` (`chrome: false` draws no fill or focus ring, for a field inside the caller's own bar). `text_field` is unchanged.
- `Ui::text_area` with `AreaStyle`: a multi-line field that wraps and shows up to `max_lines`, with focus, caret, selection and the edit bubble as in `text_field`. It draws no box.
- Frosted glass: `Ui::backdrop(rect, radius, blur, tint, edge, fallback)` and `DrawCmd::Backdrop`. What was drawn before it inside the rounded rect is blurred (Gaussian, `blur` pt), then `tint` and a 1 pt `edge` rim are painted; a host without blur paints `fallback`. The headless renderer blurs with three box passes; `shift_since`, `transform_since` and clip culling handle it like a rect.
- `rustcanvas-bevy/` (not published, outside the root workspace): a Bevy 3D scene inside a native slot. `BevyView` widget, `BevyWorld` deterministic headless driver, host surface glue, offscreen verifier, Swift and Kotlin halves, cube example. No change to the `rustcanvas` crate.

### Changed
- The UniFFI `DrawCmd` has the `Backdrop` variant: use the hosts from this release (a host built from 0.1.2 fails to compile against the new enum). The iOS host blurs with a SwiftUI `GraphicsContext` blur filter, the Android host with `RenderEffect` (API 31+; below that it paints `fallback`).
- Hosts: `hosts/ios/ContentView.swift` and `hosts/android/MainActivity.kt` report the keyboard with `set_keyboard_height`, pass `resize` the insets without it, and show the field's Return key. The UniFFI `HostStatus` has a `return_key` field.
- Flings decelerate like UIScrollView's normal rate: `FLING_K` is 0.002002 (`-ln(0.998)` per ms), was 0.003. A fling coasts about 1.5 times as far as before, on every platform.

## [0.1.2]

### Added
- Colour sprites. `DrawCmd::Sprite` and `Ui::sprite(name, rect)` / `Ui::sprite_with(name, rect, SpriteOpts)` paint a bundled image in its own colours (`Ui::image` stays a template: alpha plus one tint). `SpriteOpts`: `src` crop in pixels, `rot` (radians, clockwise) around `pivot` (fractions of the rect), `flip_x`, `flip_y`, `tint` (multiplies each channel and the alpha). Rotation is draw-only: `hit` / `hit_labeled` use the unrotated rect. `shift_since`, `transform_since` and clip culling handle it like an image (a rotated sprite is culled by its rotated bounds, `DrawCmd::bounds`).
- `Ui::line(a, b, width, color)` and `DrawCmd::Line`: a straight line with round caps.
- Atlases. `App::atlases() -> Vec<AtlasAsset>`: one PNG with named frames (`AtlasAsset { name, png, frames: Vec<(String, [u32; 4])> }`); `ui.sprite("<frame>", rect)` draws a frame. The runtime points such a sprite at its atlas and the frame's rect, so hosts decode each atlas once and need no atlas code. `host_images` lists what a host decodes.
- `examples/sprites`: colour art drawn eight ways plus lines and atlas frames, with flow tests.

### Changed
- The UniFFI `DrawCmd` has the `Sprite` and `Line` variants and `UiApp::images()` also returns the atlas PNGs: use the hosts from this release (a host built from 0.1.1 fails to compile against the new enum).

### rustcanvas-cli 0.1.2
- Fixed: `rustcanvas build android` (and `plugin add`) regenerated `RustCanvasPlugins.kt` with the iOS bundle id's case in the `package` line and the folder (`com.acme.ArcherMaster`) instead of the Android `applicationId` (`com.acme.archermaster`). `dev android` and `agent android` also use the `applicationId` now.

## [0.1.1]

### Added
- Interactive swipe back. A touch that starts within `EDGE_BACK_W` (24 pt) of the left screen edge, in an app whose `App::back()` is `Some`, claims the sequence and the top screen follows the finger.
  - `App::back_drag(BackDrag, &mut Cx) -> bool`: the new trait method receives `Update(p)`, then `Commit { v }` or `Cancel { v }`. It has a default (a drag of more than 60 pt runs `back()` on release, as the iOS edge swipe did), so existing `App` impls keep compiling and behaving as before.
  - `BackDrag` and `EDGE_BACK_W`, exported from the crate root.
  - `Nav::drag`, `Nav::drag_end`, `Nav::back_drag` (the one-line forward from `App::back_drag`) and `Nav::is_dragging`. The swipe, the pop that finishes it and the spring back all run on the Rust clock, so tests and agents fast-forward them like any animation.

### Changed
- `Nav::pop` and `Nav::pop_to_root` continue from where a swipe back or a spring back has the top screen.
- The iOS and Android hosts send the edge touch to Rust instead of recognising the back swipe themselves. Use the hosts from the same release (the C ABI is unchanged).

## [0.1.0]

First release: the framework (`App`, `Ui`, runtime, flex layout, scroll areas and virtualized lists, gesture arena with pinch, `Nav` with slide transitions, shaped text layout, accessibility tree, agent API and headless renderer behind the `render` feature, `host!` bindings, plugin API).

[0.2.0]: https://github.com/trmquang93/rustcanvas/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/trmquang93/rustcanvas/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/trmquang93/rustcanvas/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/trmquang93/rustcanvas/releases/tag/v0.1.0
