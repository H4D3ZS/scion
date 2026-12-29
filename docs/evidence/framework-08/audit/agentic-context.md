# Agentic tooling and the context baseline

Audit of `feat/scion-stability-04` at `6bed49e9`, 2026-12-28. Read-only.

**What was measured:** bytes, lines and file counts, with `wc -cl`. **No model was run, so nothing here
is a token count or a token saving.** No build or test was run either, so claims about what the compiler
would reject come from reading the `match` arms. The one program run was the existing read-only hash check
of the frozen benchmarks (A5).

Status words: **EXISTS**, **PARTIALLY-EXISTS**, **ABSENT**, **UNVERIFIED**.

## Main findings

1. **Adding one widget kind takes 29 files**: 18 hand-edited sources, 6 test files, 5 regenerated
   artifacts. Read whole, the 24 hand-edited files are 1,255,899 bytes. On a host `cargo check`, only 2 of
   the other 17 sources fail when the enum grows. The rest go wrong silently.
2. **File size is the main inflation in every task.** Whole files are 2.6 to 13.9 times larger than the
   parts that matter.
3. **`scion docs --task` already exists, but it answers "which API?" and not "which files?"**. It never
   returns a path, and its index excludes application code.
4. **The frozen model benchmarks are not isolated from this checkout.** Their graded apps depend by path on
   `/Users/dev/Desktop/scion/crates/scion`, so framework edits can change future scores (A5).
5. **No feature-ownership map and no per-task modification scope exist.** A crate-level dependency graph and
   a names-only interface index do.

---

## Part A. Inventory

### A1. Scion Intelligence: EXISTS

An umbrella name for three deterministic, offline tools. No model, embedding or network
(`docs/SCION_INTELLIGENCE.md:1-9`). Each step is a separate command that someone has to run.

| Tool | Input | Output | Source |
| --- | --- | --- | --- |
| `scion diagnose` | a log: plain text, cargo JSON, or JSON from `check`/`doctor`/`verify` | id, class, origin, status (`verified`/`probable`/`unknown`), evidence lines, fix, knowledge ids | `crates/scion-cli/src/diagnose.rs:198` |
| `scion knowledge` | symptom text, diagnostic id or area | ranked entries from `ai/knowledge/` (40 entries, compiled into the CLI) | `crates/scion-cli/src/knowledge.rs:93`, `:411`, `:1289` |
| `scion docs --task` | a task in words, a budget, an optional error | guide sections, signatures, platform gaps | `crates/scion-cli/src/task_context.rs:1358` |

`crates/scion-cli/src/intelligence.rs` is only the MCP surface for `diagnose`, `knowledge` and `compose`.

**Wiring.** One function, `diagnose::retrieve` (`diagnose.rs:328`), attaches knowledge cards to failures. It is
called from `check.rs:41`, `dev.rs:126`, `hot_dev.rs:566`, `proposal.rs:317`, `mcp.rs:811` and `main.rs:978`.

It reacts to failures. It does not model the architecture and cannot say which files a change touches.

### A2. Compose and Semantic Compose: EXISTS

| | Compose (`schema_version` 1) | Semantic Compose (`schema_version` 2) |
| --- | --- | --- |
| Input | JSON plan with Rust in strings | JSON plan with typed operations |
| Output | one Rust screen file | the same: the plan is lowered to version 1, then rendered |
| Source | `crates/scion-cli/src/compose.rs:1117` (render), `:1862` (entry) | `crates/scion-cli/src/semantic.rs`, `semantic/{types,values,source,schema}.rs` |

`semantic/types.rs` holds the tables that validation, the guide and the JSON Schema all read, so those three
cannot disagree about a name (`docs/SEMANTIC_COMPOSE.md`, "How it is built"). Behaviour is fixed by
`docs/SEMANTIC_COMPOSE_CONTRACT.md`. `docs/SEMANTIC_COMPOSE_PROPOSAL.md` is the design that preceded it; its
line "nothing here is implemented" is historical.

**Is generated output kept in step with the framework? PARTIALLY-EXISTS.** There is no runner or sync step.

| Drift | Detected by | Limit |
| --- | --- | --- |
| A person edited a generated file | SHA-256 of the body in the first line (`compose.rs:1669-1680`); then refused with P600 (`:1732`) | only when compose runs again |
| The generator no longer matches the compiled copy | test `the_validated_form_example_is_the_file_that_is_compiled` (`compose.rs:1985`) against `examples/scion-finance/tests/composed_form.rs` | covers one of the six examples |
| A plan name shadows the prelude | `prelude_names()` reads the API index (`compose.rs:1070`) | names only |
| The framework changed after a screen was generated | nothing specific; the app's build fails | **ABSENT** |

