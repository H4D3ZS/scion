# Repository quality audit: duplication, dead code, cohesion, coupling, tests, documentation

- Commit `6bed49e`, branch `feat/scion-stability-04`. Source reading and `grep`/Python text analysis only: nothing was built, tested, formatted or run on a device.
- Other workstreams were working in the same checkout, and `HEAD` moved to `9f55f7d` before this file was finished. Between the two commits only documentation, `examples/scion-finance/src/screens/onboarding.rs` and `examples/scion-finance/tests/workflows.rs` changed. All counts are for `6bed49e`; the later commit adds to the Finance workflow tests.
- Short paths: `core/` = `crates/scion-core/src/`, `layout/` = `crates/scion-layout/src/`, `ui/` = `crates/scion-ui/src/`, `ios/` = `crates/scion-ios/src/`, `android/` = `crates/scion-android/src/`, `web/` = `crates/scion-web/src/`, `abi/` = `crates/scion-wasm-abi/src/`, `cli/` = `crates/scion-cli/src/`, `runner/` = `templates/android-runner/src/dev/scion/runner/`, `finance/` and `travel/` = `examples/scion-finance/` and `examples/scion-travel/`.

**Severity rule used here.** *Blocking*: a documented public API silently does nothing, or tells the reader something false that they will act on. *Should-fix*: copies that have already drifted, or tests that cannot catch the regression they appear to cover. *Cosmetic*: no behaviour depends on it. File length is never a finding; line counts are context.

## Summary

| # | Finding | Class | Severity |
|---|---|---|---|
| 2.1 | `.spring()`, `.interactive_press()`, `.shared_element()` and `.keyboard_docked()` write fields nothing reads; the docs and skills recommend them | DEFECTIVE | **blocking** |
| 1.1 | Motion bookkeeping exists three times; only the wasm guest uses the shared `MotionHost`, and the native copies have drifted | DEFECTIVE | should-fix |
| 1.2 | `FrameResolver`, `EventQueue`, `normalize_viewport` copied between `scion-ios` and `scion-android` | DEFECTIVE | should-fix |
| 1.3 | Three springs called `snappy` with three different physics; two functions called `rubber_band` | DEFECTIVE | should-fix |
| 1.7 | Two WCAG/44pt audit engines that disagree | DEFECTIVE | should-fix |
| 2.2 | `--backend` prints a codegen backend that is not the one used | DEFECTIVE | should-fix |
| 2.3 | `DomMounter` has no caller | DEFECTIVE | should-fix |
| 4.1 | `cli/ship.rs` is a hub with 11 two-way module dependencies | DEFECTIVE | should-fix |
| 5.2 | The iOS host tests drive a frame cycle that production does not run | DEFECTIVE | should-fix |
| 5.4 | The shared test harness is a hard link; git stores two files | DEFECTIVE | should-fix |
| 6.3 | `AGENTS.md`/`CLAUDE.md`: 9 of 14 concrete claims checked are false or outdated | DEFECTIVE | should-fix |
| 6.2 | 98.7% of public items in `crates/` have a doc comment, enforced by CI | COMPLIANT | – |

---

## 1. Duplication

**Method.** I extracted every Rust `fn` body from tracked `src/` files, stripped comments and whitespace, and grouped identical bodies longer than 60 characters. That finds exact copies only. Near-copies and cross-language copies were found by grepping for the maths (`TAU`, `exp`, `0.2126`, `>> 24`, `/ 2f`, `0xEDB8_8320`) and reading each hit.

| # | What | Copies | Forced? | Class | Severity |
|---|---|---|---|---|---|
| 1.1 | Motion bookkeeping | 3 (core, iOS, Android) | Avoidable | DEFECTIVE | should-fix |
| 1.2 | Host-side frame and event helpers | 2 of each | Avoidable | DEFECTIVE | should-fix |
| 1.3 | Spring presets, `rubber_band` | 3 and 2 | Avoidable | DEFECTIVE | should-fix |
| 1.4 | Hero spring and rubber band in Java | 1 Java mirror each | Forced by language; unguarded | PARTIALLY-IMPLEMENTED | should-fix |
| 1.5 | Colour, corner, shadow, gradient | see 1.5 | Mixed | PARTIALLY-IMPLEMENTED | cosmetic |
| 1.6 | Frame flush cycle | 7 sites | Avoidable | PARTIALLY-IMPLEMENTED | should-fix |
| 1.7 | Layout and accessibility audit rules | 2 engines | Avoidable | DEFECTIVE | should-fix |
| 1.8 | SHA-256, base64, small CLI helpers | 6, 5+4, several | Avoidable | DEFECTIVE | should-fix |
| 1.9 | Enum wire codes | 2 Rust + Java | Partly avoidable; guarded | COMPLIANT | cosmetic |
| 1.10 | Dates, money, initials in the example apps | 3 date types | Avoidable | DEFECTIVE | should-fix |
| 1.11 | App scaffolding and PNG encoder in the example apps | 2 of each | Avoidable | PARTIALLY-IMPLEMENTED | cosmetic |

### 1.1 Motion bookkeeping, three times (DEFECTIVE, should-fix)

`core/motion_host.rs:1-19` states that it owns "everything a host has to remember around the engine, all of which is identical on every platform". `docs/MOTION_PARITY.md:3-9` says "Scion has exactly one motion implementation". Outside tests, `MotionHost` is constructed only in `abi/guest.rs:41,67`. The native hosts keep their own versions:

| Concern | Shared | iOS | Android |
|---|---|---|---|
| Request drain | `core/motion_host.rs:314-358` | `ios/app.rs:412-462` | `android/jni_bridge.rs:420-480` |
| Exit, pan, scroll, transition registries | `core/motion_host.rs:36-46` | `ios/mounter.rs` fields `exit_registry`, `flips`, `pan_configs`, `scroll_bindings` | `android/pack.rs:1710-1748` |
| FLIP detection | `core/motion_host.rs:277-309` | `ios/common.rs:198-242`, `ios/mounter.rs:1863-1891` | `android/pack.rs:2030-2072` |
| `GestureBind` | `core/motion_host.rs:70` | – | redefined at `android/pack.rs:1694` |

They have already drifted:

| Behaviour | `MotionHost` | iOS | Android |
|---|---|---|---|
| Exit of a node that is already moving | `engine.exit` → `start_exits` starts from the on-screen value and velocity (`core/motion/owner.rs:276-299`) | `start_exit(.., track.from, 0.0, track.to, ..)` (`ios/app.rs:444-457`) | same as iOS (`android/jni_bridge.rs:455-471`) |
| Smallest move that animates | 0.01 pt (`core/motion_host.rs:278`) | 0.5 pt (`ios/common.rs:219-222`) | any difference (`android/pack.rs:2058`) |
| Taking a view back from a platform effect before a drag | `take_back` per sample (`core/motion_host.rs:408,415`) | absent (`ios/app.rs:468-491`) | absent (`android/jni_bridge.rs:536-558`) |

`start_exit` takes the starting value it is given and does not consult the live track (`core/motion.rs:1368-1378`). From the source, a node removed halfway through its entrance on iOS or Android starts its exit from the preset's own start value at zero velocity. A full rebuild on iOS goes through `ExitPool`, which does use `start_exits` (`core/exit.rs:201-203`), so this concerns ordinary removal. The test for this case, `leaving_mid_entrance_starts_from_what_is_on_screen` (`core/exit.rs:703`), drives a `MotionHost` "the way the web guest is one" (`core/exit.rs:485`), so it cannot catch the native path. **The visible jump on a device is UNVERIFIED.**

*Boundary:* the hosts should feed `MotionHost` their ops and samples and keep only view ownership. The real obstacle is coordinates: `MotionHost` sees absolute frames, and the native copies compare parent-relative ones.

