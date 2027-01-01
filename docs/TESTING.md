# Tests: what each kind proves

| Kind | Command | Proves | Does not prove |
| --- | --- | --- | --- |
| Unit and integration | `scripts/run-tests.py -- --workspace --no-fail-fast` | logic, on the host | anything about a platform's views |
| Cross-target checks | `cargo clippy -p scion-ios --target aarch64-apple-ios …` | the platform code compiles | that it runs |
| Headless audit | `scion verify` | layout and rules in the headless runtime, with a mock text measurer. In this checkout it audits `hello-lippie`; in an app, that app | what the OS draws, or that real text fits |
| iOS on a Mac | `scion dev --platform ios --device mac` | the UIKit host runs: real text, controls and materials, in a window (tier "catalyst") | anything about an iPhone: its keyboard, status bar, gestures, speed |
| Native audit | `scion verify --native` | every declared screen in the real UIKit host on a Mac: a picture, the tree of native views, and what is cut, covered or too small there (tier "catalyst") | an iPhone's idiom, keyboard and sheets, motion, speed |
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

`scion device screenshot --platform ios --id mac --out app.png` has the running app write a picture of its window, and the
tree of its native views beside it as `app.json`. The app draws it itself, so macOS asks for no permission.

## Every screen in UIKit

`scion verify --native --dir <app>` generates a small program that opens each route of `Route::every_route`, and shows it
in eleven looks: four sizes, light and dark, text at 1.0, 1.75 and 3.1 times its size, and right to left. For each it
writes `<screen>/<look>.png` and `.json`, and all of them on one page, `index.html`, into `target/scion-verify/native` or
`--out`. `--screen` and `--look phone-light,phone-dark` take some of them. 33 screens in 11 looks took 73 to 103 seconds on an M1.

| Finding | What it is in the native tree |
| --- | --- |
| `text_truncation`, `value_cut` | the text needs more height than its view has, a title of a button or tab loses its middle, an amount is cut |
| `word_broken` | a line of Apple's own layout ends inside a word |
| `touch_target_too_small` | a finger reaches the control on less than 44 points, asked of the window with a hit test |
| `control_covered` | a touch in the middle of the control reaches something else, and neither scrolling nor a swipe frees it |
| `missing_a11y_label` | VoiceOver has nothing to say for the control |
| `off_screen` | a text or control reaches out of the window, and no scrolling leads there: a list leads down and not sideways |
| `icon_on_label` | the icon of a system control, such as a tab, lies on its label |
| `native_frame_differs` | UIKit has the view elsewhere than Rust put it |
| `picture_changed` | the picture is not the one in `--baseline` |

`measuring` in the report compares the mock that the headless audit measures text with, and Apple, for every text shown.
`held_back` lists every text that is drawn smaller than the user asked for, by a limit of its own or because its button has
no room, with how large it is and how large it was to be. That is no finding: whether it is right is for a person to say.

- **Pictures to compare with** are written only when asked for: `--baseline <dir> --write-baseline`. Then `--baseline
  <dir>` compares, passes over smoothed edges, and writes `<look>.diff.png`. A screen without a stored picture fails, and
  is named. They belong to one version of macOS; keep them out of Git, or few.
- **It is repeatable.** The clock of the app is stepped a fixed number of frames, motion has ended, the cursor is not
  drawn, and a picture counts when two in a row are equal. A screen that never holds still is `inconclusive`, and so is one
  that still waits for a request, a picture or a task after three seconds: what it shows is that it loads. The date is the
  real one: an app that shows today has to fix it for itself.
- **A screen that ends the app** is reported as failed, and the others are still shown.
- **What a picture shows:** all that UIKit draws in the window, Liquid Glass, bars and blur included. A sheet is in a
  window of its own on a Mac, with a picture of its own, `<look>.sheet.png`; how high it stands says nothing about a phone.
