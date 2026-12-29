# Commands, checks and what agents are told

Design by A16, read at `a268201`. Labels as in `profiles.md`.

## 1. The surface

**One new option, no new command, no new binary.**

| Command | Change |
|---|---|
| `scion new <name> --methodology <m>` | New option. Writes `[sdlc]`, `docs/sdlc/`, one story |
| `scion check` | Reads the records. Same receipt, two more lines |
| `scion ship` | A store build needs an approved release, when the app has `[sdlc]` |
| `scion docs --write` | Also writes `docs/sdlc/STATUS.md`. SCION013 then reports it when it is stale |
| `scion docs --task` | Adds a few lines on the next record, when the app has `[sdlc]` |
| `scion handoff` | Adds open stories, and criteria that failed or are blocked |
| `scion knowledge receipt` | Unchanged, and already the way to get evidence for a test |

There is no `scion sdlc` command. Records are files; people and agents edit them, and `scion check` judges
them. If writing them by hand turns out to go wrong, the model for a writer is `scion knowledge record`.

## 2. `scion new --methodology`

```
scion new demo --architecture enterprise --methodology hybrid
```

- Both options are read together (`profiles.md` §4). Without `--methodology`, the files are byte for byte those
  of today.
- An unknown value is an error that lists the six. `starter` with anything but `agile` or `kanban` is an error
  that names `standard`.
- **Given twice, it is refused with no extra work.** That comes from the table of options since `7388c96`
  [code: `help.rs:175`]. It holds only if the option is added to that table.
- `p6_declared_options_are_read.rs` then demands that a file named for `new` reads it. It does not prove that the
  value **changes** anything; its own header says so. So the option needs a test that two methodologies write
  different files. That is the `--screen` lesson applied to this design.

**What it writes:** `[sdlc]` in `scion.toml`; `docs/sdlc/README.md`; `.gitattributes`; and one real story:
"Tapping the button on Home counts", whose criterion names a test that the app already has. In `starter` that is
`app::the_home_counter_counts` [code: `templates/workspace/app_test.rs:22`]; in `enterprise`,
`app::the_home_counter_counts_and_is_there_after_a_restart`. So a new project has a true example and passes
`scion check`. No `approvers` file is written: an empty list of approvers would look like a decision.

**For an existing app:** write the `[sdlc]` table by hand. `scion check` says what is missing.

## 3. `scion check`

Two lines in the receipt, both in the default mode, since they cost only file reads and Git queries:

```
sdlc_records     pass     hybrid: 4 requirements, 11 stories, 31 results (24 passed, 1 failed, 0 unsupported, 3 not executed, 2 blocked, 1 inconclusive)
sdlc_approvals   pass     3 approvals verified; 1 approver: work and approval are not separated
```

The first line gives all six counts, so a reader cannot take "pass" for "everything passed". `pass` means that
the records are true, not that the work is finished.

| Situation | Outcome |
|---|---|
| No `[sdlc]`, no `docs/sdlc/` | `nothing to check` |
| No `[sdlc]`, but records | **error** |
| `[sdlc]`, no records yet | `nothing to check`, and the detail says so. A store build is refused |
| A record cannot be read | SCION028, as for any other file |
| No Git history, or no `ssh-keygen` | `NOT RUN`, so `DEGRADED` |

Do not copy `check_sdk_consistency` for the third row without its fix (A17): that check goes quiet in the one
configuration that fails.

## 4. `scion ship`

For a store-bound build of an app with `[sdlc]`, beside the existing gates in `run_preflight`:

1. A release record in state `candidate` names a commit. `HEAD` differs from it in `docs/sdlc/` only.
2. The working tree is clean. `scion check` passes on a dirty tree today [record: P9, item 4]; evidence for a
   commit says nothing about uncommitted files.
3. Each criterion in scope is complete at that commit, or named in a waiver that has not expired.
4. The release has an approval that verifies.

`AuditPolicy` decides as for the other gates: a store build fails, `--dry-run` says what would block, `dev` and
`post-dev` warn. The preflight must not write any of these files.

**Without `[sdlc]`, nothing changes.** `scion ship --upload` then has no approval step, now or under this design.
"An agent may never self-approve a production release" holds there only as far as the credentials are kept from
it. Whether an upload should always ask is a question for the owner (§8).

## 5. Side effects on code that exists