The marker stores no generator version, framework version or plan path. A generated file therefore cannot be
traced to its plan or listed as stale.

**Other generated artifacts do have drift gates:**

| Artifact | Regenerate | Gate |
| --- | --- | --- |
| `ARCHITECTURE.md`, `llms.txt` | `scion docs --write` | SCION013 in `scion check --strict` (`check.rs:590`), run by CI (`.github/workflows/ci.yml:54`) |
| `ai/SKILL.md` | `scion docs --guide > ai/SKILL.md` | `crates/scion-cli/tests/skills_tests.rs:167` |
| `classes.dex`, `ScionActivity.aar` | `scripts/build-android-runner.sh` | digests in `scion.lock`; `scion sdk verify` (`sdk.rs:308`), `scripts/android-runner-digest.sh` |

### A3. RSI: PARTIALLY-EXISTS, as a practice and not a component

No file expands the acronym, and no module, command or type has that name. A whole-word search finds it only in
five milestone reports: `STABILITY_04`, `AGENTIC_05_3`, `AGENTIC_05` and `FRAMEWORK_07_MOTION`/`_UI`. Reading it as
"recursive self-improvement" is an inference.

What the reports use it for is a human-gated learning loop. A failure is diagnosed and can be saved as a redacted
incident. A person turns it into a draft with a reproduction and an existing regression test. `scion knowledge
evaluate` judges a fix in its own worktree: the new test must fail on the base and pass with the change, and the
change may not touch the files that judge it. A receipt ties the test to a commit, `record` writes one new entry, and
`retrieve` then shows that entry on the next similar failure. Nothing merges, edits code or changes itself
(`docs/AGENT_EFFICIENCY_PLAN.md`, section 7; `docs/AGENTIC_05_REPORT.md`, section 6).
`docs/RSI_BUILD_GC_INCIDENT.md` was the first such record and is marked historical.

### A4. MCP server (`scion mcp`): EXISTS, 29 tools

23 are defined in `crates/scion-cli/src/mcp.rs:1091-1329`, one in `task_context.rs:1708` and five in
`intelligence.rs:126-219`. A `--read-only` server hides three (`mcp.rs:1077`). Every result is sent twice, as text
and as structured content (`mcp.rs:305-313`). `*` marks a required parameter.

**Live runtime.** These drive the built-in `hello-lippie` app and not the user's (`mcp.rs:84`, `reference_app.rs`).

| Tool | Parameters | Returns |
| --- | --- | --- |
| `inspect_tree` | none | `root_id`, `node_count`, nodes with kind, tag, text, frame, events |
| `get_signals` | none | signal count, dirty nodes, clock, text nodes |
| `get_stores` | none | stores and event history (debug builds) |
| `get_viewport` | none | size, scale, font scale, dark mode, insets, keyboard |
| `set_viewport` | `width`, `height`, `scale_factor`, `font_scale`, `dark_mode`, `keyboard_height` | the viewport, `mutation_count` |
| `advance_clock` | `ms`* | `now_ms`, `fired_timers`, `mutation_count` |
| `tap_node` | `node_id` or `tag` or `x`+`y`; `tree` | changed and removed nodes, or the whole tree |
| `type_text` | `text`*, `node_id` or `tag`; `tree` | same |
| `focus_node`, `submit_input`, `long_press_node`, `trigger_refresh` | `node_id` or `tag`; `tree` | same |
| `swipe_node` | `direction`*, `node_id` or `tag`; `tree` | same |
| `run_verify` | `full` | audit report of the reference app |

**Workspace**

| Tool | Parameters | Returns |
| --- | --- | --- |
| `search` | `query`*, `path`, `extensions`, `max_results` (default 50, at most 200) | `{path, line, text}` hits, `files_scanned`, `truncated`, `skipped_large` |
| `patch_apply` (hidden when read-only) | `diff`* | the files changed; all or nothing |
| `scion_check` | `strict`, `cargo` | `passed`, diagnostics, gate receipt |
| `scion_verify` (hidden when read-only) | `screen` | compact report; diagnoses and knowledge cards on failure |

**Documentation and generation**

