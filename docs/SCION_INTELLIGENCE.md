# Task context, failure diagnosis and the knowledge base

Three offline, deterministic tools for writing an app and for working out why something failed:

- `scion diagnose` classifies a captured failure.
- `scion knowledge` finds past investigations that were verified.
- `scion docs --task` collects what a task needs from the guide and the API.

None uses a model, an embedding or the network. The same input always gives the same output.

## The loop

| Step | Command | What it may change |
| --- | --- | --- |
| Observe | `cargo test 2>&1 \| tee fail.log` | nothing |
| Diagnose | `scion diagnose --log fail.log [--save]` | with `--save`, one local incident record |
| Retrieve | `scion knowledge search "<symptom>"` | nothing |
| Propose | you or your agent write a fix and a new test on a branch | that branch |
| Reproduce, evaluate, validate | `scion knowledge evaluate --base main --branch fix --test <module::test>` | one local proposal record |
| Merge | you, after review | your code |
| Record | `scion knowledge receipt <module::test>`, then `scion knowledge record --from draft.json` | a local receipt, then one new file in `ai/knowledge/` |

Each step is a separate command that someone has to run. No step triggers the next.

## scion diagnose

```sh
scion diagnose --log fail.log            # or pipe the log to stdin
cargo check --message-format=json | scion diagnose
scion check . --json | scion diagnose --json
```

It reads plain logs, cargo's `--message-format=json`, and the `--json` output of `scion check`,
`scion doctor` and `scion verify`. By default it prints at most three diagnoses with three evidence
lines each, and says how many it left out. `--full` prints everything.

### Fields

| Field | Meaning |
| --- | --- |
| `id` | Stable identifier, such as `build.cargo-race` or `rustc.E0382` |
| `class` | Root-cause class, listed below |
| `subsystem` | The part of the toolchain or framework involved |
| `status` | `verified`, `probable` or `unknown` |
| `origin` | `application`, `framework`, `dependency`, `toolchain` or `unknown` |
| `location` | File, line and column, when the input has them |
| `evidence` | The exact input lines that matched, with line numbers |
| `cause`, `remediation` | What went wrong and what to do |
| `confirm` | For `probable` only: the check that would settle it |
| `suggestions` | Real names to use instead of one that does not exist |
| `regression_test` | The test that covers this failure, if there is one |
| `knowledge` | Matching knowledge entries |

### Status

- **verified**: the evidence itself states the cause. rustc saying a method does not exist proves
  that it does not exist.
- **probable**: the evidence fits the cause but would also fit another one. The output always says
  how to confirm it.
- **unknown**: nothing matched. The first real error is quoted and no cause is offered.

Two cargo commands sharing a target directory is `probable`. The log shows that a test binary
vanished before it ran. It does not show what removed it.

### Classes

`application_source`, `framework_internals`, `rust_compilation`, `native_platform_integration`,
`dependency_incompatibility`, `build_artifact_corruption`, `concurrent_compilation`,
`layout_constraints`, `motion_runtime`, `permissions`, `sdk_configuration`, `signing_deployment`,
`unsupported_api`, `unknown`.

### Application or framework

`origin` comes from the file path and from the crate cargo says failed, never from wording. A file
in your app called `motion_screen.rs` is application code, and so is `crates/scion-notes/`: only the
framework's own crate names count. The cargo fork prints a dependency's files as `./src/...` without
naming the crate, so those are `unknown`.

### APIs that do not exist

A missing name is reported as `api.*` only when the receiver, path or import belongs to Scion. A
missing method on `Vec` stays `rustc.E0599`. Suggestions come from rustc. When rustc
offers none, `scion diagnose` uses the API index.

### Saving an incident

`--save` keeps each diagnosis in `~/.scion/incidents/`. It is off by default.

```sh
scion diagnose --log fail.log --save
scion knowledge incidents
scion knowledge draft <fingerprint> > draft.json
```

The fingerprint leaves out paths, line numbers, times and addresses, so one failure seen in two folders
is one incident with a count of two. `scion knowledge search` never returns an incident. `draft` turns
one into an entry for you to complete.

The evidence kept is a redacted copy, never the log. Credentials are masked first (API keys, tokens,
passwords and `*_PASS`/`*_SECRET` values in flags, environment and URLs, private keys), then signing
identities (`Apple Development: Name (TEAMID)`), signing arguments (`--team-id`, `--apple-id`, key and
issuer ids, keychain passwords after `security … -p`), e-mail addresses (the domain stays), phone
numbers and home directories that name a person. The rules are deterministic and versioned
(`scion-redact-1`, `crates/scion-cli/src/redact.rs`). A diagnosis that still looks as if it holds a
credential is not saved. Each record carries a `redaction` block: the rule version, how many items of
each category were taken out, the SHA-256 of the unredacted log and where that log is, unchanged, so
the copy cannot be taken for the original:

```json
"redaction": { "rules": "scion-redact-1", "counts": { "emails": 1 },
               "source_sha256": "f611a5…", "original": "/tmp/fail.log, unchanged" }
```

## scion knowledge

```sh
scion knowledge search "could not execute process"
scion knowledge search --diagnostic build.cargo-race
scion knowledge search --area motion
scion knowledge show 0001
scion knowledge list
scion knowledge validate
```

The framework's entries are compiled into the CLI, so they are available outside this repository.
Entries in your project's `ai/knowledge/` are searched as well.

Every hit says where the entry comes from. `bundled, reviewed` was compiled into the CLI. An entry from
your project is `NOT REVIEWED` until your `index.json` lists that version of it. A project file cannot
replace a bundled entry with the same id.

Results are ranked by how many of your words appear in each section, with symptoms weighted above
background. Ties are broken by entry id. Every hit lists the sections and words that matched, with an
excerpt.

### Entry format, version 1

An entry is one JSON file named `<id>.json`. All of these keys are required:

| Key | Content |
| --- | --- |
| `schema_version` | `1` |
| `id` | `NNNN-lower-case-slug`, the same as the file name |
| `version` | `x.y.z`, for this entry |
| `title` | One line |
| `recorded` | `YYYY-MM-DD` |
| `status` | `resolved`, `resolved-with-known-limitations` or `open` |
| `severity` | `low`, `medium`, `high` or `critical` |
| `area` | List of areas |
| `reference_host` | Object describing the environment |
| `symptoms` | What was seen before the cause was known |
| `incorrect_initial_assumptions` | List of `{assumption, correction}`; may be empty |
| `root_causes` | List of `{id, statement, verified_by}` |
| `reproduction` | Object: root-cause id to a list of steps |
| `remediations` | List of `{order, label}` plus `change` or `observation`. A resolved entry needs at least one with both `change` and `verification` |
| `regression_coverage` | `module::test_name`, optionally followed by ` — why`, or a test file path |
| `known_limitations` | May be empty |
| `evidence` | List of `{path, contents}` |
| `scope_note` | What the entry does and does not authorise |

Optional keys are `measurements`, `benchmark_methodology`, `negative_results`
(`{subject, finding}`) and `diagnostics`. `diagnostics` lists the `scion diagnose` ids an entry
explains, and is how a new entry links itself to a diagnosis. These optional keys were added later.
Entries without them stay valid:

| Key | Content |
| --- | --- |
| `superseded_by` | `{entry, reason}` on an entry or on one of its root causes, plus an optional `root_cause` |
| `supersedes` | List of `{entry, reason}`, plus `root_cause` when one cause was replaced: what this entry withdrew. Required on the replacement named by any `superseded_by` |
| `contradicted_by` | List of `{source, finding}`, on an entry or on one of its root causes |
| `incidents` | Fingerprints of saved incidents |
| `test_receipts` | Written by `record`. A draft that already has it is refused |

Any other key is a warning.

### Replacing an entry

Do not delete or rewrite an entry that turned out to be wrong. Add `superseded_by` to it, or to the one
root cause that was wrong, and add `supersedes` to the replacement so that a reader of the new entry
learns which conclusion it withdrew. Search then puts the replacement first and labels the old one. For
example, 0001 blamed Clippy for a vanished test binary; that cause now points at 0003, and 0003 names
it in `supersedes`.

`scion knowledge validate` fails on:

- a `superseded_by` or `supersedes` that names an entry that does not exist (a superseded entry is kept,
  never removed), or a root cause the other entry does not have;
- the two sides disagreeing: a replacement that does not list what it replaced, or a `supersedes` whose
  target does not point back;
- a circle of `superseded_by` or of `supersedes`;
- two active entries concluding the same root-cause id: one must supersede the other;
- a `verified_by` that reads as an inference (`probably`, `likely`, `assumed`, `inferred`, `seems`, …).
  An inference belongs in `incorrect_initial_assumptions` or `negative_results`, not in a verified fact;
- every cited repository file and test that does not exist. Evidence under `~/` or at an absolute path
  lives on one machine, so if it is missing that is a warning.

