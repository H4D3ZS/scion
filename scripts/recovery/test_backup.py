#!/usr/bin/env python3
"""backup.py brings back every ref and every uncommitted file of a small repository, and says so when something is missing.

The seal needs macOS and is tested there. Everything happens in a temporary folder.
"""
import json, os, pathlib, platform, shutil, subprocess, sys, tempfile, unittest

SCRIPT = pathlib.Path(__file__).with_name("backup.py")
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
        self.assertIn("not there, so not in it: ~/not-there", said)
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
        (folder / "extra/private.tar").unlink()
        self.assertIn("missing: extra/private.tar", self.backup("verify", folder, want=1))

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
