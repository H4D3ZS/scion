# The documented surface outside the widget rows: what is honoured, and what only compiles

Audit of `feat/scion-stability-04` at `c65eaee`, by P6. The defect class this milestone is named for
is **absence and success sharing a representation**: an API, a flag, a check or a test compiles, is
documented, is recommended by the generated skills, and does nothing, while every green signal
reports success because nothing tells "did the work" apart from "was never wired".

Workstream D1 closed that class **for widget kinds** with the typed component contract
(`crates/scion-core/src/component.rs`, `b43e0f6`): one row per `WidgetKind`, 17 of them, and a row
that contradicts itself does not compile. This page is everything that is not a widget row.

Every row below is settled by a line of host code, a test, or a command that was run — never by a
reading of the docs. Where only the source was read, the row says so.

**Classes**

| Class | Meaning here |
|---|---|
| HONOURED | Every host it claims reads it, and a test or a run shows the difference. |
| PARTIAL | Some hosts read it; the others are an empty answer, and the docs say which. |
| INERT | Accepted, documented, and reaches nothing anywhere. |
| UNKNOWN | Nothing distinguishes the two, and this audit did not settle it. |

**How to re-run this.** `cargo test -p scion-android --test p6_runner_calls -- --ignored --nocapture`
prints the JNI census; `cargo test -p scion-cli --test p6_declared_options_are_read --test
p6_every_verify_check_fires` re-derives the CLI and `scion verify` ones. None of the three is a list
that has to be edited when the surface grows.

## 1. Where the brief was wrong

Four of the seed items given to this workstream no longer hold. Each was checked, not assumed.

| Claim | Finding | How it was settled |
|---|---|---|
| `scion run --ios --release` silently drops `--release` | **Fixed already.** Without `--device`/`--target` the command hands off to `scion dev`, which does not declare `--release`, so `help::operands` refuses it by name; with a target route `run_ios_device` passes `opts.release` into `build_ios_app_bundle` (`ios_deploy.rs:888`). | Ran `scion run --ios --release`: exit 1, `unknown option '--release' for 'scion dev'`. |
| The web host does not play `RollText`, edge gestures or parallax stretch "while the docs do not say so" | **Represented.** The web host answers `HostAction::Unplayed { kind: "RollText" }` and the report carries `warned: ["RollText"]` (`scion-web/tests/web_tests.rs:1638,1687`; `scion-wasm-abi/src/guest/tactile.rs:305`). Absence has its own name there now. | Read the host and its tests. |
| `.shared_element(..)` and `.keyboard_docked()` are documented and no host reads them | **True, and already fenced.** Both are `#[deprecated]`, both are on the `DEAD` list of `scion-web/tests/b2_every_builder_does_something.rs:33-41`, and `docs.rs:685-686` names the call that works instead. | Read the builder, the test and the docs. |
| Deliverable 2 — "a check that fails when a builder method no host reads appears" | **Already built, by B2.** `b2_every_builder_does_something.rs` calls every `NodeBuilder`, `NodePatch` and `ResponsiveStyle` method in a scene of its own, mounts the same scene without the call, and requires what a host is given to differ. It reads the method list out of the source, so a method added without a case fails. | Ran it; read it. |

The brief's `cx.lazy_list`, `scion-remote` and "159 setter × kind combinations" items do hold and are
in the table below or closed by D1.

## 2. `NodeBuilder`, `NodePatch`, `ResponsiveStyle`

**Closed, by B2, not by this workstream.** 167 methods, each exercised against a real host diff. Seven are
listed `DEAD` with the call to use instead, and a deprecated one that starts working has to leave the
list. Six `UiNode` fields are known dead and asserted to stay exactly that set
(`b2_every_builder_does_something.rs:649-668`).

What that test explicitly does not see, in its own words: an op that differs but that one host
ignores, a value a host applies wrongly, and **builders outside `scion-core`**. `scion-ui`'s
components, `kit/`, `blocks/`, `motion_recipes` and `charts` are therefore unaudited for this defect
class. They compose core builders, so a dropped argument is the shape to look for, and nothing looks
for it. **UNKNOWN**, and the largest open gap on this page.

## 3. `UiContext` and `Runtime` methods that build no node

