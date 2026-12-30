#!/usr/bin/env python3
"""The two scripts that compare Scion's lists with their publishers find a planted fault, and the three programs that take the
digest of an Android package take the same. Nothing is loaded. A second.
"""
import hashlib, importlib.util, pathlib, subprocess, tempfile, unittest, zlib

HERE = pathlib.Path(__file__).resolve().parent


def script(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Lists(unittest.TestCase):
    def test_a_line_that_no_publisher_stands_behind_is_a_fault(self):
        lists = script("android-gradle-list")
        data, other = b"library", b"another"
        served = {}
        lists.load = served.get
        lists.cached = lambda component, name: data
        row = ["com.a:b:1", "b-1.jar", hashlib.sha256(data).hexdigest()]
        self.assertIn("neither Google nor Maven Central has it", lists.fault(row))
        at = "https://repo.maven.apache.org/maven2/com/a/b/1/b-1.jar"
        served[f"{at}.sha1"] = hashlib.sha1(data).hexdigest().encode()
        self.assertIsNone(lists.fault(row))
        served[f"{at}.sha1"] = hashlib.sha1(other).hexdigest().encode()
        self.assertIn("publishes another file", lists.fault(row))
        self.assertIn("another SHA-256", lists.fault([*row[:2], "0" * 64]))
        # Not in Gradle's cache: what is served is compared.
        lists.cached = lambda component, name: None
        served[at] = other
        self.assertIn("another SHA-256", lists.fault(row))

    def test_the_versions_are_read_from_the_code(self):
        lists = script("android-gradle-list")
        self.assertRegex(lists.constant("GRADLE"), r"^\d+\.\d+")
        self.assertRegex(lists.constant("ANDROID_GRADLE_PLUGIN"), r"^\d+\.\d+")
        self.assertGreater(len(lists.rows()), 500)

    def test_the_shell_and_python_take_the_same_digest(self):
        packages = script("android-sdk-packages")
        with tempfile.TemporaryDirectory() as sdk:
            packages.SDK = pathlib.Path(sdk)
            top = packages.SDK / "build-tools/1.0"
            # Names that sort one way alone and another way with what follows them.
            for name in ("d8", "d8.bat", "lib/a.jar", "lib/a b.jar", "lib64/x", "package.xml", "lib/package.xml"):
                (top / name).parent.mkdir(parents=True, exist_ok=True)
                (top / name).write_text(name)
            files = packages.installed("build-tools;1.0")
            self.assertEqual(files["d8"][:2], (zlib.crc32(b"d8"), 2))
            self.assertNotIn("package.xml", files)
            mine = packages.digest({name: about[2] for name, about in files.items()})
            shell = subprocess.run(["bash", "-c", '. "$1"; android_sdk_digest "$2"', "sh", HERE / "android-sdk-held.sh", top], capture_output=True, text=True, check=True)
            self.assertEqual(shell.stdout.strip(), mine)
            (top / "link").symlink_to("/tmp")
            shell = subprocess.run(["bash", "-c", '. "$1"; android_sdk_digest "$2"', "sh", HERE / "android-sdk-held.sh", top], capture_output=True, text=True, check=True)
            self.assertEqual(shell.stdout.strip(), "it has a link")


if __name__ == "__main__":
    unittest.main(verbosity=1)
