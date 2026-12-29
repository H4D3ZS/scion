# Development environment benchmark

Measures what it costs to build and iterate on a Scion app: compile time, preview latency, memory,
disk, cache reuse, build-lock overhead and release size. Python 3.9 or later, standard library only.
Recorded sessions are under `results/`. It compares nothing with other frameworks; `../compare` covers runtime
behaviour of apps.

```sh
python3 benchmarks/devenv/bench.py run --quick          # does it work here? never a measurement
python3 benchmarks/devenv/bench.py run --cargo fork     # everything, 5 repetitions; hours, not minutes
python3 benchmarks/devenv/bench.py run --cargo upstream --scenarios build --projects framework --targets host,ios
python3 benchmarks/devenv/summarize.py RESULTS/runs.jsonl > table.md
python3 benchmarks/devenv/test_devenv.py                # the harness's own tests; no cargo needed
python3 benchmarks/devenv/bench.py sweep                # after a SIGKILL or power loss
```

App scenarios need a `scion` CLI (`--scion-bin`, `$SCION_BIN` or PATH); its hash is recorded. Mobile
targets need their rustup target, and Android needs an NDK under `$ANDROID_HOME`. Builds are offline,
so the dependencies of every target you build must already be in the cargo registry. If a build stops with
"attempting to make an HTTP request", run `cargo fetch --target <triple>` in the repository first.

## When it runs

`run` exits with code 1 when any step failed and 130 when interrupted; results so far are kept.

It exits with code 3, before building anything, when the one-minute load exceeds 0.3 per CPU
(`--max-load`) or another build process exists (`cargo`, `rustc`, `xcodebuild`, `clang`, `ld`, `javac` and similar; a Gradle daemon shows up as
`java` and is not recognised). `--allow-contaminated` runs anyway and labels the whole
session `contaminated-validation-only`, as does `--quick`. The summariser refuses such a session, and
also one where a foreign build process appeared part-way through. Load during a run is recorded but not
judged, because the build itself raises it.

A run stops when free disk falls below 10 GiB (`--disk-floor-gib`), killing the build in progress.

## Isolation, and what "clean" means

Everything happens in one temporary directory: a copy of the repository's tracked files *as they are on
disk*, a scaffolded app, a private `CARGO_HOME` whose `registry` and `git` are symlinks to the real ones,
and a private `HOME` for `scion` commands. No file of your checkout is edited and no user cache is
deleted. Edits are undone by a context manager, on Ctrl-C and SIGTERM too, and the directory is removed at
exit. Reading the registry can unpack a crate source that was only present as an archive; that is the one
write outside the temporary directory.

`CARGO_*`, `SCION_*`, `RUSTFLAGS`, wrapper and similar variables are removed so the shell cannot change the
build; their names are in the session record. `CARGO_BUILD_JOBS` is kept and recorded.

Deleting `CARGO_TARGET_DIR` is not enough to get a clean build with every cargo:

| Cargo | Where output goes | Clean build requires deleting |
|---|---|---|
| upstream | `CARGO_TARGET_DIR` | that directory |
| `huacnlee/cargo` fork | ignores `CARGO_TARGET_DIR` (and says so); shared dependencies in `$CARGO_HOME/targets/shared-deps`, intermediates and incremental state in `$CARGO_HOME/targets/<project>-<hash>`, final artifacts in `<project>/target` | `$CARGO_HOME/targets` **and** `<project>/target` |

This was established by building a two-crate probe with each cargo and looking at where files appeared, on
fork 0.103.0-3 (cargo 1.102.0) and upstream 1.98.1. The harness deletes all of these places for either
cargo. The private `CARGO_HOME` is what makes that safe: in the real one, `targets` is shared by every
project on the machine.

The fork therefore has two honest answers to "how long is a clean build". `clean` starts from nothing, as
on a new machine. `clean-warm-shared-deps` keeps the shared dependencies, as for a second checkout.
Upstream has only the first. Compare `clean` with `clean`.

## Scenarios

| Scenario | Step | What the clock covers |
|---|---|---|
| `build` | `clean`, `clean-warm-shared-deps` | `cargo build`, dev profile |
| | `noop` | the same command again, nothing changed |
| | `incremental-leaf`, `-core`, `-app` | the same command after one added line in a crate directly under the app, in `scion-core`, or in the built package |
| `hot-reload` | `session-start` | starting `scion dev` until it watches; includes the first guest build |
| | `edit-to-delivered` | a string literal is written → 120 ms watcher debounce → guest rebuilt → last byte of a module *containing the new string* received over loopback |
| `web` | `clean` | `scion web build hello-lippie-wasm --release` |
| | `edit-to-served` | a string literal is written → the same command → `app.wasm` containing it fetched over loopback HTTP |
| `lock` | `noop-direct`, `noop-locked` | the same no-op build with and without `--lock-cmd`, order alternating |
| | `lock-around-true` | the lock command around `/usr/bin/true` |
| `size` | `artifact` | not timed: bytes of the untouched scaffold's release artifact, by section |

