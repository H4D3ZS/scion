#!/usr/bin/env python3
"""bootstrap.sh opens no download whose checksum is wrong, and says what failed. Every tool is a stand-in in a temporary
home; nothing is downloaded or installed. macOS on Apple silicon only, like the script. A few seconds.
"""
import hashlib, os, pathlib, platform, shutil, subprocess, tarfile, tempfile, unittest, zipfile

HERE = pathlib.Path(__file__).resolve().parent


@unittest.skipUnless(platform.system() == "Darwin" and platform.machine() == "arm64", "bootstrap.sh supports a Mac with Apple silicon only")
class Bootstrap(unittest.TestCase):
    def setUp(self):
        self.home = pathlib.Path(tempfile.mkdtemp(prefix="scion-bootstrap-test-")).resolve()
        self.addCleanup(shutil.rmtree, self.home, ignore_errors=True)
        root = self.home / "checkout"
        shutil.copytree(HERE, root / "scripts/setup", ignore=shutil.ignore_patterns("__pycache__"))
        shutil.copy(HERE.parent / "android-sdk-held.sh", root / "scripts")
        listed = root / "crates/scion-cli/bundled/android-sdk/packages.sha256"
        listed.parent.mkdir(parents=True)
        shutil.copy(HERE.parent.parent / listed.relative_to(root), listed)
        self.listed = listed
        shutil.copytree(HERE.parent / "gate", root / "scripts/gate", ignore=shutil.ignore_patterns("__pycache__"))
        self.root, self.tools, self.served = root, self.home / "tools", self.home / "served"
        self.served.mkdir()
        # `curl -o FILE URL` gives what is served under the last part of the address.
        self.tool("curl", 'while [ $# -gt 1 ]; do [ "$1" = -o ] && { shift; out=$1; }; shift; done\ncp "$SERVED/$(basename "$1")" "$out"')

    def tool(self, name, text, at=None):
        path = (at or self.tools) / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"#!/bin/bash\n{text}\n")
        path.chmod(0o755)
        return path

    def pin(self, **values):
        env = self.root / "scripts/setup/versions.env"
        with env.open("a") as f:
            f.writelines(f"{key}={value}\n" for key, value in values.items())

    def run_it(self, *args):
        done = subprocess.run(["bash", str(self.root / "scripts/setup/bootstrap.sh"), *args], cwd=self.root, capture_output=True, text=True, timeout=120,
                              env={"HOME": str(self.home), "SERVED": str(self.served), "TMPDIR": str(self.home), "PATH": f"{self.tools}:/usr/bin:/bin:/usr/sbin:/sbin"})
        return done.returncode, done.stdout + done.stderr

    def jdk(self):
        """An archive with a JDK whose keytool makes a key."""
        at = self.home / "made/jdk-21.0.13+9/Contents/Home"
        self.tool("keytool", 'while [ $# -gt 1 ]; do [ "$1" = -keystore ] && echo key > "$2"; shift; done', at / "bin")
        self.tool("javac", "exit 0", at / "bin")
        (at / "release").write_text('JAVA_VERSION="21.0.13"\nJAVA_RUNTIME_VERSION="21.0.13+9-LTS"\nOS_ARCH="aarch64"\n')
        with tarfile.open(self.served / "jdk.tgz", "w:gz") as tar:
            tar.add(self.home / "made/jdk-21.0.13+9", arcname="jdk-21.0.13+9")
        return hashlib.sha256((self.served / "jdk.tgz").read_bytes()).hexdigest()

    def test_the_right_archive_is_installed_and_a_wrong_one_is_not_opened(self):
        digest = self.jdk()
        installed = self.home / "Library/Java/JavaVirtualMachines/jdk-21.0.13+9"
        self.pin(JDK_ARM64_URL="https://example.com/jdk.tgz", JDK_ARM64_SHA256="0" * 64)
        code, said = self.run_it("--only", "jdk")
        self.assertEqual(code, 1, said)
        self.assertIn("not the one in versions.env: deleted, not opened", said)
        self.assertRegex(said, r"(?m)^jdk +failed ")
        self.assertFalse(installed.exists(), "it was unpacked all the same")
        self.pin(JDK_ARM64_SHA256=digest)
        code, said = self.run_it("--only", "jdk")
        self.assertEqual(code, 0, said)
        self.assertRegex(said, r"(?m)^jdk +installed .*21\.0\.13\+9-LTS, aarch64, makes a key$")
        self.assertTrue(installed.exists())
        self.assertRegex(self.run_it("--only", "jdk")[1], r"(?m)^jdk +present ")

    def test_googles_tools_do_not_run_when_the_checksum_is_wrong(self):
        ran = self.home / "ran"
        with zipfile.ZipFile(self.served / "tools.zip", "w") as z:
            info = zipfile.ZipInfo("cmdline-tools/bin/sdkmanager")
            info.external_attr = 0o755 << 16
            z.writestr(info, f"#!/bin/bash\necho ran >> '{ran}'\n")
        self.pin(ANDROID_TOOLS_URL="https://example.com/tools.zip", ANDROID_TOOLS_SHA1="0" * 40)
        code, said = self.run_it("--only", "android", "--accept-android-licenses")
        self.assertEqual(code, 1, said)
        self.assertFalse(ran.exists(), "sdkmanager ran")
        self.assertFalse((self.home / "Library/Android/sdk/cmdline-tools/latest").exists())
        self.pin(ANDROID_TOOLS_SHA1=hashlib.sha1((self.served / "tools.zip").read_bytes()).hexdigest())
        self.run_it("--only", "android", "--accept-android-licenses")
        self.assertTrue(ran.exists(), "the right one is used")

    def test_a_package_that_is_not_googles_is_removed_again(self):
        # An sdkmanager that installs one file where the real one unpacks a package.
        sdk = self.home / "Library/Android/sdk"
        self.tool("adb", "exit 0", sdk / "platform-tools")
        self.tool("sdkmanager", f"""for p in "$@"; do case $p in *\\;*) d="{sdk}/${{p//;//}}"; mkdir -p "$d/lib"; echo tool > "$d/lib/d8.jar"; echo licence > "$d/package.xml";; esac; done""",
                  sdk / "cmdline-tools/latest/bin")
        self.pin(ANDROID_PACKAGES='"build-tools;1.0.0"')
        inner = hashlib.sha256(b"tool\n").hexdigest()
        right = hashlib.sha256(f"lib/d8.jar {inner}\n".encode()).hexdigest()
        self.listed.write_text(f"build-tools;1.0.0 macos 1 {'0' * 64}\n")
        code, said = self.run_it("--only", "android", "--accept-android-licenses")
        self.assertEqual(code, 1, said)
        self.assertIn(f"its digest is {right}", said)
        self.assertIn("deleted, not used", said)
        self.assertFalse((sdk / "build-tools/1.0.0").exists())
        self.listed.write_text("# nothing\n")
        code, said = self.run_it("--only", "android", "--accept-android-licenses")
        self.assertEqual(code, 1, said)
        self.assertIn("there is no digest of build-tools;1.0.0", said)
        self.listed.write_text(f"build-tools;1.0.0 macos 1 {right}\n")
        self.assertEqual(self.run_it("--only", "android", "--accept-android-licenses")[0], 0)
        # And one that was changed since is not called present.
        (sdk / "build-tools/1.0.0/lib/d8.jar").write_text("other\n")
        code, said = self.run_it("--check", "--only", "android")
        self.assertEqual(code, 2, said)
        self.assertIn("is not what Google released", said)

    def test_rustup_is_checked_before_it_runs(self):
        ran = self.home / "ran"
        (self.served / "rustup-init").write_text(f"#!/bin/bash\necho ran >> '{ran}'\n")
        self.pin(RUSTUP_URL="https://example.com/rustup-init", RUSTUP_SHA256="0" * 64)
        code, said = self.run_it("--only", "rust")
        self.assertEqual(code, 1, said)
        self.assertFalse(ran.exists(), "rustup-init ran")
        self.pin(RUSTUP_SHA256=hashlib.sha256((self.served / "rustup-init").read_bytes()).hexdigest())
        self.assertEqual(self.run_it("--only", "rust")[0], 1)  # The stand-in installs nothing, which is said too.
        self.assertTrue(ran.exists())

    def test_a_part_that_does_not_exist_is_not_ready(self):
        # A name that nobody has, and lists that name nothing: with a space every name was known and none was looked for.
        for only in ("cargo_tools", "rust,jdk21", "", "rust jdk", ",", ",,,", " ", "rust, jdk"):
            code, said = self.run_it("--check", "--only", only)
            self.assertEqual(code, 2, f"{only!r}: {said}")
            self.assertIn("cargo-tools, jdk", said)
            self.assertNotIn("ready", said)
        self.assertRegex(self.run_it("--check", "--only", ",jdk,")[1], r"(?m)^jdk +not-executed ")

    def test_looking_installs_nothing(self):
        code, said = self.run_it("--check", "--only", "rust,jdk,android,cli,gate")
        self.assertEqual(code, 2, said)
        self.assertEqual(len([line for line in said.splitlines() if " not-executed " in line]), 5, said)
        self.assertFalse((self.home / "Library").exists() or (self.home / ".cargo").exists())


if __name__ == "__main__":
    unittest.main(verbosity=1)