- **On a Simulator that is booted**, with `--device sim`, the program is an app of its own: its bundle id is the app's with
  `.scion-verify` behind it, and it is removed at the end. Your copy of the app and what it saved are not touched.
- None of this is in a build for a phone, or in any release build (`native_verify.rs` searches one).

## Counting what ran

`cargo test` exits 0 when nothing ran. `cargo test -p motion-acceptance` is such a case: its tests need
`--features acceptance`, and without it 0 tests run. `scripts/run-tests.py` wraps `cargo test` and also
fails when fewer than `--min` tests ran (default 1) or when a test binary printed no result:

```sh
scripts/run-tests.py --min 10 -- -p motion-acceptance --features acceptance
```

Its last line is JSON with the discovered, executed, passed, failed and ignored counts, and the
name and reason of each ignored test.

## How a green result lies

Each of these was met in this repository. None was a fault of the code under test, and each hid whether there was one.

| What it was | How it showed | What to do |
| --- | --- | --- |
| A filter that did not select the tests it was for. Cargo runs none, or others, and exits with 0 | The tests it was to run were counted | Count what ran wherever a name or a filter chooses it, and be red below the number you expect, as `scripts/run-tests.py --min` is |
| A test that compared an app with itself. Two runtimes gave out the same ids, so a handle of the first read the second | The defect with the ids was corrected, and the test went red | Read what you compare with before the second runtime starts, and keep the value and not the handle |
| A test that read a value and checked it nowhere | The lint: an unused variable | Write the assertion. A `_` before the name hides it for good |
| A lint that stopped early. With `-D warnings` nothing after the first crate with a remark is judged | By reading how far it had got | Say how far a lint got, and not only that it ran |
| `cargo test -- --exact <name>` with a bare name. `--exact` wants the test's whole path (`module::name`), so a bare name selects nothing, prints "0 passed; N filtered out" and exits 0 | By reading the line. It is the most innocent of these: `--exact` reads as the most precise thing one could write | Filter by substring and demand that the count of tests run is above zero. Print the **names** that ran: a substring also matches a test whose name merely begins with the one you meant, so a count alone cannot be read for which |
| A test marked `#[ignore]` whose file no step of the gate names. Neither a run of the workspace nor the gate reaches it, and no one's own job names it either | By comparing every package that has an ignored test against the packages the gate names | Give every ignored suite a gate step with a `--min` that matches the count you expect. Where the step names a test that is ignored, it needs `-- --ignored`, or libtest answers "0 passed; 1 ignored" |
| A test that skips itself when a tool is missing, and is then counted green | By reading the lines around each skip message for a guard | Read a guard from the environment and `assert!` it is unset when the tool is absent; set it in the gate (`SCION_REQUIRE_JVM`, `_IOS`, `_XCODE`, `_NODE`, `_OPENSSL`). An openssl that is present **and fails** is the same class |
| A part of a test behind a `cfg` of a feature the step does not name. `mac_push` ran with `sdk-background-push` while its last part needed `sdk-transfers` | Nothing. **Nothing is reported as left out and the count of tests is unchanged** | Ask Cargo what a run resolves, not the manifests: the feature graph is resolved, not declared. Better than a gate step is to let the crate turn the feature on for its own tests, so the ordinary run reaches the code |

A red result can lie as well: a check wrote its own log lines into the file that it then compared. That showed because another
test of the same text was green in the same run. And a test can be red because its expectation is wrong: ask which of the
two is right before you change either.

A failing test can also destroy the account of its own failure, which is worse than either, because nobody goes looking. What
was seen: a job was red, the file had failed, and **no test was named**. What was then shown, by changing one thing so that a
value dropped on the way out no longer writes while the test asserts: with the same fault planted the test **is** named. So the
second panic was what took the name — a panic while a test cleans up ends the process, and the name goes with it. That the
other results in the same file go too follows from the process ending, and was not counted. The same class, each with the
failure real and the report of it gone: a job script whose last line exits 0 while two of its steps exited 101, and a lint that
judged nothing after the first crate with a remark. So: let nothing run in a cleanup path that can fail, and let a script carry
the worst exit of its steps rather than the last one.