Projects are `app` (a fresh `scion new`, depending on the framework copy by path) and `framework` (the
workspace on the host; `hello-lippie` on a mobile target, because the CLI does not run there). Both use
the repository's lockfile, so they resolve the same dependency versions.

**Not covered by the preview numbers.** `hot-reload` talks to a stub that speaks the DevTools handshake but
never runs the module. Sending it over USB or Wi-Fi, instantiating it and drawing the first frame are
excluded; `scion dev` prints those itself when a real device is connected. `web` has no watcher or live
reload to measure, so noticing the edit, reloading the page, compiling the module and painting are excluded.
Neither number is "edit to pixels".

**Lock.** `--lock-cmd 'some-wrapper --flag'` is a prefix put before `cargo build …`. Without it, or when the
command does not exist, the scenario records a skip. It is uncontended: this is the cost of taking the lock, not of
waiting for it. If the locked build recompiles anything, the pair is rejected, since the wrapper then
changes the build and not only its timing. `SCION_*` variables of the calling shell are passed to
both sides of the pair.

**Size.** iOS is the linked arm64 executable, unsigned and outside its `.app`; Android is `lib*.so`, not an
APK, linked for 16 KiB pages as `scion ship` does; wasm is the app inside the same guest wrapper `scion dev`
generates, built with the app's release profile and without `wasm-opt`. Section sizes are file bytes and add
up to the file. `zlib9_bytes` approximates download size and is not a store's own figure.

## Output

`runs.jsonl` holds one `session` record (cargo and rustc versions, host, load, memory, power and thermal
state, free disk, git revision, options), one `run` record per step, and an `end` record. Each build has wall
time, CPU time, peak resident memory of the process tree, bytes added per location, fresh and
rebuilt units with the rebuilt names, and foreign build processes seen. Failures and skips are records too.

`summarize.py` prints median, minimum, maximum and spread over all successful repetitions, with failures
counted and listed. It discards no outliers, never pools sessions, and rejects a file whose run numbers have
gaps.

## Known biases

- Peak memory sums resident pages over the process tree, so pages shared between processes count more than
  once. It is sampled about every 0.2 s, so short peaks are missed; a very short command reports
  its largest single process instead.
- The first `clean` of a session may read sources from disk and later ones from the page cache. macOS
  gives no unprivileged way to drop it. Look at the spread before trusting the median.
- The edit adds a new public item, so dependents are rebuilt. A change inside a function body can
  be cheaper; this is deliberately the pessimistic case.
- Restoring a file gives it a new timestamp, and a `settle` build then returns to the baseline before the next
  edit. Those builds are recorded but not summarised.
- The fork keeps one set of app artifacts per source content and switches back to an old set when that content
  returns, so its `settle` builds compile nothing, and repeating an identical edit would too. Every
  timed edit therefore contains a new number. The switch was checked by comparing binaries, not assumed.
- The app is compiled against a path dependency. Until the crates are published there is no other way, but
  the framework crates count as workspace-like units and not as registry dependencies.
- On the fork, `cargo_home_other` contains those sets and incremental state, and grows with every edit. Growth is
  relative to the step before.
- Thermal state and power source are recorded for every build but do not stop a run. On a laptop, use mains
  power.
- Copying files and measuring storage happen outside the timed region but warm the page cache.

## Adding React Native or Flutter fairly

Nothing here measures them. If you add them:

1. Use each framework's own scaffold, unmodified, at a stated version, with its default debug and release
   commands. Do the same for Scion.
2. Match the start state first. `clean` must delete everything each tool writes: Gradle, CocoaPods,
   DerivedData, Metro, `.dart_tool` and the engine artifacts it downloaded, all redirected to a private
   location. List them in a table as above. If one tool keeps a prebuilt engine and another compiles it, report both
   `clean` variants for each and say so.
3. Match the segment. "Edit to delivered" must end at the same event. Flutter and Metro report times that
   may include applying the change on the device; do not set those beside `edit-to-delivered`. Prefer
   edit-to-pixels on one physical device for all of them.
4. Match the edit: the same visible string, in the same kind of file. Report a structural edit
   separately, because hot-reload tools differ in what they can apply.
5. Match the artifact: one architecture, release, stripped, same packaging level, and count engine and
   bundle files, not only the main binary.
6. Keep daemons honest. A warm Gradle or Metro process is part of memory use and of the warm start; say which
   state was measured.
7. Interleave frameworks within a session, use the same repetition count, and publish the raw files and the
   failures. Have someone who uses each framework check its setup.

In code: add the project to `Bench.project`, its edit files to `EDITS`, and a `scenario_…` method that emits
through `Bench.record`. `run_measured`, `EditGuard` and the summariser do not depend on cargo.