| Tool | Parameters | Returns |
| --- | --- | --- |
| `scion_context` | `task`, `budget`, `error`, `have`, `section` | `context`, `estimated_tokens`, `sections`, unknown words |
| `scion_api` | `action`* (`search`, `show`, `platforms`), `query`, `limit` | signature, docs, **source `file:line`**, example, platform support |
| `scion_imports` | `query` | the compiled import map, or matching lines |
| `scion_compose` | `plan`, `write_to`, `dry_run`, `force`, `schema`, `v2`, `example` | rendered Rust, or coded problems |
| `scion_diagnose` | `log` or `path`; `full` | diagnoses, knowledge cards |
| `scion_knowledge_search` | `query`, `diagnostic`, `area`, `limit` | ranked entries |
| `scion_knowledge_show` | `id` | one entry, or the list |
| `scion_knowledge_record` | `entry`*, `dry_run` | the file written |

**iOS devices**

| Tool | Parameters | Returns |
| --- | --- | --- |
| `scion_ios_devices`, `scion_ios_doctor` | none | targets; toolchain health |
| `scion_ios_deploy` (hidden when read-only) | `package` or `app_path`; `p12_path`, `profile_path`, `out_ipa`, `target`, `bundle_id`, `release`, `sign_only`, `launch`, `phonycode`, `min_ios` | deploy summary |

**Could any of them find the files for a task?**

| Tool | Verdict | Why |
| --- | --- | --- |
| `search` | PARTIALLY | Returns paths, but it is an exact substring search with no ranking or grouping |
| `scion_api show` | PARTIALLY | Gives `file:line`, for public framework items only |
| `scion_context` | Not today; the natural place for it | Has the task text, ranking, budget and `have` list, but returns no paths |
| `scion_knowledge_search` | PARTIALLY | Entries cite evidence paths, for past incidents only |

No tool lists a directory, reads a file, outlines a module or finds callers.

### A5. The frozen agentic baseline: EXISTS

**Do not modify anything in this table.** The hash check reported 2,380 files with one difference,
`.scion-gate/logs/guard.jsonl`, which `FREEZE.md` expects to change.

| What | Where |
| --- | --- |
| Master manifest, copy and binaries | `~/.scion/evidence/stability-04-2026-12/freeze-06.3/` (`MANIFEST.sha256`, `evidence.tar.gz`, `FREEZE.md`, `bin/`) |
| First benchmark: 5 known tasks, 6 holdout tasks | `.../model/bench/`, with `holdout/FROZEN.json` (37 files) |
| Corrected-prompt benchmark | `.../model/bench-06/`, with `FROZEN-06.json` (68 files) and `holdout/FROZEN.json` |
| Unseen-task benchmark: 14 tasks | `.../model/bench-07/`, with `FROZEN-07.json` (136 files) |
| Regrades, attribution, oracle and verifier evidence | `.../model/regraded/`, `.../agentic-06/` |
| First candidate record (`6ce44e2`) | `.../agentic-05/candidate.json` (not in the master manifest) |
| Harness | `~/.scion-gate/a6*`, `a63*`, `gate`, `aenv.sh`, `bin/cargo` |
| Benchmark binaries | `~/.scion-gate/scratch/model/bin/scion` and `scion-v2` |

Frozen source commit: `b051007`. Check with `python3 ~/.scion-gate/a63-freeze-all.py`.

**In this repository**, `benchmarks/agentic/` is part of the baseline in practice: 167 tracked files, 332,972 bytes,
16 tasks. It is unchanged since `b051007`. **No manifest covers it**, although all three frozen graders import
`bench.py` from it (`bench-07/grade.py:175-179`).

**Isolation gap.** The generated bench app depends on the framework by absolute path:

```toml
scion = { package = "scion-framework", path = "/Users/dev/Desktop/scion/crates/scion" }
```

- 228 files under `crates/`, `examples/` and `templates/` have changed since `b051007`.
- The unseen benchmark has no model answers yet. As set up, it would be graded with a frozen CLI against whatever
  framework source is checked out that day.
- **Before those runs:** put a worktree at `b051007` and point the harness at it. Both `SCION_REPO` (graders) and the
  framework path in the bench app have to follow. This audit did not test that setup.

Two related freezes: `ai/API_FREEZE_CHECKLIST.md` freezes the public API for dataset generation, and
`docs/TRAVEL_LAB_SPEC.md` freezes the Travel Lab's scope.

### A6. `scion docs`: EXISTS, including `--task`

