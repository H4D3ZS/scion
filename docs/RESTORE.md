# Restoring the Scion work on a new or freshly formatted Mac

What GitHub has is the published line of `feat/scion-stability-04` and the older public branches. Everything else that
existed on the machine is in one encrypted disk image made by [`scripts/recovery/backup.py`](../scripts/recovery/backup.py):
the detailed history with every local branch and tag, the heads of all worktrees, uncommitted work, device evidence, the
logs of every gate run, and private notes.

**Before anything is erased:** the image and its checksum are on a disk or in storage that is not this Mac, you have
opened that copy there with your passphrase, and the checksum matches. Nobody can recover the passphrase.

## 1. Open the image

It needs nothing but macOS. Copy it to the new Mac, then compare and open it:

```sh
shasum -a 256 -c scion-backup-<time>.dmg.sha256        # must print: OK
hdiutil attach scion-backup-<time>.dmg                 # asks for the passphrase
cd /Volumes/scion-backup-<time>
```

| In the image | What | Goes back to |
| --- | --- | --- |
| `MANIFEST.json` | the commit and time of the backup, and size and SHA-256 of every file | |
| `repo/scion-all.bundle` | every branch, tag and worktree head, pushed or not | step 2 |
| `repo/refs.txt`, `repo/worktrees.json` | what the bundle must contain; which worktree was where | step 4 |
| `repo/dot-git.tar` | the raw `.git`, with reflogs, should the bundle ever fall short | |
| `uncommitted/<worktree>/` | `changes.diff`, `untracked.tar`, and in `changed.tar` the changed files whole | step 3 |
| `gate/gate-home.tar` | logs, rounds, session evidence and scripts of the gate's state directory | step 5 |
| `extra/<number>-<name>.tar` | private folders that were named when the backup was made; paths are relative to the home folder | step 5 |
| `machine/facts.txt` | toolchain and SDK versions of the old machine | |
| `backup.py` | the script that made it, and checks it | step 4 |
| `RESTORE.md`, `SETUP.md` and others | this guide and the ones it refers to, for a Mac without a network | |

**What is not in it** stands in `MANIFEST.json` under `not_in_it`, and step 4 prints it again: files that git ignores, such
as an `.env`, are listed there by name and were not saved, and so is every folder that was asked for and was not there,
every link in a private folder that leads out of it, every repository nested in a worktree, and the parts of the gate's
state that are a key or that are made again. Not listed at all are empty folders, and ignored ones called `target`,
`node_modules` or `__pycache__`. **It cannot name what nobody asked for:** the keychain, signing keys, other projects, and
the data of your apps are yours to save.

## 2. The repository

First set the machine up: [`SETUP.md`](SETUP.md), steps 1 to 3. Then bring the unpublished branches into the checkout:

```sh
cd ~/scion                                             # your clone from GitHub
B=/Volumes/scion-backup-<time>/repo/scion-all.bundle
git switch --detach                                    # git does not fetch into a branch that is checked out
git fetch "$B" 'refs/heads/*:refs/heads/*' 'refs/tags/*:refs/tags/*' 'refs/backup/*:refs/backup/*' 'refs/t3/*:refs/t3/*'
git switch feat/scion-stability-04
git log --oneline -1 history/scion-stability-04        # the detailed history is back
```

A branch of your clone that has moved on at GitHub since the backup is *rejected* as non-fast-forward and stays as GitHub
has it; the others arrive all the same. Do not add `--update-head-ok` or a `+`: the first moves a branch under the files of
your checkout, the second takes newer commits away. A public branch that your clone did not have yet arrives as old as the
backup. This brings those forward and touches no other:

```sh
for b in $(git for-each-ref --format='%(refname:short)' refs/heads); do
  git rev-parse -q --verify "origin/$b" >/dev/null && git fetch -q . "origin/$b:$b"
done                                                   # it refuses the branch you are on: use git pull there
```

- `history/scion-stability-04` is the detailed development line. It was published as one commit, so most commit hashes in
  the reports are found only there.
