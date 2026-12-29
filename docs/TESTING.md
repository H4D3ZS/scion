# Tests: what each kind proves

| Kind | Command | Proves | Does not prove |
| --- | --- | --- | --- |
| Unit and integration | `scripts/run-tests.py -- --workspace --no-fail-fast` | logic, on the host | anything about a platform's views |
| Cross-target checks | `cargo clippy -p scion-ios --target aarch64-apple-ios …` | the platform code compiles | that it runs |
| Headless audit | `scion verify` | layout and rules in the headless runtime, with a mock text measurer. In this checkout it audits `hello-lippie`; in an app, that app | what the OS draws, or that real text fits |
| Runtime acceptance | [MOTION_ACCEPTANCE.md](MOTION_ACCEPTANCE.md) | native views on a simulator, emulator, browser or device | performance or touch feel, unless it ran on a device |
| Native input | [MOTION_ACCEPTANCE.md](MOTION_ACCEPTANCE.md#real-input-the-second-layer) | real touches and system settings reach the native views and come out right | touch feel, or anything marked `synthetic` or `not_run` |

A build that compiles is not a runtime pass. `docs/MOTION_PARITY.md` records which runtime runs have
happened, and on what.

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
`tests/common/mod.rs`: overflow, 44 pt targets, accessibility names, text contrast and system symbols.
Git holds two copies of it. Finance's `tests/common` is a symlink to the gallery's, but Travel has its
own file. In some checkouts Travel's copy is a hard link to the gallery's, which Git does not record,
so in a fresh clone an edit to one does not reach the other. Until the harness moves to one place,
change both files in the same commit and check that they match:

```sh
cmp examples/scion-gallery/tests/common/mod.rs examples/scion-travel/tests/common/mod.rs
```

The plan for one source is in
[doc-claims.md](evidence/framework-08/audit/doc-claims.md#3-the-shared-test-harness).

## The acceptance gate

`scripts/gate/full-gate.sh` is the list of what a candidate has to pass, one command per step: the lints for
the workspace and for every device target, the workspace tests, the slow tests that are ignored by default,
the self-tests of the benchmarks, the dependency audits, release builds for a phone, and then the framework's
own `check --strict`, `verify`, `sdk verify`, `knowledge validate` and `docs --write`, after which the
checkout must be clean.

- **It is kept twice and compares itself.** The copy in the repository is the one that is reviewed and
  changed. The machine that runs the gate has its own copy, and the gate's first step is that the two are the
  same: a checkout is judged by the gate it carries, and a gate that was changed outside the repository
  fails at once.
- **It is never piped.** `full-gate.sh | tee log` exits with the status of `tee`. Only a last line
  `full-gate: passed` is a pass; the script warns when its output is a pipe.
- **A full disk is not a failed test.** It ends the run with exit 75 and says so.
- **One run is not a result.** A candidate passes when independent rounds, cold and warm, pass on the same
  commit, run by somebody other than who built it.
- A slow test that is ignored by default and is in no step of the gate is *not executed*, however green the
  rest is. Two were found that way in December 2026 and are steps now. When you write an `#[ignore]`d test,
  add its step.

The lock that serialises builds on one machine, the storage guard and the self-test that proves each step's
failure reaches the exit status are the machine's own and are not in the repository.

## Formatting

`cargo fmt --all --check` fails, and it is not a gate. The repository was never formatted with rustfmt,
has no `rustfmt.toml`, and most of the difference predates any current work: 2,880 hunks in 319 files at
`d2f8c2f`. Match the code around you, and do not reformat files you are not otherwise changing. A
report on a release says that this check fails; it does not leave it out.