To know that a test finds its fault, put the fault back. Where the fault is a loop without an end, the proof is that the test has
*not* ended after a time you choose.

## A measurement in one profile can say the opposite of the other

Measure **release and debug**, and say which a figure is. They do not merely differ in size; they can differ in
direction, and then a reader who has only one of them draws the opposite conclusion.

On 1 January 2027 a repair of the restoration code was measured on the same machine, same program, three rounds,
median, at 8,000 rows:

| | debug | release |
| --- | --- | --- |
| A list built with `cx.keyed`, going dark | 666 → 505 ms — **faster** | 113 → 134 ms — **19 % slower** |

Two readings of the same change had been made in debug alone before that, and both would have published "faster".
The cost that a person feels is in the release column.

Two more rules that come with it:
- **Say how the figure was taken**: rounds, median or mean, what else was running, and the round you left out. A
  median of three with the outlier named is worth more than a clean median.
- **A comparison is only a comparison while the two trees differ by the change alone.** If even one line of a measured
  crate differs for another reason, measure again rather than argue about whether that line matters.

## Tests that are ignored on purpose

| Test | Why | Run it with |
| --- | --- | --- |
| `scaffold_passes_scion_check_strict_and_scion_verify` | builds a scaffolded app and its verify harness | `cargo test -p scion-cli --test cli_tests -- --ignored` |
| `release_app_binaries_carry_no_hot_reload_code` | builds the gallery for the iOS Simulator in release | `cargo test -p scion-cli --test hot_release_audit -- --ignored` |
| `every_profile_builds_and_passes_its_own_tests` | scaffolds the `standard`, `enterprise` and `fullstack` profiles, runs each one's tests and lints it | `cargo test -p scion-cli --test c4_architecture_profiles -- --ignored` |
| `a_server_is_tested_without_the_app_and_its_contract_without_either` | builds a server with the app deleted | `cargo test -p scion-cli --test a8_separation -- --ignored` |
| `xcode_builds_the_app_extension`, `xcode_links_what_a_crate_needs_and_an_adapter`, `xcode_archives_the_gallery` | have Xcode read the generated project and build the extension, link a plugin's Swift and make an archive, unsigned, for a device | `cargo test -p scion-cli --test release_tests -- --ignored` |
| `a_release_build_has_nothing_of_it`, `planted_faults_are_found_in_uikit`, `what_uikit_draws_is_there_on_the_first_frame`, `a_title_without_spaces_stands_on_two_lines_in_uikit`, `an_app_in_a_window_is_built_for_the_size_and_insets_of_the_phone`, `a_plugin_of_the_app_has_its_native_half` | build apps for this Mac and show them in its UIKit; they need the target `aarch64-apple-ios-macabi` and a logged-in Mac | `cargo test -p scion-cli --test native_verify -- --ignored` |
| `the_program_empties_no_home_but_the_one_made_for_it` | builds the program of the native audit and opens it as a person would | `cargo test -p scion-cli --lib verify::native -- --ignored` |
| `mac_exit` | needs UIKit on the main thread, so it has no harness and is not run by default | `cargo test -p scion-ios --target aarch64-apple-ios-macabi --test mac_exit` |
| `mac_push` | the same, and it hands the delegate what Apple's push service would | `cargo test -p scion-ios --target aarch64-apple-ios-macabi --features sdk-background-push --test mac_push` |
| `what_the_library_brings_reaches_the_runner` | fetches Google's messaging library, 1.5 MB | `cargo test -p scion-plugin-fcm --test jvm -- --ignored` |
| `the_adapter_compiles_over_the_library_and_names_what_is_in_it` | fetches Google's Material library and nine of androidx, 6 MB | `cargo test -p scion-plugin-material-expressive --test jvm -- --ignored` |
| `xcode_builds_every_kind_of_extension`, `xcode_reads_the_app_intents_out_of_the_app` | have Xcode build, unsigned | `cargo test -p scion-cli --test release_tests -- --ignored xcode_` |
| `mac_answers` | in a window on this Mac: ends the lines of some fifty texts where a `UILabel` ends them, presses UIKit's own tabs and segments, some of which the app refuses, and turns dark under an open alert | `cargo test -p scion-ios --target aarch64-apple-ios-macabi --test mac_answers` |
| `what_a_with_and_a_delivery_cost` | prints timings of the event ingress and asserts nothing about them | `cargo test --release -p scion-core --lib what_a_with_and_a_delivery_cost -- --ignored --nocapture` |
| `frame_cost_by_node_count` | prints timings and asserts nothing about them | `cargo test --release -p scion-android --test motion_alloc_tests -- --ignored --nocapture` |
| `print_the_calls` | prints the runner calls that `p6_runner_calls.rs` reads, for an audit, and asserts nothing | `cargo test -p scion-android --test p6_runner_calls -- --ignored --nocapture` |
| `launch` in Travel's `tests/cold_launch.rs` | must start in a process of its own, so the other tests of that file run it and it never runs by itself | `cargo test -p scion-travel --test cold_launch` (through those tests) |
| `the_probe_calls_its_swift_adapter_on_uikit`, `the_tour_of_the_written_plugins_answers_on_uikit`, `a_new_plugin_works_on_uikit_before_a_line_of_it_is_written` | build an app with plugins, open it on this Mac and read what every call ended in | `cargo test -p scion-cli --lib xcode::adapters -- --ignored` |
| `the_tour_is_packaged_over_the_libraries_it_locks` | runs Gradle and loads Google's libraries for passkeys and reviews | `cargo test -p scion-cli --lib gradle -- --ignored` |
| `gradle_installs_no_part_of_the_android_sdk` | runs Gradle against an empty Android SDK and a server on this computer | `cargo test -p scion-cli --lib gradle -- --ignored` |
| `gradle_loads_no_tool_that_scion_does_not_list` | runs Gradle with its check switched off and one changed checksum | `cargo test -p scion-cli --lib gradle -- --ignored` |
| `gradle_makes_the_shell_of_an_app_with_a_library_and_kotlin` | runs Gradle, which loads its plugins and the libraries | `cargo test -p scion-cli --lib gradle -- --ignored` |
| two tests in `apple_storekit.rs` | need Xcode, and macOS 15 to run: the Swift adapter for every target, and against Apple's own StoreKit code | `cargo test -p scion-plugin-storekit2 --test apple_storekit -- --ignored` |
| `the_app_sells_over_apples_storekit` | the same for a whole app, as a Mac Catalyst app; opens a window | `cargo test -p store-paywall --test catalyst -- --ignored` |
| `the_adapter_says_what_the_library_says` | fetches Google's billing library, held to its SHA-256; needs a JDK and an Android platform | `cargo test -p scion-plugin-play-billing --test jvm -- --ignored` |
| `the_java_half_compiles_against_the_library` | the same for RevenueCat's library; it only compiles | `cargo test -p scion-plugin-revenuecat --test compiles -- --ignored` |
| five doc examples marked `ignore` (`AiSkill`, `DeepLinkTable`, `hero`, `rich`, `shader`) | fragments that need an app around them | not runnable |