| Command | Output | Source |
| --- | --- | --- |
| `scion docs`, `--llms` | the full bundled reference | `docs.rs:554` |
| `--llms --index`, `--llms --topic <name>` | index, or one topic | `docs.rs:31`, `:104` |
| `--write [--dir]` | `ARCHITECTURE.md`, `llms.txt` | workspace crates, plugin catalog and lints (`project_docs.rs:35`) |
| `--task <text\|file\|->` with `--budget`, `--error`, `--have`, `--json` | task-scoped pack, default budget 3,000 estimated tokens, minimum 500 | `task_context.rs:1358` |
| `--section <name>`, `--guide` | part or all of the guide | `skills/scion/` |

`--task` ranks guide sections and public item names with BM25, plus hand-written synonym tables
(`task_context.rs:97-290`). Limits for framework or lab work:

- Its API lines carry a signature and one sentence, but **no path** (`task_context.rs:907-925`).
- The index starts from the `scion` facade and drops what an app cannot reach (`api_index.rs:7-8`). So `scion-travel`,
  the platform mounters and the wire codecs are outside it.
- **UNVERIFIED:** how it answers the eight tasks below. The CLI was not run.

---

## Part B. The measured baseline

### Method

- **Whole files.** The files that must be edited, the files that define a contract the edit has to respect, and the
  tests that pin the behaviour.
- **Relevant part.** The line ranges a reader of those files would need. **The ranges are the auditor's judgement**; the
  bytes inside them are measured. They are listed per task so they can be disputed.
- **Not counted:** `AGENTS.md` (246 lines, 18,465 bytes), which an agent that reads it loads for every task, and
  generated files, which are run and not read.
- The choice of files is a judgement too. For (g) it was checked against commit `744dac0`, which added three kinds.

### Results

| Task | Files | Lines | Bytes | Relevant part, bytes | Ratio | What inflates it |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| (a) button styling | 5 | 5,284 | 192,677 | 22,371 | 8.6 | `components.rs` is 64% of the set; one style table in three places |
| (b) transition timing | 2 | 2,398 | 94,520 | 9,172 | 10.3 | one duration written twice; no central timing tokens |
| (c) Travel Lab business rule | 5 | 3,457 | 131,663 | 32,190 | 4.1 | one `Store` for every feature; types share a file with seed data |
| (d) API call | 3 | 2,158 | 79,826 | 11,326 | 7.0 | shared types, parser and backend trait in one file |
| (e) persistence query | 4 | 2,838 | 100,850 | 14,228 | 7.1 | the whole atlas is one saved value; no repository layer |
| (f) new Travel Lab screen | 8 | 3,901 | 143,745 | 42,514 | 3.4 | one route listed in seven places in `routes.rs` |
| (g) new widget kind, sources | 18 | 24,495 | 1,062,089 | 76,252 | 13.9 | six files repeat the wire numbers; five files over 99,000 bytes |
| (g) with its tests | 24 | 29,487 | 1,255,899 | not measured | – | six per-host test files |
| (h) theme colours | 2 | 1,296 | 48,939 | 19,021 | 2.6 | a token is named in four lists; seven presets in one file |

### (a) Change a button's styling

| File | Lines | Bytes | Relevant lines |
| --- | ---: | ---: | --- |
| `crates/scion-ui/src/components.rs` | 3,547 | 123,286 | 29-272 |
| `crates/scion-cli/src/eject_templates/button.rs` | 48 | 2,134 | all |
| `crates/scion-ui/src/theme.rs` | 561 | 23,043 | 10-103 |
| `crates/scion-ui/tests/p2_components.rs` | 322 | 10,503 | 1-90 |
| `crates/scion-ui/tests/design_system.rs` | 806 | 33,711 | 613-746 |

- **The variant-to-colour table exists three times**: `Button::mount` (`components.rs:132-148`), `button()`
  (`components.rs:233-249`) and the eject template (`eject_templates/button.rs:25-30`). The template is compiled in a
  test, but nothing found compares it with the library version.
- Restyling a button in one app screen needs only that screen: `button(..)` returns a `NodeBuilder` that takes further
  modifiers.

### (b) Change a transition's timing

Measured for the push and pop of screens.

| File | Lines | Bytes | Relevant lines |
| --- | ---: | ---: | --- |
| `crates/scion-ui/src/router_host.rs` | 1,340 | 51,909 | 47-54, 741-782, 1100-1175 |
| `crates/scion-layout/src/motion.rs` | 1,058 | 42,611 | 14-150 |

- **Hidden pair.** `TRANSITION_SPRING.response` is `0.34` and `EXIT_SETTLE_MS` is `340` (`router_host.rs:48-53`). The
  second decides when the old screen is unmounted. Slow the spring alone and the screen can disappear mid-animation.
  No assertion ties them together.