- `refs/backup/worktree/<name>` is the commit that worktree was on, also when no branch had it.
- `refs/backup/stash/<number>` are the stashes, 0 the newest, if there were any: `git stash apply refs/backup/stash/0`.
- `refs/backup/set-aside/<name>` is what a rebase or merge in progress had set aside in that worktree, if one was.
- `refs/t3/*` are checkpoints that an editor made by itself. Several hundred commits are found only there.
- **What is not public stays so.** `git push` with no refspec pushes the current branch alone. Do not push `history/*`,
  `wip/*`, `lane04/*`, `t3/*`, `refs/t3/*` or `refs/backup/*` to the public repository.
  [`PRIVATE_HISTORY_SYNC.md`](PRIVATE_HISTORY_SYNC.md) says how the whole of it goes to a private one.
- Set `git config user.name` and `user.email` as before, or new commits have another author.

## 3. Uncommitted work

`repo/worktrees.json` lists the worktrees with their `status`. For one that had uncommitted work:

```sh
U=/Volumes/scion-backup-<time>/uncommitted/<name>
git worktree add --detach ../restored/<name> refs/backup/worktree/<name>   # beside the clone, which has a name already
cd ../restored/<name>
[ -s "$U/changes.diff" ] && git apply --binary "$U/changes.diff"           # empty where only new files were
[ -f "$U/untracked.tar" ] && tar -xf "$U/untracked.tar"
```

What was staged comes back unstaged. Where a file was staged and then changed again, `staged.diff` beside it has the
staged version. A patch cannot carry every change: a name that changed only its capitals on a Mac, or a file near a
gigabyte. If it does not apply, nothing of it does; `verify` in step 4 then takes the whole files, and with
`--into <empty folder>` it leaves every worktree there as it was.

## 4. Prove it

```sh
python3 /Volumes/scion-backup-<time>/backup.py verify /Volumes/scion-backup-<time>
```

It hashes every file, restores the repository from the bundle into an empty folder, compares every ref with the list,
checks that the history is complete, and puts the uncommitted work back into fresh worktrees. It has to end with
`"result": "passed"` and an empty list of faults. A damaged file is named in that list, also when it stops the restoration.
It changes nothing outside a temporary folder.

Then the machine itself: `scripts/setup/acceptance.py` ([`FRESH_MACHINE_ACCEPTANCE.md`](FRESH_MACHINE_ACCEPTANCE.md)).

## 5. Evidence, logs and private folders

```sh
mkdir -p ~/.scion-gate && tar -xf /Volumes/scion-backup-<time>/gate/gate-home.tar -C ~/.scion-gate
for t in /Volumes/scion-backup-<time>/extra/*.tar; do tar -tf "$t" | head -3; done      # look before you unpack
tar -xf /Volumes/scion-backup-<time>/extra/<number>-<name>.tar -C ~
scripts/gate/setup.sh                                                                    # a storage guard of the new machine
```

**An archive replaces what is there.** One that holds `.cargo/bin/cargo` or `.cargo/config.toml` has the old machine's own
Cargo and its settings. `SETUP.md` has just installed the one this project is accepted with, so leave those packed unless
you want the old one back.

Paths are relative to the home folder, and they name the old user and the old place of the checkout. Where yours differ,
unpack into an empty folder and move what you need. Some evidence was made read-only on purpose: `chmod -R u+w <folder>`
before you delete a copy of it.

The Android virtual device is made again by `scripts/setup/bootstrap.sh --emulator`.

## 6. Making the next backup

```sh
scripts/recovery/backup.py create --out ~/scion-recovery --extra <a file with one path per line>
scripts/recovery/backup.py seal ~/scion-recovery/scion-backup-<time>
```

**Stop what works in the checkout and its worktrees first.** `create` stops when one of them changes while it runs, and
when it cannot read the uncommitted work of one, for instance because its folder was renamed or its disk is not mounted: a
backup without it would look whole. Repair the worktree (`git worktree repair <path>`), or name it with `--without` if you
know that nothing is lost; the manifest then says so. A folder whose name ends in `.partial` is not a backup. `seal` makes
the encrypted image and checks it from the inside. **The folder that `create` made stays and is not encrypted: delete it once the image is safe in
another place.**

## 7. Credentials

- **Keys are not in the backup on purpose** where the script knows them. Put them back from where you keep them.
- **The backup can still hold old credentials,** in logs and private notes. Treat it as a secret for as long as it exists.
- **A credential that was ever exposed is changed where it was issued.** Neither formatting the Mac nor deleting a backup
  revokes it.
- Signing keys: [`SETUP.md`](SETUP.md), Signing.
