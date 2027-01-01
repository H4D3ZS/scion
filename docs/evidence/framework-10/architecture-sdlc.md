# Architecture and process: what a tool can hold

31 December 2026, workstream architecture-sdlc. The designs are [sdlc](../framework-09/sdlc/profiles.md) and
[architecture](../framework-09/architecture/design.md); the guide for developers is [PROCESS.md](../../PROCESS.md). This record says what
was built, what was changed in the design on the way, and what was seen.

## Part 1: the records, two lines of `scion check`, and the hole in the layer rules

### The records: the first version did not hold

It was built on 31 December, merged, and read by somebody who had not written it. The check of a signature was sound. Around it there were ten ways to
look approved or tested without being it, and fourteen smaller faults. Most came from three things: results and approvals were files that anybody can write or copy; the name
and number of a file decided something; and a record referred to texts beside it. Each of the 24 has a test now, or the thing it was a hole in is gone.

### The records, built again

| | First version | Now |
|---|---|---|
| Kinds of record | eight | four: requirement, iteration, story, release. Each is complete in its own file |
| A test passed | a result in the repository, written by the program or by anybody | a sealed receipt on the computer that ran it, of one criterion in its words, one test, one source. Elsewhere it is *not executed* |
| The source | a commit | the files as they are, with every package beside the project. No commit is needed to run a test, and a squash loses nothing |
| An approval | a file with a hash that somebody copied, decided by the highest number | one chain of signed entries. Each has the hash of the record with all it refers to, and the hashes of the entries before it. One command writes it |
| Who may approve | a list whose changes were followed through Git | an entry in the same chain, so each approval has the list of its time |
| Gone from Git | not seen in a merge or a move | an error, on every side of every merge and in every directory |
| Nothing could be verified | "not approved" | *not run*, and nothing is held up |

Gone with their holes: written results, waivers, `supersedes`, `body`, change records, decisions, `observe` and `control`, `of`, `tier`, `require`. A test holds what `observe` and
`control` held: a run with the thing and one without it.

Found while building it, by the author: a person taken off the list could sign a list of their own dated before that; an entry could be put aside in another directory of the
repository, where it counted as not lost. Both have a test.

**Fewer lines: not met on the plain count.** It's 1,879 lines against 1,712, or 1,489 against 1,408 without comments and blank lines. It does more now: the approval command, `scion new`, the
status page, the next step and the release gate.

### The second reading, and what it changed

1 January 2027, at `f8ba88b5`: not ready. 8 critical faults, 6 major and 7 minor, all proved with runs. None had a test, and of sixteen guards the reader took out ten were not missed by a test. Going through
the same code again, the author found a ninth critical one: a rejection whose `.sig` got another file name no longer counted. One of the eight the author had seen while building and had thought
unimportant, and had not said so.

| Was | Is |
|---|---|
| Whether an entry is gone was asked by the texts of signatures, in the places where one would be | Every signed entry that Git ever had has to be read and to count, by its text. Below any name, after any move, in a clone that has it all |
| The source was what looked as if it belonged to the project | The whole repository, what is inside it, and what its manifests lead to |
| The harness was asked for a word, and its answers were searched | It is asked for one test by its whole name |
| A prepared entry was named to the approver by its record | Only if it approves, for this source, after all that is here |

Of the 55 tests, 21 failed on the code before, which is the proof that they can. All attack scripts of the reader were run again on the new program, and no critical one gets through.

**Faults the author found in this round, by reading the output of the attacks and not its exit codes:** three of the new tests were wrong about their own subject. And in the new code: a program that
speaks of `docs/sdlc` could never have a release approved, because the approval changed its source; the command to bring a lost entry back had its name in small letters; a title of two lines was refused
and still wrote a line of its own into `STATUS.md`; the verdict on a release did not mention that the records do not hold.

The run on the rebased tree found one more: a person who began two projects in one repository made the same first entry twice, and the check took the two chains for one and asked each for the
entries of the other. The first entry has a random word in it now.

**A rejected release** could go out from the commit before the rejection, and under another number without anybody being told. Both were asked by the coordinator and run before they were answered. The answer "a
rejection is of one source", which both had taken for true, was wrong: it holds against the release. Now a rejection counts from every branch the clone has, and an approval of the same work under another
number counts only if its signed text names the rejection.

### Going through it as a developer

A script made an app for each of the six ways of working and did only what the sentence after `Next:` says, from the first `scion check` to the last, with a throwaway key. It got stuck in
these places, all mended:

| Way | Where | Now |
|---|---|---|
| all | an approval took five steps, a hash to copy among them | the program writes the entry and prints the line that signs it |
| `hybrid`, `waterfall` | after the entry was written the sentence still said to write it | it says who signs it, and with what |
| `devops` | everything was done, and nothing spoke of a release | the next story, or a release |
| the second app on one computer | it was told of a pass that belonged to the first | a pass is spoken of only for the source it is of |

### Moving over from the first version

