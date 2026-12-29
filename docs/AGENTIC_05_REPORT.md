# SCION-AGENTIC-05.2: native knowledge intelligence and deterministic development

2026-12-25, branch `feat/scion-stability-04`, commits `b0e5dae`, `6297c26`, `ad4bed2` on top of the Hindsight
evaluation `a8476ad`. Nothing pushed, nothing installed, no model downloaded, no cloud key. Every number says
whether it was measured on this host or is an estimate.

## 1. Knowledge validation improvements (P1) — done, measured

`scion knowledge validate` now refuses: a replacement that does not list what it replaced (new `supersedes`
field, required on the entry named by any `superseded_by`); the two sides disagreeing; a `supersedes` whose
target is gone (a superseded entry is kept, never removed); a circle through `superseded_by` or `supersedes`;
two active entries that conclude the same root-cause id; a `verified_by` that reads as an inference
(`probably`, `likely`, `assumed`, `inferred`, `seems`, …). Evidence against a still-active conclusion is a
warning. The seven provenance distinctions of the schema are unchanged; incidents stay observations and never
become entries by themselves. Entry 0003 now names the 0001 root cause it withdrew (version 1.1.0). All 34
entries validate (`scion knowledge validate`: valid, two notes for evidence outside the repository).

## 2. Diagnostic redaction (P2) — done, measured

`scion diagnose --save` stores a redacted copy, never the log. Rules `scion-redact-1`
(`crates/scion-cli/src/redact.rs`), deterministic: credentials (the existing masking: keys, tokens, passwords,
`*_PASS`/`*_SECRET` in flags, environment and URLs, private keys), signing identities
(`Apple Development: Name (TEAMID)`), signing arguments (`--team-id`, `--apple-id`, key and issuer ids,
keychain passwords after `security … -p`), e-mail addresses (domain kept), phone numbers, home directories.
Indirections (`--ks-pass env:KS_PASS`, `file:`, `stdin`) stay readable. Tested on 17 sensitive formats and 12
false-positive candidates (package specs, `git@github.com:`, digests, mangled symbols, addresses, versions,
`ssh -p`). The record carries `redaction: { rules, counts, source_sha256, original: "<path>, unchanged" }`;
verified end to end on a planted log: the log's SHA-256 was unchanged after saving and matched the record.

## 3. Deterministic retrieval improvements (P3) — partly done

Done: `docs --task` adds a four-line Shape block (the three measured failure habits of §4 and the compose
command) when a task is given; two verbose MCP tool descriptions were shortened so the tool list stays under
its 12,300-byte test budget with the new `scion_compose` tool. Imports, exact signatures, platform limits,
diagnosis with its knowledge entry, deduplication (`--have`) and progressive expansion (the "Left out" list
with the command that prints each part) already existed and are unchanged.
Not done: the token count per accepted application. The benchmark now records what is needed for it (§8), but
the run needs the model, which needs mains power.

## 4. Local model failure analysis (P4) — done, measured

`docs/LOCAL_MODEL_FAILURE_ANALYSIS.md`. Qwen2.5-Coder-7B Q3_K_M produced 0 buildable applications in 24
attempts (3 generation items + the responsive-cards and repair items, under none/compact/full/retrieval): 21
of 21 compiler runs failed. The 21 outputs show three code habits, not missing facts: `*signal.get()` (E0614,
12 errors), `cx` kept inside closures (E0505/E0521), handler and component names and arities from other
frameworks (E0599 21, E0061 4). More context (6,036 words) and per-item retrieval changed the names it used
and not the shape; both reached 9/24 overall and 0/3 on generation. Knowledge entry 0034 records the cause,
the negative results and the limits (one model, one run).

## 5. Validated development operations (P4) — done, measured

`scion compose` and the `scion_compose` MCP tool (`crates/scion-cli/src/compose.rs`) render a screen from a
JSON plan: `screen`, `constants`, `state`, `derived`, `children` (text, reactive text, button with actions,
text input, form field, toggle, stepper, card, column, row, spacer, responsive grid, conditional visibility,
derived rows) and actions (set, update, if, haptic). Expressions in a plan are Rust; the output is the Rust of
the compiled reference screens and the project owns the file. The validator refuses, before the compiler:
`cx` or `use_state` in an expression, `.get()` in an action, unknown or mistyped state, duplicate test ids,
unknown variants, styles and gaps. Measured: the five example plans, which are the five tasks the model
failed in every condition, pass build, acceptance, `scion check --strict` and `scion verify` on the
benchmark's scaffolded app (5/5, `compose-verify.json`). Not covered yet: navigation, lists, motion, SDK calls
other than a haptic. Nothing new runs at runtime; no second language: the plan is data, the expressions are
Rust, the knowledge store is the one that existed.