All of them are steps of the acceptance gate but `what_a_with_and_a_delivery_cost` and `print_the_calls`, which assert nothing, and the examples. The third and the fourth were in no step until December 2026, so no gate had ever run them. The gate sets `SCION_REQUIRE_JVM`, `SCION_REQUIRE_IOS` and `SCION_REQUIRE_XCODE`: a JDK, a target or an Xcode that is missing is a failure there. Without them such a test says `not executed` and ends well, so read what it wrote.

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
- **Jobs run in the order they came.** Each draws a ticket named for the second it arrived, and touches that ticket
  before every attempt. A waiter gives the lock back while an older ticket is still asking, and steps over one whose
  caller is alive but has gone quiet for a minute — a job may hold a ticket while it does something other than ask, and
  it must not be able to stop the machine by doing so. Nothing else confers a turn; `SCION_GATE_FIRST=1` puts a job in
  front by hand.
- **One job may be reserved to go next.** `echo <a log-name or its beginning> > ~/.scion-gate/reserved`, and every other
  waiter gives the lock back until that one has had it; the reservation is spent when it takes the lock and lapses after
  fifteen minutes, so a job that never comes cannot starve the machine. It is for putting one job in front of an order
  that holds — not a cure for one that does not. Waiting used to confer the turn by itself: a waiter called *itself*
  first after ten minutes, which in a deep queue made every job first and told none of them apart.