`UiContext` carries ~60 methods that are not widget constructors — stores, signals, focus, images,
lifecycle, tasks, hot-reload state. `WidgetKind::component().calls` covers the constructors; B2's
test covers the builders. **Nothing covers these.** `cx.lazy_list` is the known instance: it stores
the row builder, only `Runtime::build_lazy_item` (`runtime.rs:1153`) runs it, and no host calls that,
so no rows appear — D1's row records it as `works_on: Hosts::NONE` with the note "no host builds its
rows; use virtual_list". Whether any of the other ~60 is in the same state was not settled.
**UNKNOWN.**

## 4. CLI options — 139 declared, 1 inert

`help::operands` refuses an option a command does not **declare**, which is what stopped `scion verify
--root app` auditing something else and passing. It says nothing about the other direction. Checking
it found one:

| Command | Option | Class | Finding |
|---|---|---|---|
| `scion ai test` | `--model <file.gguf>` | **INERT → removed** | `--model` was read nowhere. `ai_tests.rs:86` covered it and passed only because the *value* ends in `.gguf`, which `requests_local_ai` matched on any argument; the path itself went to no one, and `--model qwen.bin` did nothing at all. The tests pick their own model, so there was no receiver to wire it to. Removed from `OPTIONS`, from the usage line and from `requests_local_ai`; `scion ai test --model x` is now refused by name. |
| the other 138 | — | HONOURED | Each is named in a file that implements its command. |

`every_declared_option_is_read_by_its_command` (`crates/scion-cli/tests/p6_declared_options_are_read.rs`)
keeps it that way. It is exhaustive in both directions: a command added to `OPTIONS` fails until it
names the files that read its options.

**It is not a compile-time check, and it cannot be.** Options are strings each command looks for one
at a time (`flag_value(args, "--dir")`), so there is no type whose variants the compiler could make a
command handle. Getting compile-time enforcement means giving every command a parsed options type —
about thirty commands — which is a larger change than this milestone. What the check does see is that
the command *names* the option; what it does not see is a value that is parsed and then ignored.

## 5. `scion verify` — 11 defect kinds, 5 of which had never been shown to fire

This is the worst instance found. `scion verify` is what an agent is told to trust instead of a
device, and `"passed": true` is the whole of its evidence. A detector with no test is
indistinguishable from one whose predicate is wrong: both report nothing, forever, and the audit
passes.

| Kind | Tier | Before | Now |
|---|---|---|---|
| `text_truncation` | Floor | tested | tested |
| `horizontal_overflow` | Floor | tested | tested |
| `low_contrast` | Floor | tested | tested |
| `missing_a11y_label` | Floor | tested | tested |
| `redundant_a11y_hint` | Finish | tested | tested |
| `touch_target_too_small` | Reflex | tested | tested |
| `duplicated_boilerplate` | Reflex | tested | tested |
| `zero_area` | Floor | **named by no test** | scene + near miss |
| `sibling_overlap` | Floor | **named by no test** | scene + near miss |
| `interactive_overlap` | Floor | **named by no test** | scene + near miss |
| `placeholder_copy` | Reflex | **named by no test** | scene + near miss |
| `release_links_interpreter` | Floor | **named by no test** | reads a built binary, not a tree: recorded in `NOT_FROM_A_SCENE` with `ship_tests.rs` as what covers it |

All four new scenes fire, and all four near misses do not (run, not read). `every_kind_has_a_test`
reads the kinds out of `verify.rs`, so a new detector fails until a scene exists for it — proved by
adding a `p6_pretend_defect` kind, watching the test fail by name, and removing it.

`tier_of` ends in `_ => Tier::Floor`, so an unknown kind blocks rather than passes. That fails closed
and is not this defect class.

**The remaining hand-written part** is `THROUGH_A_VARIABLE`, two kinds that
`AuditViolation::new` is given through a `match` instead of a literal. They need a list only because
`kind` is a `&str`. Making it an enum, `WidgetKind`-style, would hand the whole set to the compiler
and delete the list — **the recommended next step, and the only way this check becomes compile-time.**

## 6. `scion mcp` — 25 tools

All 25 advertised tools have a dispatch arm; none falls through to an error. Nothing checks that
mechanically, but the two lists are in one file and a diff of them is trivial to re-run. 24 of 25 are
named by a `scion-cli` test; `scion_layer` is not. **HONOURED** on the dispatch question,
**UNKNOWN** for `scion_layer`'s behaviour.

