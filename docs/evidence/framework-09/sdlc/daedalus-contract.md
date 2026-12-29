# Integration contract: SDLC records of a Scion project

**Contract version 0.1, draft.** Design by A16, read at `a268201`. Labels as in `profiles.md`.

For Daedalus Studio, or any other tool that shows or edits a project's process. It describes files and commands
of Scion only. No other repository was read or changed. **What Daedalus needs, stores or can parse is unknown to
me**: this repository only mentions it on the website and as a user of `scion build-lock`
[code: `docs/BUILD_TOOLCHAIN.md:477`]. Its maintainer has to confirm §9.

Status: the commands in §6 marked "today" exist. The files, checks and `[sdlc]` are a proposal. Version 1.0
starts when Scion ships them.

## 1. Rules

1. **The files are the source of truth.** A tool may cache them. On a difference, the file wins.
2. **Scion judges.** A tool may show a state it computed, but reports only what `scion check --json` says as
   the project's status.
3. **A tool never signs.** It can show what would be signed and start `ssh-keygen` for a person.
4. **Unknown is not passed.** A state, kind or schema that the tool does not know is shown as unknown.
5. Everything here is development-time. Nothing is linked into, bundled with or read by an application.

## 2. Versions

| What | Where | A reader that does not know it |
|---|---|---|
| This contract | this document | |
| Setting | `schema` in `[sdlc]` | Refuses to write; may show the files as text |
| Record | `schema_version` in each file, integer | Refuses to write that record |

- A new optional key keeps the version. A reader keeps unknown keys when it writes a file back.
- A new mandatory key, state, kind or meaning raises it.
- Scion itself warns on an unknown key. It does so for knowledge entries today [code].

## 3. Files

Paths are relative to the root of the project, where `scion.toml` is. UTF-8, `\n` line ends, two-space indent,
newline at the end.

| Path | Format | Tool may write |
|---|---|---|
| `scion.toml`, `[sdlc]` | TOML subset: strings, numbers, lists of strings | no |
| `docs/sdlc/<directory>/<ID>.json` | §4 | see §5 |
| `docs/sdlc/evidence/**` | anything; JSON for observations | add only |
| `docs/sdlc/approvals/<ID>.json.sig` | detached OpenSSH signature, namespace `scion-approval` | **no** |
| `docs/sdlc/approvers` | OpenSSH allowed-signers file | **no** |
| `docs/sdlc/STATUS.md` | generated | **no** |
| `docs/sdlc/README.md` | prose | no |

Directories: `requirements` REQ, `decisions` ADR, `stories` STORY, `iterations` ITER, `acceptance` ACC,
`changes` CHG, `releases` REL, `approvals` APR.

**Do not reformat an approved file.** A signature covers bytes; a changed space voids it.

## 4. Records

Id: `^(REQ|ADR|STORY|ITER|ACC|CHG|REL|APR)-[0-9]{4,}$`, equal to the file name. Criterion: `<id>/C<n>`. Task:
`<id>/T<n>`.

**Every record:** `schema_version` 1, `id`, `title`, `created` (`YYYY-MM-DD`). Optional: `owner` (a role or name,
free text), `body` (path of a Markdown file), `external` (ids in other tools), `supersedes`, `superseded_by`. A record that was wrong is
superseded, not deleted.

| Kind | Mandatory besides those | Optional |
|---|---|---|
| REQ | `state`, `statement`, `criteria[]` | `source` (where it was asked for) |
| ADR | `state` (draft, superseded), `context`, `decision`, `consequences`, `rejected[]` | `requirement` |
| STORY | `state`, `type` (feature, defect, chore), `criteria[]` | `requirement`, `iteration`, `rank`, `tasks[]`, `blocked_by`, `reason` |
| ITER | `state`, `goal`, `order` | `phase`, `starts`, `ends`, `returned[]` (`story`, `reason`) |
| ACC | `criterion`, `state`, `commit`, `tier`, `recorded` | `command`, `exit_code`, `reason`, `covered[]`, `not_covered[]`, `test_receipts[]`, `test_sha256`, `evidence[]` |
| CHG | `state`, `why`, `affects[]` | `commits[]`, `test_changes[]` (`test`, `before_sha256`, `after_sha256`, `lost[]`), `impact[]` |
| REL | `state`, `version`, `candidate` (commit), `scope[]` (REQ or STORY ids), `rollback` | `watch[]`, `supported_until`, `known_limitations[]`, `gates[]` (criteria that every candidate must meet) |
| APR | `decision` (approve, reject, waive), `approver`, `because`, `subjects[]` (`id`, `sha256`) | `expires` (mandatory for waive), `waives[]` (criterion ids) |

**Criterion:** `id`, `text`, `method` (`test`, `observation`, `manual`), and with it `test`, or `observe` and
`control`. Optional: `scope` (`unit`, `of`, `of_from`), `tier` (the lowest that counts).

**ACC `state`:** `passed`, `failed`, `unsupported`, `not-executed`, `blocked`, `inconclusive`. `reason` is
mandatory unless `passed`.

**ACC `tier`:** `code-read`, `compiled`, `headless`, `emulator`, `simulator`, `device`. The order holds within one
platform only. `emulator` is Android; `simulator` is iOS. Neither stands for the other.

**ACC `evidence[]`:** `path`, `sha256`, `role` (`subject`, `control`, `log`, `picture`).

