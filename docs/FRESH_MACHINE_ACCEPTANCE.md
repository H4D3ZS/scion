# Acceptance of a freshly set up machine

`scripts/setup/acceptance.py` does the checks below in this order, measures them, and writes
`~/.scion-gate/setup/acceptance-<time>/record.md`. Six states, and only *passed* is good: passed, failed, unsupported,
not executed, blocked, inconclusive.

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
| signing | diagnostics | a dry run of a store build says what it would need. A real certificate and an upload are the owner's |
| documents | guide and generated documents | `docs --write` changes nothing, the guide answers a task, `scion mcp` lists its tools |
| gate | the whole acceptance gate | `--gate`: last line `full-gate: passed` |

## What is measured

| Figure | Where it comes from |
| --- | --- |
| installation time | `bootstrap.sh`, the seconds of each part |
| manual interventions | `bootstrap.sh`, the parts that ended as *manual* |
| first build, incremental build | the two `compile` rows |
| storage | the target directory, the crate registry, the fork's store if there is one, and the free space used in all |

## After a restore

Also compare the restored repository with its manifest: [`RESTORE.md`](RESTORE.md), step 4.

## By hand, once

- [ ] A person who has not seen the project follows [`SETUP.md`](SETUP.md) alone and writes down each place where it did
      not say enough.
- [ ] `scion dev` on a device: change a line, and it shows without losing the screen's state.
- [ ] `scion ship --stage production --dry-run` names the certificate and the profile that are missing.
- [ ] An agent opened in the checkout finds `AGENTS.md` and the skills, and `scion mcp` answers it.