- **Timing has no single home.** Other defaults are in `motion_compose.rs:22-24`, `motion_recipes.rs:51`,
  `motion.rs:50` (stagger), `scion-core/src/motion.rs:1844-1851` (entrance and exit) and named springs in
  `scion-layout/src/motion.rs`. `Theme` has no motion tokens. Finding the right one is a search problem.

### (c) Add a business rule to the Travel Lab

Measured for a rule on adding a stop to a day.

| File | Lines | Bytes | Relevant lines |
| --- | ---: | ---: | --- |
| `examples/scion-travel/src/store.rs` | 925 | 33,174 | 1-155, 455-600 |
| `examples/scion-travel/src/data.rs` | 1,324 | 42,024 | 405-490, 542-577 |
| `examples/scion-travel/src/screens/journeys.rs` | 711 | 31,221 | 325-428 |
| `examples/scion-travel/tests/workflows.rs` | 387 | 18,289 | 1-125, 191-211 |
| `docs/TRAVEL_LAB_SPEC.md` | 110 | 6,955 | all |

- `Store` holds persistence, queries and rules for every feature. `data.rs` mixes domain types with the generated
  world, which starts at line 697.
- SCION012 keeps `domain-*` crates free of framework imports, but the lab is one crate, so the rule does not apply.
- A new public method changes the API digest, so `ARCHITECTURE.md` and `llms.txt` have to be regenerated.

### (d) Change an API endpoint or network call

**The Travel Lab makes no network calls, by specification**, and neither does the Finance Lab. The nearest real client is
the T3 adapter; the task measured is changing one of its calls.

| File | Lines | Bytes | Relevant lines |
| --- | ---: | ---: | --- |
| `crates/scion-agent-protocol/src/t3.rs` | 716 | 27,019 | 1-65, 289-316, 558-581 |
| `crates/scion-agent-protocol/src/lib.rs` | 1,056 | 36,547 | 630-683, 722-780 |
| `crates/scion-agent-protocol/tests/protocol_tests.rs` | 386 | 16,260 | 267-319 |

- Method names are constants in one module (`t3.rs:26-42`), which is good. Payloads and response names are inline.
- **If the `AgentBackend` signature changes** (`lib.rs:724`), three adapters and the cockpit follow: 6 files,
  4,712 lines, 179,640 bytes.

### (e) Change a persistence query

| File | Lines | Bytes | Relevant lines |
| --- | ---: | ---: | --- |
| `examples/scion-travel/src/store.rs` | 925 | 33,174 | 1-155 |
| `examples/scion-travel/src/data.rs` | 1,324 | 42,024 | 628-695 |
| `crates/scion-platform/src/storage.rs` | 202 | 7,363 | 60-176 |
| `examples/scion-travel/tests/workflows.rs` | 387 | 18,289 | 212-250 |

- There are no queries in the database sense: the whole `Atlas` is one JSON value under one key.
- The load logic is repeated in `Store::load` and `Store::at` (`store.rs:43`, `:73`), and `saved_appearance` reads the
  key by itself (`:63`).
- **Silent data loss.** `load` turns a failed read into a fresh world and saves it over the old one (`store.rs:43-58`).
  `data.rs` has no `#[serde(default)]`, so adding a required field to `Atlas` would erase a traveller's data. Read from
  the source, not reproduced.

### (f) Add a screen to the Travel Lab

| File | Lines | Bytes | Relevant lines | Edited |
| --- | ---: | ---: | --- | --- |
| `docs/TRAVEL_LAB_SPEC.md` | 110 | 6,955 | all | yes; it is frozen at 26 screens |
| `examples/scion-travel/src/routes.rs` | 281 | 11,336 | all | yes, up to 7 places |
| `examples/scion-travel/src/screens/mod.rs` | 232 | 9,378 | 1-96 | yes |
| `examples/scion-travel/src/screens/saved.rs` | 328 | 13,905 | 1-98 | yes: the new screen and a link to it |
| `examples/scion-travel/src/ui.rs` | 430 | 16,165 | 1-68 | no |
| `examples/scion-travel/src/store.rs` | 925 | 33,174 | 1-155 | no |
| `examples/scion-travel/src/data.rs` | 1,324 | 42,024 | 405-421, 665-695 | no |
| `examples/scion-travel/tests/screens.rs` | 271 | 10,808 | 1-175 | yes |