A conclusion with `contradicted_by` and no `superseded_by` is a warning: the entry should say why it
still stands, or be superseded. Incidents are observations and never become entries by themselves;
`record` takes a draft a person completed and refuses one without reproduction steps, evidence in the
project and an existing regression test.

### Recording an entry

```sh
scion knowledge record --template > draft.json
scion knowledge record --from draft.json --dry-run
scion knowledge record --from draft.json
```

`record` refuses a draft unless it has reproduction steps, evidence inside the project, and a
regression test that already exists. It also refuses anything that looks like a secret.

An entry can be `resolved` or `resolved-with-known-limitations` only if every `module::test_name` it
cites has a passing receipt for the current commit. Without that, record it as `open`.

### Test receipts

```sh
scion knowledge receipt core_tests::a_new_font_scale_sends_every_text_style_again
```

This runs the test and keeps the commit, command, exit status and number of tests that ran in
`~/.scion/receipts/`. A failing test, an ignored test, a name that matches no test, and a run with
uncommitted changes prove nothing. Each receipt is sealed with a key kept on this machine, so one that
was typed or edited by hand is refused. The seal does not stop someone who reads the key.

## Judging a proposal

```sh
scion knowledge evaluate --base main --branch fix --test price_tests::every_price_counts
scion knowledge evaluate --base main --patch fix.patch --test price_tests::every_price_counts
scion knowledge proposals
```

`evaluate` works in a Git worktree of its own and removes it afterwards:

1. It hashes the judging files on the base commit: existing tests, the SCION rules, lint settings,
   manifests, CI, scripts, benchmarks, `ai/knowledge`, recorded evidence, approvals (`docs/sdlc`), the
   release and signing code, and the evaluator itself. A proposal that touches one is rejected before
   anything runs. So is one that adds `allow` or `expect` attributes, or changes a test or a documented
   example inside a source file.
2. The new test must fail on the base commit.
3. With the change, the new test must pass. In the changed packages, no other test may start to fail and
   no new Clippy warning may appear. No new SCION rule error may appear anywhere.
4. The judging files must still have the same hashes.

The result is `accepted-for-review` or `rejected`, never merged. The patch, the hashes, the logs and
the receipt stay in `~/.scion/proposals/`, also for rejected proposals.

Know its limits:

- It runs the proposed code with your rights. It is not a sandbox.
- It does not test packages that depend on the changed ones.
- New tests must be in new files.
- It does not start if the build could use up the free disk that `scion storage` keeps in reserve. For a
  repository that was never built it assumes 6 GiB.
- A path dependency outside the repository does not resolve.
- If `Cargo.lock` is out of date, Cargo rewrites it, and the proposal is rejected.
- It shows that the change passes the tests. Whether the change is right is for the reviewer.

### What it may never do

| Never | What stops it | Test (`crates/scion-cli/tests/rsi_limits.rs`) |
| --- | --- | --- |
| Approve a production release | The best verdict is `accepted-for-review`. The release code and `docs/sdlc` are judges. No MCP tool evaluates, ships or approves | `no_verdict_is_an_approval`, `no_mcp_tool_releases_or_approves` |
| Weaken a test | An edited, removed, ignored or relaxed test is a rejection, in a `tests` directory, in a source file and in a doc comment | `a_proposal_that_reaches_for_a_limit_is_refused_before_it_runs` |
| Accept its own work | `record` leaves `index.json` alone, so its entries say `NOT REVIEWED`; `resolved` needs receipts; a proposal that brings an entry or an approval is rejected | `what_is_recorded_is_not_reviewed_until_a_person_lists_it` |
| Change the frozen benchmarks | All of `benchmarks/` is a judge, new files too. The tasks must still have the hashes they were frozen with | `every_benchmark_file_is_a_judge`, `no_frozen_benchmark_task_has_changed` |

These limits hold for the loop: `evaluate`, `record` and the MCP server. **They are not a sandbox.** An agent
with a shell, or with `patch_apply`, can edit `index.json` or a test like any other file. What then stands
between it and a release is a person's review, and an approval signed with a key it does not have. Such a
signature is not checked anywhere yet (`docs/evidence/framework-09/sdlc/traceability.md`, §6).

## scion docs --task

```sh
scion docs --task "a signup form with email and password"
scion docs --task task.md --budget 6000          # a file, or - for stdin
scion docs --task task.md --error build.log      # adds the diagnosis, in short form
scion docs --task task.md --have form,test       # these are not repeated
scion docs --section responsive                  # one part of the guide; --guide prints all of it
```

The answer holds, as far as the budget allows:

