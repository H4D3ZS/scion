#!/usr/bin/env python3
"""acceptance.py takes nothing for a pass that is none. Its commands are stand-ins: nothing is built. About a second."""
import contextlib, io, json, pathlib, shutil, subprocess, sys, tempfile, types, unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import acceptance


class Stand(acceptance.Machine):
    """A machine whose commands answer what a test wants."""

    def __init__(self, work, answers):
        self.rows, self.work, self.shipped, self.answers = [], work, None, answers
        self.env, self.commit, self.args = {}, "0" * 40, types.SimpleNamespace(gate=False, device=False)

    def run(self, name, command, **more):
        said = " ".join(map(str, command))
        code, text = next(answer for words, answer in self.answers.items() if words in said)
        return code, text, 0.1

    def states(self):
        return [row["state"] for row in self.rows]


PLAN = json.dumps({"dry_run": True, "preflight": {"policy": "preview", "store_blockers": []}}, indent=2)
REFUSED = "no Android signing keystore supplied: pass --keystore <path>"


class Acceptance(unittest.TestCase):
    def setUp(self):
        self.work = pathlib.Path(tempfile.mkdtemp(prefix="scion-acceptance-test-"))
        self.addCleanup(shutil.rmtree, self.work, ignore_errors=True)

    def signing(self, dry=(0, PLAN), store=(1, REFUSED), shipped=None):
        m = Stand(self.work, {"--dry-run": dry, "ship": store})
        m.shipped = shipped
        with contextlib.redirect_stdout(io.StringIO()):
            acceptance.signing(m)
        return m.states()[:3]

    def test_signing_passes_only_for_what_ship_really_says(self):
        debug = {"signing": {"state": "debug-signed", "missing": ["a release key"]}}
        self.assertEqual(self.signing(shipped=debug), ["passed"] * 3)
        self.assertEqual(self.signing(shipped=None)[0], "not-executed")
        # A compiler error, a refusal without a reason, and a store build that ends well are none of them a pass.
        broken = (101, "error[E0425]: cannot find value `x` in this scope")
        self.assertEqual(self.signing(dry=broken, store=broken, shipped={}), ["failed"] * 3)
        self.assertEqual(self.signing(dry=(0, "warning: something\nfine"), store=(0, REFUSED), shipped=debug)[1:], ["failed"] * 2)
        (self.work / "store").mkdir()
        (self.work / "store/app.aab").write_bytes(b"")
        self.assertEqual(self.signing(shipped=debug)[2], "failed", "it left a package")

    def test_only_what_passed_ends_with_zero(self):
        def verdict(*states):
            return acceptance.verdict([{"state": state} for state in states])
        self.assertEqual(verdict("passed", "not-executed"), 0)
        self.assertEqual(verdict("passed", "failed", "blocked"), 1)
        for state in ("blocked", "inconclusive", "unsupported"):
            self.assertEqual(verdict("passed", state), 2, state)

    def test_what_was_asked_for_is_looked_at_or_refused(self):
        """`--gate --only checkout` ran no gate, said nothing about it, and ended with 0."""
        class Refused(Exception):
            pass

        class Parser:
            def error(self, why):
                raise Refused(why)

        def asked(only=None, gate=False, device=False):
            args = types.SimpleNamespace(only=only, gate=gate, device=device)
            return acceptance.asked_for(args, Parser()), args.gate
        self.assertEqual(asked(), (list(acceptance.PARTS), False))
        self.assertEqual(asked("checkout"), (["checkout"], False))
        self.assertEqual(asked("checkout", gate=True), (["checkout", "gate"], True))
        self.assertEqual(asked("gate"), (["gate"], True))
        self.assertEqual(asked("reload", device=True), (["reload"], False))
        for wrong in ({"only": "checkout", "device": True}, {"only": ""}, {"only": "checkout,"}, {"only": "chekout"}):
            with self.assertRaises(Refused, msg=wrong):
                asked(**wrong)

    def test_the_installation_is_added_up_over_every_run(self):
        head = "part\tstate\tseconds\tdetail\n"
        first, second = self.work / "bootstrap-1.tsv", self.work / "bootstrap-2.tsv"
        first.write_text(head + "xcode\tmanual\t0\tinstall it\nrust\tinstalled\t120\t1.98\n")
        second.write_text(head + "xcode\tpresent\t0\t26\nrust\tpresent\t0\t1.98\nandroid\tinstalled\t300\tsdk\n")
        self.assertEqual(acceptance.installation([first, second]), (420, ["xcode"]))
        self.assertEqual(acceptance.installation([]), (0, []))

    def test_a_report_is_found_among_the_lines_of_progress(self):
        self.assertEqual(acceptance.report('[scion ship] building\n{\n  "a": {\n    "b": 1\n  }\n}\nwarning: late'), {"a": {"b": 1}})
        self.assertEqual(acceptance.report("no report"), {})

    def test_a_key_in_the_environment_is_not_passed_on(self):
        code = "import acceptance, argparse; m = acceptance.Machine(argparse.Namespace(out='%s', clean=False)); print(sorted(n for n in m.env if 'KEY' in n))" % (self.work / "out")
        done = subprocess.run([sys.executable, "-B", "-c", code], cwd=pathlib.Path(acceptance.__file__).parent, capture_output=True, text=True,
                              env={"PATH": "/usr/bin:/bin", "HOME": str(self.work), "SCION_ANDROID_KEYSTORE_PATH": "x", "SCION_IOS_KEY_PATH": "x", "APP_STORE_CONNECT_KEY_ID": "x", "OTHER_KEY": "x"})
        self.assertEqual(done.stdout.strip(), "['OTHER_KEY']", done.stderr[-400:])


if __name__ == "__main__":
    unittest.main(verbosity=1)
