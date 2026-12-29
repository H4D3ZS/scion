# The contracts between the layers

By A8. **Status: on the branch at `6a884d7` (2026-12-29), built and run by the coordinator.** A8 wrote it
without a compiler. It built on the first run. What the run changed:

- **Three tests expected one finding where the rule gives two.** A use against the layers, where the app
  already has the use the other way, is a circle of modules as well, and in a profile with limits SCION029
  says so beside SCION027. Both are true. The tests now ask for exactly those two and no third.
- An older test of the lockfile made a crate with no source file. The new rule refuses to call such a crate
  read (SCION028), which is right; the fixture has a root now.

On that tree: 982 tests passed over 64 targets of `scion-cli`, the two labs and their domain crates; the one
failure is the generated project documents, regenerated last. The slow test that builds a server alone was
run by name and passed. clippy `-D warnings` clean. `scion check --static-only` on this repository: modules
of 4 crates read, limits skipped because this repository sets none.

**Not done:** the text of `scion check`'s rule list in `docs.rs` does not name SCION029 and SCION030 yet.
SCION029's advice ("move what both need into a module of its own") is the wrong advice when the circle
comes from a use against the layers: there the use is what has to go.

## 1. The layers

One table, `context_layers.rs`. A crate or a module of the layer on the left may use those in the row.

| Layer | domain | ports | app | state | contract | infra | ui | shell | backend | From outside |
|---|---|---|---|---|---|---|---|---|---|---|
| `domain` rules | yes | | | | | | | | | plain crates; no IO |
| `ports` repository interfaces | yes | yes | | | | | | | | plain crates; no IO |
| `app` use cases | yes | yes | yes | | | | | | | framework; HTTP, database and IO only without `infra` crates |
| `state` UI state | yes | yes | yes | yes | | | | | | as `app`, and no `NodeBuilder` |
| `contract` the wire | | | | | yes | | | | | plain crates; no IO |
| `infra` data | yes | yes | yes | | yes | yes | | | | anything |
| `ui` screens | yes | yes | yes | yes | | | yes | | | as `app` |
| `shell` wiring | yes | yes | yes | yes | yes | yes | yes | yes | | anything |
| `backend` server | yes | yes | yes | | yes | yes | | | yes | anything but the framework and UI libraries, however deep |

81 pairs: 35 allowed, 46 refused. It was 36, with 18 refused.

Three decisions:

- **`state` never uses `ui`.** What a screen shows can then be tested without one.
- **`contract` never uses `domain`.** A server in another language has the contract and none of our types.
- **`backend` may use `infra`, but not one that brings the framework.** Forbidding `infra` would also have
  refused a server its own database crate.

## 2. A layer is a crate or a module

Seven crates for one screen would be ceremony, so a module can have a layer too.

- **By name:** in a `ui` crate, `state`, `screens` and `components`; in an `app` crate, `ports`, and everything
  else is a use case. The three new layers are never guessed from a *crate's* name, since crates called `state`
  may exist already.
- **By declaration**, for any crate:

```toml
[package.metadata.scion.modules]
store = "app"
screens = "ui"
"store::disk" = "infra"
```

A declared module that does not exist is an error. Otherwise a renamed file would end the rule in silence.

Modules are found as the compiler finds them, along `mod x;`. Names are followed through `use`, groups, globs,
aliases and re-exports of the crate root. A module without a layer hides nothing: the way goes on through it.

**What this cannot see.** The crate graph is Cargo's own; the module graph is read from text. A name that a
macro writes is not seen. A step that takes the framework's `fetch` from the prelude looks like any other word.
A screen with a business rule in it is in the right place for every rule here. Where a boundary must hold
against somebody who wants to cross it, make it a crate.

## 3. The rules

| Code | New here |
|---|---|
| SCION026 | `ports` and `contract` as `domain`. `std::fs`, `net`, `process`, `env` in source. `app`, `state` and `ui` once the project has an `infra` crate. A server built with the framework, with the way it gets there |
| SCION027 | The three layers. Modules. A `state` that draws. A file of another crate by `#[path]` or `include!` |
| SCION029 | Modules in a circle, more than `module_cycles` allows |
| SCION030 | A file longer than `file_lines` allows |