### 1.2 Host helpers copied between iOS and Android (DEFECTIVE, should-fix)

| Item | iOS | Android | Difference |
|---|---|---|---|
| `FrameResolver`: all 5 methods identical | `ios/common.rs:111-192` | `android/pack.rs:1607-1688` | none |
| `EventQueue`, `PendingEvent` | `ios/common.rs:468-520` | `android/pack.rs:2126-2178` | `drain_all` returns `Vec` or an iterator |
| `normalize_viewport` | `ios/common.rs:76-106` | `android/pack.rs:2076-2106` | fallback constants only (375×812@2 or 412×915@2.625) |
| Hook bus | `ios/hook_bus.rs` | `android/hook_bus.rs` | event names; which events replay on cold launch |

None of this touches UIKit or JNI, and both crates already depend on `scion-core`. If `FrameResolver` diverged, the same tree would be placed differently on each platform while each crate's own tests stayed green.

### 1.3 One name, different physics (DEFECTIVE, should-fix)

| Preset | Stiffness / damping | Damping ratio | Response |
|---|---|---|---|
| `SpringSpec::snappy` (`core/mutation.rs:239`) | 180 / 20 | 0.745 | 0.47 s |
| `SpringConfig::snappy` (`core/motion.rs:208`) | 320 / 32 | 0.894 | 0.35 s |
| `Spring::snappy` (`layout/motion.rs:40`) | 504 / 36.8 | 0.82 | 0.28 s |

`gentle`, `bouncy` and `sheet` also differ between the last two types. All three appear in `scion-ui`: `ui/components.rs:202`, `ui/responsive.rs:688`, `ui/components.rs:2129`. Two types are also both called `MotionTransform`, one in radians with a uniform scale (`layout/motion.rs:156`) and one in degrees with separate scales (`core/motion.rs:528`).

Inside `layout/motion.rs`, `Spring::physical` clamps the damping ratio to `0.1..=1.0` (`:142`) and `spring_coefficients` clamps it to `0.05..=1.0` (`:587`).

`rubber_band` is two curves, each documented as shared by every platform or surface:

| Overshoot | `core/motion.rs:2202` (linear, 55%) | `layout/motion.rs:239` (asymptotic, limit 120) |
|---|---|---|
| 60 pt | 33.0 | 25.9 |
| 120 pt | 66.0 | 42.6 |

A panel dragged with `.on_pan_motion` therefore resists differently from a swipe row (`ios/mounter/motion.rs:739`), although both comments claim the native feel.

### 1.4 Java mirrors of Rust physics (PARTIALLY-IMPLEMENTED, should-fix)

The copies are forced: Java animates without calling Rust for each frame. The gap is the guard.

| Java | Mirrors | Guarded by a test? |
|---|---|---|
| `runner/ScionVelocity.java:17-19` | `VelocityTracker` (`layout/motion.rs:745-749`) | Yes, constants (`runner_contract_tests.rs:405`) |
| Opcodes in `runner/ScionViewMounter.java:98-138` | `android/pack.rs` `OP_*` | Yes (`android/pack.rs:2951`) |
| `HeroFlight.state` / `settle`, `ScionViewMounter.java:1639-1661` | `spring_state`, `spring_settle_time` (`layout/motion.rs:598,617`) | **No** |
| `rubberBand`, `ScionViewMounter.java:1802-1810` | `layout/motion.rs:239` | **No** |
| `springInterpolator`, `ScionViewMounter.java:1387` | Not a mirror: an `OvershootInterpolator` stands in for the spring | Documented as approximate (`core/mutation.rs:296-298`) |

If `spring_state` changed, an interrupted hero transition would jump on Android and not on iOS, which calls the Rust function (`ios/mounter/hero.rs:46`).

The web is the good example. Its velocity horizon, control sizes and magic numbers are generated from Rust (`web/shell.rs:456-489`), and a test rejects physics in the loader (`crates/scion-web/tests/web_tests.rs:1220-1240`). **COMPLIANT.**

### 1.5 Colour and surface conversion (PARTIALLY-IMPLEMENTED, cosmetic)

| Computation | Where | Forced or avoidable |
|---|---|---|
| Unpack `0xRRGGBBAA` | `ios/common.rs:30`, `ios/mounter/shader.rs:152`, `web/dom.rs:622`, `web/shell.rs:505`, `ui/theme.rs:317,370,474`, `core/motion.rs:496`, `runner/ScionViewMounter.java:730` | Rust copies avoidable (one `Rgba` accessor in core); Java and JS forced |
| sRGB to linear | `core/motion.rs:485`, `ui/tonal.rs:21`, `ui/theme.rs:466`; the inverse at `core/motion.rs:489`, `ui/tonal.rs:25` | Avoidable |
| Shadow, corner and gradient CSS | `web/dom.rs:37-70` and `web/surface.js:3-24` | Avoidable: the Rust copy is unused (2.3) |
| Gradient end points | `core/surface.rs:140-155` and `runner/ScionSurface.java:186-203` | Forced; same formula |
| Radius capped at half the short side | `ios/mounter.rs:712`; `runner/ScionSurface.java:170,214,246,322` | Forced between languages; three avoidable repeats in Java |
| Pixel snapping | `core/viewport.rs:292` and `layout/snap.rs:8` | Avoidable. Production uses the first; only `layout_tests.rs:339` calls the second |
| Text measurement fallback, `font_size * 1.25` | `android/measure.rs:57,85` | Avoidable; only the second has a 1 pt floor |

`theme.rs` uses the sRGB threshold 0.03928 and the other two use 0.04045. I checked all 256 channel values and none falls between them, so there is no difference today.

`rgba_to_android_argb` and its inverse (`android/pack.rs:353,360`) are called only by `android_pack_tests.rs:335-337`. Production uses Java's `rgbaToArgb`. The tested converter is not the one that runs.

Pixel snapping itself is **COMPLIANT**: every frame goes through `snap_frame` in `layout/engine.rs:495-546`.

### 1.6 The frame flush cycle (PARTIALLY-IMPLEMENTED, should-fix)

"Flush mutations, compute layout, append" is written out in `ios/app.rs:219-236`, `ios/common.rs:531-545`, `android/pack.rs:2372-2381`, `abi/guest.rs:272-275`, `web/bridge.rs:239-245`, `crates/scion-ota/src/parity.rs:263-269` and `cli/mcp.rs:382-384`.

The layout condition differs. iOS, Android and parity use `is_layout_dirty() || !ops.is_empty()` (`ios/app.rs:228`, `android/pack.rs:2377`, `parity.rs:265`). The guest and the web bridge use `is_layout_dirty()` alone (`guest.rs:273`, `bridge.rs:241`). Whether any op changes geometry without marking layout dirty is **UNVERIFIED**. If one does, it is stale only in guests, and the parity harness would miss it because it uses the native condition.

### 1.7 Two audit engines (DEFECTIVE, should-fix)

`scion verify` audits with `audit_runtime_tree` (`cli/verify.rs:942-1260`). The example apps audit with `Harness::audit` (`examples/scion-gallery/tests/common/mod.rs:229-318`). Both check overflow, 44 pt targets, names and contrast, by different rules:

| Rule | `scion verify` | Test harness |
|---|---|---|
| Tappable `Text` under 44 pt | reported (`:1041`) | **exempt** (`n.kind != WidgetKind::Text`) |
| Native switch under 44 pt | exempt | no exemption |
| Content of a horizontal scroller | no exemption (`:1017`) | exempt |
| Contrast tolerance | 0.05 (`:1130`) | none |
| Rich text spans | node colour only (`:1121`) | each span |
| Translucent fills | skipped to the next opaque ancestor (`:1265`) | composited |
| Gradients | sampled (`:1271`) | **ignored** |

A screen can pass one gate and fail the other. The Travel Lab's text over media depends on gradients, which its own gate does not see. *Boundary:* one auditor in a library crate, called by both.