**The seven places in `routes.rs`:** the enum (7), `follows_the_atlas` (67), `title` (98), `route_id` (131),
`from_route_id` (163), the test list `every_route` (213) and the count of 26 (264).

- The compiler catches `title`, `route_id` and the arm in `screens/mod.rs:41`. It does not catch `from_route_id`,
  either test list, or `follows_the_atlas`, where a forgotten form screen would lose half-typed text.
- `screens.rs:26` repeats the route list in `routes.rs:213`. A screen missing from both is not audited at all.
- `scion new screen` cannot help here: it needs `crates/app-shell` and `crates/features` (`grow.rs:155`).

### (g) Add a native widget kind, end to end

Case measured: a leaf control with its own size and accessibility role, and no new `MutationOp`.

**18 hand-edited sources**

| # | File | Bytes | What changes | If it is forgotten |
| ---: | --- | ---: | --- | --- |
| 1 | `crates/scion-core/src/mutation.rs:14` | 33,487 | the enum | – |
| 2 | `crates/scion-core/src/runtime.rs:2860-2935` | 164,276 | the `cx.` builder | no way to create it |
| 3 | `crates/scion-core/src/semantics.rs:36`, `:167` | 6,345 | role, interactivity | silent: no role |
| 4 | `crates/scion-layout/src/measure.rs:69` | 7,793 | default size | silent: 0 by 0 |
| 5 | `crates/scion-layout/src/engine.rs:286-373` | 28,054 | measuring | silent: 0 by 0 |
| 6 | `crates/scion-ios/src/mounter.rs:1332` | 124,970 | create the view | compile error, iOS target only |
| 7 | `crates/scion-ios/src/measure.rs:98` | 8,479 | iOS size | silent: 0 by 0 |
| 8 | `crates/scion-ios/src/mounter/control.rs` | 17,666 | the control | no behaviour |
| 9 | `crates/scion-android/src/pack.rs:189`, `:214` | 117,831 | encode and decode number | **encode: compile error on the host** |
| 10 | `crates/scion-android/src/jni_bridge.rs:1925` | 99,377 | name in DevTools | silent: `FrameLayout` |
| 11 | `.../runner/ScionViewMounter.java:170`, `:1226` | 187,567 | number, create the view | silent: an empty `FrameLayout` |
| 12 | `.../runner/ScionControls.java` | 18,199 | the control | no behaviour |
| 13 | `crates/scion-wasm-abi/src/codec.rs:370`, `:392` | 55,170 | encode and decode number | **encode: compile error on the host** |
| 14 | `crates/scion-wasm-abi/src/fingerprint.rs:69` | 4,603 | widget list, as text | silent: an old host accepts a new patch |
| 15 | `crates/scion-web/src/dom.rs:101` | 30,391 | element | compile error, wasm target only |
| 16 | `crates/scion-web/src/shell.rs:92-142`, `:458`, `:809` | 62,828 | style, size, element | silent: missing size |
| 17 | `crates/scion-web/src/controls.js:8` | 5,812 | element | silent: class `scion-undefined` |
| 18 | `crates/scion-cli/src/docs.rs:601` | 89,241 | widget table | silent: undocumented |

**6 test files** (4,992 lines, 193,810 bytes): `scion-core/tests/control_tests.rs`, `scion-layout/tests/layout_tests.rs`,
`scion-android/tests/android_pack_tests.rs`, `scion-android/tests/runner_contract_tests.rs`,
`scion-wasm-abi/tests/abi_tests.rs`, `scion-web/tests/web_tests.rs`.

**5 regenerated files:** `ScionActivity.aar`, `classes.dex`, `scion.lock`, `ARCHITECTURE.md`, `llms.txt`.

**Total: 29 files.** Depending on the control, up to 8 more (216,652 bytes): `scion-layout/src/style.rs`; `node.rs`,
`control.rs` and `hot/mirror.rs` in core when it has new state; `scion-cli/src/verify.rs`; `scion-ios/src/common.rs` and its
test; `skills/scion/SKILL.md`. A new `MutationOp` adds more edits in the codecs and hosts.

- **Check against history.** `744dac0` touched 54 files, with 2,978 insertions. It added three kinds, two new operations,
  new accessibility roles and new test helpers, so 54 is not the cost of one kind.
- **The wire number is written by hand in six files:** 9, 11, 13, 14, 16 and 17. Android and wasm use the same values from
  separate tables. `runner_contract_tests.rs:797` checks Java against Rust, but only for kinds someone listed there.
