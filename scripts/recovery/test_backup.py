#!/usr/bin/env python3
"""backup.py brings back every ref and every uncommitted file of a small repository, and says so when something is missing.

The seal needs macOS and is tested there. Everything happens in a temporary folder.
"""
import json, os, pathlib, platform, re, shutil, subprocess, sys, tarfile, tempfile, unittest

SCRIPT = pathlib.Path(__file__).with_name("backup.py")
GUIDE = SCRIPT.parents[2] / "docs/RESTORE.md"
sys.path.insert(0, str(SCRIPT.parent))
WHO = {"GIT_AUTHOR_NAME": "a", "GIT_AUTHOR_EMAIL": "a@example.com", "GIT_COMMITTER_NAME": "a", "GIT_COMMITTER_EMAIL": "a@example.com"}


class Backup(unittest.TestCase):
    def setUp(self):
        self.home = pathlib.Path(tempfile.mkdtemp(prefix="scion-backup-test-")).resolve()
        self.addCleanup(shutil.rmtree, self.home, ignore_errors=True)
        self.env = {**os.environ, **WHO, "HOME": str(self.home), "SCION_GATE_HOME": str(self.home / "gate"), "GIT_CONFIG_GLOBAL": "/dev/null",
                    "PYTHONDONTWRITEBYTECODE": "1"}
        self.repo = self.home / "checkout"
        self.git("init", "-q", "--object-format=sha256", str(self.repo), at=self.home)
        (self.repo / "kept.txt").write_text("first\n")
        self.git("add", ".")
        self.git("commit", "-qm", "first")
        self.git("branch", "other")
        self.git("tag", "v1")
        # A commit that only a detached worktree holds, with work beside it that nobody committed.
        self.side = self.home / "side"
        self.git("worktree", "add", "-q", "--detach", str(self.side))
        (self.side / "side.txt").write_text("a commit on no branch\n")
        self.git("add", ".", at=self.side)
        self.git("commit", "-qm", "on no branch", at=self.side)
        (self.side / "kept.txt").write_text("first\nchanged\n")
        (self.side / "new").mkdir()
        (self.side / "new/picture.bin").write_bytes(bytes(range(256)))
        (self.home / "gate/logs").mkdir(parents=True)
        (self.home / "gate/logs/round.log").write_text("full-gate: passed\n")
        (self.home / "gate/remote.env").write_text("KEY=hunter2-correct-horse\n")
        (self.home / "private").mkdir()
        (self.home / "private/note.md").write_text("a note\n")
        (self.home / "extra.txt").write_text("# private folders\nprivate\nnot-there\n")

    def git(self, *args, at=None):
        return subprocess.run(["git", *args], cwd=at or self.repo, env=self.env, check=True, capture_output=True, text=True).stdout

    def backup(self, *args, want=0, **more):
        done = subprocess.run([sys.executable, str(SCRIPT), *map(str, args)], env=self.env, capture_output=True, text=True, **more)
        self.assertEqual(done.returncode, want, done.stdout + done.stderr)
        return done.stdout + done.stderr

    def make(self):
        said = self.backup("create", "--repo", self.repo, "--out", self.home / "out", "--extra", self.home / "extra.txt")
        self.assertIn("not in it: ~/not-there", said)
        return next((self.home / "out").iterdir())

    def test_everything_comes_back(self):
        folder = self.make()
        manifest = json.loads((folder / "MANIFEST.json").read_text())
        self.assertEqual((manifest["branches"], manifest["tags"], manifest["worktrees"]), (2, 1, 2))
        self.assertEqual(manifest["worktrees_with_uncommitted_work"], ["side"])
        self.assertEqual(manifest["commit"], self.git("rev-parse", "HEAD").strip())
        into = self.home / "restored"
        report = json.loads(self.backup("verify", folder, "--into", into))
        self.assertEqual((report["result"], report["branches"], report["tags"], report["worktree_heads"], report["uncommitted_work"]),
                         ("passed", "2 of 2", "1 of 1", "2 of 2", "1 of 1 worktrees put back"))
        self.assertEqual((into / "worktrees/side/kept.txt").read_text(), "first\nchanged\n")
        self.assertEqual((into / "worktrees/side/new/picture.bin").read_bytes(), bytes(range(256)))
        self.assertEqual((into / "worktrees/side/side.txt").read_text(), "a commit on no branch\n")

    def test_a_worktree_that_git_cannot_read_stops_the_backup(self):
        """A renamed checkout broke the link of every worktree once. An unreadable one looked like one with nothing to save."""
        link = self.side / ".git"
        kept = link.read_text()
        link.write_text("gitdir: /nowhere/.git/worktrees/side\n")
        said = self.backup("create", "--repo", self.repo, "--out", self.home / "out", want=1)
        self.assertIn("No backup was made", said)
        self.assertIn("side", said)
        self.assertFalse((self.home / "out").exists())
        link.write_text(kept)
        self.side.rename(self.home / "elsewhere")
        self.assertIn("its folder is not there", self.backup("create", "--repo", self.repo, "--out", self.home / "out", want=1))
        # Somebody who knows says so, and the restore says it again.
        self.backup("create", "--repo", self.repo, "--out", self.home / "out", "--without", "side")
        report = json.loads(self.backup("verify", next((self.home / "out").iterdir())))
        self.assertTrue(any("the uncommitted work of side: its folder is not there" in what for what in report["not_in_the_backup"]), report)

    def test_what_is_not_saved_is_said(self):
        (self.repo / ".gitignore").write_text(".env\ntarget/\n")
        (self.repo / ".env").write_text("LOCAL=1\n")
        (self.repo / "target").mkdir()
        (self.repo / "target/x.o").write_text("built\n")
        (self.home / "linked").symlink_to(self.home / "private")
        (self.home / "a_b").mkdir()
        (self.home / "a_b/one").write_text("one\n")
        (self.home / "a").mkdir()
        (self.home / "a/b").mkdir()
        (self.home / "a/b/two").write_text("two\n")
        (self.home / "extra.txt").write_text("linked\na/b\na_b\nnot-there\n")
        folder = self.make()
        report = json.loads(self.backup("verify", folder))
        told = "\n".join(report["not_in_the_backup"])
        self.assertIn("~/not-there", told)
        self.assertIn("ignored files of checkout: .env", told)
        self.assertNotIn("target", told)
        self.assertIn("in the gate's state, a key or made again by `scripts/gate/setup.sh` and a build: remote.env", told)
        inside = {}
        for tar in (folder / "extra").iterdir():
            with tarfile.open(tar) as archive:
                inside[tar.name] = archive.getnames()
        self.assertEqual(inside, {"01-linked.tar": ["linked", "linked/note.md"], "02-a_b.tar": ["a/b", "a/b/two"], "03-a_b.tar": ["a_b", "a_b/one"]})
        self.assertEqual(folder.stat().st_mode & 0o077, 0, "others can read it")

    def test_every_ignored_file_and_every_link_that_leads_away_is_named(self):
        """The names were cut at twenty, and an .env behind them was not mentioned."""
        (self.repo / ".gitignore").write_text(".env\nout*/\n")
        (self.repo / "app").mkdir()
        (self.repo / "app/kept.txt").write_text("kept\n")
        self.git("add", ".")
        self.git("commit", "-qm", "an app")
        for number in range(25):
            (self.repo / f"a/out{number}").mkdir(parents=True)
            (self.repo / f"a/out{number}/x").write_text("x\n")
        (self.repo / "app/.env").write_text("LOCAL=1\n")
        (self.home / "private/away").symlink_to(self.home / "gate")
        (self.home / "private/near").symlink_to(self.home / "private/note.md")
        folder = self.make()
        told = "\n".join(json.loads((folder / "MANIFEST.json").read_text())["not_in_it"])
        self.assertIn("app/.env", told)
        self.assertIn("what the links in ~/private lead to: away", told)
        self.assertNotIn("near", told)

    def test_an_ignored_folder_that_was_asked_for_is_not_called_missing(self):
        (self.repo / ".gitignore").write_text(".env\ndist/\n")
        (self.repo / ".env").write_text("LOCAL=1\n")
        (self.repo / "dist/symbols").mkdir(parents=True)
        (self.repo / "dist/symbols/app").write_text("symbols\n")
        (self.home / "extra.txt").write_text("checkout/dist\nnot-there\n")
        folder = self.make()
        told = json.loads((folder / "MANIFEST.json").read_text())["not_in_it"]
        self.assertIn("ignored files of checkout: .env", told)
        with tarfile.open(folder / "extra/01-checkout_dist.tar") as archive:
            self.assertIn("checkout/dist/symbols/app", archive.getnames())

    def test_what_git_was_told_not_to_look_at_is_saved(self):
        """`git status` says nothing about such a change, and the backup passed without it."""
        for name in ("one.txt", "two.txt", "three.txt"):
            (self.side / name).write_text("first\n")
        self.git("add", ".", at=self.side)
        self.git("commit", "-qm", "three", at=self.side)
        self.git("update-index", "--skip-worktree", "one.txt", at=self.side)
        self.git("update-index", "--assume-unchanged", "two.txt", at=self.side)
        for name in ("one.txt", "two.txt"):
            (self.side / name).write_text("my own\n")
        # Staged, and then changed again: two versions of one file.
        (self.side / "three.txt").write_text("staged\n")
        self.git("add", "three.txt", at=self.side)
        (self.side / "three.txt").write_text("and changed again\n")
        folder, into = self.make(), self.home / "restored"
        self.backup("verify", folder, "--into", into)
        self.assertEqual([(into / "worktrees/side" / name).read_text() for name in ("one.txt", "two.txt", "three.txt")], ["my own\n", "my own\n", "and changed again\n"])
        self.assertIn("+staged", (folder / "uncommitted/side/staged.diff").read_text())
        # The worktree is as it was: git still does not look.
        self.assertNotIn("one.txt", self.git("status", "--porcelain", at=self.side))

    def test_the_files_are_compared_and_not_the_wording_of_a_patch(self):
        """A good backup was called a failure: the restored repository had passed 16,384 objects, and git writes longer names there."""
        for name in ("moved.txt", "gone.txt", "run.sh"):
            (self.side / name).write_text(f"{name}\n" * 20)
        (self.side / ".gitignore").write_text(".env\n")
        self.git("add", ".", at=self.side)
        self.git("commit", "-qm", "more", at=self.side)
        (self.side / "staged new.txt").write_text("staged\n")
        (self.side / "a -> b.txt").write_text("a name like a rename\n")
        (self.side / "\u00fc\u4e2d.txt").write_text("not ASCII\n")
        (self.side / ".env").write_text("forced\n")
        self.git("add", "staged new.txt", at=self.side)
        self.git("add", "-f", ".env", at=self.side)
        self.git("mv", "moved.txt", "elsewhere.txt", at=self.side)
        (self.side / "gone.txt").unlink()
        (self.side / "run.sh").chmod(0o755)
        (self.side / "link").symlink_to("kept.txt")
        (self.side / "away").symlink_to("/nowhere/at/all")
        # Settings under which `git diff` writes a patch that no `git apply` takes.
        for key, value in (("core.abbrev", "12"), ("diff.noprefix", "true"), ("diff.mnemonicPrefix", "true"), ("diff.external", "false"), ("color.ui", "always"),
                           ("status.renames", "copies"), ("core.quotePath", "false"), ("diff.context", "0"), ("core.fileMode", "false")):
            self.git("config", key, value)
        folder, into = self.make(), self.home / "restored"
        report = json.loads(self.backup("verify", folder, "--into", into))
        self.assertEqual((report["result"], report["uncommitted_work"]), ("passed", "1 of 1 worktrees put back"))
        back = into / "worktrees/side"
        self.assertEqual([(back / name).read_text() for name in ("staged new.txt", "a -> b.txt", "\u00fc\u4e2d.txt", ".env", "elsewhere.txt")],
                         ["staged\n", "a name like a rename\n", "not ASCII\n", "forced\n", "moved.txt\n" * 20])
        self.assertEqual([(back / name).exists() for name in ("moved.txt", "gone.txt")], [False, False])
        self.assertEqual((os.readlink(back / "link"), os.readlink(back / "away"), (back / "run.sh").stat().st_mode & 0o100), ("kept.txt", "/nowhere/at/all", 0o100))

    def test_a_change_that_no_patch_can_carry_comes_back_as_whole_files(self):
        """Where capitals do not count, a patch cannot rename a file to itself in other capitals, and then nothing of it applies."""
        (self.side / "folder").mkdir()
        (self.side / "folder/one.txt").write_text("one\n")
        (self.side / "file.txt").write_text("a file\n")
        (self.side / "deep").mkdir()
        (self.side / "deep/er.txt").write_text("deeper\n")
        self.git("add", ".", at=self.side)
        self.git("commit", "-qm", "more", at=self.side)
        self.git("mv", "side.txt", "SIDE.txt", at=self.side)
        self.git("mv", "deep", "between", at=self.side)
        self.git("mv", "between", "Deep", at=self.side)
        shutil.rmtree(self.side / "folder")
        (self.side / "folder").write_text("a file where a folder was\n")
        (self.side / "file.txt").unlink()
        (self.side / "file.txt").mkdir()
        (self.side / "file.txt/two.txt").write_text("a folder where a file was\n")
        folder, into = self.make(), self.home / "restored"
        report = json.loads(self.backup("verify", folder, "--into", into))
        self.assertEqual((report["result"], report["uncommitted_work"]), ("passed", "1 of 1 worktrees put back"))
        back = into / "worktrees/side"
        self.assertEqual(sorted(p.name for p in back.iterdir() if p.name != ".git"), ["Deep", "SIDE.txt", "file.txt", "folder", "kept.txt", "new"])
        self.assertEqual([(back / name).read_text() for name in ("SIDE.txt", "Deep/er.txt", "kept.txt", "folder", "file.txt/two.txt")],
                         ["a commit on no branch\n", "deeper\n", "first\nchanged\n", "a file where a folder was\n", "a folder where a file was\n"])

    def test_a_repository_inside_the_repository_is_named(self):
        """It is a commit id in the outer one: its files and its own commits were gone, and `verify` said passed."""
        nested = self.side / "nested"
        self.git("init", "-q", "--object-format=sha256", str(nested))
        (nested / "inner.txt").write_text("inner\n")
        self.git("add", ".", at=nested)
        self.git("commit", "-qm", "inner", at=nested)
        self.git("add", "nested", at=self.side)
        self.git("commit", "-qm", "a link", at=self.side)
        told = json.loads((self.make() / "MANIFEST.json").read_text())["not_in_it"]
        self.assertIn("nested repositories of side, with their own commits and changes: nested", told)

    def test_what_a_rebase_has_set_aside_comes_along(self):
        self.git("switch", "-qc", "topic", at=self.side)
        self.git("commit", "-qam", "topic", at=self.side)
        (self.repo / "kept.txt").write_text("first\nother\n")
        self.git("commit", "-qam", "conflict")
        (self.side / "side.txt").write_text("set aside\n")
        main = self.git("rev-parse", "HEAD").strip()
        done = subprocess.run(["git", "rebase", "--autostash", main], cwd=self.side, env=self.env, capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0, "the rebase has to stop at the conflict")
        folder, into = self.make(), self.home / "restored"
        self.backup("verify", folder, "--into", into)
        self.assertEqual(self.git("show", "refs/backup/set-aside/side:side.txt", at=into / "scion"), "set aside\n")

    def test_a_worktree_that_changes_while_it_runs_stops_the_backup(self):
        """A worktree that was clean at first was not looked at again: a later edit was in no file, and nothing said so."""
        (self.home / "bin").mkdir()
        real = shutil.which("git")
        (self.home / "bin/git").write_text(f'#!/bin/sh\n[ "$3" = bundle ] && echo late >> "{self.repo}/kept.txt"\nexec "{real}" "$@"\n')
        (self.home / "bin/git").chmod(0o755)
        self.env["PATH"] = f"{self.home / 'bin'}:{self.env['PATH']}"
        said = self.backup("create", "--repo", self.repo, "--out", self.home / "out", want=1)
        self.assertIn("No backup was made", said)
        self.assertIn("checkout", said)
        self.assertEqual([p.suffix for p in (self.home / "out").iterdir()], [".partial"])

    def test_what_cannot_be_read_ends_in_a_message_and_no_folder_that_looks_whole(self):
        (self.side / "new/picture.bin").chmod(0)
        said = self.backup("create", "--repo", self.repo, "--out", self.home / "out", want=1)
        self.assertIn("create stopped: ", said)
        self.assertNotIn("Traceback", said)
        self.assertFalse(any(p.suffix != ".partial" for p in (self.home / "out").glob("*")))

    def test_neither_the_machine_nor_a_disk_makes_a_good_backup_look_bad(self):
        self.git("worktree", "add", "-q", "--detach", str(self.home / "my side"))
        (self.home / "my side/kept.txt").write_text("in a folder with a space\n")
        folder = self.make()
        (folder / "repo/.DS_Store").write_text("Finder was here\n")
        (folder / "repo/._refs.txt").write_text("so was a disk of another system\n")
        (self.home / "hooks").mkdir()
        (self.home / "hooks/post-checkout").write_text("#!/bin/sh\necho hooked > hooked.txt\n")
        (self.home / "hooks/post-checkout").chmod(0o755)
        (self.home / "gitconfig").write_text(f"[core]\n\thooksPath = {self.home / 'hooks'}\n")
        self.env["GIT_CONFIG_GLOBAL"] = str(self.home / "gitconfig")
        report = json.loads(self.backup("verify", folder))
        self.assertEqual((report["faults"], report["uncommitted_work"]), ([], "2 of 2 worktrees put back"))

    def test_work_that_comes_back_different_is_found(self):
        folder = self.make()
        import backup
        for name, was, now in (("changes.diff", b"+changed", b"+chxnged"), ("untracked.tar", bytes(range(200, 256)), bytes(56))):
            saved, manifest = folder / "uncommitted/side" / name, folder / "MANIFEST.json"
            kept, told = saved.read_bytes(), manifest.read_text()
            self.assertIn(was, kept)
            saved.write_bytes(kept.replace(was, now))
            changed = json.loads(told)
            changed["files"][f"uncommitted/side/{name}"]["sha256"] = backup.sha256(saved)
            manifest.write_text(json.dumps(changed))
            report = json.loads(self.backup("verify", folder, want=1))
            self.assertEqual(report["faults"], [f"side: 1 of 2 files are not as they were: {'kept.txt' if name == 'changes.diff' else 'new/picture.bin'}"])
            saved.write_bytes(kept)
            manifest.write_text(told)

    def test_every_stash_comes_along(self):
        for text in ("older\n", "newer\n"):
            (self.repo / "kept.txt").write_text(text)
            self.git("stash", "-q")
        folder, into = self.make(), self.home / "restored"
        self.backup("verify", folder, "--into", into)
        self.assertEqual([self.git("show", f"refs/backup/stash/{number}:kept.txt", at=into / "scion") for number in (0, 1)], ["newer\n", "older\n"])

    def test_a_key_is_left_out(self):
        folder = self.make()
        for file in folder.rglob("*"):
            self.assertFalse(file.is_file() and b"hunter2-correct-horse" in file.read_bytes(), file)

    def test_damage_is_found(self):
        folder = self.make()
        log = folder / "gate/gate-home.tar"
        kept = log.read_bytes()
        log.write_bytes(kept.replace(b"passed", b"failed"))
        self.assertIn("changed: gate/gate-home.tar", self.backup("verify", folder, want=1))
        log.write_bytes(kept)
        (folder / "extra/01-private.tar").unlink()
        self.assertIn("missing: extra/01-private.tar", self.backup("verify", folder, want=1))

    def test_damage_that_stops_the_restoration_is_in_the_list(self):
        """With a damaged bundle `verify` ended in git's own message, and the list that names the file was never printed."""
        folder = self.make()
        bundle, refs, trees = folder / "repo/scion-all.bundle", folder / "repo/refs.txt", folder / "repo/worktrees.json"
        damaged = bytearray(bundle.read_bytes())
        damaged[-200:-100] = bytes(100)
        for file, broken, fault in ((bundle, bytes(damaged), "changed: repo/scion-all.bundle"), (bundle, None, "missing: repo/scion-all.bundle"),
                                    (refs, b"", "changed: repo/refs.txt"), (refs, None, "missing: repo/refs.txt"),
                                    (trees, b"[", "changed: repo/worktrees.json")):
            kept = file.read_bytes()
            file.unlink() if broken is None else file.write_bytes(broken)
            report = json.loads(self.backup("verify", folder, want=1))
            self.assertEqual(report["result"], "failed")
            self.assertEqual(report["faults"][0], fault)
            self.assertIn("the restoration stopped: ", report["faults"][-1])
            file.write_bytes(kept)
        self.assertEqual(json.loads(self.backup("verify", folder))["result"], "passed")
        manifest = json.loads((folder / "MANIFEST.json").read_text())
        (folder / "MANIFEST.json").write_text(json.dumps({**manifest, "schema": 1}))
        self.assertIn("Use the one that lies in it", self.backup("verify", folder, want=1))
        (folder / "MANIFEST.json").write_text("{")
        self.assertIn("nothing can be compared without it", self.backup("verify", folder, want=1))

    def test_the_guide_brings_back_every_ref(self):
        """Its commands left out the refs an editor had made by itself: they were in the bundle, and nobody was told."""
        for name in ("feat/scion-stability-04", "history/scion-stability-04", "wip/one"):
            self.git("branch", name)
        self.git("commit", "-qm", "a checkpoint", "--allow-empty", at=self.side)
        self.git("update-ref", "refs/t3/checkpoints/1", self.git("rev-parse", "HEAD", at=self.side).strip())
        folder = self.make()
        published, clone = self.home / "published.git", self.home / "scion"
        self.git("clone", "-q", "--bare", "--single-branch", "-b", "feat/scion-stability-04", str(self.repo), str(published))
        self.git("clone", "-q", str(published), str(clone))
        step = re.search(r"## 2\. The repository.*?```sh\n(.*?)```", GUIDE.read_text(), re.S).group(1)
        step = step.replace("cd ~/scion ", f"cd '{clone}' ").replace("/Volumes/scion-backup-<time>", str(folder))
        done = subprocess.run(["bash", "-euc", step], env=self.env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, step + done.stderr)
        want = {line for line in (folder / "repo/refs.txt").read_text().splitlines() if " refs/remotes/" not in line}
        have = set(self.git("for-each-ref", "--format=%(objectname) %(refname)", at=clone).splitlines())
        self.assertEqual(want - have, set())
        self.assertTrue(any("refs/t3/" in line for line in want))

    def test_a_ref_that_the_bundle_lacks_is_found(self):
        folder = self.make()
        refs, manifest = folder / "repo/refs.txt", folder / "MANIFEST.json"
        first = refs.read_text().splitlines()[0].split(" ")[0]
        refs.write_text(refs.read_text() + f"{first} refs/heads/lost\n")
        import backup
        told = json.loads(manifest.read_text())
        told["files"]["repo/refs.txt"] = {"bytes": refs.stat().st_size, "sha256": backup.sha256(refs)}
        manifest.write_text(json.dumps(told))
        self.assertIn("ref differs: refs/heads/lost", self.backup("verify", folder, want=1))

    @unittest.skipUnless(platform.system() == "Darwin", "hdiutil is a macOS tool")
    def test_the_sealed_image_opens_with_its_passphrase_alone(self):
        folder = self.make()
        secret = self.home / "passphrase"
        secret.write_text("too short\n")
        self.assertIn("shorter than 12", self.backup("seal", folder, "--passphrase-file", secret, want=1))
        secret.write_text("correct horse battery staple\n")
        said = self.backup("seal", folder, "--passphrase-file", secret)
        self.assertIn("a wrong passphrase was refused; the sealed image restores", said)
        self.assertNotIn("correct horse", said)
        image = folder.with_suffix(".dmg")
        self.assertNotIn(b"a commit on no branch", image.read_bytes())
        self.assertEqual(image.with_name(image.name + ".sha256").read_text().split()[1], image.name)


if __name__ == "__main__":
    unittest.main(verbosity=1)