### 1.8 Hashing, encoding and CLI helpers (DEFECTIVE, should-fix)

- **SHA-256, 6 versions.** `cli/plugin.rs:65-150` is hand-written FIPS 180-4. The same crate depends on `sha2` (`crates/scion-cli/Cargo.toml:37`) and wraps it at `cli/go.rs:52` and `cli/storage/duplicates.rs:91`. Further wrappers: `crates/scion-ota/src/crypto.rs:266`, `crates/scion-ai/src/model_manager.rs:43`, `apps/scion-go/src/preview_host.rs:44`. The hand-written one verifies pinned vendor archives (`cli/supply_chain.rs:16,75`). An error in it would weaken the supply-chain gate and nothing else. I found no error in it; the point is that it should not exist.
- **Base64, 5 encoders and 4 decoders.** Encoders: `core/devtools/ws.rs:58`, `android/pack.rs:1554`, `cli/ship.rs:2663` (URL-safe), and two in one crate, `crates/scion-plugin/src/rest.rs:422` and `client.rs:249`. Decoders: `android/pack.rs:1578`, `cli/ship.rs:2703`, `scion-plugin/src/client.rs:267`, `crates/scion-agent-protocol/src/lib.rs:1027`.
- **Within `scion-cli`:** `flag_value` ×4 (`main.rs:275`, `ai.rs:240`, `go.rs:329`, `identity.rs:160`); package name from `Cargo.toml` ×3 (`doctor.rs:298`, `project_docs.rs:183`, `ship.rs:688`); PascalCase ×2 (`plugin.rs:1183`, `ship.rs:672`); `xml_escape` ×2, **drifted**: `ship.rs:2654` escapes apostrophes and `plugin.rs:908` does not.
- **Within `scion-agent-protocol`:** `append_delta`, `schedule_reconnect`, `handle_socket_message`, `mark_approval_resolved`, `str_field` and `disconnect` are identical in `t3.rs` and `paseo.rs` (for example `t3.rs:110` and `paseo.rs:255`). A thread-state type should own them.
- **Reference app:** `build_hello_lippie` is 159 identical lines in `cli/reference_app.rs:52` and `examples/hello-lippie/src/lib.rs:59`. The reason is stated at `reference_app.rs:1-4`, but the repository already shares such files by symlink (`crates/scion-cli/bundled/kit/*.rs`). If they diverge, `scion verify` measures an app that is not the published example.

### 1.9 Enum wire codes (COMPLIANT, cosmetic)

`android/pack.rs:189-560` and `abi/codec.rs:370-690` each hold the same tables; seven encode functions are body-for-body identical. They serve different wires, so they are allowed to differ. The `match` is exhaustive, so a new variant fails to compile in both, and Java's side is checked by `runner_contract_tests.rs:38,797`. The pattern to follow already exists in core (`Corners::bits`, `core/surface.rs:97`).

### 1.10 Format logic in the example apps (DEFECTIVE, should-fix)

There are **three calendar date types**, and the framework's own is one of them:

| | Framework | Finance | Travel |
|---|---|---|---|
| Type | `CalendarDate`, `ui/controls.rs:475-582` | `Day`, `finance/src/data.rs:221-345` | `Day`, `travel/src/data.rs:12-90` |
| Day number | Hinnant's algorithm (`:495`) | year-by-year loop (`:281`) | Hinnant's algorithm (`:42`) |
| Month 13 | clamped on construction | "December" (`:309-323`) | "" (`format.rs:24`) |

Both apps convert to `CalendarDate` by hand to use the pickers (`travel/src/screens/journeys.rs:15`, `finance/src/screens/goals.rs:206`, `finance/src/screens/transactions.rs:412`).

| Helper | Finance `src/format.rs` | Travel `src/format.rs` | Drift |
|---|---|---|---|
| Thousands grouping | `:30-37` | `:98-104` | also public in the framework: `ui/blocks/mod.rs:159` |
| `symbol` | `:12` | `:111` | Travel lacks CNY and INR, so it prints `INR95` |
| `compact_money` | `:49` | `:122` | Travel has no millions branch: 1,000,000 is `$1000k` |
| Relative day | `relative_day` `:82` | `countdown` `:67` | absolute date after 13 days, or weeks after 45 |
| `initials`, `percent` | `:111`, `:95` | `:169`, `:157` | identical |
| `short_date`, `long_date` | `:63`, `:69` | `:43`, `:49` | same output |

Pluralisation is a local `if` in each place (`travel/src/format.rs:152`, `ui/blocks/social.rs:889`). Amounts genuinely differ (signed cents or whole units), so `money` should not simply be merged. Dates, grouping, `symbol`, `initials` and `percent` should be shared: these are the two reference apps, so their copies are what readers will copy.

### 1.11 App scaffolding (PARTIALLY-IMPLEMENTED, cosmetic)

- `pushed` and `root` are identical (`finance/src/screens/mod.rs:76-90`, `travel/src/screens/mod.rs:73-87`). `section_heading` differs by one weight and letter spacing.
- The persisted-store pattern (`kv`, `save`, `snapshot`, `with`, `update`, `revision`, `reset`) is the same code around a different type (`finance/src/store.rs:97-150`, `travel/src/store.rs:98-150`). Two apps needing it suggests a missing framework utility.
- The uncompressed PNG encoder is copied from `examples/scion-gallery/src/lib.rs:402-442` to `travel/src/media.rs:158-199`.

---

## 2. Dead code

**Method.** For every `pub`, `pub(crate)` and private `fn`/`struct`/`enum`/`trait`/`const`/`static`/`type` in all 19 crates, I counted the identifier across every tracked `.rs`, `.java` and `.js` file, excluding comments, `use` statements, `pub use` re-exports and test code. One remaining hit is the definition. Separately, I counted reads and writes of every `UiNode` field.

**Limits.** Matching is by name, so a dead item that shares a name with a live one is missed: the counts are lower bounds. Trait methods, `extern` exports and Objective-C methods look unused and were excluded by hand. Rustc covers unused *private* items: CI denies warnings (`.github/workflows/ci.yml:16,38`), which matches my finding none in `scion-core` or `scion-ui`.

| Crate | Public items | No production use by name | Reading |
|---|---|---|---|
| `scion-core` | 1,173 | 74 (6.3%) | mostly expected |
| `scion-ui` | 760 | 42 (5.5%) | mostly expected |
| `scion-android` | 240 | 56, mostly JNI exports | 8 real candidates |
| `scion-cli` | 807 | 14 | it is an application, so these are dead or test-only |

| # | Finding | Class | Severity |
|---|---|---|---|
| 2.1 | Builder methods with no effect | DEFECTIVE | **blocking** |
| 2.2 | `--backend` selects nothing | DEFECTIVE | should-fix |
| 2.3 | `DomMounter` unreachable | DEFECTIVE | should-fix |
| 2.4 | Internal functions used only by tests | DEFECTIVE | should-fix |
| 2.5 | Smaller leftovers | DEFECTIVE | cosmetic |
| 2.6 | Public API unused internally | COMPLIANT | – |
| 2.7 | `#[allow(dead_code)]`, `#[allow(unused)]` | COMPLIANT | cosmetic |

### 2.1 Builder methods that do nothing (DEFECTIVE, blocking)

| Method | Writes | Reads anywhere |
|---|---|---|
| `.spring(SpringSpec)` (`core/runtime.rs:4015`) | `UiNode.spring` (`core/node.rs:681`) | **none** |
| `.shared_element(tag)` (`core/runtime.rs:4023`) | `UiNode.shared_element` (`core/node.rs:671`) | **none** |
| `.keyboard_docked()` (`core/runtime.rs:4031`) | `UiNode.keyboard_docked` (`core/node.rs:673`) | **none** |

