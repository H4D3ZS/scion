# How your project works: records a tool can check

> **To try, not to rely on.** On 1 January 2027 an independent reader proved eight ways to make something look approved or tested here that is not, and its author
> found a ninth on the same day. They are being corrected.
> **Until then, do not let an approval here decide about anything real.** Where this page says *today*, it says what does not hold yet.

An app needs none of this. Without `[sdlc]` in `scion.toml` there is no file, no rule and no line in the output.

With it, you write down what you would write down anyway, as short text files in `docs/sdlc/`, and `scion check` says
where one claims more than there is behind it. Work that is not finished is never an error.

Two things nobody writes, because whoever writes them could make them up: **that a test passed**, which the computer that ran it knows, and
**that something is approved**, which is a signature.

## Start

```sh
scion new demo --methodology agile
cd demo && git init && git add -A && git commit -m "The start"
```

There is one story, `docs/sdlc/stories/STORY-0001.toml`, about something the new app does already:

```toml
title = "Tapping the button on Home counts"
state = "in-progress"

[[criteria]]
id = "C1"
text = "One tap adds one"
test = "app::the_home_counter_counts"
```

The name of the file is its id. Run the test, set `state = "done"`, commit:

```sh
scion knowledge receipt STORY-0001
```

**`scion check` ends its line about the records with the one thing to do next.** An app that exists already starts with two lines in
`scion.toml`, `[sdlc]` and `methodology = "agile"`, and its first story.

## Ways of working

| `methodology` | What it adds | What a person signs |
|---|---|---|
| `agile` | A story says how somebody will see that it is done | nothing |
| `scrum` | A story in progress belongs to a sprint, and one sprint is open at a time | nothing |
| `kanban` | No more stories in progress than `wip` | nothing |
| `hybrid` | Work names a requirement that somebody approved. Below it, everybody is free | requirements, releases |
| `waterfall` | And phases in an order, each closed and approved before the next begins | requirements, phases, releases |
| `devops` | As kanban, and a release says how to go back and what will be watched | releases |

`signed = ["release"]` in `[sdlc]` replaces the last column: some of `requirement`, `iteration` and `release`. Until somebody may approve, what waits
for a signature is listed as *open* and holds nothing up.

## The files

| File | Keys, those that can be left out in brackets |
|---|---|
| `requirements/REQ-0001.toml` | `title` (`text`, `owner`, `state = "withdrawn"`) |
| `iterations/ITER-0001.toml` | `title`, `state` (planned, open, closed), `order` (`text`, `owner`) |
| `stories/STORY-0001.toml` | `title`, `state` (draft, ready, in-progress, done, dropped) (`text`, `owner`, `requirement`, `iteration`, `rank`, `reason`), and `[[criteria]]` |
| `releases/REL-0001.toml` | `version`, `scope`: the stories in it (`text`, `owner`, `rollback`: what to go back to, `watch`) |

`text` can have several lines between `"""`. A record is complete in itself: it names other records and never a text beside it. Decisions about the
architecture stay what they are, a page of Markdown where you like it.

## Criteria

A criterion has an `id`, a `text` and one line that shows it:

- **`test = "module::name"`**. You can name a test before you write it. **A test that would pass without the thing shows nothing: take the thing away once and see it fail.**
  For an option that means a run without it, and for "every screen" a test that counts the screens.
- **`seen = "Ana, on an iPhone 17"`** for what only a person can see. It is counted apart from what a test showed, and where your way of working asks for signatures it counts once
  the story is signed.
- **`blocked = "no phone here"`** or **`unsupported = "Android has no such thing"`**. Neither is a pass, and a release does not go out with one: take the criterion out of
  the story and say why in `text`.

`scion check` counts what came out in six states: passed, failed, unsupported, not executed, blocked, inconclusive. A pass is of the criterion in these words, of a
test, and of the source as it is: the files of the project, committed or not. Change one and it is *not executed* again. On
another computer it is *not executed* until somebody runs it there. A test that passed and failed on one source is *inconclusive*, and running it again
does not settle that.

*Today* a pass says less than that. Another test of the same file can count for the one you named. A package that a workspace names (`workspace = true`), a change in a submodule that is not
committed, and text in `docs/sdlc/` that the program includes are not part of the source. Other words for a criterion make an inconclusive test pass again. `seen` beside `test` hides what
the test did, so do not write both.