- **The web has two mounters**, one in Rust (`dom.rs`) and one in JavaScript (`shell.rs`), and both need the kind.
- **No prelude edit is needed**: the builder is a method on `UiContext`.

### (h) Change the theme's colour tokens

| File | Lines | Bytes | Relevant lines |
| --- | ---: | ---: | --- |
| `crates/scion-ui/src/theme.rs` | 561 | 23,043 | 10-235, 377-447 |
| `crates/scion-ui/src/presets.rs` | 735 | 25,896 | 66-118, 180-200, 520-575, 631-676 |

- This is the best-contained task. Changing a value is one edit in one preset, and the contrast test in the same file
  checks it (`presets.rs:637`).
- **Adding** a token takes the struct field, a value in `light()` (and `dark()`, or it inherits the light value), an entry
  in `TOKEN_NAMES` (`theme.rs:377`) and an arm in `set_token` (`:385`). The test at `theme.rs:545` checks that listed names
  can be set. It does not notice a field missing from the list.

### Patterns across the tasks

1. **Large files.** Five files hold 39% of the 1,849,436 bytes that all eight tasks cover together: `ScionViewMounter.java` (187,567), `runtime.rs` (164,276),
   `mounter.rs` (124,970), `components.rs` (123,286) and `pack.rs` (117,831).
2. **The same list by hand in several places:** widget numbers, routes, button styles, token names. Compilers catch only
   some of them.
3. **Tests share the file with the code** in `router_host.rs`, `store.rs`, `theme.rs` and `presets.rs`, which adds to
   whole-file reads.

---

## Part C. What is missing for architecture-aware retrieval

| Capability | Status | Evidence |
| --- | --- | --- |
| Feature-ownership map (feature to files, tests and docs) | **ABSENT** | No `CODEOWNERS`; no match for ownership or feature maps in code, config or docs |
| Dependency graph, crate level | **EXISTS** | `ARCHITECTURE.md`, generated and gated by SCION013. Mermaid text only, with no JSON form. It leaves out `scion-finance` and `scion-travel` edges because they depend on `scion`, whose package is named `scion-framework` |
| Dependency graph, module or symbol level | **ABSENT** | No match; rejected earlier as "no measurable gain" for small apps (`docs/AGENT_EFFICIENCY_PLAN.md:161`). Framework work was not what that tested |
| Public-interface summary | **PARTIALLY-EXISTS** | `llms.txt` (73,131 bytes) lists names per crate with a digest, but no signatures or paths. `scion api show` gives both, for the facade only |
| Interface summary for apps and platform hosts | **ABSENT** | Outside the index (`api_index.rs:7-8`); `llms.txt` has their names only |
| Task-scoped retrieval of API and recipes | **EXISTS** | `scion docs --task`, `scion_context` |
| Task-scoped retrieval of files | **ABSENT** | The pack returns no paths |
| Change recipes ("adding X touches these files") | **ABSENT** | No such document for widget kinds, routes or tokens |
| Impact analysis (what a change affects) | **ABSENT** | No match in `crates/`, `docs/`, `skills/`, `ai/` or `scripts/` |
| Per-task modification scope | **ABSENT** | See below |
| Coarse write restrictions | **PARTIALLY-EXISTS** | `--read-only`; paths confined to `--root` with `.git` and `.cargo` refused (`workspace.rs:117`, `:161`); compose writes only `.rs` files under `crates/`; `knowledge evaluate` rejects changes to its judging files (`proposal.rs:39-75`) |
| Architecture lint | **PARTIALLY-EXISTS** | SCION012 covers `domain-*` crates. Neither lab has one |
| Saved agent benchmark for framework-level tasks | **ABSENT** | All 16 tasks in `benchmarks/agentic` build or repair small apps |

### Suggested order

These follow from the measurements. Their effect on an agent is unknown until it is tested.

1. **Isolate the frozen benchmarks** (A5) before more framework edits land.
2. **Write change recipes for widget kinds, routes and tokens**, with a test that fails when a listed path or anchor
   disappears. Task (g) gains most: its relevant part is 7% of what a whole-file read loads.
3. **Return `file:line` from `scion docs --task`.** The API index already holds both.
4. **Reduce the duplicated lists.** Generating the widget numbers from one table would remove hand edits in up to five
   files. `Button::mount` and `button()` could share one style function; the eject template is standalone by design, so it
   needs a test that compares it instead.
5. **Then** consider ownership maps and scope restrictions, which need new data and upkeep.

## Not verified