### Example

```json
{
  "schema_version": 1,
  "id": "ACC-0031",
  "title": "Finance on the welcome route",
  "created": "2026-12-29",
  "criterion": "REQ-0003/C1",
  "state": "not-executed",
  "reason": "only the launch route was laid out; the other 25 were never built",
  "commit": "<full commit id>",
  "tier": "headless",
  "recorded": "2026-12-29T00:14:00Z",
  "command": "scion verify --dir examples/scion-finance",
  "exit_code": 0,
  "covered": ["welcome"],
  "not_covered": ["lock", "dashboard", "accounts"],
  "evidence": [
    { "path": "docs/sdlc/evidence/finance-welcome.json", "sha256": "<sha-256>", "role": "subject" }
  ]
}
```

(`not_covered` is cut to three of its 25 names here.) The command exits 0 and the state is still `not-executed`. That difference is what the record is for.

## 5. Transitions and who may make them

"Tool" is Daedalus acting on its own or for an agent. "Person" is an approver with a key.

| Record | Transition | Tool | Condition |
|---|---|---|---|
| REQ | new → draft; edit in draft | yes | |
| | draft → approved | person | signature |
| | approved → anything | person | change record |
| STORY | new → draft → ready → in-progress | yes | criteria before `ready`; the rules of the profile |
| | in-progress → done | yes | one result for each criterion |
| | done → in-progress | yes | |
| | done → accepted | person | signature |
| | any but accepted → dropped | yes | `reason`; a change record if a requirement loses its only story |
| ITER | planned → open → closed | yes | unfinished stories in `returned` |
| ACC | new | yes | results only from something that ran |
| | edit or delete | **no** | write a new one |
| CHG | new → proposed → applied | yes | `applied` only after approval |
| | proposed → approved, rejected | person | signature |
| REL | new → draft → candidate | yes | every criterion in `gates` passed **at the candidate commit** |
| | candidate → approved | person | signature |
| | approved → released | yes | an ACC with the package's SHA-256, from the `scion ship` report |
| APR | new, unsigned | yes | shown as "waiting for a signature"; it has no effect |
| | signed | person | |

`approved`, `accepted`, `rejected` and `released` are not values of `state`. Scion derives them. A tool that
writes one gets an error from `scion check`.

## 6. Operations

**Read. No lock, safe at any time.**

| Operation | How | |
|---|---|---|
| Records | read the files | proposed |
| Is it all true? | `scion check --static-only --json`: `status`, `diagnostics[]`, `receipt.checks[]` | command today, `sdlc_*` lines proposed |
| Layout result | `scion verify --dir <p>` (JSON) | today; covers the launch screen only |
| Past investigations | `scion knowledge search <text> --json` | today |
| Session summary | `scion handoff --json` | today |
| Who holds the build lock | `scion build-lock status --json` | today |

`receipt.checks[]` has `name`, `outcome` (`pass`, `fail`, `skipped`), `skip` (`not-run`, `not-asked-for`,
`nothing-to-check`) and `detail`. **Show `skip` beside `outcome`.** A `skipped` line is never green.
`status: "degraded"` exits 0 unless `--require-tools` is given.

**Write.**

| Operation | How |
|---|---|
| Create or edit a record of §5 | Write a temporary file beside it and rename. Then `scion check --static-only --json`. On a new error in that file, show it; do not undo in silence |
| Get evidence for a test | `scion knowledge receipt "<module::test>" --json`. Exit 1 also means "passed, but the tree is dirty". This builds, and takes the build lock itself |
| Run any other Cargo command | `scion build-lock run --json -- cargo …`. Exit 75: the lock stayed busy, nothing ran |
| Refresh `STATUS.md` | `scion docs --write` |
| Offer a signature | Show the subjects and their six counts. Start `ssh-keygen -Y sign -n scion-approval -f <key> <file>` in a terminal the person controls |

**Never:** store or ask for a key or passphrase; run `scion ship --upload` or `--stage production` without a
person starting it; edit `[sdlc]`, `approvers`, `STATUS.md` or a signed file; delete a record; commit or push
unless the person set that up in the tool.

## 7. Two writers

There is no lock on the records. A tool compares the file with what it read before it writes, and reloads if it
differs. New numbers come from the highest one in the directory plus one. A clash shows as a Git conflict; the
later branch renumbers.

## 8. Data

Records are committed, so they are as public as the repository. A tool must not put these in: conversations or
prompts, credentials, device identifiers, personal data of users, or absolute paths in a home directory. Evidence
that quotes a log should go through the masking that `scion diagnose --save` uses. `scion check` does not look for
secrets; A1 lists that check as never built [record].

## 9. To be confirmed by Daedalus Studio

1. JSON files and a command-line tool are enough, or does it need a stream of changes?
2. Does it have a story model of its own? Then it needs a stored mapping of ids. Its ids go in an `external` key
   of the record, never in `id`.
3. Which platforms does it run on? Signing was tried on macOS only.
4. Does it start agents? Then the "Never" list of §6 has to be enforced in what it lets them run.

## 10. Conformance

Before 1.0, Scion should publish a small example project under its test fixtures: one valid record of each kind,
and one broken file for each rule with the expected diagnostic. A consumer is conformant when it reads the valid
set without loss, writes it back byte for byte, and shows each broken one as broken. Until that exists, nothing
can claim conformance.