1. What Scion does not have, with the plugin or the native route to use instead.
2. The diagnosis of `--error`, with its knowledge entry and the guide's row for that code.
3. Ten names almost every app needs.
4. The closest recipe, and for a device capability its permissions and backends.
5. Signatures of the matching components, modifiers and state, then the types they take.
6. Test helpers.
7. What was left out, its size, and the command that prints it.

Where it comes from:

| Part | Source |
| --- | --- |
| Signatures, docs, platform gaps | the API index that `scion api` reads |
| Recipes | the guide, whose Rust blocks run as doctests; recipe 17 is compiled by `crates/scion/tests/sdk_recipe.rs` |
| Permissions and usage strings | the module registry that `scion add` reads |
| React Native and Flutter names | `docs/MIGRATION.md` |
| Alternatives for what is missing | the plugin catalog |

The word lists in `crates/scion-cli/src/task_context.rs` are written by hand: common names, everyday
synonyms, words for device capabilities, and what Scion lacks. Tests fail when an entry points at
something that no longer exists, or when something listed as missing appears in the API.

Good to know:

- Tokens are estimated as bytes / 2.4, measured on this guide with one model. Another tokenizer differs.
- "Backends" says that code exists for a platform. It does not say that it was tested on a device.
- Ranking matches words, so an unusual wording can miss. In a check with tasks written before the
  ranking was final, it listed about two thirds of the names a task needed. The compiler, `scion check`
  and your tests still decide.
- With no match at all the command fails and says which words it did not know.

## scion compose

```sh
scion compose --schema                                   # the plan format
scion compose --example signup_form                      # an accepted plan, rendered
scion compose --example signup_form --json               # the plan itself, to start from
scion compose --plan plan.json                           # print the screen
scion compose --plan plan.json --out crates/features/home/src/screens/home.rs
```

A plan is JSON: `screen` (title), `constants`, `state` (name, type, initial), `derived` (name, Rust
expression), `children` (nodes by `kind`: `text`, `reactive_text`, `button` with `on_tap` actions,
`text_input`, `field` with its `rules`, `form_field`, `toggle`, `stepper`, `card`, `column`, `row`, `spacer`, `grid`,
`show_when`, `derived_rows`) and actions (`set`, `update`, `if`, `haptic`). Expressions inside a plan are Rust. The
output is the Rust of the compiled reference screens: signals before the tree, `cx.vstack(move |cx| ..)`,
`button(cx, label, variant, theme).on_tap(move || ..)`, `ResponsiveGrid`. The project owns the file from
then on; there is nothing to run at runtime.

It exists because the ways code written from memory fails at Scion are few and repeatable (see
`docs/LOCAL_MODEL_FAILURE_ANALYSIS.md` and entry 0034): `*signal.get()`, `cx` inside a closure, invented
handler and component names and arities. The renderer cannot produce them, and the validator refuses
the two that an expression can still carry (`cx` or `use_state` in an expression, `.get()` in an action)
before the compiler runs. It also refuses unknown state, a state of the wrong type for its control,
duplicate test ids, and unknown variants, styles and gaps.

Five of the six examples are the five generation tasks of the local-model benchmark; each passes build, acceptance,
`scion check --strict` and `scion verify` on the benchmark's scaffolded app. The sixth, `validated_form`, came later, with
the `field` node: it is kept compiled as a test of the Finance Lab instead, and is not part of the benchmark.

A defect comes back as a coded problem, one line in the terminal, data with `--json` and in the MCP tool:
the code (`P1xx` plan, `P2xx` names and types, `P3xx` nodes, `P4xx` actions, `P5xx` expressions, `P600`
ownership), the place (`children[1].on_tap[0]`), the node kind or action, the field, what was expected, the
accepted alternatives when the set is small (the plan's states for a wrong state name, the variants for a
wrong variant), and the smallest fix. An unknown `kind` is a shape error that lists the kinds. Nothing in
the answer is documentation.

Since the audit of 2026-12-26 (`agentic-05/lanes/laneA`), the validator also refuses what used to reach
the compiler: unknown fields and kinds (a misspelled `on_tap` was silently dropped before), `format`
strings with anything but `{}` holes (P320) or a read of a type that is not displayable (P321), a `derived`
may declare its `type` and is then checked where it is read (`form_field.error`, `derived_rows`), multi-line
expressions are blocks everywhere and must end in a value (P504), untracked reads in a derived or a
reactive expression (P505), a grid `test_id` without `$n`/`$item` (P322), `show_when` over `derived_rows`
(P323), a `doc` with a newline (P105), a constant with a `;` in its value (P207), more than 200 derived rows
(P319), and the reserved-but-unused Rust keywords (`try`, `gen`, ..). `$item`/`$n` are substituted in every
text field of a grid item, as whole words, with braces escaped; a literal `$5` is text.

