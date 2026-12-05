# Publishing to crates.io

A published version can **never be deleted or overwritten**, only yanked.

| Crate | Folder | Gives users |
| --- | --- | --- |
| `rustcanvas` | `rustcanvas/` | the framework |
| `rustcanvas-cli` | `tools/rustcanvas-cli/` | `cargo install rustcanvas-cli` -> `rustcanvas` binary |

Both are at 0.1.2 on crates.io. Nothing else is published:
- Examples, `bench`, `tools/uniffi-bindgen`: not crates.
- No `rustcanvas-plugin-kit` crate: that name is the Android Gradle module (Swift: `RustCanvasPluginKit`); both are git mirrors ([plugins.md](plugins.md#publishing-the-kits)). Do not reserve it.
- `rustcanvas-webview`: own repo, published there ([plugins.md](plugins.md#publish)).

## Order
1. `rustcanvas`.
2. `rustcanvas-cli`, after `cargo search rustcanvas` shows the new version (the CLI's scaffolded apps depend on it from the registry; the index lags about a minute). The framework never depends on the CLI.

## Commands
On the release commit (clean tree, `Cargo.lock` committed). `cargo login` is yours; never paste a token elsewhere.

```bash
cargo test --workspace
cargo publish --dry-run -p rustcanvas
cargo login                                  # if logged out
cargo publish -p rustcanvas
git tag v<version> && git push origin v<version>
cargo search rustcanvas                      # until it shows <version>
cargo publish --dry-run -p rustcanvas-cli
cargo publish -p rustcanvas-cli
cargo install rustcanvas-cli --version <version>   # smoke test
```
- `no matching package` / dependency error: wait a minute, rerun.
- CLI tag: `rustcanvas-cli-v<version>`.
- A crate that later depends on `rustcanvas`: publish in dependency order, `cargo search` between.

## Versions
- Below 1.0: breaking = minor (`0.2.0`), fix = patch.
- Crates are versioned independently. Plugin wire version = `PLUGIN_API` in `rustcanvas/src/plugin.rs`.
- Bump `Cargo.toml` (the CLI bump is its own commit), commit, tag, publish.
- No `rust-version` (MSRV): dependencies need Rust 1.85+ (taffy, skrifa); only current stable is tested.

## Embedded scaffold (CLI)
`rustcanvas new`, `plugin new`, `plugin add`, `build` need `skills/`, `hosts/`, `examples/counter`; a published crate cannot reach `../../`, so `tools/rustcanvas-cli/embedded/` holds a copy (62 files, about 0.9 MB; `.crate` about 0.45 MB, limit 10 MB).
- `build.rs` makes `include_bytes!` entries. First use extracts to `<cache dir>/rustcanvas/scaffold-<cli version>-<content hash>/` and runs `scaffold.sh`, `add-plugin-kit.sh`, `gen-plugins.py` from there. Old folders are never deleted.
- Cache dir: `~/Library/Caches/rustcanvas` (macOS), else `$XDG_CACHE_HOME` / `~/.cache/rustcanvas`; override `RUSTCANVAS_CACHE=<dir>`.
- A checkout wins: `--rustcanvas`, `$RUSTCANVAS`, the repo it was built from, an ancestor of the binary. Else embedded; new apps and plugins then depend on registry `rustcanvas = "<version>"` (from the embedded `rustcanvas/Cargo.toml`, the minimum the hosts need). With a checkout: path dependency.
- **After changing `skills/`, `hosts/` or `examples/counter`: run `tools/rustcanvas-cli/vendor.sh`, commit `embedded/`.** Else `embedded_matches_the_repository` (`tools/rustcanvas-cli/tests/embedded.rs`) fails, listing stale files. `Cargo.toml` is stored as `Cargo.toml.embed` (cargo drops folders with a manifest); `build.rs` restores it.
- If embedded code needs an API newer than the published `rustcanvas`: publish `rustcanvas`, then bump the CLI.
- Before publishing the CLI: `cargo package -p rustcanvas-cli --list | grep -c '^embedded/'` prints 62; install the extracted `.crate` into an empty `--root` with `RUSTCANVAS` unset; run `rustcanvas new`, `plugin new`, `plugin check` outside the repo.

## Cannot be undone
- `cargo yank --version <v> <crate>` only stops new resolution; lockfiles keep working.
- Wrong metadata (description, README, keywords): fixed by the next version.
- The crate name is yours from the first upload.
