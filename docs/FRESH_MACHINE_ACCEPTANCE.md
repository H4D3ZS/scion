# Acceptance of a freshly set up machine

`scripts/setup/acceptance.py` does the checks below in this order, measures them, and writes
`~/.scion-gate/setup/acceptance-<time>/record.md`. Six states, and only *passed* is good: passed, failed, unsupported,
not executed, blocked, inconclusive. It exits with 0 when all it was asked for passed, with 1 when a check failed, and
with 2 when one was blocked, inconclusive or unsupported. What was not executed is named at the end.

| Part | Check | Passed when |
| --- | --- | --- |
| checkout | clone or restored checkout | a commit with nothing uncommitted, and `git fsck` finds its history complete |
| compile | the toolchain commands, first build | `scion` builds. With `--clean` this is a build from nothing |
| compile | every crate | `cargo check --workspace` |
| compile | one changed line | an app builds again; its time is the incremental build |
| doctor | `scion doctor` | PASS |
| targets | Android, iPhone, Simulator, wasm | each host compiles for its target. *Blocked* without the NDK or Xcode |
| runner | the Android runner | it is the one `scion.lock` pins, and building it from its Java gives the same file |
| example | `scion new` | the new app passes its tests, `scion check` and `scion verify`; the two labs pass their tests |
| reload | an edit reaches a running guest | the guest and interpreter tests. On a device: `--device`, and a person has to look |
| release | packages | an optimized Android package, debug-signed, and an iPhone binary |
| signing | diagnostics | a package with a debug key is reported as one, a dry run of a store build says what would block it, and a store build without a key is refused by name. A real certificate and an upload are the owner's: *not executed* |
| documents | guide and generated documents | `docs --write` changes nothing, the guide answers a task, `scion mcp` lists its tools |
| gate | the whole acceptance gate | `--gate`: last line `full-gate: passed` |

## What is measured

| Figure | Where it comes from |
| --- | --- |
| installation time | every run of `bootstrap.sh` on this machine, the seconds of each part |
| manual interventions | the parts that ended as *manual* in any of those runs |
| first build, incremental build | the two `compile` rows |
| storage | the target directory, the crate registry, the fork's store if there is one, and the free space used in all |

## After a restore

Also compare the restored repository with its manifest: [`RESTORE.md`](RESTORE.md), step 4.

## By hand, once

- [ ] A person who has not seen the project follows [`SETUP.md`](SETUP.md) alone and writes down each place where it did
      not say enough.
- [ ] `scion dev` on a device: change a line, and it shows without losing the screen's state.
- [ ] With the owner's certificate and profile: the report of `scion ship --platform ios` has an empty `signing.missing`.
- [ ] An agent opened in the checkout finds `AGENTS.md` and the skills, and `scion mcp` answers it.