The derived `Debug` and `PartialEq` on `UiNode` are the only other code that touches them.

`.interactive_press()` and `.press_spring()` only call `.spring()` (`ui/motion.rs:134-140`), so they do nothing either. Their documentation says "the platform press animator honors the node's spring" (`ui/motion.rs:121`). The iOS press animator uses fixed values, 0.34 s and 0.62 damping (`ios/mounter.rs:201-230`), and the Android one a fixed 0.97 scale (`runner/ScionViewMounter.java:1882`). Views still react to a press; the modifier is not why. It is called 46 times, 38 of them in `examples/` and `apps/`.

These are recommended to users and agents:

- `skills/scion-ui-craft/SKILL.md:46-48` says to add `.keyboard_docked()` so the bar tracks the keyboard "instead of being covered". The chat dock relies on it (`ui/blocks/chat.rs:286`).
- `skills/scion-ui-craft/SKILL.md:63-64` recommends `.shared_element("tag")` and "let the framework interpolate". The working mechanism is `ui/hero.rs`.
- `skills/scion/references/motion.md:43` recommends `.interactive_press()`. `cli/docs.rs:422,431,694-695` puts the others into the generated reference.

*Consequence:* the code compiles, passes every check and has no effect. An agent following the skill ships an input bar with no keyboard handling from that call. Whether the bar is actually covered depends on the screen's own `avoid_keyboard` setting and is **UNVERIFIED**. The helpers `shared_element_delta` and `keyboard_docked_offset` (`core/perf.rs:155,177`) are called only by `engine_tests.rs:81,92`. Those tests pass, which makes the features look covered.

### 2.2 `--backend` selects nothing (DEFECTIVE, should-fix)

`main.rs:845-847` prints `codegen backend -> <label>` from `cli/backend.rs`. The value goes no further: `DevOptions` has no backend field (`cli/dev.rs:38-50`), and `run_dev` decides for itself with `has_cranelift_backend()` (`dev.rs:91`). `scion check` prints it the same way (`main.rs:511`). `scion dev --once --backend llvm` can therefore print LLVM and build with Cranelift, and `flint` is never invoked. The interactive `scion dev` returns before the flag is read (`main.rs:837-839`). `cli/docs.rs:739` documents the flag as working.

### 2.3 `DomMounter` (DEFECTIVE, should-fix)

`web/dom.rs:73`, a 628-line file, is a Rust DOM mounter compiled only for wasm32 (`web/lib.rs:12-13`). A search of `crates/`, `apps/`, `examples/`, `benchmarks/` and `website/` finds no constructor call. The browser path is the generated JavaScript loader (`web/shell.rs:472`, called from `cli/web.rs:81`). It has no tests, and every new `MutationOp` must still be handled in it. It is public, so an outside caller is possible, but the crate documents the loader as the product.

### 2.4 Internal functions used only by tests (DEFECTIVE, should-fix)

| Item | Callers | Why it matters |
|---|---|---|
| `flush_frame_cycle`, `ios/common.rs:531` | `ios_common_tests.rs:174,203` | see 5.2 |
| `symlink_escapes_target`, `cli/supply_chain.rs:173` | `pentest_tests.rs:30`, unit tests | Its documentation says such entries "must be rejected". The two extraction paths check names only and then run `unzip` (`cli/release.rs:1154-1162`, `cli/xcode.rs:198-203`). Archives are pinned by SHA-256, which limits exposure. Exploitability is UNVERIFIED |
| `generate_ephemeral_xcodeproj`, `cli/ship.rs:1239` | `ship_tests.rs:198` | Writes a project with no targets. The real one is in `cli/xcode.rs` |
| `build_altool_upload_args`, `ship.rs:1330` | `ship_tests.rs:210` | Production calls the private `altool_args` (`ship.rs:2132`) |
| `verify_cached_plugin_artifact`, `plugin.rs:215` | `ship_tests.rs:441` | Replaced by `verify_artifact` in `supply_chain.rs` |
| `rgba_to_android_argb`, `android/pack.rs:353` | `android_pack_tests.rs:335` | see 1.5 |

`decode_frame` (`android/wire.rs:192`) and `unpack_batch` (`android/pack.rs:1065`, 488 lines) are also test-only, legitimately: they are the reference decoders for the encoder tests.

### 2.5 Smaller leftovers (DEFECTIVE, cosmetic)

- `idToPair` in the generated web loader is defined and never called (`web/shell.rs:1065`). It ships in every bundle.
- `replay_cold_launch` (`ios/hook_bus.rs:81`) has no caller, although the module documentation says the app delegate uses it (`:8-9`). `register` already replays.
- No reference at all: `SCION_REPO_URL` (`cli/scaffold.rs:18`), `verify_elf_file_16kb_alignment` (`cli/ship.rs:159`), and `EXPORT_MOTION_FRAME`, `_INPUT`, `_BINDS`, `EXPORT_SET_REDUCE_MOTION` (`abi/lib.rs:79-87`; the loader uses string literals).
- Never called in the Travel Lab: `next_journey` (`store.rs:479`), `kinds_saved` and `days_planned` (`screens/system.rs:428,437`), `traveller_badge` and `loading_cards` (`ui.rs:355,361`). `compact_money` and `distance` are called only by their tests. In the Finance Lab: `category_hint` (`screens/dashboard.rs:513`), `unavailable` (`screens/profile.rs:134`), `merchant_badge` (`ui.rs:314`).
- `runner/ScionViewMounter.java` imports four classes twice (`HapticFeedbackConstants`, `MotionEvent`, `EditorInfo`, `ProgressBar`).

### 2.6 Public API unused internally (COMPLIANT)

Expected for a framework: `set_font_size`, `set_max_width` and other `NodePatch` setters (`core/node.rs:1114-1252`), `sheet_out`, `push_in`, `pop_out` (`ui/motion_recipes.rs:193-220`), `time_picker` (`ui/controls.rs:748`), `virtual_list_variable` (`ui/virtualize.rs:363`), router result helpers (`crates/scion-router/src/lib.rs:1057-1105`). Nothing shows they are broken, and nothing in the repository exercises about half of them.

The older capability traits in `crates/scion-platform/src/lib.rs` (`Clipboard:155`, `Haptics:166`) have no implementation, and say so ("Interface only: Scion ships no implementation"). They sit beside working `sdk::*` modules with the same names, and `HapticStyle` is defined both there (`:33`) and in core (`core/mutation.rs:205`). Deprecating them would remove a wrong turn.

### 2.7 Allow attributes (COMPLIANT, cosmetic)

Outside test code there are few, and most give a reason:

| Where | Assessment |
|---|---|
| `ios/frame_probe.rs:16,20,133,142` | Used only on iOS; correct |
| `ios/app.rs:120`, `core/runtime.rs:679`, `ui/theme.rs:436`, `android/jni_bridge.rs:2126` | `unused_variables` / `unused_mut` under a feature; correct |
| `crates/scion-cli/build.rs:6` | Module shared with the build script; correct |
| `crates/scion-codesign/src/code_requirement.rs:49,53` | Constants kept as format documentation |
| `crates/scion-codesign/src/plist_der.rs:409,468` | A test with `#[test]` commented out: dead, from upstream |

I found no `#[cfg(test)]`-only helper outside a test module. `reset` in the two `hook_bus.rs` files is documented as "Test-only" but is public.

---

## 3. Module cohesion

**Method.** I listed the top-level items and `impl` ranges of the largest modules and grouped them by concern. A module is a finding only where concerns that change for different reasons share one file, with the lines given.

