# docs

Code and tests are the source of truth. If a page disagrees, fix the page.

| Page | Read it to |
| --- | --- |
| [reference.md](reference.md) | learn how text, scrolling, navigation, plugins, accessibility and speed work |
| [testing-guide.md](testing-guide.md) | run, drive and test apps headless and on devices |
| [plugins.md](plugins.md) | write, add and publish a plugin |
| [codebase-map.md](codebase-map.md) | find a module and the test that guards it |
| [../rustcanvas-bevy/src/lib.rs](../rustcanvas-bevy/src/lib.rs) | put a Bevy 3D scene in a native slot (recipes: testing-guide.md "Bevy") |
| [ci.md](ci.md) | see what CI runs, and run the same checks locally |
| [publishing.md](publishing.md) | release `rustcanvas` and `rustcanvas-cli` to crates.io |

Also: [../README.md](../README.md) (goal, quick start, roadmap), [../CLAUDE.md](../CLAUDE.md) (rules), [../skills/rustcanvas/SKILL.md](../skills/rustcanvas/SKILL.md) (build an app).

## Quick finds
- Bevy tests: `cd rustcanvas-bevy && cargo test` (own workspace, not part of `cargo test` at the root).
- Tests: `cargo test` (all), `cargo test -p todo` (one app), `cargo test -p todo <name>` (one test).
- Agent commands: `HELP` in `rustcanvas/src/agent.rs`.
- Widgets: `grep -n "pub fn" rustcanvas/src/ui.rs`.
- Action ids look like `Filter:Active`; each app lists them in its `action_id`.
