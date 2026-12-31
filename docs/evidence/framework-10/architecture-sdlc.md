# Architecture and process: what a tool can hold

31 December 2026, workstream architecture-sdlc. The designs are [sdlc](../framework-09/sdlc/profiles.md) and
[architecture](../framework-09/architecture/design.md); the guide for developers is [PROCESS.md](../../PROCESS.md). This record says what
was built, what was changed in the design on the way, and what was seen.

## Part 1: the records, two lines of `scion check`, and the hole in the layer rules

### The records

Eight kinds in `docs/sdlc/`, six ways of working, `[sdlc]` in `scion.toml` (`crates/scion-cli/src/sdlc.rs`, `sdlc/rules.rs`,
`sdlc/approvals.rs`). A project without the table and without records has no line of this in any output. SCION032 is about the records, SCION033 about the
signatures. Approvals are computed from OpenSSH signatures; the program makes no key and asks for none, and `scion mcp` cannot write
in `approvals/` or `approvers`.

What the design had and this does not, because it was ceremony or did not work:

| Design | Now | Why |
|---|---|---|
| JSON | the syntax of `scion.toml` | A person writes these. The strict reader refuses each line it does not understand and names it |
| `id`, `schema_version` and `created` in every file | the file name, `schema` in `[sdlc]`, Git | Three keys that say again what is known |
| `method` of a criterion | what the criterion names | `test`, `observe` or neither says it |
| A copy of the receipt in the result | its seal, and `scion knowledge receipt STORY-0001/C1` writes the whole record | Nobody copies a commit and a hash by hand. No new command and no new option |
| `applied` as the state of a change | nothing | Writing it changed the bytes that were signed, and took the approval away |
| `superseded_by` on the old record | `supersedes` on the new one | The same: the old one may be signed |
| A result whose commit is not in the history is an error | the criterion counts as *not executed* | A squash or a rebase does that to every result. This repository publishes so |
| An unapproved requirement below work in progress is an error in `hybrid` | an error if `approval` is in `require`, else it is listed as *open* | Whoever has no key yet can start, and nothing calls it approved |
| "`[sdlc]` says less than before" needs a signature | left out | A small app requires less from the start, and the check cannot tell the two apart. It is one line in a diff |
| Commits without a story are counted | left out | A number nobody acts on, in every output |

What was added: a change of the list of approvers has to be signed by somebody who was in the list before, for each change in its history.
Without that, whoever can commit can approve. The tier `catalyst`, which is newer than the design.

### The hole in the layer rules

The brief says that 41 names of database and HTTP crates pass. Those 41 are in the lists since `cfd7e45`. The hole was larger than the names:

- **A list knows what somebody thought of.** 232 well-known crates were not in it (looked up on crates.io on this day). 85
  are known by name now. 97 are found by the category that their own manifest names, such as `database`; the check asks Cargo for it. 5 are what
  every connection is built on (`socket2`, `mio`, `rustls` ...), so a client under any name leads there. 45 are left: general crates
  such as `bytes` and `tower`, and small clients of which most stand on one of the five. Whether each does was not looked up.
- **Only `domain`, `ports` and `contract` were looked behind.** An `app-core` with a wrapper around a database passed. Where a project has `infra`
  crates, `app`, `state` and `ui` are now held to it behind packages as well. The framework's own network is not held against them.
- **A category can be wrong**: `svix-ksuid` makes ids and says `database`. The finding names the way out, a line with a reason in the
  manifest of the crate. It has no say over a crate that is known by name.

Each finding of SCION026 and SCION027 now ends with what to do instead.

### What was seen

- A starter app that follows the guide: two lines in `scion.toml` and one file of seven. `scion check` counts the criterion as *not executed*;
  with `state = "done"` it fails and names the command that puts it right.
- Each of `scion new --architecture starter|standard|enterprise|fullstack` has no finding and no line about records.
- Planted with real packages in a fullstack app: `rsqlite-vfs` in `domain`, which no list names, is refused by its category, with the way out.
  `tokio` with `sync`, `chrono` and `uuid` pass. `tokio` with `net` ended as a warning and NOT RUN here, because Cargo cannot list the packages of all
  systems until they are downloaded; the line says `cargo fetch`. The error itself was seen with packages made for the test.
- The tests found a fault in the rules before anybody used them: a criterion with a list in `observe` was read as one without it, and its control was
  not asked for. A list where one text belongs, and an empty value, are refused now.

### Open

| State | What |
|---|---|
| not built | `scion new --methodology`, the gate in `scion ship`, `STATUS.md`, the lines in `scion handoff` and `scion docs --task`, an example for each way of working |
| not built | A receipt that another computer can verify. Until then the line counts what rests on one |
| not executed | Signing on Windows and Linux. OpenSSH 10.0 on macOS only |
| for the owner | Which key approves. Whether an upload to a store always asks for a signature, also without `[sdlc]`. Whether this repository fails while approvals are open |
