# Writing and sharing a RustCanvas plugin

A plugin = **one Rust crate + optional Swift package + optional Gradle module, one version**. Same call / event envelope as the built-ins ([reference.md](reference.md#plugins)). The `rustcanvas plugin` commands do every edit. Example: `examples/plugin-battery`.

| Want | Run |
| --- | --- |
| new plugin | `rustcanvas plugin new battery` |
| plugin with a native view | `rustcanvas plugin new maps --widget map` ([section 5](#5-plugins-with-a-native-widget)) |
| use one | `rustcanvas plugin add <path \| crate \| git-url>` |
| list in an app | `rustcanvas plugin list` |
| find what is not wired | `rustcanvas plugin check` (exit 1, a fix per problem) |
| release | `rustcanvas plugin publish --dry-run`, then `rustcanvas plugin publish --bump patch` |

Each command prints one JSON object on stdout (`ok`, `command`, ...), human lines on stderr.

## 1. Write a plugin
```bash
rustcanvas plugin new battery --owner <github-user> --group com.acme   # ./rustcanvas-plugin-battery
cd rustcanvas-plugin-battery
cargo test                  # flow tests on the fake: no device
rustcanvas plugin check     # manifest, Cargo.toml, Swift, Kotlin agree
```
`--owner` is required: it is the `repository` in `rustcanvas-plugin.toml` and `Cargo.toml`, where SwiftPM fetches the package.

| File | Role |
| --- | --- |
| `rustcanvas-plugin.toml` | manifest: `ns`, `api`, `version`, constructor, iOS class + Info.plist keys, Android group / artifact / class / permissions |
| `src/lib.rs` | Rust half: typed API (`ping(cx, ..)`, `BatteryEvent::parse(&ev)`), `Plugin` impl, `fake` |
| `tests/flows.rs` | flow tests with a test-only app |
| `Package.swift`, `ios/Sources/<Pkg>/<Class>.swift` | Swift half (`--no-ios` skips) |
| `android/` | Gradle module, Kotlin half, publishing (`--no-android` skips) |
| `.github/workflows/` | CI + manual release workflow running `rustcanvas plugin publish` |

**Rules**
1. One namespace in all halves; never a built-in (`haptics`, `clipboard`, `a11y`, `open_url`, `share`, `lifecycle`).
2. Wire = JSON per op. Name ops and fields once in `src/lib.rs`; keep Swift and Kotlin strings equal (`check` compares `ns` and `api`).
3. Hide private values with `Plugin::redact` (logs and `describe()` show the redacted form).

**Fake:** `Plugin::fake` plays the native half in process; `Plugin::agent` lets a test or reflex play the platform (`plugin battery set {"percent":15,"charging":false}`). Label it (`source: "fake"`).

**Optional plugin** (`Plugin::requires` -> `required: false`): without a native half, calls are dropped and logged instead of the setup-problem screen.

**Test**
- Plugin: `cargo test` (battery example: six flows).
- App: `rustcanvas plugin add ../rustcanvas-plugin-battery`; `cargo test` / reflex use the fake; `rustcanvas build ios|android` uses the real half.
- Native events: `rt.deliver(..)`; on a device see [testing-guide.md](testing-guide.md#on-a-device).

## 2. Add a plugin to an app
```bash
cd my-app
rustcanvas plugin add ../rustcanvas-plugin-battery        # folder
rustcanvas plugin add rustcanvas-plugin-battery           # crates.io (name or name@version)
rustcanvas plugin add https://github.com/acme/rustcanvas-plugin-battery.git --rev v0.2.0   # git, cloned into plugins/
rustcanvas plugin check
```
`add` prints every edit; rerunning changes nothing.

| Where | Edit |
| --- | --- |
| `<crate>/Cargo.toml` | dependency (`cargo add`) |
| `<crate>/src/lib.rs` | `.with(<constructor>)` above `// rustcanvas:plugins` in `fn plugins()` (added to older projects) |
| `ios/project.yml` | Swift package (path; or URL + exact version for crates.io) + target dependency |
| `android/settings.gradle.kts`, `app/build.gradle.kts`, `build.gradle.kts` | `include(..)` + `projectDir`, `implementation(..)`, kit substitution |
| `rustcanvas-plugins.toml` | registry entry (input of `skills/rustcanvas/scripts/gen-plugins.py`) |
| `ios/<App>/RustCanvasPlugins.swift`, `android/.../RustCanvasPlugins.kt` | regenerated (also by `rustcanvas build`); never hand-edit |

**Permissions:** `add` prints the manifest's Info.plist keys / Android permissions and asks before touching `Info.plist` / `AndroidManifest.xml`. No terminal: merges nothing, `permissions.status: "pending"` (`check` fails). `--yes` merges; `--no-permissions` skips.

**One kit copy:** in an app, the local kit copy replaces the plugin's URL / coordinates (SwiftPM identity override; a Gradle substitution `add` writes).

**Kit source** (tag `v0.1.0` on both mirrors):
- Swift: `https://github.com/trmquang93/RustCanvasPluginKit.git`. The URL must end in the app copy's folder name so SwiftPM lets the copy replace it.
- Kotlin: `com.github.trmquang93:RustCanvasPluginKit-Android:v0.1.0` via [JitPack](https://jitpack.io) (version = git tag; the plugin's `settings.gradle.kts` lists `maven { url = uri("https://jitpack.io") }`).
- `plugin new` / `publish` check both tags (`git ls-remote --tags`); a missing one is a maintainer action.
- License `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`), in mirrors and scaffolds.

### Security
**A plugin's Swift and Kotlin code runs with the app's full rights**; Rust is no sandbox. Read its native sources, pin a version or revision, read the permission list before saying yes. RustCanvas does not review plugins.

## 3. Versions
- `version` in `rustcanvas-plugin.toml` = crate version = Swift tag `v<version>` = Maven version. `publish` edits all three; `check` fails if they differ.
- `api` = wire version (ops, JSON). Bump on an incompatible change, in all three halves. At startup a mismatch shows an error screen naming the half to update.
- `requires_rustcanvas_api` = lowest RustCanvas `PLUGIN_API` it works with.
- Crate semver: a new `api` is a major bump (below 1.0, minor).

<a id="publish"></a>
## 4. Publish
```bash
rustcanvas plugin publish --dry-run                 # changes nothing; lists steps and missing prerequisites
rustcanvas plugin publish --bump patch              # patch | minor | major | X.Y.Z (default: current version)
rustcanvas plugin publish --bump minor --maven github
rustcanvas plugin publish --resume                  # finish an interrupted release at the same version
```
Steps: **check**, **tests**, **git** (clean tree, a remote), **names** (version not out, tag free), **credentials**, **bump** (three files + a `release vX` commit), **cargo**, **maven** (`./gradlew publish`), **tag** (`vX`, pushed). Swift needs no upload (SwiftPM fetches the tag).

**Yours to set up**
- crates.io account and token (`CARGO_REGISTRY_TOKEN` or `cargo login`; crates.io/settings/tokens).
- A pushable git remote and a real `repository` URL in the manifest.
- A Maven target: `--maven central`, `--maven github`, or `--maven local` (to try it). Central: a verified namespace (`io.github.<user>` or your domain), a Portal user token, a GPG key.
- `rustcanvas` published first ([publishing.md](publishing.md)).
- Kit tag on both mirrors (maintainer): `scripts/mirror-kits.sh --push --tag v0.1.0`; `publish` refuses without it.

Credentials come **only from environment variables**; checked for presence, never printed or written (logs show names).

| Target | Variables |
| --- | --- |
| crates.io | `CARGO_REGISTRY_TOKEN` |
| Maven Central | `MAVEN_USERNAME`, `MAVEN_PASSWORD` (Portal token), `ORG_GRADLE_PROJECT_signingInMemoryKey`, `ORG_GRADLE_PROJECT_signingInMemoryKeyPassword` |
| GitHub Packages | `GITHUB_ACTOR`, `GITHUB_TOKEN` (`write:packages`) |

GitHub Packages: `[plugin] repository` must be `github.com/<owner>/<repo>`; upload goes to `https://maven.pkg.github.com/<owner>/<repo>`. `[android] repository` (the Maven line consumers get) is **not** checked against it: keep them equal (commented out in the template; uncomment).

### When it fails
**No rollback**: crates.io and Maven versions cannot be deleted. A failure reports where things stand, also in `.rustcanvas-publish.json` (git-ignored):
```json
{ "ok": false, "partial": true, "version": "0.2.0", "out": ["cargo"], "not_out": ["maven", "tag"],
  "resume": "rustcanvas plugin publish --resume", "yank": "cargo yank --version 0.2.0 rustcanvas-plugin-battery" }
```
- `--resume`: same version; asks the registry (crates.io index, Maven POM, `git ls-remote`) before trusting a done step, so nothing is published twice. Central may 404 for a while after upload: counts as done.
- A new `--bump` during an unfinished release is refused.
- Fix a bad release with the next version; `cargo yank` only stops new resolutions.
- Failing before **cargo** published nothing: fix, rerun.

## 5. Plugins with a native widget
### Start one
```bash
rustcanvas plugin new maps --widget map --owner <github-user> --group com.acme   # ./rustcanvas-plugin-maps
cd rustcanvas-plugin-maps && cargo test && rustcanvas plugin check
cd ../my-app && rustcanvas plugin add ../rustcanvas-plugin-maps && rustcanvas plugin check
```
`--widget <kind>`: lower-case snake kind (`map`, `video_player`) names the Rust builder (`Map`, `VideoPlayer`; `plugin new video --widget video` gives `VideoView`, avoiding the `Video` plugin type).

| File | Added |
| --- | --- |
| `rustcanvas-plugin.toml` | `[[widget]] kind = "map"` |
| `src/lib.rs` | `Map` (`Widget` builder: id, props, label, touch), `MapEvent` + `parse`, `Maps::widgets()`, `fake` for `native.props` / `cmd` / `destroy`, reflex `plugin maps tapped {"id":".."}` |
| `tests/flows.rs` | slot at three sizes, one `native.props` per change, tap reaching app state (agent + queue), other plugins' events ignored |
| `ios/.../MapsPlugin.swift` | `RustCanvasWidgetProvider` whose `makeWidget(kind:id:emit:)` returns a `RustCanvasWidget` (a `UIButton` emitting `tapped`) |
| `android/.../MapsPlugin.kt` | same in Kotlin (a `Button`) |

The scaffold is a working button view. `check` also compares kinds in four places (`widget.manifest`, `widget.<kind>.rust`, `.ios`, `.android`). `rustcanvas-plugins.toml` needs no widget field (the host asks each `makeWidget`). Test: `tools/rustcanvas-cli/tests/widget.rs`.

### Protocol
A widget plugin declares kinds and answers three more ops.

```rust
impl Plugin for Maps {
    fn ns(&self) -> &'static str { "maps" }
    fn widgets(&self) -> &'static [&'static str] { &["map"] }   // makes it a widget plugin
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match call.op.as_str() {
            OP_PROPS => { let id = call.id();
                          fx.native_ready(call, json!({ "center": call.props()["center"] }));
                          fx.emit_native(&id, "moved", json!({ "lat": 16.06, "lon": 108.21 })); }
            OP_CMD => { /* call.cmd() == "fit" */ }
            OP_DESTROY => {}
            _ => {}
        }
    }
}
```
```rust
ui.native("m", "maps", "map", rect, json!({ "center": [16.05, 108.2] }), "Da Nang", rustcanvas::Touch::Native);
ui.widget(&Map::new("m").center(16.05, 108.2), rect);          // typed builder
```
One call draws the placeholder, registers the slot, the a11y node and the `describe()` entry.

| Op / event | Direction | When |
| --- | --- | --- |
| `native.props {id, kind, props}` | Rust -> native | id first appears; then only when props change (by value) |
| `native.cmd {id, name, ..}` | Rust -> native | `cx.plugin("maps").notify(OP_CMD, json!({ "id": "m", "name": "fit" }))` |
| `native.destroy {id}` | Rust -> native | 500 ms of Rust clock (`NATIVE_DESTROY_MS`) after last drawn; redrawing cancels |
| `native.event {id, event, data}` | native -> Rust | view spoke; crate parses it (`Widget::event`) |
| `native.error {id, error}` | native -> Rust | creation failed; placeholder stays; `describe()["natives"][i]["error"]` |

- A view exists only while partly visible. Scroll areas clip the slot like a hit; in a transition the outgoing view is `live: false`.
- Drawing inside a live slot: `describe()["native_warnings"]` (warn only).
- `Touch::Native` (default): the view keeps touches; a hit fully inside is not listed. `Touch::Pass`: the canvas does.
- Unregistered plugin or kind: `"unknown"`.
- Models: `rustcanvas/tests/native.rs`, `examples/native_widget/tests/flows.rs`.

### Native half
The host's `NativeLayer` sits above the canvas and receives the frame's slots. The widget is created on the first `native.props`, so the plugin's `call` never sees `native.*`.

```swift
public final class WebviewPlugin: RustCanvasWidgetProvider {              // RustCanvasPluginKit
    public let ns = "webview", api: UInt32 = 1
    public func call(_ call: RustCanvasCall) {}
    public func makeWidget(kind: String, id: String, emit: @escaping RustCanvasWidgetEmit) -> RustCanvasWidget? {
        kind == "web" ? WebWidget(emit: emit) : nil }                 // nil = unknown kind: placeholder + error
}
// RustCanvasWidget: `view` (UIView), `update(props)`, `command(name, args)`, `destroy()`; emit("message", json) -> native.event
```
```kotlin
class WebviewPlugin : RustCanvasPlugin, RustCanvasWidgetProvider {                // rustcanvas-plugin-kit
    override fun makeWidget(activity: Activity, kind: String, id: String, emit: RustCanvasWidgetEmit): RustCanvasWidget? = ...
}
// RustCanvasWidget: `view`, `update(props: JSONObject)`, `command(name, args)`, `destroy()`
```
The layer sets the frame from the slot (a widget never positions itself), clips, rounds corners, applies `alpha`, hides when not `live` or scrolled out, gives touches only while `interactive`. Slots come from `scene()` (`DrawCmd::Native`). iOS: wrapper `UIView`s over the SwiftUI canvas. Android: a view group over Compose, moved by translation and `clipBounds` (no recomposition).

### Community widgets
No first-party widgets: maps, video, payment sheets and web views are community plugins (own repo, crate, Swift package, Maven artifact). Build one: `plugin new <name> --widget <kind> --owner <user>`, replace view and props (keep a typed `Widget` builder, an event enum with `parse`, a `fake`, three-size flow tests), then publish (section 4; Swift needs a `v<version>` tag and `Package.swift` at the repo root; Kotlin via JitPack or Central). Its native code runs with the app's rights: expose no needless bridge.

Reference widget **`rustcanvas-webview`** ([trmquang93/rustcanvas-webview](https://github.com/trmquang93/rustcanvas-webview)): `WKWebView` / `android.webkit.WebView` for inline html or a url on an allow-listed origin. Page to app: `rustcanvas.postMessage(json)` (`WebEvent::Message`). Other origins: refused, reported (`WebEvent::Blocked`). No bridge to files, storage or app data; no persistent store. Add: `rustcanvas plugin add rustcanvas-webview`.

`examples/native` is the `NativeLayer` device app; its `webview` module copies the plugin's `src/lib.rs`. `bench/scripts/make-rustcanvas-host.sh native` swaps in the real plugin (`RUSTCANVAS_WEBVIEW_DIR`).

## Quick reference: `rustcanvas-plugin.toml`
```toml
[plugin]
name = "rustcanvas-plugin-battery"    # crate
ns = "battery"                  # equal in every half
api = 1
version = "0.1.0"
requires_rustcanvas_api = 1
repository = "https://github.com/acme/rustcanvas-plugin-battery"
[rust]
constructor = "rustcanvas_plugin_battery::Battery::new()"
[ios]
package = "RustCanvasBattery"
class = "BatteryPlugin"
plist = { NSExampleUsageDescription = "Why" }       # optional
[android]
group = "com.acme"
artifact = "rustcanvas-battery"
module = "android"
class = "com.acme.battery.BatteryPlugin"
permissions = ["android.permission.EXAMPLE"]        # optional
```
The app keeps `rustcanvas-plugins.toml` (written by `add`).

## Publishing the kits
Maintainer only. The monorepo is the source; mirrors are never edited.

| Kit | Folder | Mirror | Consumed as |
| --- | --- | --- | --- |
| Swift | `hosts/ios/RustCanvasPluginKit` | `github.com/trmquang93/RustCanvasPluginKit` | SwiftPM `from: "0.1.0"` |
| Kotlin | `hosts/android/rustcanvas-plugin-kit` | `github.com/trmquang93/RustCanvasPluginKit-Android` | JitPack `com.github.trmquang93:RustCanvasPluginKit-Android:v0.1.0` |

```bash
scripts/mirror-kits.sh --tag v0.1.0              # dry run (default): split locally, print the `git push` commands
scripts/mirror-kits.sh --push --tag v0.1.0       # run them
```
Or push tag `kit-v0.1.0`: `.github/workflows/mirror-kits.yml` runs it. Also `--only ios|android`, `--print-remotes`; `scripts/test-mirror-kits.sh` checks the URLs. Locally it uses your git credentials over https.

- **CI auth:** one SSH write deploy key per mirror; private halves are secrets `KIT_MIRROR_KEY_IOS` (on `RustCanvasPluginKit`), `KIT_MIRROR_KEY_ANDROID` (on `RustCanvasPluginKit-Android`). The workflow pins github.com's ed25519 host key, uses one ssh `Host` alias per key with `IdentitiesOnly`, pushes to `git@github-kit-ios:trmquang93/RustCanvasPluginKit.git` / `git@github-kit-android:trmquang93/RustCanvasPluginKit-Android.git` (aliases from `MIRROR_IOS_SSH_HOST` / `MIRROR_ANDROID_SSH_HOST`), and deletes the keys at job end.
- **Rotate a key** (per mirror):
  ```bash
  ssh-keygen -t ed25519 -N "" -C "kit-mirror-ios" -f /tmp/kit-ios            # kit-android for the other
  gh repo deploy-key list -R trmquang93/RustCanvasPluginKit                  # note the old id
  gh repo deploy-key add /tmp/kit-ios.pub -w -t "kit-mirror" -R trmquang93/RustCanvasPluginKit   # -w = write
  gh secret set KIT_MIRROR_KEY_IOS -R trmquang93/rustcanvas < /tmp/kit-ios   # KIT_MIRROR_KEY_ANDROID for Android
  gh repo deploy-key delete <old id> -R trmquang93/RustCanvasPluginKit       # only after the add
  shred -u /tmp/kit-ios /tmp/kit-ios.pub 2>/dev/null || rm -P /tmp/kit-ios /tmp/kit-ios.pub
  ```
  Then run the workflow by hand (Actions > mirror-kits, empty tag). A wrong key fails "Load the deploy keys" with `deploy key for <alias> was not accepted`; current mirrors say "nothing to push". A leaked key reaches only its own mirror: delete it in that repo's Deploy keys.
- **How:** `git subtree split --prefix=<folder>`, then `scripts/kit-overlay/<kit>` is added to every split commit (deterministic; a rerun is a no-op).
  - Swift overlay: README, `.gitignore`.
  - Kotlin overlay: `settings.gradle.kts`, Gradle wrapper, `jitpack.yml`, a `maven-publish` block appended to `build.gradle.kts` (the monorepo folder has no Gradle settings). Result: a standalone single-module project, so JitPack's artifact = repo name.
- **Tags:** `--tag vX.Y.Z` tags both mirrors (SwiftPM and JitPack read it). A tag on another commit is never moved. Keep equal to `KIT_VERSION` in `tools/rustcanvas-cli/src/plugin/mod.rs` and `rustcanvas/Cargo.toml`.
- **Non-fast-forward:** a hand-seeded mirror refuses the first sync. `--force-first-sync` uses `--force-with-lease` pinned to the dry-run sha, only if the mirror's tree equals the new one; a same-tree tag is moved onto the new history. Changing an overlay file rewrites the Kotlin history: needs the flag again.
- **JitPack:** no setup; the first request for a tag builds it (`https://jitpack.io/#trmquang93/RustCanvasPluginKit-Android/v0.1.0`; log `https://jitpack.io/com/github/trmquang93/RustCanvasPluginKit-Android/v0.1.0/build.log`). Build: `./gradlew publishToMavenLocal` (`jitpack.yml`), JDK 21.
- **Maven Central, later:** verified namespace `io.github.trmquang93`, Portal token, GPG key (yours). Then coordinate = `io.github.trmquang93:rustcanvas-plugin-kit`: change `KIT_MAVEN` in `mod.rs` and its tests, drop the JitPack line from the template's `settings.gradle.kts`.