- Any effect on tokens, cost, acceptance or time.
- That the compiler reports exactly the errors listed for (g).
- The data loss in (e), the cut-off animation in (b) and the web fallback in (g) were read from source, not reproduced.
- Whether `ARCHITECTURE.md` and `llms.txt` are current at this commit.
- How `scion docs --task` answers these eight tasks.

---

## Part D. What was built (FRAMEWORK-08.2, 2026-12-28)

Appended after the audit. Nothing above was changed. Commits `d52119d` and the one that adds this part.

Two MCP tools, both **workspace or documentation** tools. Neither is a UI tool: those still drive the reference app only,
and `inspect_tree` now says so.

| Tool | Question | Where the answer comes from |
| --- | --- | --- |
| `scion_native` (`query`) | What is this widget, component or `scion:` tag on iOS, Android and the web? | The hosts' source, read when the CLI is built (`context_index.rs`) |
| `scion_layer` (`path`) | Which layer is this file or crate in, what may it depend on, and what does it use now? | The project's manifests, read on each call, and one table of rules (`context_layers.rs`) |

`scion_layer` works on the user's own project (`--root`) and on this repository. `scion_native` needs no project.

This changes three rows of Part C: the crate graph has a JSON form, and the architecture rules can be asked for.
**Still absent:** a feature-ownership map, impact analysis below crate level, change recipes, and paths from `scion_context`.

### How `scion_native` decides

It follows the argument of the host's `native::declare(..)` call through the constants and functions it names. A host that
declares nothing for a tag may still mention it elsewhere, and that is reported as what it is:

| State | Shown as |
| --- | --- |
| Declared | `yes`, with `file:line` |
| Acted on, not declared | says so, and that `native::supports` is false |
| Refused in code | `refused`, with the host's own reason |
| Never mentioned | `no` |
| Declared in a way the reader cannot follow | `unknown`, and a test fails |

The contracts are not read. While this was being built, iOS went from declaring nothing to declaring six tags, and five
components gained native forms. The answers followed without an edit here.

**It reports that code exists, not that a device ran it.** An `if` around a declaration is not evaluated either: a tag that
iOS declares only from some version on would be shown as declared.

### Measured size of an answer

Bytes of the `text` result against this repository. The token column is an **estimate** at 2.4 bytes per token, the figure in
`task_context.rs`. No model was run. The server sends each result twice, as text and as structured content (A4), for these
tools as for all others.

| Question | Tool | Tokens, est. | By `search` | By reading the source |
| --- | ---: | ---: | ---: | ---: |
| Is a menu native on each host, and what draws it if not? | 439 | 183 | 11,675 in three searches | 52,645 in four `native.rs` files |
| What is `scion:glass` on each host? | 494 | 206 | 8,907 in one search, cut off at 50 hits | – |
| What is `cx.switch` on each host? | 278 | 116 | – | 350,389 in three mounters |
| What may `scion-android` depend on? | 476 | 199 | – | 46,494 (`ARCHITECTURE.md` and the boundary audit) |
| Every layer of this repository | 1,549 | 646 | – | the same |

The last column is whole files. Someone who knew which lines to read would load far less; what the tool saves them is
knowing where to look. The searches are `native::MENU`, `native::declare` and `scion:native:menu`.

**Cost in every request:** `tools/list` went from 12,307 to 12,337 bytes, inside the limit of 12,400 that a test holds. The two
entries take 795 bytes, paid for by shortening 13 other descriptions.

### What keeps it true

| Kept by hand | Fails when |
| --- | --- |
| The view class of each widget kind, per host (`WIDGETS`) | a kind has no row, a mounter stops creating that class, or a subclass changes its parent |
| Three notes, such as "not blurred" on Android (`NOTES`) | the code the note rests on is gone, or the runner starts to use `setRenderEffect` |
| The layer of each framework crate | a crate in `crates/` has none, or a real dependency breaks the table |

Android's answers are compared with `scion_android::native::declared()`, the function the host calls at launch. `scion-ios`
does not build on the test host, so its list is read a second time, in a simpler way. The class and note checks were tried
by putting a wrong class, a missing row and a false note in, one at a time. Each failed.

### Limits

- A published CLI gets its index from `scion api dump`, which does not write the new rows yet. Until it does, `scion_native`
  in a packaged CLI says that it has no index.
- "Builds this from widgets" is said of any `scion-ui` component with no native request. It does not say which widgets.
- In a project, a crate whose name implies no layer and whose manifest names none is reported as having none. It is not guessed.