| Module (lines) | Class | Severity |
|---|---|---|
| `cli/ship.rs` (3,067) | DEFECTIVE | should-fix |
| `cli/plugin.rs` (2,000) | DEFECTIVE | should-fix |
| `runner/ScionHost.java` (2,061) | DEFECTIVE | should-fix |
| `runner/ScionViewMounter.java` (4,401) | PARTIALLY-IMPLEMENTED | should-fix |
| `core/runtime.rs` (4,144) | PARTIALLY-IMPLEMENTED | should-fix |
| `android/pack.rs` (2,966) | PARTIALLY-IMPLEMENTED | should-fix |
| `layout/motion.rs` (1,058) | PARTIALLY-IMPLEMENTED | should-fix |
| `cli/verify.rs` (1,967) | PARTIALLY-IMPLEMENTED | cosmetic |
| `ui/components.rs` (3,547) | PARTIALLY-IMPLEMENTED | cosmetic |
| `ios/mounter.rs` (2,849), `core/motion.rs` (3,959) | COMPLIANT | – |

**`cli/ship.rs`** holds six concerns: store checks (`:49-210`, `:964-1029`), preflight (`:748-940`), manifest and plist text (`:1029-1230`), iOS signing and upload (`:1288-1345`, `:1455-1600`, `:1665-1920`), Android signing and keystores (`:2232-2650`), and general utilities (`format_bytes:656`, `to_pascal_case:672`, `TempDirGuard:608`, `xml_escape:2654`, base64 `:2663-2725`). *Boundary:* move the utilities and the option types (`ShipPlatform`, `ShipOptions`) out first. They cause most of the coupling in 4.1.

**`cli/plugin.rs`** holds SHA-256 (`:65-182`), a TOML subset parser (`:411-550`), plist and manifest merging (`:339-405`, `:790-905`), registry discovery (`:556-770`), CLI commands (`:928-1118`), and Swift and Kotlin generators (`:1194-1372`). *Boundary:* parser, merger, generator and commands. Hashing leaves the module.

**`runner/ScionHost.java`** interleaves the activity lifecycle, vsync pump, display policy and insets (`:154-895`) with about a dozen device services after the marker at `:896`: notifications, vibration, clipboard, battery, network, share, biometrics, location, documents, recording, photos. iOS keeps the same services in one file each (`ios/sdk/*.rs`). *Boundary:* one class per service at `:896`. The Rust side has the same shape: `android/sdk/mod.rs` puts 17 providers in one file.

**`runner/ScionViewMounter.java`** mixes op dispatch (`:793-1225`) with a disk- and memory-cached image pipeline (`:3682-3970`), web view policy (`:3377-3570`), accessibility (`:3970-4236`), and effect drawing and physics (`:1387-1830`, `:2270-2625`). `ScionText`, `ScionSurface` and `ScionControls` show the extraction pattern already works. The image pipeline is the cleanest next cut: only `setImage` and `imageFrameChanged` touch the mounter.

**`core/runtime.rs`** has 13 concerns in one `impl Runtime` (`:167-2411`): stores, persistence, focus, images, fonts, tasks, hot reload, signals, clock, tree, dispatch, accessibility semantics (`:1540-1702`), and diff emission (`:1770-2384`). `UiContext` (`:2544-3185`) and `NodeBuilder` (`:3186-4144`) follow. *Boundary:* diff emission and accessibility are self-contained, and `runtime/keyed.rs` shows the split. `NodeBuilder` can move without touching `Runtime`.

**`android/pack.rs`** holds the codec (`:189-1590`), `FrameResolver` (`:1607`), the packer with motion registries (`:1710-2072`), web view policies (`:1752`), haptics (`:2110`) and the event queue (`:2135`). *Boundary:* the codec alone. The rest moves to core under 1.1 and 1.2.

**`layout/motion.rs`** is not about layout: springs, gesture curves (`:239-335`), shader presets (`:338`), a thread-local command queue (`:640-745`) and velocity tracking (`:759`). Its header gives the reason, that every mounter already depends on `scion-layout` (`:12-13`). That reason also holds for `scion-core`, where the other motion vocabulary lives.

**`cli/verify.rs`** carries the parity conformance suites (`:1333-1740`) and the generated project harness (`:1744-1918`) beside the auditor. The auditor should move out (1.7).

**`ui/components.rs`** is marked by its own section comments (`:1195`, `:2073`, `:2902`). `ProductCard` (`:2998-3265`) is a commerce block and belongs in `ui/blocks/commerce.rs`. The rest are peers of one kind.

**`ios/mounter.rs`** and **`core/motion.rs`** are large but coherent. The first already delegates to 11 submodules (`ios/mounter.rs:7-17`), and the second is one engine with `motion/owner.rs` and `motion/play.rs` split out.

---

## 4. Coupling

**Method.** I resolved every `crate::<module>` path in non-test source to its top-level module and counted distinct importers (fan-in) and imports (fan-out). Two-way pairs were extracted, and those cited below were read. `super::` paths are not counted, so these are lower bounds.

| # | Finding | Class | Severity |
|---|---|---|---|
| 4.1 | `scion-cli`: 38 two-way pairs, 11 through `ship` | DEFECTIVE | should-fix |
| 4.2 | `scion-ui`: components import from blocks | DEFECTIVE | should-fix |
| 4.3 | Magic tag strings defined twice | PARTIALLY-IMPLEMENTED | should-fix |
| 4.4 | `scion-core`: 6 two-way pairs | PARTIALLY-IMPLEMENTED | cosmetic |
| 4.5 | `scion-ios`: `app` is a hub | PARTIALLY-IMPLEMENTED | cosmetic |
| 4.6 | Crate graph | COMPLIANT | – |

| Crate | Highest fan-in | Assessment |
|---|---|---|
| `scion-ui` (30 modules) | `theme` 21, `motion` 12, `typography` 9 | `theme` is a design token module; imported by most things for the right reason |
| `scion-core` (38) | `id` 18, `node` 10, `mutation` 9 | vocabulary types; healthy |
| `scion-cli` (73) | `paths` 26, `plugin` 19, `ship` 19 | `paths` is fine; `ship` and `plugin` are hubs by accident |
| `scion-ios` (21) | `app` 7, `common` 5 | see 4.5 |

### 4.1 `ship` is the god-module of the CLI (DEFECTIVE, should-fix)

`ship` is imported by 19 modules and imports 24. Eleven dependencies run both ways:

| `ship` imports | Back-import |
|---|---|
| `android_package` `ship.rs:15` | `android_package.rs:18` |
| `app_icon` `:16` | `app_icon.rs:12` |
| `app_identity` `:17` | `app_identity.rs:18` |
| `doctor` `:27` | `doctor.rs:13` |
| `release` `:28` | `release.rs:26` |
| `signing` `:29` | `signing.rs:15` |
| `store_audit` `:34` | `store_audit.rs:13` |
| `xcode` `:39` | `xcode.rs:23` |
| `links` `:1033` | `links.rs:10` |
| `hot_dev` `:2037` | `hot_dev.rs:28` |
| `ios_deploy` `:2754` | `ios_deploy.rs:26` |

Many importers want something that is not about shipping: `format_bytes` in `storage.rs:28`, `cache.rs:26` and `storage/{guard,reclaim,duplicates}.rs`; `xml_escape` in `links.rs:10`; `ShipPlatform` in `bench.rs:32` and `hot_dev.rs:28`. Moving utilities and option types out removes at least the `links`, `hot_dev`, `app_identity` and `app_icon` cycles.

Other cycles include `release` ↔ `xcode` (`release.rs:39`, `xcode.rs:22`), `release` ↔ `gradle` (`release.rs:39`, `gradle.rs:10`), `build_lock` ↔ `storage` (`build_lock.rs:212`, `storage.rs:25`) and `diagnose` ↔ `knowledge` (`diagnose.rs:26`, `knowledge.rs:28`). *Consequence:* the ship path cannot be split into a crate, and a change to it can reach storage and diagnostics.

### 4.2 Components depend on blocks (DEFECTIVE, should-fix)