- **It is never piped.** `full-gate.sh | tee log` exits with the status of `tee`. Only a last line
  `full-gate: passed` is a pass; the script warns when its output is a pipe.
- **A full disk is not a failed test.** It ends the run with exit 75 and says so. It still writes a log, and that
  log is what misleads: the storage note is *appended* after the command returns (`run.sh`), so a log ending in
  `STORAGE EXHAUSTED (exit 75)` may be a run that got a long way or a job the guard turned away before it compiled
  anything. The first line tells them apart — a job that never started has `scion storage guard: refused:` as line 1
  and twelve lines in all. **Read the line that states the verdict, not the last line and not the file's existence.**
  On 1 January four jobs ended this way within two minutes and one tool read the logs as four results. The surer
  witness is the `.done` file a job's caller writes beside its log: `exit=75` there is no result either. A *missing*
  `.done` proves nothing on its own, because not every caller writes one and the names need not match — it means the
  job was killed partway only for a name whose owner guarantees the file.
- **One run is not a result.** A candidate passes when independent rounds, cold and warm, pass on the same
  commit, run by somebody other than who built it.
  `scripts/gate/round.sh <name> <worktree> <commit>` runs one, and `watch.py` beside it decides from outside whether
  the round counts, without reading its result. A void round is kept and repeated under a new name.
- A slow test that is ignored by default and is in no step of the gate is *not executed*, however green the
  rest is. Two were found that way in December 2026 and are steps now. When you write an `#[ignore]`d test,
  add its step.

| Script in `scripts/gate/` | What it is for |
| --- | --- |
| `full-gate.sh` | the steps, in six parts; `--part <n>` runs one |
| `in-parts.sh` | the whole gate, giving the lock back after each part so that one other job runs in between. Not for the rounds of a candidate |
| `run.sh`, `bin/cargo`, `storage.sh` | one heavy job at a time, in the order they came or as `~/.scion-gate/reserved` says, under the storage guard, with its log and exit status kept |
| `idle.py` | ends a job that did nothing for ten minutes (exit 124) and says what it waited for, such as a window that nobody closes |
| `env.sh` | finds the JDK, the Android SDK and the NDK of this machine; a JDK has to make a key to be taken |
| `setup.sh` | the directories, and a storage guard built from this checkout |
| `reclaim.sh` | frees build files with the lock held. `run.sh` calls it after a job that leaves less than 25 GiB free |
| `detached.sh` | a long command in a session of its own, which a closed terminal does not end |
| `round.sh`, `watch.py` | one independent round, and whether it counts. Exits 0 when it counts and the gate passed, 1 when it counts and the gate did not, 3 when it does not count |
| `selftest.py`, `test_watch.py` | that a failure in each step reaches the exit status, and that each reason voids a round. The first two steps |

## Formatting

`cargo fmt --all --check` fails, and it is not a gate. The repository was never formatted with rustfmt,
has no `rustfmt.toml`, and most of the difference predates any current work: 2,880 hunks in 319 files at
`d2f8c2f`. Match the code around you, and do not reformat files you are not otherwise changing. A
report on a release says that this check fails; it does not leave it out.