The changelog says to delete the old approvals, and the check reports a signature that is gone from Git. Whether the two go together was tried on 1 January with the program of `9d471e39`, in a
`hybrid` project as the first version left it: a requirement, a story, a written result, a list of approvers and an approval with a good signature, all committed.

| Step | `scion check` |
|---|---|
| As it was | fails: "[sdlc] has no setting `require`; there are methodology, signed and wip" |
| `require` taken out | fails twice, by name: `acceptance/ACC-0001.toml` is no record, and `approvals/APR-0001.toml` is not an entry |
| `acceptance/`, `approvals/` and `approvers` deleted, and committed | no finding, and the next step: begin STORY-0001. The old signature is not reported as gone, because it was never an entry |
| `scion knowledge approval approvers --add owner --key <key.pub>` | writes the first entry and prints the line that signs it |

Done once, by hand. It is no test of the suite. A release record of the first version was not among the files.

### Do the tests hold what they say

Fourteen guards were taken out of the program one after another. For twelve a test failed, as it has to. For two none did: an entry put where another project could be, and a test of the
same name that was the only one to run. Both tests are sharper now. Beside the second there was a fault: a test in `lib.rs` could not count once another file had one of its name.

### A new app is verified on every tab

`scion new` declares its tabs, so `scion verify` opens each. The first run found **46 blocking findings on the Explore tab** of every new app: the title of a `ProductCard` opens the
product and was as high as its line, 20 to 40 points where 44 are needed. It is the component of `scion-ui`, so every app with that card had it. **Two workstreams found
it on the same day without knowing of each other,** this one by looking at a new app and *intelligence* by building with one, and both mended it in the same way: a row around the title, as high as
a finger needs.

| | *intelligence*, kept | this workstream, dropped |
|---|---|---|
| Around the title | a row, centred | a column, centred |
| Height, label, role, tap | 44 points, the title, a button, opens the product | the same |
| A test at the component | yes | no |

So the height is set once, and by the one of the two that fails a test when somebody undoes it. The card is up to 24 points taller. How it looks in UIKit is *not executed*.

### The hole in the layer rules

The brief says that 41 names of database and HTTP crates pass. Those 41 are in the lists since `cfd7e45`. The hole was larger than the names:

- **A list knows what somebody thought of.** 232 well-known crates were not in it (looked up on crates.io on this day). 85
  are known by name now. 97 are found by the category that their own manifest names, such as `database`; the check asks Cargo for it. 5 are what
  every connection is built on (`socket2`, `mio`, `rustls` ...), so a client under any name leads there. 45 are left: general crates
  such as `bytes` and `tower`, and small clients of which most stand on one of the five. Whether each does was not looked up.
- **Only `domain`, `ports` and `contract` were looked behind.** An `app-core` with a wrapper around a database passed. Where a project has `infra`
  crates, `app`, `state` and `ui` are now held to it behind packages as well. The framework's own network is not held against them.
- **A category can be wrong**: `svix-ksuid` makes ids and says `database`. The finding names the way out, a line with a reason in the
  manifest of the crate, and the receipt names what it lets through. It has no say over a name on a list or one that begins like it. Twenty names that the first reader found to get past are on the lists.
- **The rule was weakened for some hours, and is not any more.** The first reader asked for a way out for crates that only begin like a name on a list. It was built as a line in the manifest, and that line let `aws-sdk-s3`
  and `google-cloud-storage` into the domain as well; the second reader proved it. Crates of the project itself that begin like one were no longer looked at either. Both are as they were. For the
  harmless ones there is a fixed list of ten, each looked up on crates.io with what it depends on, which no manifest can add to.

Each finding of SCION026 and SCION027 now ends with what to do instead.

### What was seen

- Each of `scion new --architecture starter|standard|enterprise|fullstack` without `--methodology` has no finding and no line about records.
- Planted with real packages in a fullstack app: `rsqlite-vfs` in `domain`, which no list names, is refused by its category, with the way out.
  `tokio` with `sync`, `chrono` and `uuid` pass. `tokio` with `net` ended as a warning and NOT RUN here, because Cargo cannot list the packages of all
  systems until they are downloaded; the line says `cargo fetch`. The error itself was seen with packages made for the test.

### Open

| State | What |
|---|---|
| not executed | A third independent reading. Until it has been, the guide says not to rely on an approval |
| not executed | `scion verify` on nine tabs of the starter templates: Search, Bag and Account of `commerce`, Explore, Inbox and Profile of `social`, Activity, Accounts and Settings of `dashboard`. A signal chooses the tab there and no router, so only the first tab of each can be opened. A router is the next change, and what the nine show then is reported here |
| not executed | Signing on Windows and Linux, and with a hardware key. OpenSSH 10.0 on macOS with a key in a file only |
| for the owner | Which key approves. Until there is one, everything that waits for a signature is *open* and holds nothing up |
| known limits | In the guide, under "What this does not do": who can rewrite the history, who has a shell on the computer that checks, the first list of approvers, and that whoever can push can block |