## 6. Controlled RSI improvements (P5) — partly done

Retrieval of verified corrections during development: `scion diagnose` names the three habits
(`app.signal-value-dereferenced` probable with a confirmation step, `app.cx-inside-closure` verified,
`app.handler-name` verified) with the correction and entry 0034, from three captured compiler outputs of the
model's answers; rustc's own nearest-name suggestions (`on_link`, `on_long_press`) are contradicted where
they change the meaning. The benchmark's plan items feed the validator's message back for one second turn.
The loop's separations are unchanged: incidents are not entries, `record` still needs reproduction, evidence
and an existing test, receipts are machine-made, superseded conclusions stay on record (now on both sides),
nothing modifies itself, no gate or policy is weakened.

## 7. Multi-agent continuity (P6) — done, measured once

`scion handoff` writes a compact record from what is on disk: branch, commit, dirty flag, commits since the
base, the knowledge entries changed on the branch reduced to findings, withdrawn assumptions and negative
results (what not to repeat) and known limitations (what is open), every `open` entry, local incidents, and
the next action; six lines per kind per entry; no conversation. For this brief the record is 6,658 bytes
(about 2,800 tokens) against 73,381 bytes for the two reports a new session would otherwise read, and the
commit messages alone are 2,429 bytes. The reduction in repeated investigations is not measured: that needs a
second session to use it.

## 8. End-to-end agentic benchmark (P7) — prepared, not run

Added to the local-model benchmark: five `plan-*` items (counter, signup form, search filter, responsive cards,
repair) whose answer is a plan; `grade.py` renders it with `scion compose --plan -`, fails a rejected plan with
the validator's message (also the second-turn feedback), and judges the rendered screen with the same
acceptance suites as the whole-file items. 29 items, 12 need cargo; the bench's own tests pass (17, one
pre-existing skip). The comparison the brief asks for (compact guidance / retrieval / validated operations /
operations + corrections) is the run of the `plan-*` and whole-file items under `none`, `compact` and
`retrieval`, then `grade.py --selftest-cargo` and `--cargo`. Not run: the battery was at 16 % and falling, and
the model must not run beside the emulator or builds. The handoff record names the exact command. Until it
runs, "the model writes valid plans more often than valid Rust" is a hypothesis; what is shown is that a
plan is enough to reach an accepted application and that the renderer cannot produce the three habits.

## 9. Resource and storage measurements (P8) — measured

Free disk 44 GiB at the start of the brief, 40 GiB at the end (builds and tests of `scion-cli`; the 10 GiB
reserve was never approached; the gate refuses below 14 GiB). Build artifacts under `~/.cargo/targets`: 21 GiB.
Evidence tree `~/.scion/evidence/stability-04-2026-12`: 204 MiB. No database, no background service, no new
dependency: `redact.rs`, `compose.rs` and `handoff.rs` use `serde`, `serde_json` and the standard library. All
intelligence code is in `scion-cli`, outside the runtime crates and production binaries.

## 10. Regression results and limitations

- `cargo test -p scion-cli`: 477 passed, 0 failed (unit, intelligence, learning-loop, docs-sync, fixtures).
- `cargo clippy -p scion-cli --all-targets -- -D warnings`: clean.
- `scion knowledge validate`: 34 entries valid. `scion docs --write` and `ai/SKILL.md` regenerated.
- Benchmark tests: 17 pass, 1 skipped (pre-existing: needs the model).
- Limitations: the model comparison (§8) is not run; P3's token-per-accepted-application measure waits on it;
  `compose` covers the operations of the five tasks and not navigation, lists, motion or most SDK calls; the
  handoff's effect on repeated investigation is unmeasured; the redaction rules are tested on representative
  formats, not on every log a host can produce; the provider interface of the Hindsight evaluation stays a
  design document (P9), unchanged.
