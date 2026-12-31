# How your project works: records a tool can check

> **To try, not to rely on, 31 December 2026.** An independent reading found five ways to make an approval look present without the key of anybody on
> the list, and five to make a criterion look tested. The signature itself holds. It is being corrected, and this note goes when a second reader has said yes.

An app needs none of this. Without `[sdlc]` in `scion.toml` there is no file, no rule and no line in the output.

With it, you write down what you would write down anyway, as short text files in `docs/sdlc/`, and `scion check` says
where a file claims more than there is behind it. Work that is not finished is never an error. `done` with nothing
to show for it is.

## Start

Two lines in `scion.toml`:

```toml
[sdlc]
methodology = "agile"
```

And one file, `docs/sdlc/stories/STORY-0001.toml`:

```toml
title = "Tapping the button on Home counts"
state = "in-progress"

[[criteria]]
id = "C1"
text = "One tap adds one"
test = "app::the_home_counter_counts"
```

The name of the file is its id. Who wrote it and when is in Git. When the story is finished:

```sh
scion knowledge receipt STORY-0001/C1   # runs the test on this commit and writes the result
```

Then set `state = "done"` and commit both. A small app can leave the results out too, with `require = ["story"]`: then
`done` only needs a test that exists, and the check says how many criteria were *not executed*.

## Ways of working

| `methodology` | What it adds | Kinds it requires if you do not list them |
|---|---|---|
| `agile` | A story has criteria before it is `ready`, and a result for each before it is `done` | story, acceptance, approval |
| `scrum` | One sprint open at a time; a closed one says what went back | and iteration |
| `kanban` | No more stories in progress than `wip` | as agile |
| `hybrid` | Work names a requirement that a person approved; below it, everybody is free | requirement, story, acceptance, change, release, approval |
| `waterfall` | Phases in an order, each closed and approved before the next begins | all of them |
| `devops` | As kanban, and a release says what will be watched | story, acceptance, change, release, approval |

`require = ["story", "acceptance"]` replaces the last column. A kind you do not require is still checked when you use it.

## The files

Every record can also have `owner`, `body` (a longer text beside it), `external` (its id in another tool) and
`supersedes` (the record that this one replaces). Keys in *italics* are optional.

| File | Keys |
|---|---|
| `requirements/REQ-0001.toml` | `title`, *`statement`, `source`, `state` (draft, withdrawn)*, `[[criteria]]` |
| `stories/STORY-0001.toml` | `title`, `state` (draft, ready, in-progress, done, dropped), *`type`, `requirement`, `iteration`, `rank`, `tasks`, `reason`*, `[[criteria]]` |
| `decisions/ADR-0001.toml` | `title`, `decision`, *`context`, `consequences`, `rejected`, `requirement`* |
| `iterations/ITER-0001.toml` | `title`, `state` (planned, open, closed), `order`, *`starts`, `ends`*, `[[returned]]` with `story` and `reason` |
| `acceptance/ACC-0001.toml` | `criterion`, `state`, `commit`, `tier`, *`reason`, `command`, `receipt`, `test_sha256`, `covered`, `not_covered`*, `[[evidence]]` with `path`, `sha256`, *`role`* |
| `changes/CHG-0001.toml` | `title`, `why`, `affects`, *`commits`, `impact`*, `[[tests]]` with `test`, `now`, `lost` |
| `releases/REL-0001.toml` | `version`, `state` (draft, candidate), and for a candidate `candidate`, `scope`, `rollback`; *`gates`, `watch`, `known_limitations`, `supported_until`* |
| `approvals/APR-0001.toml` | `decision` (approve, reject, waive), `approver`, `because`, *`expires`, `waives`*, `[[subjects]]` with `id`, `sha256` |

## Results

A result has one of six states: `passed`, `failed`, `unsupported`, `not-executed`, `blocked`, `inconclusive`. All but
the first need a `reason`. `scion check` counts all six, one for each criterion, and a criterion without a result is *not executed*.

A criterion says how it is shown:

- **`test = "module::name"`**: the receipt of a run on that commit. `scion knowledge receipt` writes the record.
- **`observe = "/scenarios/0/node_count"` and `control = "the same without --screen"`**: a value in a JSON report
  that has to be another one in the control run. Use it for every new option: a test can be green for an option that does nothing.
- **neither**: a person looked. Name the `[[evidence]]`, or say in `reason` who looked at what.

`scope = "route"` with `of = 26` makes the size of the claim part of it: `covered` has to list all 26. `tier = "phone"` says how
near to a phone it has to be seen: code-read, compiled, headless, catalyst, simulator, emulator, phone.

A result is about a commit. Later the source moves on, and the check says how many passes are for an earlier one. After a
squash or a rebase the commit is gone from the history, and the criterion counts as not executed until it is run again.

## Approvals

`approved` is never written. A person signs, and the check computes it.

1. The people who may approve are in `docs/sdlc/approvers`, one line each: a name and the public key.
2. Somebody writes `approvals/APR-0001.toml` with the id and the SHA-256 (`shasum -a 256 <file>`) of what is approved.
3. The approver signs that file with a key that only they have, best one that asks for a touch or a passphrase:

```sh
ssh-keygen -Y sign -n scion-approval -f <your key> docs/sdlc/approvals/APR-0001.toml
```

Any later edit of the approved file or of the approval takes the approval away. A change of the list of approvers needs a signature of
somebody who was in the list before. With two or more approvers, nobody approves a record that names them as `owner`. Put
`docs/sdlc/approvals/* -text` in `.gitattributes`, or Git on Windows changes the line ends and with them what was signed.

What waits for a signature is listed as *open*. It fails the check only when `approval` is in `require` and work goes on
without it.

This shows that something was changed. It does not stop somebody with a shell on your computer: keep the keys of the store where
an upload needs a second person.

## What the check does not see

- Whether a requirement is the right one, or a criterion says what it means.
- A test that passes and asserts too little. `observe` helps, a second reader helps more.
- A decision that nobody wrote down.
- A receipt made on another computer. It says how many results rest on one; let your CI run those tests again.