Blocks are compositions of components (`ui/blocks/mod.rs:1-2`), but the base layer imports back: `ui/components.rs:21` uses `blocks::commerce::PAGED_TAG` for its carousel, and `ui/motion.rs:271,361` uses `blocks::compact_count` and `blocks::ink_on`. The forward imports are at `ui/blocks/commerce.rs:14,20`. All three items are general and should move down.

### 4.3 Tags as untyped wire (PARTIALLY-IMPLEMENTED, should-fix)

Six tag strings are agreed between `scion-ui` and `scion-ios` by spelling alone:

| Tag | `scion-ui` | `scion-ios` (`ios/mounter.rs`) |
|---|---|---|
| `scion:glass` | `ui/chrome.rs:13` | `:659` |
| `scion:sheet` | `ui/chrome.rs:48` | `:683` |
| `scion:paged` | `ui/blocks/commerce.rs:24` | `:687`; Java `ScionViewMounter.java:3202,4015` |
| `scion:scroll-reset` | `ui/adaptive.rs:25` | `:692` |
| `scion:live-scroll` | `ui/virtualize.rs:34` | `:696` |
| `scion:clip` | `ui/kit/accordion.rs:15` | `:700` |

I found no test comparing them. A typo compiles and silently loses the behaviour. `scion-layout` already holds such constants (`layout/style.rs:332-350`), and both crates depend on it.

### 4.4 and 4.5

In `scion-core`: `mutation` ↔ `node` (`mutation.rs:6`, `node.rs:10`), `embed` ↔ `node` (`embed.rs:5`, `node.rs:6`), `motion` ↔ `exit` (`motion.rs:1513`, `exit.rs:24`), `motion_host` ↔ `motion_wire` (`motion_wire.rs:425`), `devtools` ↔ `runtime` (`runtime.rs:1337`, `devtools/inspect.rs:6`), `devtools` ↔ `hot` (`hot/protocol.rs:330`). The first two exist because `ScrollAxis` and `Frame` are defined in `node`; moving them to a small types module breaks both.

In `scion-ios`: `app` ↔ `mounter` (`app.rs:28`, `mounter.rs:55`), `observers` (`app.rs:29`, `observers.rs:20`), `brownfield` (`app.rs:269`, `brownfield.rs:24`) and `sdk` (`app.rs:1412`, `sdk/system_ui.rs:22`). It is the owner of the thread-local host state, which explains the shape.

### 4.6 Crate graph (COMPLIANT)

Crate dependencies are acyclic for normal builds, and `ARCHITECTURE.md` generates the graph from metadata. One development-only cycle exists, `scion-android` tests on `scion-ui`, and it is explained at `crates/scion-android/Cargo.toml:62-63`.

---

## 5. Test organisation

**Method.** Lines matching `^\s*#\[(tokio::|wasm_bindgen_)?test`, so string literals and commented tests are not counted. "Tree" is decided per file: *layout* if it builds a `LayoutEngine` or `Harness`, *arena* if it builds only a `Runtime`, *none* otherwise. A file with one mounted test counts all its tests as mounted. Nothing was run, so this says what exists, not what passes.

**Total: 1,691** (1,542 in `crates/`, 144 in `examples/`, 5 in `apps/`), plus 2 inside `scion new` templates. Four are `#[ignore]`d, each with a reason.

| Crate | Unit | Integration | Total | None | Arena | Layout |
|---|---|---|---|---|---|---|
| `scion` | 0 | 8 | 8 | 1 | 6 | 1 |
| `scion-core` | 216 | 114 | 330 | 192 | 138 | 0 |
| `scion-layout` | 26 | 40 | 66 | 26 | 0 | 40 |
| `scion-ui` | 93 | 23 | 116 | 40 | 47 | 29 |
| `scion-router` | 1 | 8 | 9 | 0 | 9 | 0 |
| `scion-ios` | 11 | 17 | 28 | 11 | 2 | 15 |
| `scion-android` | 33 | 61 | 94 | 42 | 45 | 7 |
| `scion-web` | 0 | 18 | 18 | 0 | 18 | 0 |
| `scion-wasm-abi` | 15 | 8 | 23 | 15 | 8 | 0 |
| `scion-ota` | 7 | 66 | 73 | 45 | 22 | 6 |
| `scion-net` | 8 | 10 | 18 | 12 | 6 | 0 |
| `scion-platform` | 37 | 5 | 42 | 38 | 4 | 0 |
| `scion-plugin` | 19 | 11 | 30 | 30 | 0 | 0 |
| `scion-ai` | 0 | 9 | 9 | 1 | 8 | 0 |
| `scion-codesign` | 80 | 13 | 93 | 93 | 0 | 0 |
| `scion-ios-deploy` | 21 | 0 | 21 | 21 | 0 | 0 |
| `scion-agent-protocol` | 0 | 4 | 4 | 4 | 0 | 0 |
| `scion-agent-cockpit` | 1 | 0 | 1 | 0 | 0 | 1 |
| `scion-cli` | 321 | 238 | 559 | ~502 | ~26 | ~31 |
| `examples/scion-finance` | 20 | 19 | 39 | ~9 | ~11 | 19 |
| `examples/scion-travel` | 25 | 32 | 57 | 25 | 0 | 32 |
| `examples/scion-gallery` | 0 | 24 | 24 | 0 | 0 | 24 |
| `examples/motion-acceptance` | 17 | 0 | 17 | 17 | 0 | 0 |
| `examples/native-input` | 5 | 0 | 5 | 5 | 0 | 0 |
| `examples/hello-lippie`, `scion-commerce-wasm` | 1 + 1 | 0 | 2 | 0 | 0 | 2 |
| `apps/scion-go`, `apps/scion-remote` | 4 + 1 | 0 | 5 | 3 | 0 | 2 |

`motion-acceptance` and `native-input` compile their tests only with `--features acceptance` (`lib.rs:21` and `lib.rs:14`), which CI passes (`ci.yml:42,44`).

### 5.1 Integration targets

| Target | Layer exercised | Tests |
|---|---|---|
| `scion-core/tests`: `core` 19, `hardening` 20, `keyed` 13, `control` 12, `engine` 9, `runtime_completeness` 9, `reconcile` 8, `store` 6, `hot_state` 6, `hooks` 3, `devtools_server` 2, `devtools_hot` 2, `frame_timer` 2, `platform_view` 2, `patch_image` 1 | arena, signals, ops; sockets for DevTools | 114 |
| `scion-layout/tests`: `hardening` 21, `layout` 16, `parity_conformance` 3 | taffy with a mock measurer | 40 |
| `scion-ui/tests`: `design_system` 10, `p2_components` 7, `motion_stress` 5, `virtual_perf` 1 | components, motion, frame time | 23 |
| `scion-android/tests`: `runner_contract` 45, `android_pack` 6, `motion_alloc` 5, `pentest` 2, `frame_audit` 1, `net_jvm` 1, `wire_jvm` 1 | Java source text, codec, desktop JVM | 61 |
| `scion-ios/tests`: `ios_common` 15, `net_sim` 2 | host helpers; Simulator only | 17 |
| `scion-web/tests/web_tests.rs` | generated loader, run in Node | 18 |
| `scion-wasm-abi/tests/abi_tests.rs` | guest codec | 8 |
| `scion-ota/tests`: `attack` 32, `pentest` 13, `ota` 7, `hot_reload` 6, `net` 3, `ed25519_vectors` 3, `parity` 2 | signatures, sandbox, hot reload | 66 |
| `scion-net/tests`: `mock_server` 5, `reconnect` 4, `bridge` 1 | local servers | 10 |
| `scion-router`, `scion-platform` (`platform` 4, `storage` 1), `scion-ai` (`ai` 8, `pentest` 1), `scion-agent-protocol` | logic | 8, 5, 9, 4 |
| `scion-plugin/tests`: `catalog` 7, `generator` 4 | generates and compiles plugins | 11 |
| `scion-codesign/tests/signing` | whole bundles against Apple's tool | 13 |
| `scion/tests`: `prelude_surface` 3, `sdk_recipe` 3, `ai_imports` 1, `new_developer_smoke` 1 | public surface | 8 |
| `scion-cli/tests`, 18 files | commands, locks, storage, audits | 238 |
| `finance/tests`: `screens` 9, `workflows` 6, `shell` 3, `composed_form` 1 | app screens | 19 |
| `travel/tests`: `workflows` 17, `screens` 9, `shell` 6 | app screens | 32 |
| `scion-gallery/tests`: `multi_viewport` 18, `templates` 4, `virtual_list` 2 | **the framework** | 24 |