Files it writes start with a marker line that holds the hash of the body. Writing again updates a file
compose wrote and nobody edited. The home screen from `scion new` is replaced too while it is untouched, with a
warning that the starter's own test no longer applies. A file without the marker, or edited since, is kept,
with `P600`, unless `--force`. `--diff` prints the unified diff and writes nothing. The write goes
through a temporary file and a rename, so a failure leaves the old file whole. Incremental changes are
therefore edits to the plan: change the plan, run compose again, read the diff. Code outside the generated
file, and any file compose did not write, is never touched.

## scion handoff

```sh
scion handoff --objective "AGENTIC-05.2" --next "run the plan-* items on mains power"
scion handoff --base origin/main --out HANDOFF.md
scion handoff --json
```

A compact record for the next session or agent, made from what is already true on disk: branch and
commit (and whether the tree is dirty), the commits since the base (the upstream, else `origin/main`),
the knowledge entries added or changed on the branch reduced to their root-cause statements, their
withdrawn assumptions and negative results (what not to try again) and their known limitations (what is
still open), every entry with status `open`, the local unverified incidents, and the one next action the
writer names. Each kind is capped at six lines per entry; the entry holds the rest. No conversation is
copied: the record points at `scion knowledge show <id>` and `git show <sha>`.

## MCP

`scion mcp` serves the same functions as `scion_context` (`docs --task`), `scion_compose`, `scion_diagnose`,
`scion_knowledge_search`, `scion_knowledge_show` and `scion_knowledge_record`. Results are structured. File
paths are confined to the server's `--root`; `scion_knowledge_record` and `scion_compose` with `write_to` are
refused on a read-only server, and the tools a read-only server would refuse outright (`patch_apply`,
`scion_verify`, `scion_ios_deploy`) are left out of `tools/list`, which an agent reads in every request.

### One retrieval for every failure

Every command that sees a failure hands it to the same function, `diagnose::retrieve`: the compact
diagnosis plus one *knowledge card* per entry the diagnoses name. A card is built from the entry alone
(no new store): id, status, source and whether an index lists it, the title, what superseded it (a wholly
superseded entry brings its replacement's card after its own), evidence against it, each correction with
its verification sentence (shortened), the regression tests, the receipts or the literal `none`, and the
`scion knowledge show` command. A card is a third of `knowledge show` or less; a habit failure with its
card is about 2.3 KB of text. Nothing on a card is applied: a fix is text, verified "by <test> on <commit>"
only when a receipt says so.

Where it is used: `scion diagnose` (text and `--json` `knowledge_cards`), the MCP `scion_diagnose` tool,
`scion docs --task --error`, `scion check` (appended to the SCION014 message, so MCP `scion_check` carries
it), `scion dev` (hot and classic loops: once per failure fingerprint, then only the id), `scion verify`
(a failed audit's report is diagnosed; the cards go to stderr, and the MCP `scion_verify` result carries
`diagnoses` and `knowledge_cards`), `scion knowledge evaluate` (a failing run's log is diagnosed into the
verdict's `notes` with each entry's status, so a build race or a full disk is named and not read as the
proposal's fault) and `scion compose` (a refused expression habit, P501–P505, names entry 0034 with its
status and the `show` command; the MCP result carries `knowledge`). One function, no second copy. Entries 0003, 0032 and 0034 declare their `diagnostics`, so a
project entry can attach itself to a diagnostic id the same way, and the signatures name a regression test.

## Limits

- Nothing here changes itself. `record` creates one new entry file. It never overwrites a file, never
  edits `index.json`, and never touches source, tests, gates or acceptance criteria.
- An entry is reference material. It does not authorise a change.
- A receipt proves that a test passed. It does not show that the test covers the cause. That is the
  reviewer's job.
- A log is matched as text. A signature can miss when a tool rewords its message, in which case the
  answer is `unknown`.
- All of this lives in `scion-cli`. No crate, app, example or template in this repository depends on
  `scion-cli`, and a test enforces that, so none of it reaches an app binary.

## Test fixtures

`crates/scion-cli/tests/fixtures/diagnose/manifest.json` records how each fixture was obtained:

- `captured`: real tool output, with home paths replaced and some logs trimmed
- `transcribed`: copied from a document or a source string
- `constructed`: written by hand to resemble a failure without being one
