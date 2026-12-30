# Putting the whole history into a private repository

A plan. Nothing here has been done: **the owner names the private repository first**, and until then the unpublished
history is on one machine and in the encrypted backup ([`RESTORE.md`](RESTORE.md)).

## What would go there

| Refs | How many, 30 December 2026 | In the public repository |
| --- | --- | --- |
| `history/scion-stability-04`, the detailed development line | 1 branch, 579 commits that are on no public branch | as one commit |
| `feat/*` | 3 | `feat/scion-motion-responsive` and `feat/scion-stability-04`; `feat/scion-stability-03` is not |
| `wip/*`, `lane04/*`, `t3/*` | 16 | no |
| tags | 3 | `v0.1.0` and `v0.3.0`; one is local |
| `refs/backup/worktree/*`, heads of worktrees that no branch has | 32 | no |

`refs/t3/*` are checkpoints that a tool wrote while the work went on. They stay out unless the owner wants them: they are
in the encrypted backup, and they double the number of refs.

## Before the first push

1. The owner creates an **empty, private** repository. No description, README or licence, or the histories do not fit.
   It has to accept objects named by SHA-256. GitHub does, as the public repository shows; where a service does not, the
   first push fails, and the choice is another service or the encrypted backup.
2. Who else can read it is checked, forks and Pages are off, and no workflow runs there (`Settings, Actions, Disable`):
   the workflows in the tree deploy a website from `main`.
3. The history is scanned for credentials **by value**, for those known to have existed, and by pattern for the rest.
   A match is a credential to change at its issuer, not a commit to rewrite.
4. The address goes into a remote called `private`, for pushing by name alone:

   ```sh
   git remote add private <address>
   git config remote.pushDefault origin
   ```

## The push

One command, which names what goes and leaves the rest:

```sh
git push private 'refs/heads/*:refs/heads/*' 'refs/tags/*:refs/tags/*' 'refs/backup/*:refs/backup/*' --dry-run
```

Read its list, then run it without `--dry-run`. No `--force`, no `--mirror`: the first overwrites, the second deletes what
the other side has more of.

## Proof that it arrived

```sh
git ls-remote private | sort > /tmp/there
git for-each-ref --format='%(objectname)%09%(refname)' refs/heads refs/tags refs/backup | sort > /tmp/here
diff /tmp/here <(grep -v -e HEAD -e '\^{}$' /tmp/there) && echo "every ref is there"
```

And once from another machine or folder: clone it, `git fsck`, and compare the commit of `history/scion-stability-04`.

## Afterwards

- The public repository keeps getting coherent commits on its branch; the private one gets the same push and the local
  branches. Nobody pushes `history/*` to the public one: a `pre-push` hook can refuse it.
- The encrypted backup is still needed for what is not in git: evidence, logs, private notes.