| # | Finding | Class | Severity |
|---|---|---|---|
| 5.2 | iOS host tests use a different frame cycle | DEFECTIVE | should-fix |
| 5.3 | Layers without tests | PARTIALLY-IMPLEMENTED | should-fix |
| 5.4 | Hard-linked harness | DEFECTIVE | should-fix |
| 5.5 | Framework tests in an example app | PARTIALLY-IMPLEMENTED | should-fix |
| 5.6 | Java behaviour checked by text search | PARTIALLY-IMPLEMENTED | should-fix |
| 5.7 | Guards against tests that do not run | COMPLIANT | – |

### 5.2 iOS tests exercise a copy (DEFECTIVE, should-fix)

`event_queue_and_frame_cycle_drive_reactive_tap_and_text_input` (`ios_common_tests.rs:138`) calls `flush_frame_cycle`, described as "one complete deterministic iOS frame pass" (`ios/common.rs:525`). The app's own flush is separate code (`ios/app.rs:208-262`) and also handles rebuild requests, drains the async inbox, uses the glyph cache and font scale, reconciles motion and drains motion requests. A regression in any of these leaves the test green. Android does this properly: `flush_frame_batch` in its tests and the JNI bridge share `flush_frame_batch_with_motion` (`android/pack.rs:2347-2359`, `android/jni_bridge.rs:868`).

### 5.3 Layers with no tests (PARTIALLY-IMPLEMENTED, should-fix)

| Layer | State |
|---|---|
| iOS mounter, `app`, `sdk/*`, `images`, `embed`, `text_layout` | No unit tests except in `mounter/{shader,hero}.rs`. CI lints the iOS targets and runs no test on them (`ci.yml:60-94`) |
| `ios/tests/net_sim_tests.rs` | `#![cfg(target_os = "ios")]`; no workflow, script or doc names it, so it does not run automatically |
| Android JNI bridge (2,296 lines) | Linted only |
| `web/dom.rs` | None (2.3) |
| `scion-agent-cockpit` (1,326 lines) | 1 test |

The native mounters are exercised by `motion-acceptance` and `native-input` on simulators and emulators (`docs/MOTION_PARITY.md:47-48`), but those runs are manual. `docs/TESTING.md:5-11` says plainly what each kind of test does not prove, which is good practice.

### 5.4 The shared harness (DEFECTIVE, should-fix)

Confirmed, with a correction: two apps are hard-linked and the third uses a symlink.

| Path | Kind | Evidence |
|---|---|---|
| `examples/scion-gallery/tests/common/mod.rs` | hard link | inode 88784584, 2 links |
| `examples/scion-travel/tests/common/mod.rs` | hard link | **same inode** |
| `examples/scion-finance/tests/common` | git symlink (mode 120000) to `../../scion-gallery/tests/common` | `git ls-files -s` |

Git does not record hard links. It stores two ordinary files that currently share one blob (`1ed3d38c…`). Hazards:

1. In a fresh clone, a worktree or CI they are independent. An edit to one passes there and leaves the other old, with no warning.
2. In this checkout, editing one changes both, so `git status` shows a change in an app nobody touched. Committing only one path splits them permanently.
3. An editor that saves by writing a new file and renaming breaks the link silently.

The harness is 318 lines of audit rules, so a split means the apps are held to different standards. The repository's own answer is the symlink, already used by Finance and by `crates/scion-cli/bundled/`. Better still is the shared auditor of 1.7. The file also carries `#![allow(dead_code)]` (`:3`), which hides helpers no app uses.

### 5.5 Framework tests in an example (PARTIALLY-IMPLEMENTED, should-fix)

- `examples/scion-gallery/tests/multi_viewport.rs` calls itself the "gate for the whole design system" (`:1`). `tab_dock_geometry_and_top_clearance_across_viewports` (`:366`), `page_scaffold_owns_the_top_inset_once` (`:409`), `progress_ring_label_clears_the_stroke` (`:443`), `display_text_caps_dynamic_type` (`:318`) and `audit_checks_each_rich_span_contrast` (`:340`) test `scion-ui` or the harness.
- `virtual_list.rs:98,144` tests the recycler; `templates.rs` tests `scion new` templates that live in `crates/scion-cli/templates/`.
- `finance/tests/composed_form.rs` compiles the output of `scion compose`; the reason is written at `:4-7`.

*Consequence:* `cargo test -p scion-ui` passes with a broken dock. The two labs' `screens.rs`, `shell.rs` and `workflows.rs` are genuine app tests, though 83 of about 206 distinct lines of Finance's `screens.rs` recur in Travel's.

### 5.6 Contract tests read source text (PARTIALLY-IMPLEMENTED, should-fix)

Most of the 45 tests in `runner_contract_tests.rs` search the Java files for fragments. For opcodes, native method names and signatures this is right: the file says "Nothing else does" (`:1`), and it caught a class of bug the compiler cannot. For behaviour it is weak. `both_scroll_views_clip_to_their_own_bounds` (`:1035`) and `cancelling_a_notification_also_unschedules_it` (`:658`) prove a string is present, not that the view clips. A correct refactor fails them, and a wrong one that keeps the string passes. iOS has two of the same kind (`ios_common_tests.rs:306,321`); the first admits "that a real drag scrolls is a manual check". `wire_jvm_tests.rs` and `net_jvm_tests.rs` run real Java and are the better model for logic with no Android dependency, such as `HeroFlight`.

### 5.7 Guards (COMPLIANT)

`scripts/run-tests.py` fails when fewer tests ran than expected, and CI sets `--min 900` for the workspace (`ci.yml:40`). With 1,691 declared, that floor could be raised. The 12 Python tests in `scripts/test_*.py` cover the scripts themselves.

---

## 6. Documentation quality

| # | Finding | Class | Severity |
|---|---|---|---|
| 6.1 | `missing_docs` lint in 17 of 19 crates | PARTIALLY-IMPLEMENTED | cosmetic |
| 6.2 | Public item coverage | COMPLIANT | – |
| 6.3 | `AGENTS.md` / `CLAUDE.md` against the code | DEFECTIVE | should-fix |
| 6.4 | Wrong claims elsewhere | DEFECTIVE | should-fix |
| 6.5 | Findability of `docs/` | PARTIALLY-IMPLEMENTED | cosmetic |

### 6.1 Lint (PARTIALLY-IMPLEMENTED, cosmetic)

`#![warn(missing_docs)]` is in every crate root except `scion-net` and `scion-codesign`; no crate uses `deny`. CI promotes warnings to errors (`ci.yml:16`), so in effect it is enforced in 17. `scion-net` is two comments short (`sse.rs:131`, `ws.rs:137`) and could enable it now. `scion-codesign` is a fork with 51 gaps.

### 6.2 Coverage (COMPLIANT)

**Method.** Full count rather than a sample: every line in non-test `src/` declaring a `pub` function, type, constant, module or field, counted as documented if a `///`, `#[doc]` or, for a module, a `//!` header applies. Items in private modules are included, so the figure slightly understates coverage of the real public surface.

**6,799 of 6,888 (98.7%)** in `crates/`.

