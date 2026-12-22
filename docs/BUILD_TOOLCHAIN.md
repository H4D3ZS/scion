# Build toolchain audit — the Cargo fork Scion builds with

Scion currently builds with a **fork** of Cargo rather than upstream Cargo. This document records
exactly what that fork is, what Scion relies on it for, how isolated its shared artifact store is,
and how to fall back to upstream. It exists because the framework must not quietly become dependent
on an unmaintained or unverifiable external compiler fork.

Audited 2026-12-22 (SCION-BUILD-02 Phase 7) on `aarch64-apple-darwin`.

## Identity and provenance

| Field | Value |
| --- | --- |
| Reported version | `cargo 1.102.0 (6ac1245fa 2026-12-14) (huacnlee/cargo 0.103.0-3)` |
| Upstream base | Cargo 1.102.0 |
| Commit hash | `6ac1245fa44d997bfa6fcb61c2c33a657c75717a` (2026-12-14) |
| Project page | <https://huacnlee.github.io/cargo/> |
| Installed at | `~/.cargo/bin/cargo` (38,444,720 bytes, Mach-O arm64) |
| License | Cargo is dual MIT / Apache-2.0; a fork inherits those terms. **Not independently verified against the fork's own repository in this audit.** |

### Installation shadows rustup

`~/.cargo/bin/cargo` is a **real 38 MB binary**, not a rustup shim (for comparison,
`~/.cargo/bin/rustc` is a 6-byte shim). Because `~/.cargo/bin` precedes the rustup toolchain on
`PATH`, a bare `cargo` resolves to the fork, while rustup itself still reports upstream:

```console
$ rustup which cargo
/Users/…/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo
```

Consequence: the fork was placed into a directory rustup manages. A `rustup self update` or a
reinstall of the `cargo` component can overwrite it, so **fork installation is not durable** and is
not reproducible from anything checked into this repository.

## Upstream fallback — available today

Upstream Cargo is installed and usable with no extra downloads:

| Toolchain | Version |
| --- | --- |
| `stable` | 1.98.1 |
| `1.100.1` | 1.100.1 |
| `1.99.1` | 1.99.1 |
| `beta` | 1.101.0-beta.5 |
| `nightly` | 1.102.0-nightly |

Fall back explicitly with either of:

```sh
rustup run stable cargo build          # upstream cargo, same toolchain rustup reports
~/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo build
```

`scion doctor` now asserts this: the `build:cargo` check fails if the fork is in use and **no**
upstream fallback is installed.

### Verified parity — a scaffolded project builds under both

A fresh `scion new` project was built with each implementation, from the same source tree:

| Implementation | Result | Wall time | Notes |
| --- | --- | --- | --- |
| Fork `1.102.0` (huacnlee `0.103.0-3`) | `Finished dev profile` | 13.87 s | artifacts split into `~/.cargo/targets` |
| Upstream `cargo 1.98.1` | `Finished dev profile` | 17.88 s | one cosmetic warning, build succeeds |

The only behavioural difference upstream is a diagnostic:

```
warning: unused config key `build.gc` in `.../.cargo/config.toml`
```

Upstream ignores unknown config keys, so the fork-only GC guard is inert rather than fatal
there. `scion new` still only writes that guard when the active Cargo actually sweeps artifacts
(`scaffold::cargo_gc_guard`), so upstream-only hosts get a clean config and no warning.

## What the fork changes, and what Scion relies on

### 1. Split artifact layout (relied upon implicitly, not by API)

The fork separates intermediates from final artifacts:

```
~/.cargo/targets/<workspace>-<hash>/<profile>/      # intermediates for one workspace
~/.cargo/targets/shared-deps/<triple>/<profile>/…   # dependency artifacts shared across projects
<project>/target/<profile>/                         # final binaries only (no deps/ directory)
```

This is why a Scion project `target/` holds binaries but no `deps/`, and why the machine-wide
dependency cache lives outside `~/.scion` entirely. `scion storage inspect` reports both roots.

**Scion does not call any fork-specific API** — it only sets `CARGO_TARGET_DIR` and `RUSTC_WRAPPER`,
both of which are upstream features. Under upstream Cargo the layout reverts to the classic
`target/<profile>/deps/` shape and everything still builds; only cross-project dependency sharing is
lost. Nothing in Scion parses these paths, so the fallback is behavioural, not structural.

### 2. Automatic build-unit GC (actively disabled — see `.cargo/config.toml`)

