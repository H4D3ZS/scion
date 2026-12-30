# Review of the fixes after the second review: `4865d74..45f562c`

30 December 2026. Eleven commits, read against the ten findings of [`c4-acceptance.md`](c4-acceptance.md). Nothing was compiled and
no `scion` was run: the machine's build lock belonged to the gate. **Read** means the lines were opened. **Tried** means that a script or a
small repository in a temporary folder showed it. For the masking that was a port of its rules to Python, which gives the expected result
on 32 of the crate's own cases. **Inferred** means that it follows and was not seen.

**Verdict.** I would not release `45f562c`: the fix of finding 5 does not hold. `patch_apply` still uncovers a masked secret when the
patch spells the file's name in another case (A), and a private key that follows a certificate without a line break is shown with no patch
at all (B). Both are small to fix. Nothing in the range opens a way to an unchecked distribution signature, loses a backup's work without a
word in the ordinary cases, or lets a failed gate step pass.

---

## 1. What I would not release with

### A. `patch_apply` uncovers a masked secret when the name is spelled `a.YAML`

`crates/scion-cli/src/workspace.rs:358` gives `uncovers` the path as the patch spells it, and the rules for YAML, XML and programs are chosen by
that spelling. A Mac's disk ignores case, so `a.YAML` opens `a.yaml`. Under the name `a.YAML` the lines of a YAML block count as readable
before the patch, so nothing is "uncovered". The rename then keeps the old name on disk. `refuse_tool_config`, in the same file, allows for this.

*Input:* `a.yaml` holds `password: |` and below it `    hunter2`. A patch of `a/a.YAML` that replaces the first line by `note: |` is
accepted. The same patch of `a/a.yaml` is refused. The file is still `a.yaml` on disk, and `search` prints `    hunter2`. `s.XML` for `s.xml` does the
same. A private key is safe from this, since its rule does not ask for the name.
*Sure:* tried, the rules in the port and the rename on this Mac's disk. *Settled by:* taking the name from the disk, or
comparing extensions without case everywhere, and a test on a disk that ignores case.

### B. A private key right behind a certificate is not masked

`crates/scion-cli/src/redact/over_lines.rs:87`: a line with `-----END ` ends a key and is not looked at for the beginning of the next.
`cat cert.pem key.pem` makes such a line when the first file has no line break at its end.

*Input,* in a `.txt`, `.yaml` or `.md`: a line `-----END CERTIFICATE----------BEGIN … KEY-----` with `PRIVATE` in the gap, then the key. Every line of the key
is shown. Two keys joined in the same way show the second. The reviewed code did this too, so it is not new, but the milestone report now says that a key "is
masked from its first line to its last". *Sure:* tried. *Settled by:* looking behind the last `-----END …-----` of the line.

---

## 2. Wrong, and could wait

1. **Most of a normal source file is masked** (`over_lines.rs:93`). A beginning of a key followed by a backslash hides everything to the next
   `-----END `, or to the end of the file. In `crates/scion-cli/tests/learning_loop_tests.rs` line 67 is such a string and has no end: lines 68 to
   495 are hidden, 398 that hold text. In `intelligence_tests.rs` it is 615 of 933, in `workspace.rs` 151 of 1,001, in `redact.rs` 91 of 785. `search` finds
   nothing there and does not say why, and a patch that changes line 67 is refused. This is new in the range. The other 1,643 files are as good as untouched. *Tried.*
2. **Forms of a secret over lines that are still shown.** *Tried,* `hunter2` is readable in each:
   - YAML and JSON with a name and a value: `- name: DB_PASSWORD` and below it `value: hunter2`, as every Kubernetes manifest has it. The XML form of this is masked.
   - YAML: a comment between `password:` and the value (`over_lines.rs:188`), `password: &p`, a plain value that goes on below, a list.
   - XML: after a `<![CDATA[Don't]]>` or a script with `a<b` and an apostrophe, the elements up to the next apostrophe are skipped (`:235`), so
     `<password>hunter2</password>` behind it is shown. Also `<password value="hunter2"/>`, and `<array>` below a `<key>`.
   - TOML, JSON and Rust: a value in `[` … `]` over lines. Rust: a comment line between `=` and the text. Java: `+ "hunter2"` at the beginning of a line.
   - JavaScript and TypeScript: any text in single quotes, also on one line: `const password = 'hunter2'` (`redact.rs:524`). Older than the range.