| Place [code] | Effect | Needed |
|---|---|---|
| `fingerprint.rs:47` | Every setting in `scion.toml` except version and build number is part of the native fingerprint. Editing `[sdlc]` would rebuild and re-sign every cached shell | Leave out `sdlc.` there. It also states in code that `[sdlc]` never reaches a binary |
| `hot_dev.rs:125` | Saving `scion.toml` reloads the running app | Harmless |
| `proposal.rs:46` | `ai/knowledge/` is protected from proposals, `docs/sdlc/` is not | Add it to `JUDGE_DIRS` |
| `workspace.rs:163` | `patch_apply` refuses `.git` and `.cargo` only | Also refuse `docs/sdlc/approvals/` and `docs/sdlc/approvers` |
| `skills.rs:405` | `write_agents_md` overwrites `AGENTS.md` without looking. A team's own text is lost on `scion skills install` | **A defect today.** `write_project_docs` refuses in the same case. Fix it before a profile adds a line there |
| `skills_tests.rs:56` | Expects seven skills | Changes with §6 |

## 6. What agents are told

Principle: **say little, at the moment it matters.** A profile must not cost context in each prompt.

| Channel | Without `[sdlc]` | With it |
|---|---|---|
| `AGENTS.md`, generated | nothing | One line: the methodology, and "read `scion-sdlc` before you start or finish a story". The file is limited to under 100 lines by a test |
| Skill `scion-sdlc`, new | not installed | The triggers below, one example of each record, the list of what an agent may not do |
| `scion docs --task` | nothing | At most five lines: the story that matches the task, its criteria, the next record |
| `scion_check` (MCP) | as today | The two lines of §3. Each error says which record to write or run |
| `scion handoff` | as today | Open stories and unmet criteria, each with its reason |

`scion-sdlc` is a skill of its own and not a reference of `scion`, because the references of `scion` are the guide
whose recipes compile [code: `skills.rs`, `full_guide`]. `install_skills` installs every bundled skill, so it
needs a condition; otherwise each starter app gets a process manual.

**No new MCP tool.** `patch_apply` writes the records, `scion_check` judges them, `scion_layer` answers where
code belongs. A tool description is paid for in every session.

### The right record at the right time

| When an agent | It proposes | Not |
|---|---|---|
| gets a request that no story covers | a story in `draft`, with criteria | code first and a story to match |
| would change a crate's layer or add a dependency | a decision (Hybrid and Waterfall: before the code) | |
| finds that an approved requirement is wrong | a change record, and stops that story | an edit of the requirement |
| fixes a defect | a defect story and a test that failed before. `scion knowledge evaluate` checks exactly that | |
| finishes a task | `scion knowledge receipt <test>`, then an acceptance record | the word "done" |
| cannot run something | an acceptance record: `blocked`, and what is missing | leaving it out |
| sees two runs disagree | `inconclusive`, with both runs | running it again until it passes |
| must change a test that evidence cites | a change record with `lost`, then waits | committing the change with the fix |
| thinks a release is ready | a release in `candidate`, and the command to sign it | an approval |

**Agents never** write in `approvals/` or `approvers`, type `accepted` or `approved`, edit or delete an
acceptance record, or remove anything from `require`.

## 7. Who would build what

From `workstream-ownership.md`. Nothing here should start before A17 has settled the six-state contract for `verify`.

| Order | Piece | Owner |
|---|---|---|
| 0 | Receipts that disagree (`traceability.md` §5.4); the overwritten `AGENTS.md` | A15, with A18 |
| 1 | `sdlc.rs`: read and validate records. `check/sdlc.rs`: the rules | A15 |
| 2 | `[sdlc]` left out of the fingerprint; `JUDGE_DIRS`; `patch_apply` | A15 |
| 3 | `--methodology`, templates | A8 (templates), A15 (option) |
| 4 | The gate in `run_preflight` | coordinator (`ship.rs`) |
| 5 | Skill, `docs --task`, `handoff`, `STATUS.md` | A18 |

**Smallest useful part:** steps 0 to 2 with stories, acceptance and releases only. By `worked-example.md`, that
would have caught all three cases. Requirements, sprints and phases can follow when a team asks.

**Tests that must exist before this counts as built:** each rule of `traceability.md` §5 has a planted fault
that it rejects and a near miss that it accepts, as `p6_every_verify_check_fires.rs` does for `scion verify`; a
release binary built with and without `[sdlc]` has the same bytes; and `scion new` without the option writes what
it wrote before.

## 8. Questions for the owner

1. **Should an upload to a store always need a signature, also without a profile?** I left today's behaviour
   alone. The absolute rule suggests yes.
2. **Which key is the owner's?** The design needs one that asks for a touch or a passphrase.
3. **Should this repository use the Hybrid profile itself?** Its gate script is in `~/.scion-gate/`, outside the
   repository, so evidence made with it cannot be reproduced from a checkout. That would have to move first.
