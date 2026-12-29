# Scion Intelligence and the learning loop

A18, 2026-12-29. A18 wrote this without a compiler. **It is on the branch now, built and run by the coordinator**
(part 1; see [Built](#built)). Code references below are to `bd98730` and the uncommitted tree of that evening, as A18 wrote them.

## Built

On the tree that was committed, with the one test held back that waits for A9:

- **820 tests passed, 4 ignored** over `scion-cli` and `scion-ai`, the last in three feature sets (default, all, none). One failed: the
  generated project documents, regenerated when the surface has settled. The four ignored are older slow tests; none is of this work.
- clippy `-D warnings`: host, and `scion-ai` for both iOS targets, Android and wasm.
- `scion knowledge validate`: valid, with a note for each of the ten entries that it is not in `index.json` yet.

What the build found, and what was done:

| Found | Done |
|---|---|
| `failure_tests.rs` did not build without the `remote-openai` feature | Its six tests of the remote engine are built with that feature, two more with the engine they are about, and seven always |
| **`scion mcp` showed a password once the user had it shown on the screen.** Its own copy of the rule asked whether the field is masked *now*. A new test types a password, taps the eye and reads the tree: it failed with `"text":"hunter2-correct-horse"` in the answer | `mcp.rs` uses `UiNode::shown_text()` of `scion-core`, where a field that was ever masked stays one for everybody but the screen |
| Two copies of the rules for what a credential looks like (`diagnose.rs` and `scion-core`), the same to the letter, and a third of `mask_debug` that lacked what A6 added later | One copy, in `scion-core`. 384 lines removed from `scion-cli`, whose tests now test that copy |
| A6's `scion_core::Failure` had landed | `AiError` is that type under this crate's name, as planned below |
| `check.rs` allowed `unsafe` in `scion-ai/src/ffi/`, which is gone | The allowance is gone; `AGENTS.md` says what the crate holds now |
| The deleted llama.cpp declarations | Compared again with `llama.h` of llama.cpp 1.1.1 on this Mac: both functions take a struct of parameters by value, and both were declared with scalars. The finding stands |

**Still open** (part 2, after A9): `request_in_a_log.rs` is not committed, and fails as it should until `Request` stops printing its
session; `scion ai init` still sets up engines that do not exist, with an entitlement for them; the iOS task spawner patch; and the ten
entries wait for a person to put them in the index.

## Result

| Item | State |
|---|---|
| `scion mcp` shows passwords | closed, seven tests passed (one more leak found by the seventh). A request in a failure log waits for A9 |
| A request to a model can wait for ever | every request ends with a reason; `failure_tests.rs` passed in three feature sets |
| The on-device engines | **unsupported**, and say so. The README, guide and skill no longer offer them |
| Documentation that teaches an endless load | written: three places corrected, a test keeps them |
| Payment plugins without the store's rule | written: both rules in the answer, a test keeps them |
| Ranking of `scion docs --task` | A7's fix (`9046d75`) is right; both cases now have a test |
| This week's incidents | ten entries, 0041 to 0050, **`open` and not reviewed** |
| Limits of the learning loop | gaps closed in `proposal.rs`, six tests and a unit test |
| Context cost | measured in bytes. Token counts and the cost of an accepted task: **not executed** |

## 1. What an agent is shown

| Way out | Before | Now |
|---|---|---|
| `inspect_tree`, `get_signals`, the tree of each event tool | the text of a masked field | `[REDACTED]` |
| `type_text` | repeats what it was given, also in its error | shows what the field shows |
| `get_stores` | `Debug` of state and events | values named after a secret are hidden (`redact::mask_debug`) |
| `search` | any line of `.env`, `key.properties`, and `.p8` files on request | the credential is masked; key files are refused |
| Any answer or error | could hold a signing password of the server's environment | each value of a variable named after a secret, or of its `_FILE`, is removed |
| A knowledge entry written by hand | only `record` looked for credentials | `scion knowledge validate` refuses it |
| Receipts, incidents, logs of proposals, `scion diagnose` | masked already | unchanged |

**Requests.** `scion_net::Request` prints its headers, query and body with `Debug`. A9 stops that on `wip/a9-infrastructure`. No MCP
tool, receipt or knowledge entry formats a `Request` by itself. Two paths print one that an app keeps or panics with:

| Path | On this branch | After A9 |
|---|---|---|
| `get_stores`, for a store that holds a request or a response | written: header values, query and body are hidden, whatever the type prints | same |
| A failure log, on its way into `scion diagnose`, a receipt or an incident | **leaks** a header or query name that `mask_secrets` does not know, and the body as numbers. `request_in_a_log.rs` fails | that test is to pass |

`scion_net::Response` (a login's answer, `set-cookie`), `bridge::{Command::WsOpen, Delivery}` and `scion_platform::http::{HttpRequest,
HttpResponse}` still derive `Debug` on A9's branch. In a log they leak the same way.

**A3's reveal** (`wip/a3-android`) changes what the Android keyboard is told. Neither DevTools nor MCP reads a field through a mounter:
both read the node's text in Rust. So that path does not exist, and the revealed password below stays open.

**Still open**

- **Two more outlets print stores as they are**: `scion-web/src/bridge.rs:326` and `scion-wasm-abi/src/guest.rs:507`. Both show the user's own
  app to an agent, where `scion mcp` has only the reference app. `redact::mask_debug` is in the CLI, which they cannot use. The place
  for it is `scion-core`, where `StoreRegistry` makes the snapshots; then all three get it. Not my file.
- **The browser bridge has the same leak** (`scion-web/src/bridge.rs:306`). Not my file: [patch](patches/web-masked-text.patch).
- **A revealed password is shown.** The eye button removes the `secure` trait, and nothing says any more that the field holds a
  password. It needs a second trait, in `scion-ui` and the hosts.
- **An agent that may search may also guess**: a search for `password=a` hits or does not.
- Secrets shorter than eight characters in the environment are not looked for. `android` would blank ordinary words.
- These types derive `Debug` and hold a plain secret. Nothing prints them today; `Redacted<String>` would keep it so:
  `ShipOptions`, `IosSigningConfig` (`ship.rs`), `IosDeployCliOptions`, `SignOptions` (`scion-ios-deploy`), `AuthKind`
  (`scion-agent-protocol`), `HotDevOptions`, `QrServeState`, `sdk::push::PushToken`, `scion_net::Request` (its headers).

## 2. AI

`AiEffect::stream_chat` now ends each request with `Done` or `Failed(AiError)`, exactly once.

| `AiError` | When |
|---|---|
| `Unsupported` | the engine cannot answer here; known before it is asked (`capabilities().ready`) |
| `Blocked` | the server cannot be reached, or refuses the key |
| `Failed` | the server said no |
| `NotExecuted` | cancelled before it was sent |
| `Inconclusive` | silent for 60 s (`with_silence_limit`), connection lost, answer cut off, cancelled half way |

- `AiError` has the shape of A6's `scion_core::Failure`. When that lands, `pub use scion_core::Failure as AiError` replaces it.
- The router asks the next engine after `Failed`, `Blocked` or `Unsupported`, and only before the first chunk. **It does not after
  `Inconclusive`**, by the owner's ruling that such an outcome is never retried by the framework.
- The limit is wall time, not `VirtualClock`: it bounds a thread that waits for a network.
- Corrected on the way: a stream that breaks off was reported as complete; the API key was in `Debug` (M1 of the security
  audit); `max_tokens` was not sent; `tools` were dropped, and are now refused.

**The bindings are deleted, not repaired.** `llama_model_load_from_file` was declared as `(path, bool, int)`. In `llama.h` (1.1.1,
Homebrew) it takes a `llama_model_params` by value, and `llama_init_from_model` likewise. Linked to the real library, the call would
have been undefined behaviour. The Apple shim was never published: `scion ai init` names its archive with a placeholder digest.

What each engine needs: Apple's a Swift adapter, which the ruling on adapters now allows, over the plugin bridge. llama.cpp's a
binding made from the header, a built library per target, and a decode loop. Neither is started.

**For other owners**

- **On iOS every `Effect::task` runs on the main thread.** `scion-ios` never calls `set_task_spawner`; Android does. An AI
  stream there freezes the app until it ends. [Patch](patches/ios-task-spawner.patch), for A6 or A9, who hold `app.rs`. Check first
  that no app relies on a task running on the main thread.
- `scion ai init` and `--backend candle` (`ai.rs`) still set up engines that do not exist.
- `check.rs:965` allows `unsafe` in `scion-ai/src/ffi/`, which is gone. The crate now forbids `unsafe`. `AGENTS.md` names it too.
- No host answers `HostEffectKind::AiChatStream` from a `.wasm` guest. The guide says so now.

## 3. The learning loop

`docs/SCION_INTELLIGENCE.md`, "What it may never do", has the four limits and their tests (`tests/rsi_limits.rs`). Before this, a
proposal could be accepted for review that

- edited `ship.rs`, `release.rs` or `signing.rs`, or `docs/sdlc/approvers`;
- put `#[should_panic]` or `#[ignore]` above a test that fails on the base commit (A16 found the gap; a passing test was protected
  by the run after the change);
- changed a documented example or marked it `ignore`: the evaluator does not run doctests.

**The ten entries are not in `index.json`, on purpose.** An entry counts as reviewed once the index lists it, and the brief says
that the loop may not accept its own work. A reviewer adds [the rows](index-rows.json), a link in `crates/scion-cli/bundled/knowledge/` and
a line in `knowledge.rs`. They are `open` because `record` takes `resolved` only with receipts.

- 0043 and 0048 cite A17's tests, so they are committed **after** A17. 0044 to 0046 cite tests that are committed.
- 0048 replaces a conclusion of 0041: a report can now do more than repeat the request.
- **Two corrections had no test.** Provisioning (`d45e43c`) has one now. The 29 dropped results of `with_host` are not corrected; a
  test keeps the number from growing, and has to be lowered when A3 lowers the number.

## 4. Context cost

Bytes, from Git. No model was asked and no token was counted.

**Seven of D4's eight tasks**, at `6bed49e9`, where the line ranges were taken. For the first and the last row the script gives D4's
figures for each task again, to the byte.

| Read | Bytes | Of whole files |
|---|---:|---:|
| The files, whole | 792,220 | 100 % |
| The items that matter, whole, and an outline of the files | 254,246 | 32 % |
| The items that matter | 186,544 | 24 % |
| The lines the auditor marked | 150,822 | 19 % |

So retrieval that knows the code's structure could cut **37 to 82 %** per task, 68 % over all. **That is a ceiling**: a person
chose the items. No tool here chooses them yet, and `scion docs --task` returns no path. D1's change to the widget contract cut the
eighth task from 1.34 MB to 0.63 MB, which no retrieval does.

**What an agent is sent**, from the CLI built at 18:50:

| | Bytes |
|---|---:|
| `scion docs --guide`, whole | 58,957 |
| `AGENTS.md`, loaded in every session here | 26,168 |
| `tools/list`, read-only server | 10,350 |
| One `scion_context` answer: mean of eight tasks | 5,273 |

- **Each MCP answer is sent twice**, as text and as `structuredContent`: 121,446 bytes for 58,992, a factor of 2.06. Whether a model
  reads both depends on the client, which was not looked at. The declared protocol version, `2024-11-05`, has only the text.
- **`AGENTS.md` weighs five answers.** Most of it describes the code, and the tools can answer that on demand.

**Not executed**, because it needs the inference server: tokens per task, answers accepted per task, and with them the cost of
an accepted one. A smaller context that loses the answer costs more, so none of the figures above is a saving yet.

## Evidence

**Run**

- `measure/context.py` and `measure/mcp-size.py`, whose output is beside them.
- `scion knowledge validate` and `search`, `scion check --strict --static-only`, with the CLI that A7's build left in the cache. The ten
  entries are valid and found. The static rules pass; SCION013 fails until `scion docs --write`.
- Every changed Rust file parses (`rustfmt --check`). That says nothing about types.
- The logic of three new tests, repeated in Python: no example loads for ever, the AI skill names only functions that exist, and 165
  frozen benchmark files have their recorded hashes.

**Written, not run:** `scion-ai/tests/failure_tests.rs`, and in `scion-cli/tests`: `mcp_secrets.rs`, `request_in_a_log.rs` (red until A9 lands), `rsi_limits.rs`,
`taught_patterns.rs`, `incident_guards.rs`; unit tests in `redact.rs`, `proposal.rs` and `task_context/tests.rs`.

**When cleared**

```sh
~/.scion-gate/gate a18-ai   cargo test -p scion-ai --features local-llama
~/.scion-gate/gate a18-cli  cargo test -p scion-cli
scion docs --guide > ai/SKILL.md && scion docs --write    # with the CLI just built
```

To see the tests fail first, put `git show HEAD:<file>` back for `mcp.rs`, `docs.rs`, `proposal.rs` and `knowledge.rs`, one at a time.