The documented limit stands and is honest: the UI tools (`inspect_tree`, `tap_node`, …) drive a
headless copy of the reference app, not the user's app (`mcp.rs:84-86`).

## 7. `scion::sdk::*` — 20 capabilities, and the hole under them

Each capability is a provider trait plus a process-wide registry. **None of the traits has a default
method body**, so the compiler already forces each host backend to implement every method, and no
backend was found with a stub body. 17 modules are installed by each host; `secure_store`, `browser`
and `sqlite` have no provider trait and go straight to the platform. So far, healthy.

The hole is one level down, on Android. Every backend reaches the Java runner by name:

```rust
let _ = with_host(|env, host| { env.call_method(host, jni_str!("scionVideoPlay"), jni_sig!("()V"), &[])?; Ok(()) });
```

A name or a signature the runner does not have raises `NoSuchMethodError`, and `let _ =` throws it
away — **`scion::sdk::video::play()` returns as if it had played.** At `c65eaee` Rust called 36 runner
methods this way and `runner_contract_tests.rs` checked four of them against the Java by hand.
**37 `scion*` methods were named by no test at all**: audio (9), camera (6), video (6), location (4),
system UI (4), notifications (5), the clipboard (2), photos, the document picker, files, the network
monitor, the vibrator, the surface.

| Direction | Class | Finding |
|---|---|---|
| Rust calls a method the runner has, with the signature Rust uses | HONOURED | All 80 call sites read match a Java declaration (62 by name + signature, the rest by name, the signature being held by a helper), or are a documented Android-SDK call. |
| The runner declares a `scion*`/`hot*` method Rust names | HONOURED | All 80 Java methods are named in Rust; none is dead. |

`crates/scion-android/tests/p6_runner_calls.rs` keeps both directions, derived from the source rather
than listed. Proved by injecting a `scionNotAThing()V` call and a wrong `scionVibrate` signature —
both failed by name — and by adding a `scionNeverCalledByRust` Java method, which failed the reverse
check. All three were removed; the tree was clean afterwards.

The 14 calls `probe.rs` makes on Android SDK classes (`View`, `Display`, `TextView`, `Layout`) are in
a `FRAMEWORK` table with the class each belongs to, so a new one has to be classified rather than
quietly skipped. They are checked against no source — the platform is not in this repository — which
is stated in the file.

## 8. Still open

| Item | Why it was not closed |
|---|---|
| `scion-ui` builders and components | Outside B2's test by its own statement; the largest unaudited surface left. Needs B2's differential shape applied to `scion-ui`. |
| `UiContext` / `Runtime` non-constructor methods | ~60 methods with no coverage of this kind. |
| `AuditViolation::kind` as an enum | The one change that makes §5 compile-time. Touches `verify.rs`, `diagnose.rs` and the tests that compare the strings; not attempted this late in the milestone. |
| iOS: the controls that announce their own state | `let native = matches!(.., Slider \| Switch)` in `scion-ios/src/mounter/control.rs:376` is a hand-written list that nothing checks. A native control added without a line here is announced twice or wrongly. Closable in D1's shape — a field on `Component`, which every one of the 17 rows would then have to fill — but the change cannot be compiled on this machine without an iOS target build, so it was not made. **Read, not run.** |
| `scion-remote` exports `build_scion_remote`, not `build_app` | `scion verify` requires a library target exposing `build_app` (`verify.rs:1967`), so the app cannot be audited by it. Confirmed by reading both; the fix is a naming decision for the app's owner. |
| Whether a parsed CLI value changes behaviour | §4's check sees the name, not the effect. Closing it means B2's differential shape for the CLI, which costs a build per option. |

## 9. What was verified how

**By running:** the four new `scion verify` scenes and their near misses; all four JNI contract tests
and three injected failures; the CLI option check and its injected failure; `scion run --ios
--release`; `cargo test -p scion-cli --test ai_tests --test c4_unknown_options --test skills_tests
--test project_docs_tests`.

**By reading only:** the iOS announce list; `scion-remote`'s entry point; the absence of default
bodies in the `sdk::*` traits and of stub bodies in the host backends; the web host's `Unplayed`
answer; `scion mcp`'s dispatch table.

**Not verified at all:** anything that needs a device or an emulator; whether a Java method the runner
declares does what its name says; `scion-ui`'s builders; `UiContext`'s non-constructor methods;
`scion_layer`'s behaviour.