3. **Time grows with the square of an XML file** (`over_lines.rs:288`): each tag looks for the next `</`, also one that needs no content. A file of flat
   `<row …/>` elements in one parent makes it read 1 GB at 0.25 MB, 4 at 0.5 and 17 at 1, so about 67 at the limit of 2 MB. That is
   tens of seconds or more for one `search`; the time in Rust is *inferred*, the figures are *tried*.
4. **`uncovers` also refuses a patch that hides more:** a line that was masked in part and would be masked whole counts as shown (`redact.rs:579`). *Tried.*
5. **The names of ignored files are cut at 20 without a word** (`scripts/recovery/backup.py:192`), and `RESTORE.md:34` says that they are listed by name. With 25
   folders of ignored files before it, `app/.env` was named neither on the screen nor in the manifest. The whole list is in
   `repo/worktrees.json`, which nobody is told. In the main checkout of this machine there are two such entries, so nothing is cut there. *Tried.*
6. **`RESTORE.md`, followed by hand:**
   - Step 3 for the main checkout, the likeliest to have uncommitted work: `git worktree add --detach ../scion …` ends with "already exists", because the clone has that name.
   - `git apply` ends with 128 on an empty `changes.diff`, which every worktree with only untracked files has. Harmless, and not said.
   - "Stays as GitHub has it" (line 49) holds only for a branch that the clone has already. Any other arrives as old as the backup, and git does not say that it is behind.
   - `refs/stash` is in the bundle and the command does not fetch it. This repository has none today.
7. **What a backup can still miss and pass:** a change under `git update-index --skip-worktree` or `--assume-unchanged` (`backup.py:90`, *tried*), the staged
   version of a file that was changed again afterwards (*tried;* its object is in `dot-git.tar`), and links inside a folder of `--extra`, saved as links.
8. **`bootstrap.sh --only cargo_tools`,** a part that does not exist, ends with "ready" and 0 (line 37). So does `--only` with nothing. `acceptance.py`
   refuses an unknown part. `acceptance.py --only gate` without `--gate` exits 0 with one *not-executed* row, as its header says. *Tried.*

---

## 3. The ten findings

| | State | How it was seen |
|---|---|---|
| 1, backup of an unreadable worktree | closed | its seven tests pass; a broken worktree inside the repository stopped `create`, or failed `verify`: tried |
| 2, wrong checksum | closed | its four tests pass; the recorded SHA-256 of `rustup` and of the JDK are the ones their publishers give: tried |
| 3, no candidate has passed | open, and now said so | the report names the runs; no whole gate on this commit was seen |
| 4, keys and the second command | closed | read: three exact names; `build`, `deploy` and `phonycode` ask before the build and again before they sign. A real certificate: not executed |
| 5, `scion mcp` and masked secrets | **closed in part** | the forms it named are masked; A and B |
| 6, a document that could not be copied | closed | read: the exception reaches `ScionPicks`, and no half file stays. On a phone: not executed |
| 7, an audit without a list | closed | read: "did not run", which blocks a store build |
| 8, acceptance of a machine | closed | its five tests pass; read |
| 9, backup and restore | closed in part | links, equal names, missing folders and permissions are; 5 and 6 above are left |
| 10, smaller | closed | read: an exit without an opacity track gets one, is counted once and completes once; the sentences on time limits and versions are true |

**The gate.** `selftest.py` passes: each of 64 commands was made to fail, and the exit status said so each time. I found no way for a failed step to pass.
The shim blames the disk only for exit 75, and builds nothing without a guard.

## 4. What I did not look at

- No Rust, Java or Gradle was built or run, so every statement about them is read, or tried on the port. The port works by character: it says
  nothing about a panic between two bytes. I read the slices for that and found none.
- `seal` was read and not run. Google's SHA-1 was not compared. No download was installed.
- Whether `classes.dex` and the `.aar` come from the changed Java: the gate's own step decides that.
- `test_watch.py`, `rehearse.sh` and the CI workflow were read only. The documents were compared with the code where the ten findings touch them.
