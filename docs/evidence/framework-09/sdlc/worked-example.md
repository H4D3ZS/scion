# Worked example: 08.3, 08.4 and the comprehensive directive in the Hybrid profile

Design by A16, read at `a268201`. Labels as in `profiles.md`. The history is real. The records are what the
profile would have asked for; none existed.

## 1. Result

| Case | Caught by | When | Certain? |
|---|---|---|---|
| Frozen candidate that was never green | The release gate: evidence must be for the candidate commit | At the freeze, 08:40, before any round | **Yes**, if the freeze is recorded. It compares two commit ids |
| `--screen` inert, with a green test | The control rule: the result must differ from a run without the option | When the feature was accepted, 9 December | **Only if** the criterion named an observation. No existing Scion check would have caught it |
| "Passed `scion verify`" meant one screen | The scope rule: 1 of 26 is not `passed` | At the first claim | **Only if** the requirement said "every route" |

The first is mechanical. The other two depend on a well-written criterion. A record cannot supply a question
nobody asked; it can refuse an answer that is smaller than the question.

**All three need little.** Stories, acceptance records and releases are enough. Sprints, phases and decisions
would have changed nothing here.

## 2. The milestone as Hybrid records

| What happened [record] | Record |
|---|---|
| The owner's directives, sent as messages. No directive text is in the repository (A1 §1) | `REQ`, approved by the owner, `source` naming the message |
| Workstreams P0 to P9, A1 to A20 | `STORY`, each naming a requirement |
| "The runner bundles no androidx" | `ADR` |
| The comprehensive directive replaces 08.4's scope but not its order (A1, C1) | `CHG` on the 08.4 requirements |
| `full-gate.sh`, the emulator probe, the per-route sweep | `ACC`, with tier and commit |
| `431a793` | `REL` in state `candidate` |
| "Production readiness remains NO-GO" | No approval on the release, and two criteria `blocked` |

**What requirement records alone would have shown.** A1 §9 lists seven things that directives asked for and
that fell through. Two examples: `FRAMEWORK_07_3_REPORT.md` was required and never written, and five directives
asked for recordings that do not exist. As criteria they would have stood in `STATUS.md` as *not executed* since
the day they were asked for. They were found by an audit that read every directive again.

**iOS** is the case for `blocked`. P1 had no simulator and no device. The reports say so clearly, in prose, many
times. One record per criterion says it once, and no summary can lose it.

## 3. The frozen candidate

**What happened [record: 08.4 §1.1, `gate-repeatability.md`].**

| Time, 29 Dec | |
|---|---|
| earlier | Last green full gate, on `f1a9256` |
| 08:21:53 | `16cb7bc`: a store build fails when its verify could not run. Five test targets are run, chosen by searching for three strings |
| 08:40:00 | `431a793`, seven commits later, is frozen |
| 08:42:50 | Round 1 starts. Step 14 fails: `a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit` |
| | Four rounds, 79 minutes of gate time, all red |

**The record.**

```json
{
  "schema_version": 1, "id": "REL-0083", "title": "08.3 regression candidate", "created": "2026-12-29",
  "state": "candidate", "version": "08.3",
  "candidate": "431a793",
  "scope": ["REQ-0083"],
  "gates": ["REQ-0083/C1"],
  "rollback": "f1a9256"
}
```

`REQ-0083/C1` is "the full gate passes". Its newest acceptance record names `f1a9256`. **The check:** the
evidence is for another commit. I ran the comparison: 54 commits and 107 files under `crates/`, `examples/` and
`templates/` lie between them. So `candidate` is refused, with "REQ-0083/C1: not executed at 431a793; last passed
at f1a9256".

That answer comes at 08:40 and costs nothing. The way out is one gate round, which is what found the failure.

**The weak point:** this freeze was a message and a worktree. Without a release record there is nothing to refuse,
and the next place that asks is `scion ship`. (Commit ids are shortened here; a record holds them in full.)

**Two more things that the records fix.**

- *Which commit was green?* The 08.2 report and a commit message both said `228e86d`. It was `f1a9256`. A
  record takes the commit from the receipt.
- *What would `16cb7bc` break?* A change record has an `impact` list, but **it would not have helped by itself**:
  the author searched for the wrong strings and would have listed the wrong tests. Only running everything on
  the candidate catches that.

**What the rounds were still good for.** Round 2 also failed step 25, which turned out to be a race that fails
in 20 of 200 runs. A candidate that was green once would have had the same race. In records, step 25 is `passed`
in three rounds and `failed` in one on one commit, so it is `inconclusive` until the cause is named, and
`failed` after. Today, `ReceiptStore::passing` would answer "passed" (`traceability.md` §5.4).

## 4. `--screen`

**What happened [record: 08.3 §4.13; code].** `addd8f7` on 9 December added `scion verify --screen <route>`. The
route went into an environment variable that nothing read, and into the report as `booted_screen`. The test
asserted that `booted_screen` was the route it had asked for. It was green for 20 days. `79be3d6` replaced the
field.

**What the existing tools would have said:**

