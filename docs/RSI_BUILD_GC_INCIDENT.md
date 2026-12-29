# Build-intelligence entry 001 — Cargo fork `build.gc` deletes cross-target artifacts

> **Historical.** Superseded by [`BUILD_TOOLCHAIN.md`](BUILD_TOOLCHAIN.md). `enabled = false` does not
> protect a project from other projects' builds.

The first verified entry in Scion's build-intelligence record. It documents a measured defect in the
build environment, the remediation, and the regression test that keeps it fixed.

This is a knowledge record for diagnosis and future reasoning. It is **not** authorization for
autonomous framework modification: every remediation below was applied under explicit owner
approval, and any future change proposed from this record is subject to the same review,
regression and benchmark gates.

- **Discovered:** 2026-12-22 (SCION-BUILD-01 Phase 1 baseline audit)
- **Remediated:** 2026-12-22 (SCION-BUILD-02 Phase 1)
- **Severity:** high — silent data loss of build artifacts, plus a large recurring compile penalty
- **Component:** build environment (`huacnlee/cargo` fork), not Scion source

## Symptoms

As reported before the cause was known:

- iOS, Android and wasm artifacts disappear from `target/` without any command having been run
  against those targets.
- `scion check --strict` reports `release_binary_audit skipped — no iOS release binary under
  target/aarch64-apple-ios/release`, even though a release build succeeded earlier.
- The `scion` CLI binary vanishes from `target/debug/` and the next command that needs it triggers a
  multi-minute rebuild.
- Total `target/` size is implausibly small for the number of targets built, which masks the problem
  as "good disk hygiene" rather than artifact loss.

## Reproduction

On the fork (`cargo 1.102.0 … huacnlee/cargo 0.103.0-3`), with artifacts present for several
triples and no `[build.gc]` configuration:

```sh
du -sh target/*                       # record wasm / ios / android / debug sizes
cargo build -p scion-core --lib       # a host-only build of one small crate
du -sh target/*                       # compare
```

Observed on a build that touched nothing but the host triple:

```
Cleaned 12 stale build units, 207.0MiB freed (build.gc)
```

| Path | Before | After |
| --- | --- | --- |
| `target/` total | 389 MB | 182 MB |
| `target/debug/scion` (CLI) | 61 MB | **deleted** |
| `target/wasm32-unknown-unknown` | 80 MB | 4.0 KB |
| `target/aarch64-apple-ios` (incl. `release/`, `ios-deploy/`) | 18 MB | 4.0 KB |
| `target/aarch64-linux-android/debug` | 47 MB | 0 B |

## Confirmed root cause

The fork runs an automatic build-unit garbage collector during an ordinary build and **does not
scope the sweep to the triple being built**. Units for every other target are judged "stale" by age
and removed.

The artifacts are **deleted, not relocated**. Verified by absence: after the sweep, no
`aarch64-apple-ios`, `aarch64-apple-ios-sim` or `wasm32-unknown-unknown` directory exists anywhere
under the fork's own store at `~/.cargo/targets`. Only the host triple survives there.

This also explains why the problem is easy to misread: the fork keeps intermediates in
`~/.cargo/targets/<workspace>-<hash>/` and only final binaries in `target/`, so a project `target/`
that holds no `deps/` looks normal — and a swept `target/` looks merely tidy.

## Affected configurations

- Any workspace built with `huacnlee/cargo` where `[build.gc] enabled` is unset (the default).
- Independent of `CARGO_TARGET_DIR` / `SCION_LOCAL_TARGET`: the sweep follows whichever target
  directory is in use.
- Worst impact on multi-target projects — which is every Scion project, since iOS, Android, wasm and
  host artifacts coexist by design.

## Measured penalty

| Measurement | Value |
| --- | --- |
| Artifacts destroyed by one host build | 207 MB across 4 triples |
| Rebuild cost of the evicted `scion` CLI alone | **150.62 s** wall, 740 MiB peak RSS |
| Relink of the same CLI when artifacts are preserved | **5.23 s** |
| Incremental rebuild, one-line edit (unaffected) | 0.90 s |

The sweep trades a modest amount of disk for a large, *recurring* amount of CPU, and it silently
invalidates platform artifacts that the triggering build never touched.

## Validated remediation

Committed in the repository so every developer inherits it — `.cargo/config.toml`:

```toml
[build.gc]
enabled = false
```

Config schema determined by probing the binary (the fork publishes no reference):

| Key | Result |
| --- | --- |
| `build.gc.enabled = false` | **accepted** — the kill switch |
| `build.gc.frequency = "N days"` | accepted |
| `build.gc.max-age = "…"` | rejected (`unused config key`) |
| `build.gc = false` | hard error — it is a table, not a bool |

Verified after remediation: **12 consecutive host and wasm builds produced zero `build.gc` output
and zero artifact churn**, with the Android `.so` byte-identical by SHA-256 throughout.

Because disabling the GC removes the fork's only automatic bound on disk, it was paired with
deliberate storage management rather than left unbounded: `scion storage inspect|clean|budget`, a
minimum free-disk reserve, and a capped `sccache` (`SCCACHE_CACHE_SIZE`, which otherwise defaults to
10 GiB).

## Regression tests

| Test | Guards |
| --- | --- |
| `storage::tests::gc_disabled_detected_as_table_and_dotted_key` | the kill switch is recognised in both `[build.gc]` and dotted form |
| `storage::tests::gc_enabled_or_absent_is_not_mistaken_for_disabled` | a commented-out or differently-tabled `enabled = false` never counts as protection |
| `doctor::build_health_tests::empty_triple_without_history_is_never_built_not_evicted` | an empty triple is reported as evicted only when history shows it was built |
| `doctor::build_health_tests::history_separates_eviction_from_deliberate_cleaning` | a swept triple is told apart from one the developer cleaned |
| `doctor::build_health_tests::profile_dirs_are_never_classified_as_triples` | an unused profile directory is not a false positive |

Plus the live `scion doctor` checks `build:gc` (fails when the GC is active, with a copy-paste fix)
and `build:eviction` (names the specific emptied triples).

## Remaining limitations

- The remediation is **per-repository**. A Scion project created outside this repo gets the fork's
  destructive default until `scion new` writes the same config, or the developer runs
  `scion doctor`.
- `build:eviction` is a heuristic: it reports a triple whose profiles contain no artifacts. A target
  that was legitimately never built is indistinguishable from one that was swept.
- The fork's config schema is undocumented and probe-derived; a future fork release could rename or
  drop `build.gc.enabled`, silently restoring the destructive behaviour. `scion doctor` would then
  report `build:gc` as protected while it is not — detection depends on the key still being honoured.
- Fork provenance (binary origin, signature, license text) has not been independently verified. See
  [`BUILD_TOOLCHAIN.md`](BUILD_TOOLCHAIN.md).
