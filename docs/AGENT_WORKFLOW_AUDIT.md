# Agent workflow audit

An app (tabs, list and detail, a validated form, saved data, entrances) was built from `scion new`
using only what the CLI prints and ships: `--help`, `scion docs`, the skill and the MCP tools. This is
what went wrong, and what was done about it. "Open" items are not fixed here.

Evidence is from macOS, run headless: CLI output, unit tests and `scion verify`. Nothing here was
checked on an iOS or Android device or in a browser.

## Friction log

| Step | What happened | Status |
| --- | --- | --- |
| Discover | `scion check --help` ran a check instead of printing help | Fixed: every command answers `--help` |
| Discover | An unknown command printed 8 KB of help and no suggestion | Fixed: names the nearest command, non-zero exit |
| Discover | Unknown flags to `scion docs --llms` were ignored; 48 KB came back with exit code 0 | Fixed: rejected |
| Discover | Help left out `scion ui` and three docs topics, and miscounted the skills | Fixed |
| Discover | No way to ask "does this API exist?" short of compiling | Fixed: `scion api search`, `scion api show`, MCP `scion_api` |
| Discover | Nothing said which events or modules work on which platform | Fixed: `scion api platforms` |
| Create | `scion new` writes no skill files without `--with-skills`, and the docs index pointed at a file the app does not have | Pointer fixed: it names `scion skills install` |
| Create | A new app warned about an unused `design-tokens` dependency | Fixed: dependency removed |
| Create | A new app had no test, and no shipped document said how to write one | Fixed: `tests/app.rs`, docs topic `testing`, recipe 18 |
| Implement | The skill's `.entering(Preset::FadeInUp(16.0))` does not compile: the prelude's `Preset` is the theme (E0599) | Fixed: `scion::motion::Preset`, docs topic `motion` |
| Implement | `kv().get` was documented as `Option<T>`; it is `Result<Option<T>, StorageError>` | Fixed |
| Implement | The storage recipe derives `Serialize`, but a new app has no `serde` (E0433) | Documented in recipe 19 |
| Implement | `form_field` never showed its error: a second `.reactive(..)` silently replaced the one that set the text | Fixed: `.reactive(..)` calls add up |
| Test | Pointing `storage::kv()` at a scratch directory from inside a test needs `unsafe`, which `scion check` rejects | Documented: `SCION_APP_DATA_DIR=$(mktemp -d) cargo test`. No safe in-process way: open |
| Diagnose | Reading one signal inside another's `with` panicked with "RefCell already borrowed", naming no app code | Fixed: `with` no longer holds the borrow |
| Diagnose | A `VirtualList` row that indexes its data panics on an empty or short list, because spare rows are built too. The docs' own examples did this | Examples and API docs use `get`, and the skill's error table lists it. The behaviour is open |
| Diagnose | `UiNode::frame` was documented as relative to the parent; it is in screen coordinates | Fixed (doc) |
| Validate | `scion verify` had no short form, and printed no JSON when the app does not build | Fixed: `--summary`; failures print `{"passed": false, "error": ..}` |
| Validate | The first `scion verify` of an app that does not compile took 173 s to say so. `cargo check` first is quicker | Open |
| Validate | In a user's app, the live tools of `scion mcp` (`inspect_tree`, `tap_node`, ..) serve the reference app, not theirs | Open; the skill now says so |

`scion web build` and `scion ship --dry-run --platform android` both exited 0 on an
earlier version of the walkthrough app, before it had tabs. Neither result was installed or opened.

## Output size

Bytes of tool text an agent reads, before and after, for the same call.

| Call | Before | After |
| --- | ---: | ---: |
| MCP `tap_node` | 10,253 | 163 |
| MCP `type_text` | 10,264 | 228 |
| MCP `run_verify` | 9,765 | 1,293 |
| MCP `inspect_tree` | 9,289 | 4,691 |
| MCP `scion_imports` with a query | 3,168 | 206 |
| MCP `search` | 798 | 570 |
| Unknown command | 8,164 | 261 |

`"tree": true` on an event tool returns the whole tree again. `scion api` answers were 780 to 1,514
bytes.

Some outputs grew: MCP `tools/list` 8,249 to 9,060 (one more tool), `scion --help` 8,124 to 8,509,
`scion docs --llms` 48,246 to 48,599, and its `--index` 7,086 to 7,687.

## Platform gaps

`scion api platforms` reads these from the host sources and `docs/MOTION_PARITY.md` at build time. It
reports what the code handles, not what was seen on a device.

- **Events.** `Tap` and `TextChanged` are wired on all three hosts. `FocusChanged` and `Pan` are wired
  on none. `Submit` and `LongPress` are Android only, `Refresh` is iOS only, and `Scroll`, `Swipe` and
  `Navigation` are missing on web.
- **SDK modules.** All 20 have an iOS and an Android backend. None has a web backend.
- **iOS** ignores `SetImagePlaceholder` and `DismissOverlay`. **Web** ignores many more, including
  content size, lists, routes, sheets, overlays, focus, progress and platform views.
- **Motion.** Every motion row is wired on all three hosts. Which of them have been seen running, and
  on what, is in [MOTION_PARITY.md](MOTION_PARITY.md).

## Repeating it

`benchmarks/agentic/` has six tasks with automated acceptance checks. See its README. A comparison was
run on 2026-12-23; its results and their limits are in
[STABILITY_03_1_REPORT.md](STABILITY_03_1_REPORT.md).