| Tool [code] | Answer |
|---|---|
| Does the cited test exist? | Yes |
| Receipt | A valid, sealed `passed` |
| `scion knowledge evaluate` | Rejects it, for other reasons: `verify.rs` and `main.rs` are judges, and it edits an existing test file. Its test of substance, "fails without the change, passes with it", does not help: the field did not exist before, and holds the route after |
| `p6_declared_options_are_read` | Passes. The option was read |

**None of the four says that the flag does nothing.** They ask whether the test exists, ran and changed colour.
None asks whether it could tell.

**The record.**

```json
{
  "schema_version": 1, "id": "STORY-0041", "title": "Verify one named screen", "created": "2026-12-09",
  "state": "in-progress", "type": "feature",
  "criteria": [{
    "id": "STORY-0041/C1",
    "text": "`scion verify --screen <route>` audits that route and not the launch screen",
    "method": "observation",
    "observe": "/scenarios/0/node_count",
    "control": "the same command without --screen"
  }]
}
```

- `/scenarios/0/node_count` is the same in both reports: `run_verify_hello_lippie_on_screen` called the plain
  audit and then set the field, and its comment said "the audit itself is unchanged" [code at `431a793`].
  **Refused: the option changed nothing.**
- An author who points to `/booted_screen` instead gets a difference, `checkout` against nothing. But `checkout`
  is in the command. **Refused: an echo**, a second pointer has to differ.

**How it can still go wrong.** The author can write `"method": "test"` and never name an observation. The skill
can say that a new option or setting always needs one; the check cannot know. An author can also point to a
value that varies by itself. And the rule proves less than it seems: see its limit in `traceability.md` §5.2.

I did not run the old binary. The first point follows from the source. The rule itself I ran on P7's reports.

## 5. "Passed `scion verify`"

**What happened [record: 08.3 §4.13, 08.4 §4].** Both labs passed 22 scenarios. Each scenario had the same
`node_count`: 77 in Finance, 81 in Travel. It was the launch screen every time. When P7 laid out every route,
9 of 53 failed, and none of the nine was a launch screen.

**The record** is the example in `daedalus-contract.md` §4: exit code 0, `covered: ["welcome"]`, state
`not-executed`. The criterion says `"scope": { "unit": "route", "of": 26 }`, so `passed` is refused for it.

The narrower claim stays available, and is true: a criterion "the launch screen passes" is `passed`.

**The denominator drifts when people copy it.** This milestone's own reports show it: 08.3 says "one of 26 in
each lab"; 08.4 counts 27 for Travel. Both are right about something. Travel has 26 screens in its `Route` type,
and `JourneyForm` with and without an id makes 27 routes [code: `examples/scion-travel/src/routes.rs`]. So
`scope` names its `unit`, and `of_from` names a test that holds the number.

## 6. What else the replay turned up

**The repair of the frozen candidate removed two assertions.** `fae28ec` moves the failing test from
`production` to `post-dev`. Its message says that the archive and its dSYMs are "no longer asserted here", and
that covering them needs an app that can be verified. The 08.4 report says only that "three literals follow".
I found no other test under `crates/scion-cli/tests` that names `xcarchive`.

The change may well be right. The point is who decided: the author of the guard also changed the test that
failed against it, and recorded it as "Decision (the author's)". Under this profile, the test's hash changes
(`034abe4d6b0b` to `d370ccd14efe`), so a change record is needed, with:

```json
{ "test": "release_tests::a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit",
  "lost": ["App.xcarchive/dSYMs is in the cache", "the out directory has the archive's dSYMs", "a production ship is cached"] }
```

and an approver signs it, or asks for a new story to win the coverage back. **The owner should see this one
now**, whatever happens to this design.

**A correction to 08.3 §4.5.** It says that knowledge entry 0011 named "a test that was never written". The test
was written on 23 December (`ca837ee`), in the same commit as the entry. `03b8c9e` removed it at 06:43 on 29
December, and `400517d` brought it back at 07:56. In between, 29 commits had an entry that cited nothing. So the
check caught something more common than an invented test: **a rewrite that removed the evidence of an older
claim.** That makes rule 2 more useful, and it is an argument for running it in `scion check`, where the author
of `03b8c9e` would have seen it. Today it runs in the test suite and in `scion knowledge validate`.

**Decisions with no approver's record.** The owner accepted `228e86d` as the baseline, and ruled on store builds.
Both are reported second-hand in a report. An approval would hold the ruling itself, and what it covers.

## 7. What it would have cost

| Record | How many | Remark |
|---|---|---|
| Requirements | about a dozen directives, some with many criteria | Most of the work, once |
| Stories | about 40 workstreams | They exist as briefs |
| Acceptance | one per criterion and commit | The reports already contain them as prose |
| Releases | 2 | `f1a9256`, `431a793` |
| Changes | about 5 | |
| Signatures | about 15 | Interrupts the owner; the main cost |

These numbers are estimates from A1's tables, not counts. **The design would replace prose, or it is not worth
having.** If the reports stay as long as they are and records come on top, it only adds work.

## 8. What no record would have caught

- The recorder that caused the jank it recorded (`c09b04b`). The numbers were real; the instrument was not
  neutral.
- A gate script whose failure was hidden by a pipe. Evidence made by a broken tool looks like evidence.
- A wrong requirement.
