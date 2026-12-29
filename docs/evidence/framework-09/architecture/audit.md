# The seven separations: what is enforced today

By A8. Read at `502a1a0`; every `file:line` is to that commit. **Nothing here was run.** "Verified" means that
an existing test plants the violation and names it, by reading that test. It does not mean that I ran it.

Short names: `layers.rs` = `crates/scion-cli/src/check/layers.rs`, `table` =
`crates/scion-cli/src/context_layers.rs`, tests are in `crates/scion-cli/tests/`.

## Verdict

Three of the seven are held apart by the crate graph: rules, use cases and infrastructure, plus the server in
one direction. Two are not told apart at all: UI state from screens, and ports from use cases. **The claim
"ahead on architecture rules" was true of three layers and a shell, not of seven.**

| # | Separation | State | What is there | What is not |
|---|---|---|---|---|
| 1 | Presentation / native UI | partial | `ui` never on `infra` or `shell` (`table:71`), planted in `p5_layer_rejections.rs:80` | A screen crate can depend on `reqwest` or `rusqlite` itself: only a layer without the framework is held to the lists (`layers.rs:216`) |
| 2 | UI state and interaction | **missing** | `state.rs` is written in `enterprise` and `fullstack` (`scaffold/architecture.rs`) | No layer has that name (`table:23-36`). `state.rs` can use its screen, and nothing says so |
| 3 | Application use cases | partial | `app` never on `infra`, `ui`, `shell`, `backend` (`table:68`), planted | An `app` crate can depend on an HTTP client or a database |
| 4 | Domain entities and rules | partial, **one defect** | No framework, platform, HTTP, database or UI crate (`layers.rs:216-241`), planted, also through other crates | **`std::fs`, `std::net`, `std::process` and `std::env` pass.** Cargo has no edge for `std`, and SCION012 looks for Scion's names only (`check.rs:1654`). The rule's own text says "no IO" (`table:93`) |
| 5 | Repository interfaces | **missing** | The port traits are in the `app` crate, so `infra` can see them and they cannot see `infra` | Nothing tells a port from a use case. A port can use the step that uses it |
| 6 | Infrastructure | partial | `infra` never on `ui` or `shell`, planted | `api-contract` is declared `infra` (`scaffold/architecture.rs`), so what goes over the network has no boundary of its own |
| 7 | Backend, on its own and in any language | **defective** | No part of the app may use `backend` (`table:65-74`), planted | A server can depend on `scion-framework`, directly or through an `infra` crate, since only `domain` is kept from it (`table:85`). For a server that is not in Rust there is no contract but a Rust type |

## Beyond the seven

| Asked for | State | Why |
|---|---|---|
| No circular dependencies between crates | delegated | Cargo refuses them |
| None between modules | **missing** | Rust allows them |
| No oversized files | **missing** | 133 of the 464 source files of this repository are over 500 lines, 50 over 1,000, 12 over 2,000 |
| "A UI change needs no server change" | **missing** as a check | True of the generated apps by reading, and no test said so |
| "The rules are testable without rendering" | partial | The generated `domain` has tests that call it. No test showed that they need nothing else |
| No duplicated infrastructure | missing | Persistence is shared in `scion::storage`; nothing finds a second copy in an app |
| Feature on feature | missing | `ui` may use `ui`, so one feature crate can depend on another. Not in this brief |
| A small app stays small | partial | `starter` is tested to be what `scion new` writes, not to stay without the files of the others |
| A file of another crate, by `#[path]` or `include!` | **missing** | It is in no manifest. `check.rs` follows both for `unsafe` only |

## The two bypasses P0-GATE closed at `cfd7e45`

Read, not inherited.

1. **A forbidden crate behind a crate of the project: closed.** `edges` (`layers.rs:85`) goes on through every
   crate without a layer. One with a layer answers for itself. Planted: `c4_layer_rules.rs:91`.
2. **Behind a package from outside: closed for four of the five kinds.** `Cargo.lock` raises the question,
   `cargo tree` answers it (`layers.rs:127`, `:147`). When the first way found is not built for this crate, the
   others are still looked at. Planted: `p0_hidden_dependencies.rs:65`, `:79`, `:102`. What is left:
   - **A platform binding behind an outside package passes**, on purpose (`layers.rs:125`): a clock needs one.
   - **The lists are finite.** A client that no list names and that wraps none of the listed ones passes.
   - **Without `--strict` or a Cargo check, it is a warning** and `passed` is true. The receipt says
     `crates_read` was not asked for.

## Corrections to the brief

- **The layers are not defined in `layers.rs`.** They are in `context_layers.rs`, which the `scion_layer` tool
  reads too. A rule cannot be added without that file.
- **`layers.rs` cannot add a code by itself.** `check.rs` lists every code in `LINTS`, and
  `every_emitted_code_is_documented` (`check.rs:1861`) wants them in order. SCION028 is made in `check.rs:122`.
- **The labs cannot be separated by declarations alone.** I read their modules. Finance's `store` calls
  `security` (keychain), and Travel's `ui` calls `media` (disk). Declared as `infra`, both are violations.
  That is work in lab code, which is A19's.
- **On A13's gap** (`scion-remote` compiles the camera with no declaration): **the profiles do not make it
  unlikely.** Cargo features are shared by the whole workspace, so a feature that one crate turns on is on in
  every crate. `scion add` writes `[sdk]` and only prints the Cargo features. A17's comparison is the right place.
- **"In any language" stops at Kotlin and Swift.** SCION004 and SCION005 (`check.rs:313-314`) refuse `.kt`,
  `.swift` and Gradle files anywhere in the project, a server's directory included. Such a server needs a
  repository of its own. Not mine to change; recorded for the owner of `check.rs`.
