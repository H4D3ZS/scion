# Tests: what each kind proves

| Kind | Command | Proves | Does not prove |
| --- | --- | --- | --- |
| Unit and integration | `scripts/run-tests.py -- --workspace --no-fail-fast` | logic, on the host | anything about a platform's views |
| Cross-target checks | `cargo clippy -p scion-ios --target aarch64-apple-ios …` | the platform code compiles | that it runs |
| Headless audit | `scion verify` | layout and rules in the headless runtime, with a mock text measurer. In this checkout it audits `hello-lippie`; in an app, that app | what the OS draws, or that real text fits |
| iOS on a Mac | `scion dev --platform ios --device mac` | the UIKit host runs: real text, controls and materials, in a window (tier "catalyst") | anything about an iPhone: its keyboard, status bar, gestures, speed |
| Runtime acceptance | [MOTION_ACCEPTANCE.md](MOTION_ACCEPTANCE.md) | native views on a simulator, emulator, browser or device | performance or touch feel, unless it ran on a device |
| Native input | [MOTION_ACCEPTANCE.md](MOTION_ACCEPTANCE.md#real-input-the-second-layer) | real touches and system settings reach the native views and come out right | touch feel, or anything marked `synthetic` or `not_run` |

A build that compiles is not a runtime pass. `docs/MOTION_PARITY.md` records which runtime runs have
happened, and on what.

## An iOS app in a window on a Mac

`scion dev --platform ios --device mac` builds the app for Mac Catalyst (`aarch64-apple-ios-macabi`, a 30 MB Rust
target) and opens it in a window of a phone's size. `--window small|large|tablet|<w>x<h>` takes another. It is the same
`scion-ios` host as on a phone, so an edit reloads over the same socket. Without `--device` it is the default for iOS
when no Simulator is booted and no iPhone is attached, and the command says so.

- The app has a home directory of its own, `~/.scion/cache/mac/<package>.home`, as it has a container on a phone. Delete
  it to start as after an installation.
- The app ends when its window is closed or the command ends. With `--once` the command stays until then.
- UIKit runs with the idiom of an iPad there. The insets of the status bar and the home indicator are added, but neither
  is drawn, and no keyboard comes up.

## Counting what ran

`cargo test` exits 0 when nothing ran. `cargo test -p motion-acceptance` is such a case: its tests need
`--features acceptance`, and without it 0 tests run. `scripts/run-tests.py` wraps `cargo test` and also
fails when fewer than `--min` tests ran (default 1) or when a test binary printed no result:

```sh
scripts/run-tests.py --min 10 -- -p motion-acceptance --features acceptance
```

Its last line is JSON with the discovered, executed, passed, failed and ignored counts, and the
name and reason of each ignored test.

## Tests that are ignored on purpose

| Test | Why | Run it with |
| --- | --- | --- |
| `scaffold_passes_scion_check_strict_and_scion_verify` | builds a scaffolded app and its verify harness | `cargo test -p scion-cli --test cli_tests -- --ignored` |
| `release_app_binaries_carry_no_hot_reload_code` | builds the gallery for the iOS Simulator in release | `cargo test -p scion-cli --test hot_release_audit -- --ignored` |
| `every_profile_builds_and_passes_its_own_tests` | scaffolds the `standard`, `enterprise` and `fullstack` profiles, runs each one's tests and lints it | `cargo test -p scion-cli --test c4_architecture_profiles -- --ignored` |
| `a_server_is_tested_without_the_app_and_its_contract_without_either` | builds a server with the app deleted | `cargo test -p scion-cli --test a8_separation -- --ignored` |
| `xcode_builds_the_app_extension` | has Xcode read the generated project and build the extension, unsigned, for a device | `cargo test -p scion-cli --test release_tests -- --ignored` |
| `what_a_with_and_a_delivery_cost` | prints timings of the event ingress and asserts nothing about them | `cargo test --release -p scion-core --lib what_a_with_and_a_delivery_cost -- --ignored --nocapture` |
| `frame_cost_by_node_count` | prints timings and asserts nothing about them | `cargo test --release -p scion-android --test motion_alloc_tests -- --ignored --nocapture` |
| `print_the_calls` | prints the runner calls that `p6_runner_calls.rs` reads, for an audit, and asserts nothing | `cargo test -p scion-android --test p6_runner_calls -- --ignored --nocapture` |
| `launch` in Travel's `tests/cold_launch.rs` | must start in a process of its own, so the other tests of that file run it and it never runs by itself | `cargo test -p scion-travel --test cold_launch` (through those tests) |
| five doc examples marked `ignore` (`AiSkill`, `DeepLinkTable`, `hero`, `rich`, `shader`) | fragments that need an app around them | not runnable |

The first five are steps of the acceptance gate. The third and the fourth were in no step until December 2026, so no gate had ever run them.

## The harness the example apps share

`scion-gallery`, `scion-finance` and `scion-travel` audit their screens with one file,
`tests/common/mod.rs`: overflow, 44 pt targets, accessibility names, text contrast, system symbols, and
that no text is pressed to nothing. The gallery has the file, and `tests/common` of the other two is a
symlink to it. Travel had a copy until 30 December 2026, which missed the last check for half a day.

A checkout without symlinks (`core.symlinks=false`) cannot build those tests. That, and the plan for a
crate of its own, is in
[doc-claims.md](evidence/framework-08/audit/doc-claims.md#3-the-shared-test-harness).

## The acceptance gate

`scripts/gate/full-gate.sh` is the list of what a candidate has to pass, one command per step: the lints for
the workspace and for every device target, the workspace tests, the slow tests that are ignored by default,
the self-tests of the benchmarks, the dependency audits, release builds for a phone, and then the framework's
own `check --strict`, `verify`, `sdk verify`, `knowledge validate` and `docs --write`, after which the
checkout must be clean.

- **A checkout is judged by the gate it carries.** The lock, the storage guard, the Cargo shim and the self-tests are
  beside it in `scripts/gate/`, and nothing of it is on the machine but its state. `scripts/gate/setup.sh` prepares a
  machine, once.
- **It is run through the lock:** `scripts/gate/run.sh <log-name> scripts/gate/full-gate.sh`. Builds of all checkouts on a
  machine share Cargo's files and its memory, so they wait for each other. The log is in `~/.scion-gate/logs/`
  (`SCION_GATE_HOME` moves it).
- **It is never piped.** `full-gate.sh | tee log` exits with the status of `tee`. Only a last line
  `full-gate: passed` is a pass; the script warns when its output is a pipe.
- **A full disk is not a failed test.** It ends the run with exit 75 and says so.
- **One run is not a result.** A candidate passes when independent rounds, cold and warm, pass on the same
  commit, run by somebody other than who built it.
  `scripts/gate/round.sh <name> <worktree> <commit>` runs one, and `watch.py` beside it decides from outside whether
  the round counts, without reading its result. A void round is kept and repeated under a new name.
- A slow test that is ignored by default and is in no step of the gate is *not executed*, however green the
  rest is. Two were found that way in December 2026 and are steps now. When you write an `#[ignore]`d test,
  add its step.

| Script in `scripts/gate/` | What it is for |
| --- | --- |
| `full-gate.sh` | the steps |
| `run.sh`, `bin/cargo`, `storage.sh` | one heavy job at a time, under the storage guard, with its log and exit status kept |
| `env.sh` | finds the JDK, the Android SDK and the NDK of this machine; a JDK has to make a key to be taken |
| `setup.sh` | the directories, and a storage guard built from this checkout |
| `reclaim.sh` | frees build files with the lock held |
| `detached.sh` | a long command in a session of its own, which a closed terminal does not end |
| `round.sh`, `watch.py` | one independent round, and whether it counts. Exits 0 when it counts and the gate passed, 1 when it counts and the gate did not, 3 when it does not count |
| `selftest.py`, `test_watch.py` | that a failure in each step reaches the exit status, and that each reason voids a round. The first two steps |

## Formatting

`cargo fmt --all --check` fails, and it is not a gate. The repository was never formatted with rustfmt,
has no `rustfmt.toml`, and most of the difference predates any current work: 2,880 hunks in 319 files at
`d2f8c2f`. Match the code around you, and do not reformat files you are not otherwise changing. A
report on a release says that this check fails; it does not leave it out.