## Approvals

`docs/sdlc/approvals/` is a chain of signed entries. The program writes them, people sign them.

**Who may approve** is the first entry. You need a key that only you have, best one that asks for a touch or a passphrase
(`ssh-keygen -t ed25519-sk`). The program is given the public half and never asks for the other:

```sh
scion knowledge approval approvers --add ana --key ~/.ssh/approve.pub
```

It writes the entry and prints the line that signs it, `ssh-keygen -Y sign -n scion-approval -f <key> <file>`. **Commit the entry and its `.sig`.**
From then on work waits for what your way of working asks for.

**To approve something:** `scion knowledge approval REQ-0001`, and sign. The entry has the hash of the record with everything it refers to, so an edit ends the approval, and
approving a release approves the text of each story in it and the requirement of each.

- **Take it back, or a signature by mistake:** sign the opposite, `--reject --because "..."`, or approve what is right now. The last word counts. Nothing is ever deleted.
- **Somebody comes or goes:** `approvers --add` or `--remove`, signed by somebody in the list. What they approved before stays approved.
- **Two people sign on two branches:** nothing to do. The next entry names both. If they said different things about one text, it is *open*, and the line says who has to sign again.
- **With two or more people** nobody's approval counts for a record that names them as `owner`, in the spelling the list has. Nothing asks for an `owner`, so this is a reminder and no lock.
- **"Git had this signature and it is gone"** or **"this comes after ..., which is not here":** somebody deleted an entry, or a merge lost it. Bring the file back from Git,
  `git log --full-history -- docs/sdlc/approvals` shows where it was.

## A build for a store

Where releases are signed, `scion ship` builds for a store only what somebody approved: this version, this source, every story in `scope` done and every criterion passed here,
*today* with the exceptions named under "Criteria", and also with a pass that was made with `--features`, or a flag of the compiler, that the app is not built with. A build that is not for a store says what is missing and goes on. The ordinary way is a build server that has the repository, with its whole history, and nothing else:

```sh
# you, on a clean commit
scion knowledge approval REL-0001        # and sign, commit, push
# the server
scion knowledge receipt REL-0001         # runs every test of every story in the release
scion ship --platform ios --upload
```

"The computer that ran the tests" and the one that ships are then the same. Writing and signing records does not change the source.

*Today* look at what you sign: `scion check` can name an entry that somebody else prepared, for a source that is not the one in front of you, or one that rejects. Write the entry yourself with
`scion knowledge approval`, on your own clean checkout, and sign that one.

## Who goes on with the work

`scion docs --write` lists all of it in `docs/sdlc/STATUS.md`. `scion handoff` and `scion docs --task` name the stories in progress and what is next.

## What this does not do

- It does not know whether a requirement is the right one, or was read before it was signed.
- It does not stop somebody who can rewrite the history of the repository, or who has a shell on the computer that checks. It shows what was changed. Keep the keys of the store
  where an upload needs a second person.
- Whoever can push can block: a list of approvers from somebody who is in none, or who was taken off, lets nobody approve until its commit is taken out of the
  history. Let `scion check` run before a branch is merged.
- *Today* whoever can push can also do more than block. When the `.sig` of a rejection is only given another file name, the rejection no longer counts and nothing is reported. In a directory whose name has other letters than English ones, behind a link or another spelling of `docs/sdlc/approvals`, after a move of the
  project, and in a partial clone without its server, an entry that was deleted is not missed: a rejection can vanish, and a list of approvers can be replaced.
- The last word counts on the commit that has it. An older commit of the same source has the approval and not the rejection that came after: let the build server build the main branch.
- The very first list of approvers is believed, because nothing comes before it. Look at who is in it: `scion check` names them. A copy of the project in
  another directory begins with a list of its own. Make the first list once, on the main branch: two first lists exclude each other.
- It is switched off by an edit of `scion.toml`, as a build script is by an edit of the script. That is a line in a diff that somebody has to read.
- "The source as it is" is what Git has or would take, and *today* only those packages beside it that a `path` in a `Cargo.toml` of the project itself names. A file that Git ignores is not seen.