| Crate | Documented |
|---|---|
| `scion-core` (1,667), `scion-ui` (980), `scion-android` (266), `scion-layout` (174) | 100% |
| `scion-cli` (1,705) | 98.9% |
| `scion-ios` (234), `scion-ota` (141) | 96.6%, 95.7%; the gaps are in private modules |
| `scion-codesign` (403) | 87.3% |

The comments are generally specific and give reasons. That is why the false ones in 2.1 and 1.3 matter: readers have grounds to trust them.

### 6.3 `AGENTS.md` / `CLAUDE.md` (DEFECTIVE, should-fix)

One file; `CLAUDE.md` is a symlink. It loads into every agent session, so an error here is repeated.

| Claim (`AGENTS.md`) | Verdict | Evidence |
|---|---|---|
| LazyList is `UICollectionView` / `RecyclerView` (`:21,120,194,209`) | **FALSE** | `ios/mounter.rs:1375` and `ScionViewMounter.java:1273-1275` create scroll views; `core/mutation.rs:28-29` says the two classes "are not used" |
| Core crates are precompiled in `~/.scion/sdk` | **TRUE as written** | The brief's wording is not what the file says. `:217` reads "planned, not built" and gives the current behaviour |
| `scion dev` builds a cdylib and swaps function pointers through a jump table (`:229`) | **FALSE** | It builds a wasm guest and pushes it over a socket (`cli/hot_dev.rs:3-6`) |
| `scion dev` compiles with Cranelift (`:229`) | **OUTDATED** | Only `--once`, only iOS, only with a suitable nightly (`cli/dev.rs:91,159`) |
| Android flush uses three flat primitive buffers (`:201-207`) | **OUTDATED** | One JNI call is right, but one direct `ByteBuffer` crosses (`android/jni_bridge.rs:295-346`) |
| `Text` is `UILabel` (`:194`) | **OUTDATED** | `ScionTextView` draws off the main thread; only rich text hosts a `UILabel` (`ios/mounter/async_text.rs:1-24`) |
| Text is measured with `UILabel::sizeThatFits` (`:180`) | **OUTDATED** | Plain text only; custom spacing or line limits use CoreText (`ios/measure.rs:58-68`) |
| Views are in an `FxHashMap` (`:192`) | **FALSE** | `HashMap` (`ios/mounter.rs:520` onward); no `rustc-hash` dependency |
| Android secrets use `EncryptedSharedPreferences` (`:212`) | **FALSE** | AES-GCM with a Keystore key over plain `SharedPreferences` (`runner/ScionSecureStorage.java:16-26`) |
| `scion ship` runs `cargo audit` and `cargo deny` (`:232`) | **FALSE** for `deny` | Only `cargo audit` (`cli/ship.rs:806`); `cargo deny` is in CI |
| Pixel snapping formula (`:184-187`) | **TRUE** | `core/viewport.rs:292-297` |
| AutoGrid uses CSS Grid auto-fit (`:182`) | **TRUE** | `layout/style.rs:115` |
| `scion gc` uses 7 days and removes unavailable simulators (`:233`) | **TRUE** | `cli/cache.rs:36`, `cli/dev.rs:59` |
| Shared target directory (`:219`) | **TRUE**, path incomplete | `~/.scion/cache/target/v<version>` (`cli/build_cache.rs:4`) |

Of these 14, 5 are true, 5 false and 4 outdated. The reference blocks are also old: `MutationOp` is shown with 11 variants and has 41; `WidgetKind` with 8 and has 17; the workspace with 8 members and has 32; `Cargo.toml` lists `apple-codesign = "0.29.0"`, now the in-tree fork.

`WindowInsetsCompat` (`:199`) is wrong too: it is an androidx class, and the runner does not bundle androidx (`ScionViewMounter.java:1005`).

### 6.4 Elsewhere (DEFECTIVE, should-fix)

| Document | Problem |
|---|---|
| DevTools inspector, `android/jni_bridge.rs:1931` | Reports a `LazyList` as `androidx.recyclerview.widget.RecyclerView`. The view is a `ScrollView`, so the tool misleads whoever is debugging |
| `docs/MOTION_PARITY.md:3-9,23` | "Exactly one motion implementation", with `MotionHost` as the shared layer; false on iOS and Android (1.1) |
| `cli/docs.rs:316,731` | Generates `EncryptedSharedPreferences` into the reference |
| `cli/docs.rs:739` | Documents `--backend` as working (2.2) |
| `skills/scion-ui-craft/SKILL.md:46,63`, `references/motion-and-gestures.md:40-49`, `skills/scion/references/motion.md:43` | Recommend methods with no effect (2.1) |
| `README.md:105`, `ARCHITECTURE.md:122`, `android/lib.rs:1` | "3-buffer" bridge. `README.md:5` correctly says direct `ByteBuffer`, so the README contradicts itself. `ARCHITECTURE.md` is generated from the crate comment, and SCION013 checks only that they match |
| `README.md:134` | "SCION001–023"; there are 25 (`cli/check.rs:238`) |
| `README.md:133` | Says CI runs `cargo nextest`; it runs `scripts/run-tests.py` (`ci.yml:40`) |
| `docs/STRATEGY.md:41,43,44` | Jump-table hot reload, a planned `UICollectionView`, and a proof in `apps/shop-mobile/`, which is not in the repository. Not edited since 2026-12-09 |
| `CHANGELOG.md` | *Unreleased* covers OTA security only; the UI kit, typography, native controls and the two labs are missing. It has a 0.3.0 release where the README and `Cargo.toml` say 0.1.0 |
| `examples/scion-gallery/tests/multi_viewport.rs:3` | "Five presets"; there are seven (`ui/presets.rs:42`) |
| `travel/src/format.rs:65` | `countdown` promises "Started" and "Last month", which it never returns |

Found accurate where checked: `docs/TESTING.md` (its list of ignored tests matches the source exactly), `docs/IOS_DEPLOY.md` on the SDK registry, and `docs/NATIVE_PLUGINS.md:89` on secure storage. In `docs/FRAMEWORK_08_NATIVE_UI_REPORT.md`, which is still being written, the widget table matches the source, but it gives 42 `MutationOp` variants where I count 41.

### 6.5 Findability (PARTIALLY-IMPLEMENTED, cosmetic)

`docs/` has 36 Markdown files and no index. User guides (`MIGRATION`, `NATIVE_PLUGINS`, `IOS_DEPLOY`, `TESTING`), specifications and dated internal reports share one folder. Nothing links to `STRATEGY.md`, `AGENTIC_05_REPORT.md`, `AGENTIC_05_3_REPORT.md` or `HINDSIGHT_EVALUATION.md`. The dated reports name the commit they describe, which is right for a record; they should not sit beside living guides. All relative Markdown links resolve. `docs/STABILITY_04_REPORT.md:256` onward cites `tests/…` without the crate, so those paths do not open.

---

## Suggested order

1. **2.1.** Make the inert builder methods work or deprecate them, and correct the skills in the same change.
2. **6.3 and 6.4.** Correct `AGENTS.md`, the DevTools class name and the generated reference. Text only.
3. **5.4.** Replace the hard link with the symlink Finance already uses.
4. **1.1 and 1.2.** Move the shared host logic into `scion-core`, starting with `FrameResolver` and `EventQueue`, which are exact copies. Then the exit path, with a test that drives the native code.
5. **1.7.** One auditor for `scion verify` and the apps.
6. **4.1.** Move the utilities and option types out of `ship.rs`.

## What this audit does not settle

- Whether the exit difference in 1.1 is visible on a device.
- Whether the layout condition in 1.6 ever leaves a guest with stale geometry.
- Whether an archive with a hostile symlink could pass the pinned-hash check and escape (2.4).
- Whether any test passes: none was run.
- Dead items that share a name with live ones (section 2, limits).
