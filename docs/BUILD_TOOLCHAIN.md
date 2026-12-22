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
