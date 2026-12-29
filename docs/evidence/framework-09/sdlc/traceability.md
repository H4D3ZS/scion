# Traceability, states and approvals

Design by A16, read at `a268201`. Labels as in `profiles.md`.

## 1. A correction to the brief

The brief calls the layer rules (SCION026 to SCION028) "the only existing mechanism that could carry an
approval gate". **They are not, and they are the wrong one.** They read manifests and say nothing about time,
evidence or people. SCION028 is not a dependency rule either: it reports input that could not be read
[code: `check.rs:308`]. Four other mechanisms already do most of the work:

| Already there [code] | What it does | Used here for |
|---|---|---|
| `TestIndex::resolve`, `knowledge.rs:1078` | Resolves `module::test_name` to a file, or says it does not exist | Every test a record names |
| `ReceiptStore`, `receipts.rs:285,317` | Runs a named test, ties the result to a commit, notes a dirty tree, seals it | Evidence that a test **ran** |
| `scion knowledge evaluate`, `proposal.rs:46-73` | Refuses a proposal that touches its judges, edits a test in place or adds lint suppressions. The best result it can give is `accepted-for-review`, and it merges nothing | The rule against weakening tests |
| `AuditPolicy`, `ship.rs:847` | Blocks store builds, previews on a dry run, warns elsewhere | The release gate |

`scion check` runs none of the first three. `scion knowledge validate` is a command of its own.

## 2. The chain

```
REQ-0003 ── STORY-0012 ── STORY-0012/T2 ── commit ── test ── ACC-0031 ── APR-0007
   criterion REQ-0003/C1     names its        names the     named by    names criterion,   signs the hashes
                             requirement      story id      criterion   commit, test       of the records
```

| Link | Written where | Checked how |
|---|---|---|
| story → requirement | `requirement` in the story | The file exists. Mandatory in Hybrid and Waterfall |
| criterion → test | `test` in the criterion: `module::test_name` | `TestIndex::resolve` |
| commit → story | The id anywhere in the message. No trailer is needed | `git log`; the id exists. Commits without one are counted, not refused |
| acceptance → criterion | `criterion` | It exists |
| acceptance → commit | `commit`, in full | Git has it, and it is an ancestor of `HEAD` |
| acceptance → test run | `test_receipts`, copied from the store | Receipt names the same test and commit, and passed |
| acceptance → file | `evidence[]`: path and SHA-256 | Exists, hash matches. Outside the project: warning, as in `knowledge.rs` today |
| approval → records | `subjects[]`: id and SHA-256 | Hash matches the file now. Any later edit voids the approval |

### Identifiers

`^(REQ|ADR|STORY|ITER|ACC|CHG|REL|APR)-[0-9]{4,}$`. Criteria append `/C1`, tasks `/T1`. The file is named for
the id. Numbers are sequential and never reused.

Two branches can take the same number. The file name is the id and nothing more, so Git reports that as a
conflict. (Knowledge entries add a slug to the name, which is why `validate_directory` has to look for it.) The
branch that merges second renumbers. Its ids are still only its own at that point.

## 3. States of a record

Written in the file: everything in plain type. **Computed, and an error if typed: bold.**

