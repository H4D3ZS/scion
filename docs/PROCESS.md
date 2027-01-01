# How your project works: records a tool can check

> **To try, not to rely on.** On 1 January 2027 an independent reader proved eight ways to make something look approved or tested here that is not, and its author found a
> ninth. Each is closed and has a test. **Until a third reader has said so, do not let an approval here decide about anything real.**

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

`scion check` counts what came out in six states: passed, failed, unsupported, not executed, blocked, inconclusive. A pass is of the criterion in these words, of the
one test you named, and of the source as it is: every file of the repository, with the repositories inside it and those that a manifest leads to, committed or not. Change one and it is *not
executed* again. In a repository with several apps that is so for all of them. On another computer it is *not executed* until somebody runs it there. A test that passed and failed on one source is
*inconclusive*, and neither running it again nor other words for the criterion settle that.

A test name that can mean two tests is refused, and the message says how to write which: `src/cart.rs::on_paper::works`. A criterion has a `test` or a `seen`, never both. It is about the app as it is
built, so its tests run without `--features` and without `--cfg`.

Records are not a part of the source, so that writing one changes nothing. Anything else in `docs/sdlc/` is, and so are the records when the program itself speaks of them.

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
- **With two or more people** nobody's approval counts for a record that names them as `owner`. Nothing asks for an `owner`, so this is a reminder and no lock.
- **"Git had this entry with its signature and it is gone"** or **"this comes after ..., which is not here":** somebody deleted an entry, or a merge lost it. Bring both files back from Git:
  the message has the command that shows where they were.

## A build for a store

Where releases are signed, `scion ship` builds for a store only what somebody approved: this version, this source, every story in `scope` done and every criterion passed here.
A build that is not for a store says what is missing and goes on. The ordinary way is a build server that has the repository, with its whole history, and nothing else:

```sh
# you, on a clean commit
scion knowledge approval REL-0001        # and sign, commit, push
# the server
git fetch --all --tags                   # a rejection on any branch stops the release, if the server has it
scion knowledge receipt REL-0001         # runs every test of every story in the release
scion ship --platform ios --upload
```

"The computer that ran the tests" and the one that ships are then the same. Writing and signing records does not change the source.

`scion check` names an entry to sign only if it approves, for the source in front of you, after all that is here. An entry that somebody else prepared for another source is not named. Look at what
you sign all the same: nobody can make a person read it.

### When a release is rejected

A rejection holds against the release, whatever you change in it, until somebody approves it again. An approval holds for one text and one source. The same work under another number is another
release: it needs its own approval, and that approval has to name the rejection. `scion knowledge approval` writes it into the text that is signed. An approval without it does not count, whoever wrote
the entry: the rule is in the check and not in the command.

A rejection stops a build only where the computer that builds has it. A clone that has not fetched the rejection ships the release. `scion ship` looks at every branch and tag that the clone has, and never
fetches by itself. So the build server fetches all branches with their whole history first. A rejection on a branch that nobody has merged stops the release too.

It does not know everything:

- A rejection on a branch that the approver did not have cannot be in what they signed. If it is of this release, `scion ship` still stops. If the same
  work was rejected there under another number, nothing names that rejection, not even as information, and it makes no difference whether this computer has fetched the branch.
- Work is the same when it has the same source or a story in common. Put into other stories, with another source, it is not recognised.

## Who goes on with the work

`scion docs --write` lists all of it in `docs/sdlc/STATUS.md`. `scion handoff` and `scion docs --task` name the stories in progress and what is next.

## What this does not do

- It does not know whether a requirement is the right one, or was read before it was signed.
- It does not stop somebody who can rewrite the history of the repository, or who has a shell on the computer that checks. It shows what was changed. Keep the keys of the store
  where an upload needs a second person.
- Whoever can push can block: a list of approvers from somebody who is in none, or who was taken off, lets nobody approve until its commit is taken out of the
  history. Let `scion check` run before a branch is merged.
- The very first list of approvers is believed, because nothing comes before it. Look at who is in it: `scion check` names them.
  Make the first list once, on the main branch: two first lists exclude each other.
- **A copied project is not told apart from the one it was copied from.** Projects that were begun separately are: the first entry has a random word in it. A copy takes the word with it.
  - *Inside one repository* (`cp -r one two`): as soon as one of them signs, the other fails with "it is gone", and can sign nothing more. That can be the original. Leave
    `docs/sdlc/approvals` out of the copy before its first commit, and begin a list of its own. `scion check` says so in both until somebody signs, and fails nothing. If it is committed already, do all of this in one commit: bring every entry that the copy
    has signed since over to the original, with its `.sig`; `git mv` the copy to another name; take `docs/sdlc/approvals` out of it. Then begin a list there. The message says the same. Bringing
    the entry over and nothing else helps until the next signature, and moving the copy and nothing else leaves both stuck if it had signed something.
  - *A fork by somebody on the list:* nothing to do, also when the two are merged later. But once the fork has fetched the first repository, a rejection there stops its release of the same number.
  - *A fork, or a repository made from a template, by somebody who is not on the list:* they can approve nothing and cannot begin a list, because the history has the old one. Somebody on the
    list adds them, or they begin a new repository without `docs/sdlc/approvals` in its first commit. Keep that directory out of a template. `scion new` writes none.
  - A first list that somebody wrote by hand without `begins` is valid. Two of those with the same words in one repository are one chain, as a copy is.
- **Whoever can push can also begin again, and that shows less than switching this off.** The project moved to another name without its approvals, with a copy of it left somewhere else, is a new
  project with a first list of its own, and `scion check` passes. It takes no more rights than an edit of `scion.toml`. But that is a line in a diff, and here only the names in the list tell.
  Look at them when a project was moved.
- It is switched off by an edit of `scion.toml`, as a build script is by an edit of the script. That is a line in a diff that somebody has to read.
- "The source as it is" is what Git has or would take, what lies in the repositories beside it that a manifest or `.cargo/config.toml` leads to. A file that Git ignores is
  not seen, nor what a program reads from elsewhere by itself, nor the settings of Cargo in your home directory.
- A clone with only the newest commits, as many build servers make it, verifies no approval. It says so, and nothing is held up in `scion check`. Let it fetch the whole history.