The limits are the project's own, in the root manifest:

```toml
[workspace.metadata.scion.limits]
file_lines = 500
module_cycles = 0
```

Both numbers for new apps are judgement. An older project can start at what it has today and lower it.
**This repository sets none.** Most of its longest files belong to other workstreams.

## 4. Profiles: a smaller app has fewer rules

No profile is recorded in the app, as A16 found too. **A rule applies because the thing it is about is there.**

| Profile | Crates of its own | Separations held | Limits |
|---|---|---|---|
| `starter` | shell, tokens, one feature | `ui` below `shell` | none |
| `standard` | + `domain` | + the rules, with no framework and no IO | none |
| `enterprise` | + `app-core` (with `ports`), `infra-device` | + state from screens, ports from steps, IO in `infra` alone | set |
| `fullstack` | + `api-contract`, `infra-api`, `backend` | + the contract, the server | set |

- A `starter` screen may fetch with `reqwest` or read a file. The same line in `enterprise` is an error.
- The cost: `app-core` is now three files where it was one, and `api-contract` has one example per message.
  `starter` and `standard` are byte for byte what they were.
- **Methodology is a separate choice.** `[sdlc]` is in `scion.toml` and its records in `docs/sdlc/`. Layers and
  limits are in `Cargo.toml`. Neither reads the other.

## 5. A server in any language

`crates/api-contract/wire/` has one JSON example per message. The Rust type is tested against it; a server in
Go or TypeScript is tested against the same file. That is all Scion checks of such a server: its inside is
**unsupported**, and it is not called checked.

## 6. The two properties as checks

| Property | Fast test | Slow test |
|---|---|---|
| A UI change needs no server change | Everything Cargo builds or tests the server with is `api-contract`, `domain`, `serde`, `serde_json`; nothing of the app is built with the server | The server's tests pass with the app deleted |
| The rules are testable without rendering | `domain` depends on nothing. Its tests, and those of `app-core`, pass with every other crate deleted | |

The first property has a limit: `domain` is shared. A change to a *rule* does rebuild the server, and should.

## 7. The six states of each rule

`scion check` has three outcomes and a reason. This is how to read them; `CheckOutcome` itself is unchanged.

| State | In the receipt | Example |
|---|---|---|
| passed | `pass`, with how many crates or files | |
| failed | `fail`, and a SCION026, 027, 029 or 030 | |
| blocked | `fail`, `NOT COMPLETE`, and a SCION028 | a manifest that cannot be read; `mod gone;`; a limit that is no number |
| not executed | `skipped`, `NOT RUN` or `not asked for` | Cargo must not run here, so nobody counted the crates |
| unsupported | `skipped`, `nothing to check` | no limits set; no crate with a layer |
| inconclusive | a SCION026 **warning**, and `crates_read` says `NOT RUN` | an outside package that may bring a database, and no Cargo to ask |

`unsupported` and "does not apply" share one line today. Telling them apart needs a new reason in `check.rs`.
The new lines are `modules` and `limits`, beside `layers` and `crates_read`.

## 8. Tests

All written, **none executed**.

| File | What it plants |
|---|---|
| `p5_layer_rejections.rs` | All 81 pairs in a generated `fullstack` app, seen by Cargo |
| `a8_separation.rs` | Each new edge inside crates, with its allowed neighbours; libraries; servers; limits; profiles; the two properties |
| `check/layers/modules.rs` | Twelve ways to write one dependency, comments, strings and tests that only look like one, the module tree, circles |
| `c4_architecture_profiles.rs`, `d2_layer_tests.rs`, `p0_receipt.rs` | Changed for the new layers and receipt lines |

## 9. Left for others

- **Regenerate `ARCHITECTURE.md` and `llms.txt`** (`scion docs --write`) with the code, or SCION013 fails.
- "SCION001-SCION028" is written out in `docs.rs`, `skills/scion/` and `skills/scion-ship-audit/` (A15, A18).
  `skills/scion-rust-ddd` teaches the older layers and says IO is kept out of a domain by SCION012, which it
  is not.
- The labs' stores mix state, use cases and storage in one file (A19). Icon names and Finance's category
  colours are still in the domain crates; no rule here finds them.
