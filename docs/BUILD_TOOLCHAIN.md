# Build toolchain — upstream Cargo, and the optional fork

Scion builds with **upstream Cargo installed through rustup**. That is the supported default on every
platform. The [`huacnlee/cargo`](https://github.com/huacnlee/cargo) fork is an optional optimisation:
it shares compiled dependencies between projects, and it changes enough behaviour that Scion detects
it. No Scion feature needs it.

Audited 2026-12-22 (SCION-BUILD-02 Phase 7, closure items revisited the same day) on
`aarch64-apple-darwin`. The machine-readable record of the second pass is
`ai/knowledge/0004-toolchain-portability.json`.

## Requirements

**Cargo and rustc 1.91 or newer.** The floor comes from a dependency, not from Scion's own code:
`notify` 9.0.0 (through `scion-cli`) declares `rust-version = "1.91"`; edition 2024 alone would allow
1.85. `cargo check -p scion-cli` was run on 1.93.1 (passes), on a 1.89 nightly (refused: `notify@9.0.0
requires rustc 1.91`) and on 1.56 (the manifest does not parse). 1.91 itself is not installed on the
reference host and was not run. Dependencies used only on Windows could not all be inspected.

| Host | Install | Status |
| --- | --- | --- |
| macOS (Apple silicon) | `xcode-select --install`, then rustup from <https://rustup.rs> and `rustup default stable`. Full Xcode for iOS builds. | **Tested** — every result in this document |
| macOS (Intel) | as above | Not tested |
| Linux | a C compiler and linker (`build-essential` on Debian and Ubuntu, `gcc` elsewhere), then rustup and `rustup default stable`. `mold` is used for host builds when installed. iOS targets need a Mac. | **Not tested** |
| Windows | Visual Studio Build Tools with the "Desktop development with C++" workload, then rustup (`rustup-init.exe`) and `rustup default stable`. iOS targets need a Mac. | **Not tested.** `paths::find_tool_in_path` does not append `.exe`, so `scion doctor` can report installed tools as missing |

Add the targets you build for: `rustup target add aarch64-apple-ios aarch64-linux-android
wasm32-unknown-unknown`. Android builds also need the Android SDK and NDK; `scion doctor` checks for
both.

## What `scion doctor` checks

The ids are stable and always present, in `scion doctor --json` too, each with a `fix` when `ok` is
`false`. *Required* checks fail the report; *advice* does not.

| Id | Kind | Not ok when |
| --- | --- | --- |
| `build:gc` | required | the fork is active and nothing turns its artifact GC off |
| `build:cargo` | required | Cargo is missing, or the fork is active without an upstream Cargo 1.91+ to fall back to |
| `build:cargo-version`, `build:rustc-version` | required | the version selected in the project (including by `rust-toolchain.toml`) is older than 1.91 |
| `build:cargo-proxy` | advice | rustup is installed but `$CARGO_HOME/bin/cargo` is not its proxy |
| `build:cargo-self-update` | advice | the fork may replace itself unattended |
| `build:target-dir` | required / advice | `CARGO_TARGET_DIR` is empty or cannot be written (required); has a literal `~`, is relative, or is ignored by the fork (advice) |
| `build:rustc-wrapper` | required | a configured rustc wrapper does not exist, which fails every build |
| `build:sccache` | advice | `SCION_SCCACHE` asks for an `sccache` that is not installed |

## The fork: identity and provenance

Checked against primary sources: the fork's GitHub repository, release and tag through the GitHub
API, and its published checksums. The downloaded binary was hashed, never run.

| Claim | Finding |
| --- | --- |
| Repository | `huacnlee/cargo`, a GitHub fork of `rust-lang/cargo` created 2026-10-28; not archived |
| Release | [`v0.103.0-3`](https://github.com/huacnlee/cargo/releases/tag/v0.103.0-3), 2026-12-14, published by the repository's Actions workflow. Not an immutable release |
| Installed binary | `~/.cargo/bin/cargo`, SHA-256 `7fb69a967256a18d20bd02b29ed8f69a2eefdf5eb62044183e18dcc0464b8c8e`: **byte-identical** to the one in the published `cargo-0.103.0-3-aarch64-apple-darwin.tar.gz` (SHA-256 `eb1e618150b4ec32d172fce1bd9db12afc8043accd026a3eb991290a91e70078`, matching the release's `SHA256SUMS`) |
| Commit `6ac1245fa` | **The fork's**, not upstream's: the merge "Merge rust-lang/cargo up to 494d68c2a (#28)" |
| Upstream base | `494d68c2abee814fde2b6de82f633ab99855653a`, upstream `master` on 2026-12-14. So `1.102.0` is a development snapshot, not a Cargo release |
| Patches | 51 commits, 70 files. The main ones: build-unit GC (`build_dir_gc.rs`), shared dependency units (`shared_units.rs`), self-update (`self_update.rs`), locking, fingerprints, target layout, installers |
| Licence | MIT OR Apache-2.0, as upstream: `LICENSE-APACHE`, `LICENSE-MIT` and `LICENSE-THIRD-PARTY` are identical to upstream's (same git blobs). The binary archive contains only `cargo`, without the licence texts |

**What could not be established:**

- *That the binary was built from that source.* There is no build attestation, the signature is
  ad hoc, and it was not reproduced. The checksums sit in the same mutable release as the binary, so
  they show consistency, not independent authenticity.
- *That this platform's binary was tested.* By the release workflow, `aarch64-apple-darwin` is
  cross-compiled on Intel macOS and skips the smoke and GC tests.
- *That the patches are sound.* They were listed, not reviewed.

### It replaces the rustup proxy

`~/.cargo/bin/cargo` is normally rustup's proxy, which starts the Cargo of the selected toolchain. The
fork's installer puts the fork there instead, turns off rustup's self-update and, on macOS, installs a
launchd job that restores the fork. The effects were established in a sandboxed
`CARGO_HOME`/`RUSTUP_HOME` with rustup 1.29.1, local toolchains and a local update server:

| Action | With the proxy | With the fork in its place |
| --- | --- | --- |
| `cargo +<toolchain>` | that toolchain's Cargo | **the fork**, with that toolchain's rustc |
| `rust-toolchain.toml` | that toolchain's Cargo | **the fork**, with that toolchain's rustc |
| `rustup run <toolchain> cargo` | that toolchain's Cargo | upstream Cargo, but a `cargo` *it* starts is **the fork** |
| `rustup which cargo` | what runs | upstream's path, which is **not** what runs |
| `rustup update` with self-update off (the installer's setting) | proxy kept | fork kept |
| `rustup self update`, or `rustup update` with self-update on | proxy kept | **proxy restored, fork gone** (until the launchd job runs; that part was read in its source, not exercised) |

Downloading a real toolchain update was not tested.

The fork also updates **itself**, silently, about once a day. `CARGO_FORK_AUTO_UPDATE=0` stops that.
To pin the audited version, keep that variable set.

## Using upstream Cargo on a host with the fork

For one command, put the toolchain first on `PATH`, so that nested `cargo` calls stay upstream too:

```sh
PATH="$(dirname "$(rustup which cargo)"):$PATH" cargo build
```

To remove the fork and restore the proxy, use its own uninstaller:

```sh
curl -fsSL https://huacnlee.github.io/cargo/install.sh | sh -s -- --uninstall
```

### Verified parity — the whole workspace builds under both

Run at commit `d2f8c2f` on the M1 reference host (8 GB, `CARGO_BUILD_JOBS=4`, rustc 1.98.1 for both),
each Cargo with its own empty artifact store and the registry already downloaded. The steps ran in this
order, so only the first is fully cold and later ones reuse what is there. Every step exited 0.

| Step | Wall, upstream / fork | CPU (user) | Peak RSS, largest process | Disk used |
| --- | --- | --- | --- | --- |
| `check --workspace --all-targets` | 144 s / 331 s | 517 s / 1170 s | 576 / 691 MiB | 809 / 1259 MiB |
| `build -p scion-cli` | 194 s / 80 s | 710 s / 256 s | 756 / 667 MiB | 1520 / 1014 MiB |
| `test -p scion-core -p scion-layout` (243 passed, 0 failed on both) | 34 s / 29 s | 104 s / 93 s | 568 / 540 MiB | 656 / 648 MiB |
| `check -p scion-ios`, `aarch64-apple-ios` | 40 s / 55 s | 84 s / 147 s | 1460 / 1471 MiB | 295 / 558 MiB |
| `check -p scion-android`, `aarch64-linux-android` | 33 s / 37 s | 110 s / 123 s | 313 / 364 MiB | 73 / 128 MiB |
| `check -p scion-web -p scion-wasm-abi`, `wasm32-unknown-unknown` | 43 s / 43 s | 132 s / 141 s | 598 / 635 MiB | 107 / 156 MiB |
| **All six** | 489 s / 576 s | 1657 s / 1930 s | | 3640 / 3738 MiB in the artifact stores |

- **The fork was slower here from cold.** It fully compiles shared dependencies even for `check` (388
  units compiled, against 98), which the `build` after it then reuses. For those two steps together,
  upstream took 338 s and the fork 412 s. The fork's intended gain, sharing between projects, is not
  what this measures.
- **Which Cargo ran:** the process list was sampled every 0.3 s and every `cargo` found through `PATH`
  was recorded. Each run used only its own Cargo, and no build started a nested `cargo` through `PATH`.
- **Precision:** one run per step on a shared machine (load average 4 to 8), so small differences mean
  nothing. The upstream `check` and `build` rows are from a second cold pass, the other upstream rows
  and the 3640 MiB from the first. Other runs of the cold `check` took 148 s and 328 s; an earlier upstream `build` took 269 s
  under a load of up to 12. Disk is the change in free space, which other work can disturb.
- **Scope:** the cross targets were checked, not linked or run. The `scion-cli` tests ran on the fork
  only.
- Upstream prints one `unused config key build.gc` warning, from this repository's own config.

## What the fork changes

### 1. Artifact layout

```
~/.cargo/targets/<workspace>-<hash>/<profile>/      # intermediates for one workspace
~/.cargo/targets/shared-deps/<triple>/<profile>/…   # dependency artifacts shared across projects
<project>/target/<profile>/                         # final artifacts only (no deps/ directory)
```

`scion storage inspect` reports both roots.

#### What every edit leaves behind

The fork names the directory of a unit after the content of its sources, so each edit adds a full new
set of libraries and test programs next to the old one. Upstream Cargo overwrites them. The
`incremental` directories do not grow this way. In this repository a one-line edit in `scion-cli` and a
build leave about 120 MiB, and one in `scion-layout`, on which 20 crates depend, 0.9 to 1.7 GiB.
`scion-cli` alone had 663 unit directories, 7.9 GiB, before they were cleared.

Every `scion` command that builds holds the [build lock](#concurrency-hazard--and-the-lock-that-closes-it-for-scion).
At most once an hour, before it releases the lock, it removes from the build directory of its
workspace:

1. units that a newer one replaced: the same package, target, profile, features, flags and checkout,
   with only the sources different (or those of a workspace dependency), and older than an hour;
2. if the directory is still above `scion storage budget --build-gb` (20 GiB, `0` turns all of this
   off), the least recently used units until it is not.

It does not do this when a test or program that Cargo runs from that build directory started it: Cargo holds
no lock then and still needs its units for the doctests. The next build does it instead.

`scion storage clean --build` does the same at once and without the one-hour rule, and `--dry-run`
shows what would go. Neither touches release profiles, finished programs, `shared-deps`, or a profile
Cargo is building in. Going back to an earlier version of a file may compile that crate once more.
The look takes 0.7 s for 490 unit directories and 3.4 s for 1,840 (debug build of `scion`, M1); within
the hour a command only reads when the last one was.

Units of one crate share the object files that an edit did not change: hard links to one file, which the
incremental cache may name too. The size of a directory is therefore less than the sum of its units: here
27.6 GiB, not 37.1. `scion storage` and `scion cache` count such a file once, and as freed only when its
last name goes, so `--dry-run` says what the disk will gain.

`scion storage preflight` predicts one full build from the newest unit of each crate and leaves out what a
cleanup would remove. It exits with 1 if that build may not leave the reserve free (`scion storage budget
--min-free-gb`, 10 GiB by default). `scion dev`, `deploy` and `ship` do not ask it: call it first where a
full disk would hurt.

#### A reserve that is kept, not asked for

`preflight` only answers. A loop that calls `cargo` itself gets neither that answer nor the cleanup: on
2026-12-26 about 4,000 test builds of changed copies of one screen wrote 49.7 GiB of units nobody
used again and left 0.1 GiB free. `scion storage guard` runs a command under the reserve:

```
scion storage guard --batch --clean --log guard.jsonl -- cargo test --test accept
```

It refuses with exit code 75, before anything starts, if the free disk cannot be measured, if the
command is projected to leave less than the reserve, or at these levels:

| Free disk | With a 10 GiB reserve | Behaviour |
|---|---|---|
| 3 times the reserve or more | 30 GiB | `normal` |
| 2 to 3 times | 20–30 | `monitor`: everything runs |
| 1.5 to 2 times | 15–20 | `pause`: `--batch` is refused, a single build is not |
| 1 to 1.5 times | 10–15 | `suspend`: nothing new starts |
| below the reserve | under 10 | `stop`: nothing starts, and what runs is ended |

While the command runs the free disk is read every second. Below the reserve the guard ends the
command with everything it started and exits with 75; otherwise it exits with the command's own code.
`--clean` removes replaced units first if that is what it takes to start, and again afterwards.
`--need-gb` replaces the estimate, `--min-free-gb` can raise the reserve but not lower it, and `--log`
appends one JSON line per run with the free disk before, at its lowest and after. Tests reach the limits
with `SCION_STORAGE_SIMULATED_FREE`, a file with a number of bytes: the free disk counts as at most that,
so it cannot be used to get past a full disk. `scion storage budget --min-free-gb` does lower the
reserve; that is the owner's setting.

The guard only sees what is started through it. **`cargo` called directly has no reserve**, whether by name in a
shell or by its full path (`~/.cargo/bin/cargo`), and the same holds for an editor or another project. Scion does
not change the Cargo installation to close this. A script that builds in a loop should start itself under the
guard, or put a small `cargo` that calls the guard first in its own `PATH`; the full path avoids that one too.
`scion dev`, `deploy` and `ship` check the budget themselves before they build, but do not watch it afterwards.

Without a network, `scion dev` goes on: when Cargo fails because the registry is out of reach, the session
runs it again with `--offline`, which resolves from the local registry (a fresh app without a lockfile too),
and says so once. Everything a session needs is in that registry after one build with a network. The
whole session was run that way on 2026-12-25: a new app, the first build, three edits delivered.

Worktrees and clones of a repository share the directory. `.cargo-checkout` in a unit names the checkout
that *built* it, and units of different checkouts never replace each other. A checkout that reused a
unit left no trace, so it may compile once more after the other one moved on, and then has its own.
Up to 2026-12-24 this document said that superseded units could not be told apart. File times and
`.cargo-checkout` cannot do it; the fingerprints Cargo stores in each unit can.

#### Build roots nobody needs any more

A root outlives its project: deleting the project or its worktree leaves `~/.cargo/targets/<name>-<hash>`
behind, and the hash does not say whose it was. Every build that takes Scion's build lock therefore
writes a record in `~/.scion/origins` with the root, the workspace and the repository.

```
scion storage reclaim [--days 7] [--json]     # lists every root and linked worktree; deletes nothing
scion storage reclaim --apply                 # deletes what is still `reclaimable`
```

Each entry has one state and one reason:

| State | Meaning |
| --- | --- |
| `reclaimable` | Its recorded workspaces (and their repository) no longer exist; or it is an idle `scion verify` harness; or it is the development output of a finished worktree. |
| `protected` | A workspace or its repository exists, or it is `shared-deps`, a release build, or holds a possible signing file. For a worktree: uncommitted changes, unmerged commits, a Git lock, or use in the last `--days` days. |
| `active` | A build is running in it, or a process has a file or its working directory in it. |
| `unknown` | Nothing proves whose it is: no record, a link, entries Cargo did not make, a volume that is not mounted, or a repository with an `origin`, whose other clones share the root. |

A worktree is finished when it is clean and its commits are in the default branch or in the branch
the main checkout is on. Only `debug` and `*-deploy` directories under its `target/` go. The checkout
stays, and the command to remove it is printed.

`--apply` takes the store lock, judges every entry again, takes Cargo's locks and looks for open files
with `lsof`, both before and after it moves the directory aside. Roots from before the record existed
are `unknown` until something builds them through `scion`. `scion storage inspect` also lists models,
Android system images, virtual devices, `sccache` and `ccache`; no command deletes them.
`scion storage duplicates` lists identical model files (same size, same SHA-256) and deletes nothing.

`scion verify` builds its harness in `~/.scion/cache/verify/<n>`. Runs one after another reuse the
same directory and so the same root; runs at the same time get one each. The harness starts from the
project's own `Cargo.lock`, so an app is audited in the versions it ships with, and takes what only the
harness needs from the framework's. The project keeps what came of it in `target/scion-verify/`.

**The fork ignores `CARGO_TARGET_DIR`**, `--target-dir` and `build.target-dir`: it warns and builds
into `<workspace>/target`. Scion used to look for its artifacts in `~/.scion/cache/target/v<version>`
regardless. `ScionCargoRunner` and the Xcode build phase now ask Cargo for the directory (`cargo
metadata`), so they find the artifacts under either.

### 2. Automatic build-unit GC (disabled by Scion)

The fork garbage-collects "stale" build units during an ordinary build, **without scoping the sweep
to the triple being built**. This was measured destroying cross-target artifacts. Full incident
record: [`RSI_BUILD_GC_INCIDENT.md`](RSI_BUILD_GC_INCIDENT.md). It is turned off in two places:

- `scion new` writes `[build.gc] enabled = false` to `.cargo/config.toml`, only when the active Cargo
  is the fork. Upstream would warn about the unknown key on every command.
- Every build through `ScionCargoRunner` sets `CARGO_BUILD_GC_ENABLED=false` on the fork, which
  upstream never sees. This covers a project created on an upstream host.

#### The fork's own way to remove superseded units

With `build.gc.enabled = true` and `build.gc.frequency = "never"` each build removes only the units it
has replaced and that no other checkout has used. In an experiment that kept two versions of four, and
two worktrees both stayed fresh. Its source returns before it looks at other projects. Scion leaves
this off: it needs the switch this section turns off, it was tried on a toy workspace only, and units
from before the switch have no such records. Scion does it [itself](#what-every-edit-leaves-behind).

### 3. Configuration keys

The fork documents its keys in its README and `config.schema.json`; an earlier version of this
document said it did not. Under `[build.gc]`: `enabled`, `frequency` (default one hour; `"always"`,
`"never"`), `max-unused`, `max-size`, `shared-max-unused`, `shared-max-size` and `projects-max-size`.
`build.gc` is a table, so setting it to a bool is a hard error. Each also works as an environment
variable, such as `CARGO_BUILD_GC_ENABLED`.

## Moving a project between hosts

| Created on | Built on | Result |
| --- | --- | --- |
| upstream | upstream | no fork-only configuration, no warning |
| fork | fork | GC off through the project's config |
| fork | upstream | builds; one `unused config key` warning, and the lines can be deleted |
| upstream | fork | builds; GC off for `scion` commands. **A bare `cargo build` still runs the GC** until the guard is added: `scion doctor` fails `build:gc` and prints the command |

All four combinations were run with the real `scion` binary in a sandboxed `CARGO_HOME`: `scion new`,
then `cargo build --workspace` (exit 0 in each), then `scion doctor --json`, which failed `build:gc` for
upstream → fork only. In that project, with a deliberately aggressive GC setting, `scion check` deleted
nothing, while a bare `cargo check` removed 177 build units (979.5 MiB).

## Is the shared dependency store safely isolated?

**Yes, by construction.** Verified on disk: the store is keyed by triple, then profile, then a
per-unit hash. One crate legitimately carries several hashes for different feature/metadata
variants:

```
shared-deps/debug/build/serde/{d69328c9…, e692295f…, f2e761c8…}   # 3 isolated variants
shared-deps/release/build/serde/52d818aa…
shared-deps/aarch64-apple-ios/release/build/serde/…
```

Debug and release never share a directory, nor do host and cross targets, and feature-set variants
of the same crate version are separated by hash. No evidence was found of incompatible artifacts
being reused across builds.

## Risk assessment

| Risk | Severity | Status |
| --- | --- | --- |
| Destructive cross-target GC | **was high** | Mitigated — disabled in `.cargo/config.toml` and by `ScionCargoRunner`, asserted by `scion doctor`. Direct `cargo` calls in `scion-cli` run under the build lock, which turns it off too |
| Fork replaces the rustup proxy | medium | Detected by `build:cargo-proxy`; effects and removal documented above |
| Fork updates itself unattended | medium | Detected by `build:cargo-self-update`; off with `CARGO_FORK_AUTO_UPDATE=0` |
| Fork binary not provably built from its source | medium | **Open** — nothing published allows it. Use upstream Cargo where that matters |
| Shared-dep cross-contamination | low | Verified isolated |
| Loss of fork ⇒ loss of builds | low | Upstream fallback installed and documented above |

## Standing requirement

Scion must keep building on upstream Cargo. The fork is an optimisation, never a dependency:

- no Scion build may depend on `~/.cargo/targets` paths (`scion storage` only measures and cleans them);
- artifact locations come from Cargo, never from an assumption about its layout;
- no Scion feature may require a `build.gc` / `build.build-dir` key to exist;
- `scion doctor` must keep failing when the fork is used without an upstream fallback present.

## Build profiles — measured, and why there are only three

Every additional Cargo profile materialises a **complete duplicate artifact set** for the crates
it covers. Measured on the 8 GB M1 reference host (`CARGO_BUILD_JOBS=4`):

| Measurement | Value |
| --- | --- |
| Host `dev` artifact root, whole workspace | 4.4 GB (3.4 GB of it incremental cache); since 2026-12-24 2.9 GiB (1.7 GiB) after a clean build, [see below](#what-the-dev-profile-costs-setting-by-setting) |
| `wasm32-unknown-unknown` `dev` root | 759 MB |
| Materialising one cold profile for **a single crate's lib** (`scion-core`, `ios-deploy`) | 87 MB in the profile root, 520 MB total disk delta |
| `dev` incremental rebuild after a one-line edit | 2.55 s, 359 MiB peak RSS |
| Same crate, cold at `opt-level = 2` (`ios-deploy`) | 10.83 s, 389 MiB peak RSS |

A profile set covering the whole workspace is therefore GB-scale per profile. Four extra
profiles would cost more than the configured 10 GiB free-disk reserve while duplicating
behaviour the three existing profiles already provide:

| Proposed | Already provided by | Evidence |
| --- | --- | --- |
| Preview | `dev` (`opt-level = 0`, deps at `1`, `incremental = true`) | fastest measured edit-rebuild at 2.55 s |
| Dev | `dev` — identical settings | a second profile would be a pure duplicate artifact set |
| Diagnose | `ios-deploy` (inherits `dev`, so it keeps `debug_assertions` and `debug = "line-tables-only"`, at `opt-level = 2`) | symbolicatable **and** fast enough on device |
| Ship | `release` (`opt-level = "z"`, thin LTO, one codegen unit, `strip = "symbols"`, `panic = "abort"`) | the profile `SCION016` [audits](IOS_DEPLOY.md#release-binary-policy-scion016) |

`[profile.ios-deploy]` is retained unchanged: nothing measured here beats it for its purpose, and
it is the only profile that is both optimised and symbolicatable (`release` strips symbols, so it
cannot symbolicate a crash).

### What the `dev` profile costs, setting by setting

`cargo test --workspace --no-run` after `cargo clean`, with the dependencies already built, then a
one-line edit in `scion-layout` and the same build again, twice (2026-12-24, fork `0.103.0-5`):

| `dev` with | Clean build | of it incremental | Each edit adds | Build after an edit |
| --- | --- | --- | --- | --- |
| **the repository's settings** | 2,951 MiB | 1,762 MiB | 1,698 and 946 MiB | 21 and 21 s |
| no debug information | 2,423 MiB | 1,443 MiB | 1,502 and 808 MiB | 22 and 22 s |
| `CARGO_INCREMENTAL=0` | 1,380 MiB | none | 1,076 and 1,076 MiB | 39 and 43 s |
| neither | 994 MiB | none | 811 and 810 MiB | 35 and 35 s |

- **Debug information stays.** Without it a clean build is 18% smaller and an edit takes as long, but a
  crash loses its function names and lines.
- **The incremental cache stays for development**, where it halves the build after an edit. For one full
  run from nothing it only takes space, so set `CARGO_INCREMENTAL=0` there, as continuous integration
  does.
- **The same build used to write 5,002 MiB.** The layout pass was generic over the text measurer, so every
  test and app compiled all of taffy again
  ([0027](../ai/knowledge/0027-layout-engine-in-every-program.json)). Before you make a public function
  generic that passes a closure to a library, look at what it adds to each program that calls it.

### Two fork storage behaviours this exposed

1. `cargo clean --profile <name>` removes the workspace profile root but **leaves**
   `~/.cargo/targets/shared-deps/<name>/` in place. Reclaiming a profile fully needs both.
2. The incremental cache is large, 1.7 GiB for this workspace after a clean build and 4.3 GiB with checks,
   Clippy and other features, but does not grow with each edit: it holds one session per crate and way
   of compiling it. This document used to say that it is what grows;
   [the units are](#what-every-edit-leaves-behind). It is pure cache, so
   `scion storage clean --cargo` removes it when space is short, and `[profile.dev.package."*"]` sets
   `incremental = false` for dependencies. That command removes only non-release incremental caches
   whose Cargo lock it can take, and never deletes a project's root by its name.

### Concurrency hazard — and the lock that closes it for Scion

Cargo releases its own build lock when compilation ends, before it executes the test binaries it
built. Anything that deletes or replaces those binaries in between surfaces as:

```
error: test failed, to rerun pass `-p <pkg> --test <target>`
Caused by:
  could not execute process `.../<target>-<hash>` (never executed)
Caused by:
  No such file or directory (os error 2)
```

with **no `test result:` line at all**.

**What deletes them.** This section used to blame an overlapping `cargo clippy --all-targets`. That
explanation did not hold up. `scripts/build-lock-collision.py` overlaps the two commands in a
fixture workspace with a private `CARGO_HOME`:

| Condition | Runs | Runs that lost test binaries |
| --- | --- | --- |
| Raw clippy and test overlapping (edited, clippy after tests start, nested build, idle-looking root) | 70 | 0 |
| Same four, through `scion build-lock run` | 70 | 0 |
| Raw `cargo test` alone, one test builds another project, idle-looking root | 20 | **20** |
| Same, with `CARGO_BUILD_GC_ENABLED=false` passed on | 20 | 0 |
| Same, through `scion build-lock run` | 20 | 0 |

The zero in the second row is therefore no evidence for the lock; the last three rows are the ones
that discriminate. Earlier variants (warm, two workspaces, 30 crates, `| head -1`, upstream Cargo
1.100.1) never reproduced a clippy/test collision either.

The proven deleter is the fork's `build.gc`. At the end of a build it removes the whole artifact
root of any *other* project it considers idle for 7 days (kept at 6.9, deleted at 7.1).
`[build.gc] enabled = false` does not prevent that: it applies to the workspace being built, not to
builds of other projects. Nor does recent use: roots whose files were 8 days old were deleted right
after a warm `cargo test`, and right after a clippy run that compiled. A test that builds a project
of its own, as `plugin_tests` does, can therefore delete the binaries still waiting to run.

The recorded incident of 2026-12-22 fits this: every target up to and including `plugin_tests`
ran, and every loss came after it. The link is **inferred**. That root had been used within the
hour, and why it would have looked idle is unexplained.

**What Scion does.** Every `scion` command and MCP tool that writes Cargo artifacts holds one lock
for the whole compile *and* run, and starts Cargo with `CARGO_BUILD_GC_ENABLED=false` unless the
environment already sets it. `.cargo/config.toml` passes the same setting to builds started by this
repository's own tests. With that cleanup off, only `scion storage`, `scion cache`, `scion gc`
and the [hourly cleanup](#what-every-edit-leaves-behind) bound disk use.

- *Scope.* A build locks its workspace, its target directory and its repository exclusively. The
  repository counts because the fork gives linked worktrees, and clones with the same `origin`, one
  artifact root; no loss between checkouts was observed, but the store is shared. They queue even on
  upstream Cargo. Unrelated projects build in parallel, holding the machine-wide store lock shared.
- *Cleanup.* `scion storage clean`, `cache prune`, `clean` and `gc` take the store lock exclusively:
  they wait for every Scion build, and no Scion build starts during them. Inside a build they refuse.
- *Mechanism.* Kernel advisory locks on files in `~/.scion/locks`, released however the holder dies.
  Children do not inherit them. If `scion` is killed but its compilers survive, their recorded
  process group still counts as a running build. Stale records are reported as stale. Processes that
  a finished command leaves in its process group keep the root busy until they end.
- *Nesting.* Children inherit a token, honoured only while the matching holder still has the lock.
  Commands started side by side under one holder (for example two recipes of
  `scion build-lock run -- make -j2`) inherit the same token and do not exclude each other; run them
  one after another, or give each its own `scion build-lock run` outside a common holder.
- *Cancellation.* SIGINT, SIGTERM or SIGHUP to `scion`, and an MCP cancel or disconnect, end the
  build's process group: SIGTERM, then SIGKILL after 3 s. A SIGHUP that is already ignored, as under
  `nohup`, stays ignored.
- *Cost.* 47 ms per operation (median of 50, M1), of which `cargo metadata` is 28 ms and
  `git config` 11 ms.

**For scripts and other tools** (Daedalus, CI, editor tasks):

```
scion build-lock run [--dir <path>] [--timeout <secs> | --no-wait] [--json] -- cargo test
scion build-lock status [--dir <path>] [--json]
```

`run` passes output and the exact exit status through. Exit **75** means the lock stayed busy, and
`--json` then describes the holder. A command that itself exits 75 is indistinguishable by code
alone. Waiting is unlimited by default; `SCION_BUILD_LOCK_TIMEOUT` sets a limit in seconds for every
`scion` command. If Cargo cannot describe the project, the command fails with exit code 1 instead of
locking a guess. Under a terminal, the command's stdin is `/dev/null`.

**Not protected.** Raw `cargo`, IDEs and rust-analyzer do not take this lock. They can overlap a
Scion build, and a raw build in a project without the guard can still delete another project's
idle-looking root, including one Scion is using. Setting `[build.gc] enabled = false` in
`~/.cargo/config.toml` closes that for the whole machine; Scion does not edit that file. Also
outside the lock:

- a child that leaves its process group (`setsid`);
- the generated Xcode build script, when no `scion` with `build-lock` is on Xcode's `PATH`;
- repository scripts that call `cargo` directly.

`scion build-lock status --dir <path>` reports `cargo_lock_held`: whether some process, raw Cargo
included, holds Cargo's own lock in that project's target directory at that instant. It is true while
Cargo compiles, false while test binaries run, and can change immediately, so it is a diagnostic, not
an exclusion.

Raw gates should still run clippy and tests one after another, and should redirect output to a file
rather than pipe it into `head`.

## Open closure items

These were raised during the SCION-BUILD-02.1 audit. They stay open until
each has its own evidence, so nothing downstream treats them as settled. Rows closed since keep their
evidence here.

| Item | Status | What closing it needs |
| --- | --- | --- |
| Actual upstream Cargo fallback execution | **closed** on macOS (2026-12-22) | The whole workspace, the `scion` binary, the core and layout tests and all three cross targets build on upstream Cargo 1.98.1, with no fork process seen in any of those builds ("Verified parity"). Not run on Linux or Windows. |
| Cargo fork provenance and licensing | closed as far as public evidence allows; one part open | Release, checksum, commit, upstream base, patches and licence were verified above. **Open:** that the binary was built from the tagged source. Closing that needs a build attestation from the fork, or a reproduced build. |
| Safe new-project configuration | **closed** on macOS (2026-12-22) | `scion new` writes the `[build.gc]` guard only when the active Cargo is the fork, and all four origin/host combinations build ("Moving a project between hosts"). The one unsafe case, a bare `cargo` on the fork in a project created on upstream, is reported by `build:gc`. Not run on Linux or Windows. |
| Optional sccache policy | **closed** on macOS (2026-12-22) | Off by default; `SCION_SCCACHE=1` turns it on. Run with real sccache 0.22.0 and a private cache, on a tiny crate through `scion check`: 0 compile requests by default, 7 with the opt-in, still 7 after unsetting it, and still 7 with the opt-in but an empty `RUSTC_WRAPPER`. With the opt-in and no sccache installed the build runs without it and `build:sccache` says so. Whether it pays off was not measured again here. |
| Atomic build coordination | closed for Scion-managed operations | `scion build-lock` and every artifact-writing `scion` command and MCP tool share one atomic lock, which cleanup also takes ("Concurrency hazard" above; `ai/knowledge/0003-atomic-build-coordination.json`). Raw `cargo`, IDEs and rust-analyzer remain unprotected, and the trigger of the original incident is inferred, not proven. |
