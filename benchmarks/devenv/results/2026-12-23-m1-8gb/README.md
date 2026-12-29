# Development measurements, 23 December 2026

One Apple M1 MacBook with 8 GB of memory, macOS 26.2, `CARGO_BUILD_JOBS=4`, rustc 1.98.1, mains power.
Raw sessions are beside this file; the only edit made to them is that the home directory reads `~`.

```sh
gunzip -k fork-build.jsonl.gz && python3 benchmarks/devenv/summarize.py fork-build.jsonl
```

The harness accepted every session it summarised as free of other builds. A web browser used about one
CPU core throughout, so absolute times are pessimistic. Fork and upstream were measured in
separate sessions, not interleaved: treat differences of a few percent as noise.

## Building a scaffolded app

Median seconds of five runs, dev profile. "Fork" is `huacnlee/cargo` 0.103.0-3 (cargo 1.102.0) and
"upstream" is cargo 1.98.1, both with the same rustc.

| Step | Host fork / upstream | iOS fork / upstream | Android fork / upstream |
|---|---|---|---|
| clean | 24.32 / 24.64 | 56.02 / 56.77 | 43.95 / 43.72 |
| clean, shared dependencies kept | 12.62 / – | 18.65 / – | 16.64 / – |
| nothing changed | 0.09 / 0.05 | 0.11 / 0.11 | 0.10 / 0.07 |
| edit in a leaf crate | 0.55 / 0.53 | 0.72 / 0.70 | 0.61 / 0.52 |
| edit in `scion-core` | 1.43 / 1.46 | 2.13 / 2.35 | 1.79 / 1.75 |
| edit in the app | 0.43 / 0.40 | 0.57 / 0.55 | 0.44 / 0.36 |

The fork's one advantage here is the second row: another checkout can reuse compiled dependencies.
Otherwise the two are equivalent.

| Clean build | Host fork / upstream | iOS fork / upstream | Android fork / upstream |
|---|---|---|---|
| Peak memory of the process tree, MiB | 1045.5 / 1043.0 | 2225.9 / 2234.0 | 1209.6 / 1225.9 |
| Disk written, MiB | 289.8 / 300.2 | 764.8 / 778.9 | 320.7 / 340.3 |

## Preview, lock and size (fork)

| Measurement | Result | Runs |
|---|---|---|
| `scion dev` until it watches, first guest build included | 17.72 s | 1 |
| Edit to new module received over loopback | 0.57 s (0.54–0.62) | 5 |
| Browser preview, clean release build | 13.05 s | 1 |
| Browser edit to new module served | 0.67 s (0.67–0.77) | 5 |
| Build lock, added to a build with nothing to do | +46 ms (+25 to +50) | 5 pairs |

Neither edit figure is "edit to pixels": transfer to a device, loading the module and the first frame are
excluded. Even so, 0.57 s is above the project's stated goal of 300 ms.

| Release artifact of an untouched scaffold | Bytes | At zlib level 9 |
|---|---|---|
| iOS arm64 executable | 1,605,744 | 660,928 |
| Android arm64 `.so` | 1,282,688 | 619,445 |
| wasm guest | 700,940 | 252,372 |

## The failed session

`upstream-android-failed.jsonl.gz` is kept because it failed. The harness ran upstream's `cargo` directly, so the
`rustc` it found was rustup's shim, which obeyed a nightly `rust-toolchain.toml` shipped inside
`simd_cesu8` 1.2.1 and mixed two compilers in one build (E0514). That was a harness fault, fixed by pinning
the toolchain, and not a fault of upstream Cargo. `upstream-android` is the session after the fix.

## Not measured

The framework workspace itself, Linux, Windows, Intel Macs, a cold file cache, builds with sccache, and
any other UI framework.