The fork garbage-collects "stale" build units during an ordinary build, **without scoping the sweep
to the triple being built**. This was measured destroying cross-target artifacts and is disabled
repository-wide. Full incident record: [`RSI_BUILD_GC_INCIDENT.md`](RSI_BUILD_GC_INCIDENT.md).

### 3. Configuration schema (undocumented upstream; probed empirically)

| Key | Type | Notes |
| --- | --- | --- |
| `build.gc` | table | Setting it to a bool is a hard error (`invalid configuration for key build.gc`) |
| `build.gc.enabled` | bool | Accepted. The kill switch Scion sets to `false` |
| `build.gc.frequency` | duration string | Accepted (`"N seconds/minutes/days/weeks/months"`) |
| `build.gc.max-age` | — | **Rejected** (`unused config key`), despite being the intuitive name |
| `build.build-dir` / `CARGO_BUILD_BUILD_DIR` | path | Present in the binary; this is also an upstream (unstable) feature |

These were determined by probing the binary's accepted/rejected config keys, because the fork
publishes no schema reference. Any of them may change between fork releases without notice.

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
| Destructive cross-target GC | **was high** | Mitigated — disabled in `.cargo/config.toml`, asserted by `scion doctor` |
| Fork install overwrites a rustup-managed path and is not reproducible | medium | **Open** — no pinned install procedure in this repo |
| Undocumented, probe-derived config schema may change silently | medium | **Open** — mitigated only by `scion doctor` detecting the GC state |
| Fork maintenance / supply-chain provenance not independently verified | medium | **Open** — binary origin, signature and license text not audited here |
| Shared-dep cross-contamination | low | Verified isolated |
| Loss of fork ⇒ loss of builds | low | Upstream fallback installed and documented above |

## Standing requirement

Scion must keep building on upstream Cargo. The fork is an optimisation, never a dependency:

- no Scion code may read, write or parse `~/.cargo/targets` paths directly;
- no Scion feature may require a `build.gc` / `build.build-dir` key to exist;
- `scion doctor` must keep failing when the fork is used without an upstream fallback present.

## Build profiles — measured, and why there are only three

Every additional Cargo profile materialises a **complete duplicate artifact set** for the crates
it covers. Measured on the 8 GB M1 reference host (`CARGO_BUILD_JOBS=4`):

| Measurement | Value |
| --- | --- |
| Host `dev` artifact root, whole workspace | 4.4 GB (3.4 GB of it incremental cache) |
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
| Ship | `release` (`opt-level = "z"`, thin LTO, one codegen unit, `strip = "symbols"`, `panic = "abort"`) | the profile `SCION016` audits for App Store 2.5.2 |

`[profile.ios-deploy]` is retained unchanged: nothing measured here beats it for its purpose, and
it is the only profile that is both optimised and symbolicatable (`release` strips symbols, so it
cannot symbolicate a crash).

### Two fork storage behaviours this exposed

1. `cargo clean --profile <name>` removes the workspace profile root but **leaves**
   `~/.cargo/targets/shared-deps/<name>/` in place. Reclaiming a profile fully needs both.
2. The incremental cache grows very fast — 3.4 GB across the workspace, and ~600 MB regrows
   within a handful of builds after a clean. It is pure cache, which is why
   `scion storage clean --cargo` targets it first and `[profile.dev.package."*"]` sets
   `incremental = false` for dependencies.

### Concurrency hazard — cargo invocations are not mutually exclusive here

Two concurrent cargo invocations against the shared workspace root were observed to **not**
serialise (no `Blocking waiting for file lock` message), and `cargo clippy --all-targets`
occupies the same unit artifact slots as `cargo test` while emitting metadata only — no linked
test executable. An overlapping clippy run therefore deletes the test binaries a test run is
about to execute, which surfaces as:

```
error: test failed, to rerun pass `-p <pkg> --test <target>`
Caused by:
  could not execute process `.../<target>-<hash>` (never executed)
Caused by:
  No such file or directory (os error 2)
```

with **no `test result:` line at all**. Gates must therefore run `cargo clippy --all-targets` and
`cargo test` strictly one after another, and long cargo invocations must never be piped into an
early-exiting filter such as `head` — the shell command returns while cargo is still writing
artifacts, so the next command races it. Redirect to a file and filter the file instead.
Scion tooling that shells out to cargo should consult `cache::build_is_active()` /
`scion storage preflight` rather than assuming mutual exclusion.