| Kind | States |
|---|---|
| requirement | draft → **approved** → withdrawn |
| story | draft → ready → in-progress → done → **accepted**; or dropped, with a reason |
| iteration | planned → open → closed → **approved** (Waterfall phase) |
| change | proposed → **approved** or **rejected** → applied |
| release | draft → candidate → **approved** → **released** (an acceptance record holds the package's SHA-256) |

`"state": "accepted"` in a file is refused with: "accepted is not written, it is signed". So nobody can mark
their own work accepted by editing it.

## 4. States of evidence

An acceptance record has one of the six states and, unless it is `passed`, a `reason`.

| State | In an acceptance record | Never read as |
|---|---|---|
| passed | Ran on this commit, and the property held in the whole scope of the criterion | |
| failed | Ran, and it did not hold | |
| unsupported | Cannot exist on this platform or configuration | done, without an approved change |
| not executed | Could have run and did not | passed |
| blocked | A tool, device, permission or credential is missing. `reason` names it | failed |
| inconclusive | Ran, and the result cannot be determined, or runs disagree | passed or failed |

**Existing types do not map one to one**, and a converter has to know it [code]:

| Existing value | State |
|---|---|
| `CheckOutcome::Pass`, `Fail` | passed, failed |
| `Skip::NotRun` | blocked if a tool is missing, otherwise not executed. The detail says which |
| `Skip::NotAskedFor` | not executed |
| `Skip::NothingToCheck` | **None of the six.** No claim was made, so no record may be written from it |
| `receipts::Outcome::NotRun` | not executed. It joins three cases: no match, ignored, build failed |
| `verify` with `not_run` | not executed |

### Complete

**A criterion is complete** when its newest state is `passed`, no other record for that commit disagrees, and
the evidence still covers the current source (§5, rule 6).

**A story or requirement is complete** when it has at least one criterion and each is complete. No criteria
means *not executed*, not complete.

**`done` is not complete.** `done` says that the work stopped and every criterion has a result, whatever it is.
Complete says that the evidence holds. A blocked story can be honestly `done`; `STATUS.md` shows both, and only a
waiver lets an approver accept it as it is. In a `starter` app, where only stories are asked for, `done` needs the
criterion's test to exist.

**A release is complete** when every criterion in its scope is complete **at the candidate commit**.

`unsupported` counts only with an approved change record that takes the criterion out of scope. `blocked`,
`inconclusive` and `not executed` never count. An approver may still ship with them, by a waiver that names
each one and expires. The waiver changes the decision, never the state.

A summary gives six numbers. When it needs one word, it is the worst: failed, inconclusive, blocked, not
executed, unsupported, passed.

## 5. What `scion check` verifies

All rules read files or run a Git query. None builds or runs a test. Two codes would do, the next two free when
this is built (SCION029 and SCION030 at `a268201`).

| # | Rule | Reuses | Severity |
|---|---|---|---|
| 1 | Records parse, have known keys, and their id is the file name. Numbers are unique | `validate_structure`, `validate_directory` | error |
| 2 | Every id, test, file and commit that a record names exists | `TestIndex::resolve`, `validate_references` | error |
| 3 | A bold state of §3 is not typed. A `done` story has a result for each criterion | new, a lookup | error |
| 4 | `passed` needs: a passing receipt for its commit when the criterion names a test; full scope (§5.1); a control when it names an observation (§5.2) | `receipts.rs` | error |
| 5 | Records of one criterion on one commit agree. Otherwise it is `inconclusive` | new, a comparison | error if any claims `passed` |
| 6 | Evidence is **current**: nothing changed since its commit except `docs/sdlc/` | `git diff --quiet <commit> HEAD -- . ':(exclude)docs/sdlc'` | reported; an error for a release |
| 7 | A cited test is still the text that was accepted: `test_sha256` over the test function | `test_items`, `proposal.rs:233` | error without a change record |
| 8 | Approvals verify, and the hashes they sign still match | `ssh-keygen -Y verify` | error |
| 9 | The rules of the active profile (`profiles.md` §3) | new, counts and order | error |
| 10 | `docs/sdlc/` exists and `scion.toml` has no `[sdlc]` | | **error, not a skip** |

Rule 10 exists because of a defect of this milestone. SCION021 returns `NothingToCheck` when `[sdk]` is empty,
and that is exactly the configuration that fails on hardware [record: 08.4 §4, P2; code: `check.rs:602`].
Records without the table that governs them are the same shape.

When Git cannot answer, the outcome is *blocked*, not a pass: `Skip::NotRun`, so the gate is `DEGRADED`. This
will happen. The CI here fetches `--depth=1`, and rule 6 then fails with status 128, not 1 (tried in a scratch clone). That
CI also calls `check --strict` without `--require-tools`, so `DEGRADED` exits 0 there.

### 5.1 Scope: the denominator is part of the claim

```json
"scope": { "unit": "route", "of": 26, "of_from": "routes::tests::every_route_is_listed" }
```

An acceptance record lists what it `covered`. `passed` requires every item. With one route of 26 looked at,
the state is `not-executed`, and `covered` and `not_covered` say which is which. `of_from` names a test that asserts the count,
because a number typed by hand drifts. Once `every_route()` exists (A17), the `scion verify` report should
carry the number and the record should point to it.

### 5.2 Control: does the evidence depend on the thing it is about?

This is the one new idea here, and the milestone needs it. A receipt proves that a test ran. It cannot prove
that the test would notice.

```json
"observe": "/scenarios/0/node_count",
"control": "the same command without --screen"
```

The acceptance record names two JSON reports, `subject` and `control`. The check reads the pointer in both, and
refuses `passed` when:

- the two values are **equal**: what was asked for changed nothing; or
- the subject's value is only an **echo**: it appears word for word in the command. An echo can be listed, but a
  second pointer has to differ too.

`observe` is written in the criterion, before the work. Chosen afterwards, it could be any number that happens
to differ, such as a frame time.

**Tested on this repository's data** with a short script over P7's per-route reports, which are not committed
yet (`docs/evidence/framework-08/audit/labs-verify/`). With `--screen` honoured, all 51 routes that are not the
default differ from the default on `node_count` (Finance 113, Travel 121), so the rule accepts all of them.
With `--screen` inert, both runs audit one tree and the rule refuses.

**Its limit, from the same data:** `lock` and `search` in Finance both have 111 nodes, `alerts` and `taste` in
Travel 151, the two journey forms 272. So this observation proves "not the default screen", not "the screen I
asked for". A better pointer is a text that only that screen has.

### 5.3 What the checks cannot see

- Whether a requirement is right, or a criterion says what the requirement means.
- A test that runs, passes and asserts too little, when the criterion has no observation.
- A test weakened through a helper it calls. Rule 7 hashes the function, not what it uses.
- A test whose file is never compiled. `TestIndex` reads text [code: `knowledge.rs:1040`]. A receipt closes this.
- An ignored test resolves like any other. Again, only a receipt shows it.
- A receipt on another machine. It is sealed with a key in `~/.scion/receipts`, so elsewhere the copy in a record
  is a claim. CI should run the cited tests again.

### 5.4 A gap in receipts to close first

`ReceiptStore::passing` returns the newest **passing** receipt for a commit and does not look at failing ones
[code: `receipts.rs:317-326`]. A test that fails nine times and passes once has proof. The race that P9 measured
fails 10 % of the time, so running it again would hide it almost always. Rule 5 covers acceptance records only
if failed receipts reach them. The store should return both, or refuse when they disagree. This is a defect
today, for `scion knowledge record` as well.

## 6. Approval

### 6.1 Who may decide what

There is no automatic approval record. **Either a tool computes a state from evidence and nobody approves it, or
a person signs.**

| Decision | Computed | Signature |
|---|---|---|
| A criterion passed or failed | yes, from receipts and reports | |
| Evidence is out of date | yes. A tool may always lower trust | |
| A story is `done` | yes, when each criterion has a result | |
| Release to `dev` or `post-dev`, evidence complete | yes | |
| A story is accepted | | yes, where `approval` is required |
| A requirement, decision, phase or change is approved | | yes, where the profile asks |
| **A store release** (`--stage production` or `--upload`) | | **always** |
| **A changed, removed or ignored test that evidence cites** | | **always** |
| **A waiver** | | **always, with an expiry** |
| **A change to `approvers`, or an `[sdlc]` with less in it** | | **always** |
| `failed`, `blocked` or `inconclusive` becomes `passed` | | **nobody.** Run it again |

### 6.2 How a signature works

An approval is a JSON file and a detached signature:

```sh
ssh-keygen -Y sign -n scion-approval -f <key> docs/sdlc/approvals/APR-0007.json
ssh-keygen -Y verify -f docs/sdlc/approvers -I <approver> -n scion-approval -s APR-0007.json.sig < APR-0007.json
```

OpenSSH is already needed for Git, so this adds no dependency and no crypto to Scion. I tried it here (OpenSSH
10.0): a good signature exits 0; a changed file, another identity, another namespace and a key that is not
listed all exit 255. **Changed line endings also fail**, so `scion new` writes `.gitattributes` with
`docs/sdlc/approvals/* -text`.

Signed Git tags were the alternative. They are lost in a shallow or tagless clone, which is what the CI fetches.

**Why not the Git author.** It is a string anyone can set, and one checkout has one of them for everyone who
works in it. It cannot carry an approval.

**No record says what kind of contributor made it.** A rule that relied on contributors declaring themselves
could be passed by not declaring. The rule is about keys: an approval needs one from `approvers`, and automation
must not be given one. The key should need a touch or a passphrase each time; a key loaded in an agent signs
for whoever asks.

If `approvers` lists two or more people, the approver must differ from the story's `owner`. If it lists one, the
receipt says "one approver: work and approval are not separated".

### 6.3 What this does not stop

It is tamper-evident, not tamper-proof. Whoever has this user's shell can edit `approvers`, build another
`scion`, or call `xcrun altool` directly. `receipts.rs` says the same of its seal [code: module docs].

- `scion ship` should compare `docs/sdlc/approvers` with a copy in `~/.scion/approvers` that the owner put
  there, and refuse if they differ. That stops a change inside the repository, not one to the home directory.
- **The real boundary is where the store credentials are.** Keep the App Store key and the Play keystore in a CI
  environment that needs a reviewer, and an agent on a laptop has nothing to upload with.

### 6.4 "Weaken a test", made checkable

Rule 7 asks for a change record when the text of a cited test changes. The record lists the `test`, both hashes,
and `lost`: what is no longer asserted. The check cannot judge whether a test got weaker. It makes sure that a
person is asked, and is told what was lost.

Counting assertions does not work instead. In `fae28ec` a removed `assert!` and a new comment that contains the
word "asserted" cancel out: 12 before, 12 after (`worked-example.md` §5).

`scion knowledge evaluate` is stricter: it rejects any edit of an existing test. That is right for a proposed
fix and too strict here, where tests also change because a requirement did.

## 7. What could not be grounded

- Whether hashing the test function gives too many false alarms in practice. Reformatting changes the hash.
- `test_items` starts at the `#[test]` line, so an attribute above it is not hashed [code: `proposal.rs:233`].
- Signing on Windows was not tried.
