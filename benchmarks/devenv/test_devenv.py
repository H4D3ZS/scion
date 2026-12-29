#!/usr/bin/env python3
"""Tests for the dev-environment benchmark: `python3 benchmarks/devenv/test_devenv.py`. No cargo."""

from __future__ import annotations

import contextlib
import io
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench  # noqa: E402
import harness  # noqa: E402
import parsers  # noqa: E402
import summarize  # noqa: E402


def artifact(name, fresh, **extra):
    return json.dumps(dict({"reason": "compiler-artifact", "target": {"name": name, "kind": ["lib"]}, "fresh": fresh, "filenames": ["/t/" + name],
                            "executable": None}, **extra))


class Parsers(unittest.TestCase):
    def test_cargo_messages_count_units_and_ignore_noise(self):
        text = "\n".join(["Compiling x", artifact("a", True), artifact("b", False), "{broken", artifact("c", False, executable="/t/c"),
                          '{"reason":"build-script-executed"}', '{"reason":"build-finished","success":true}'])
        got = parsers.parse_cargo_messages(text)
        self.assertEqual((got["fresh_units"], got["rebuilt_units"], got["success"]), (1, 2, True))
        self.assertEqual(got["rebuilt"], ["b (lib)", "c (lib)"])
        self.assertEqual(got["executables"], ["/t/c"])

    def test_a_build_that_never_finished_is_not_a_success(self):
        self.assertIsNone(parsers.parse_cargo_messages(artifact("a", True))["success"])

    def test_cargo_flavours(self):
        fork = "cargo 1.102.0 (6ac1245fa 2026-12-14) (huacnlee/cargo 0.103.0-3, https://x/)\nrelease: 1.102.0\n"
        got = parsers.parse_cargo_version(fork)
        self.assertEqual((got["flavour"], got["fork"], got["release"]), ("huacnlee-fork", "huacnlee/cargo 0.103.0-3", "1.102.0"))
        self.assertEqual(parsers.parse_cargo_version("cargo 1.98.1 (797e8a9bc 2026-08-05)\nrelease: 1.98.1\n")["flavour"], "upstream")
        with self.assertRaises(parsers.ParseError):
            parsers.parse_cargo_version("zsh: command not found")

    def test_process_tree_includes_orphans_and_separates_foreign_builds(self):
        rows = parsers.parse_ps(
            "  10   1  10  100 /bin/cargo\n  11  10  10  200 /x y/rustc\n  12   1  10   50 ld\n  20   1  20  999 /other/rustc\n  21 1 21 5 zsh\n")
        self.assertEqual(rows[1], (11, 10, 10, 200 * 1024, "rustc"))
        tree = parsers.process_tree(rows, 10)
        self.assertEqual(tree, {10, 11, 12})
        self.assertEqual(parsers.foreign_builds(rows, tree), ["rustc"])

    def test_dev_timing_line(self):
        line = "✓ Hot reloaded in 640ms (compile 590ms · transfer 12ms · apply 38ms · preserved 14 signals)"
        self.assertEqual(parsers.parse_dev_timing(line), {"total": 640.0, "compile": 590.0, "transfer": 12.0, "apply": 38.0})
        self.assertIsNone(parsers.parse_dev_timing("Reloading ..."))

    def test_hot_message(self):
        good = b"SCHT\x01\x01" + struct.pack("<QI", 7, 3) + b"abc"
        self.assertEqual(parsers.parse_hot_message(good), (1, 7, b"abc"))
        for bad in (b"", good[:-1], b"XXXX" + good[4:]):
            with self.assertRaises(parsers.ParseError):
                parsers.parse_hot_message(bad)


def macho():
    def section(name, seg, size, flags=0):
        return struct.pack("<16s16sQQIIIIIIII", name, seg, 0, size, 0, 0, 0, 0, flags, 0, 0, 0)

    def segment(name, filesize, sections):
        body = b"".join(sections)
        return struct.pack("<II16sQQQQIIII", 0x19, 72 + len(body), name, 0, filesize, 0, filesize, 0, 0, len(sections), 0) + body

    cmds = [segment(b"__TEXT", 400, [section(b"__text", b"__TEXT", 100)]), segment(b"__DATA", 0, [section(b"__bss", b"__DATA", 9999, 1)]),
            segment(b"__LINKEDIT", 40, [])]
    body = b"".join(cmds)
    return (struct.pack("<IIIIIIII", 0xFEEDFACF, 0, 0, 2, len(cmds), len(body), 0, 0) + body).ljust(1000, b"\0")


def elf():
    names = b"\0.text\0.bss\0.shstrtab\0"
    shoff = 64 + len(names)
    heads = b"".join(struct.pack("<IIQQQQIIQQ", n, t, 0, 0, o, s, 0, 0, 0, 0) for n, t, o, s in
                     [(0, 0, 0, 0), (1, 1, 64, 8), (7, 8, 0, 5000), (12, 3, 64, len(names))])
    head = b"\x7fELF\x02\x01\x01".ljust(16, b"\0") + struct.pack("<HHIQQQIHHHHHH", 3, 183, 1, 0, 0, shoff, 0, 64, 0, 0, 64, 4, 3)
    return (head + names + heads).ljust(600, b"\0")


class Sections(unittest.TestCase):
    def check(self, data, kind, expected):
        got, sections = parsers.binary_sections(data)
        self.assertEqual(got, kind)
        self.assertEqual(sum(sections.values()), len(data), "the sections must account for every byte")
        for name, size in expected.items():
            self.assertEqual(sections[name], size)
        return sections

    def test_macho_skips_zero_fill_and_counts_linkedit(self):
        self.assertNotIn("__DATA,__bss", self.check(macho(), "mach-o64", {"__TEXT,__text": 100, "__LINKEDIT": 40}))

    def test_elf_skips_bss(self):
        self.assertNotIn(".bss", self.check(elf(), "elf64", {".text": 8}))

    def test_wasm_names_custom_sections(self):
        module = b"\0asm\x01\0\0\0" + b"\x0a\x03abc" + b"\x00\x06\x04namex"
        self.check(module, "wasm", {"code": 3, "custom:name": 6, "(headers+padding)": 12})

    def test_damaged_input_is_an_error_not_a_crash(self):
        for data in (b"", b"hello", macho()[:60], elf()[:70], b"\0asm\x01\0\0\0\x0a\x7f"):
            with self.assertRaises(parsers.ParseError):
                parsers.binary_sections(data)


class Isolation(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name).resolve()

    def test_edits_are_restored_after_an_interruption_with_a_new_mtime(self):
        f = self.dir / "lib.rs"
        f.write_text('fn a() { "x" }\n')
        os.utime(str(f), (1, 1))
        with self.assertRaises(KeyboardInterrupt):
            with harness.EditGuard(self.dir) as guard:
                guard.append(f, "// one")
                guard.replace(f, '"x"', '"y"')
                self.assertEqual(f.read_text(), 'fn a() { "y" }\n', "each edit starts from the original")
                raise KeyboardInterrupt
        self.assertEqual(f.read_text(), 'fn a() { "x" }\n')
        self.assertGreater(f.stat().st_mtime, 1, "an old mtime would make cargo reuse the edited artifact")

    def test_files_outside_the_work_directory_are_never_edited(self):
        inside, outside = self.dir / "work", self.dir / "user.rs"
        inside.mkdir()
        outside.write_text("mine")
        with harness.EditGuard(inside) as guard, self.assertRaises(harness.HarnessError):
            guard.append(outside, "x")
        self.assertEqual(outside.read_text(), "mine")

    def test_wiping_keeps_the_users_registry(self):
        real = self.dir / "real"
        (real / "registry").mkdir(parents=True)
        (real / "registry" / "crate").write_text("source")
        old = os.environ.get("CARGO_HOME")
        os.environ["CARGO_HOME"] = str(real)
        try:
            ws = harness.Workspace(self.dir, "/usr/bin/true")
        finally:
            os.environ.pop("CARGO_HOME") if old is None else os.environ.update(CARGO_HOME=old)
        project = ws.root / "p"
        for d in (ws.cargo_home / "targets/shared-deps", ws.cargo_home / "targets/p-1", project / "target", ws.target_dir(project)):
            d.mkdir(parents=True)
            (d / "f").write_text("x" * 5000)
        usage = ws.usage(project)
        self.assertEqual(usage["total"], sum(v for k, v in usage.items() if k != "total"))
        self.assertGreater(usage["cargo_home_shared_deps"], 0)
        ws.wipe(project, keep_shared_deps=True)
        self.assertTrue((ws.cargo_home / "targets/shared-deps/f").exists())
        self.assertFalse((ws.cargo_home / "targets/p-1").exists())
        ws.wipe(project)
        self.assertEqual(ws.usage(project)["total"], 0)
        with self.assertRaises(harness.HarnessError):
            ws._delete(self.dir)
        with self.assertRaises(harness.HarnessError):
            ws._delete(ws.cargo_home / "registry")
        ws.close()
        self.assertFalse(ws.root.exists())
        self.assertEqual((real / "registry" / "crate").read_text(), "source")

    def test_the_build_environment_drops_what_would_change_the_build(self):
        os.environ["RUSTFLAGS"], os.environ["CARGO_PROFILE_DEV_DEBUG"] = "-Copt-level=3", "2"
        try:
            ws = harness.Workspace(self.dir, "/usr/bin/true")
            self.addCleanup(ws.close)
            env = ws.env()
        finally:
            del os.environ["RUSTFLAGS"], os.environ["CARGO_PROFILE_DEV_DEBUG"]
        self.assertNotIn("RUSTFLAGS", env)
        self.assertNotIn("CARGO_PROFILE_DEV_DEBUG", env)
        self.assertIn("RUSTFLAGS", ws.stripped)
        self.assertEqual(env["CARGO_HOME"], str(ws.cargo_home))

    def test_a_command_is_measured_with_its_whole_tree(self):
        rec, out = harness.run_measured(["/bin/sh", "-c", "sleep 1 & sleep 1; echo hi"], self.dir, dict(os.environ), self.dir / "log", self.dir, 0)
        self.assertEqual((rec["exit"], out), (0, "hi\n"))
        self.assertGreaterEqual(rec["wall_s"], 0.9)
        self.assertGreaterEqual(rec["peak_processes"], 3)
        self.assertGreater(rec["peak_tree_rss_bytes"], 0)

    def test_a_toolchain_cargo_keeps_its_own_rustc(self):
        stable = "stable-aarch64-apple-darwin"
        self.assertEqual(harness.toolchain_of("/u/.rustup/toolchains/%s/bin/cargo" % stable), stable)
        self.assertIsNone(harness.toolchain_of("/u/.cargo/bin/cargo"))

    def test_the_disk_floor_refuses_to_start(self):
        with self.assertRaises(harness.DiskFloor):
            harness.run_measured(["/usr/bin/true"], self.dir, dict(os.environ), self.dir / "log", self.dir, 1 << 60)

    def test_the_stub_device_receives_a_masked_module(self):
        stub = harness.StubDevice()
        self.addCleanup(stub.close)
        body = b"SCHT\x01\x01" + struct.pack("<QI", 1, 200) + b"token".ljust(200, b".")
        mask = b"\x01\x02\x03\x04"
        with socket.create_connection(("127.0.0.1", stub.port)) as s:
            s.sendall(b"GET / HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
            s.settimeout(5)
            time.sleep(0.2)
            self.assertIn(b"s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", s.recv(4096), "RFC 6455's own example key")
            s.sendall(b"\x82\xfe" + struct.pack(">H", len(body)) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(body)))
            self.assertEqual(stub.wait(b"token", 5, lambda: True)[1], 200)


def session(label=bench.MEASUREMENT, **extra):
    return dict({"type": "session", "schema": 1, "label": label, "source": {"head": "a" * 40, "dirty": False}, "environment": {
        "cargo": {"line": "cargo 1"}, "rustc": "rustc 1", "host": {"cpu": "c", "cpus": 8, "os": "o"}, "memory": {"total_bytes": 8 << 30},
        "jobs": "4", "load_average": [1, 1, 1], "free_disk_bytes": 1 << 35}}, **extra)


def run(seq, wall, **extra):
    return dict({"type": "run", "seq": seq, "scenario": "build", "project": "app", "target": "host", "step": "clean", "rep": seq, "status": "ok",
                 "contaminated": False, "wall_s": wall}, **extra)


class Summary(unittest.TestCase):
    def render(self, *records):
        return summarize.render(*summarize.load([json.dumps(r) for r in records]))

    def test_an_outlier_stays_in_the_table(self):
        md = self.render(session(), run(1, 1.0), run(2, 2.0), run(3, 90.0), {"type": "end", "completed": True})
        self.assertIn("| 3/3 | 2.00 | 1.00–90.00 | 4450% |", md)
        self.assertNotIn("ended early", md)

    def test_failures_lower_the_count_and_are_listed(self):
        md = self.render(session(), run(1, 1.0), run(2, 5.0, status="failed", exit=101))
        self.assertIn("| 1/2 |", md)
        self.assertIn("clean #2: failed — exit 101", md)
        self.assertIn("ended early", md)

    def test_removed_records_are_noticed(self):
        with self.assertRaisesRegex(summarize.SchemaError, "gaps"):
            self.render(session(), run(1, 1.0), run(3, 1.0))

    def test_schema_violations_are_rejected(self):
        broken = run(1, 1.0)
        del broken["contaminated"]
        for records in ([run(1, 1.0)], [session(schema=2)], [session(), broken], [session(), run(1, 1.0, status="great")], [session(), session()]):
            with self.assertRaises(summarize.SchemaError):
                self.render(*records)

    def test_one_contaminated_run_keeps_the_session_out(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "runs.jsonl"
            path.write_text("\n".join(json.dumps(r) for r in (session(), run(1, 1.0), run(2, 1.0, contaminated=True))))
            script = str(Path(summarize.__file__))
            refused = subprocess.run([sys.executable, script, str(path)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            self.assertEqual((refused.returncode, refused.stdout), (2, b""))
            shown = subprocess.run([sys.executable, script, "--include-contaminated", str(path)], stdout=subprocess.PIPE)
            self.assertIn(summarize.VALIDATION.encode(), shown.stdout)

    def test_the_lock_overhead_is_paired(self):
        rows = [run(1, 1.0, scenario="lock", step="noop-direct", rep=1), run(2, 1.1, scenario="lock", step="noop-locked", rep=1),
                run(3, 5.0, scenario="lock", step="noop-direct", rep=2), run(4, 5.3, scenario="lock", step="noop-locked", rep=2)]
        self.assertIn("2 pairs): median +200 ms, range +100 to +300 ms", self.render(session(), *rows))


class Cli(unittest.TestCase):
    def resolve(self, *argv):
        return bench.resolve(bench.parser().parse_args(["run", "--scion-bin", "/usr/bin/true"] + list(argv)))

    def test_quick_is_one_small_repetition_and_never_a_measurement(self):
        a = self.resolve("--quick", "--reps", "9")
        self.assertEqual((a.reps, a.scenarios, a.projects, a.targets, a.label), (1, ["build"], ["app"], ["host"], bench.VALIDATION))

    def test_a_busy_machine_is_never_a_measurement(self):
        self.assertEqual(self.resolve("--allow-contaminated").label, bench.VALIDATION)
        self.assertEqual(self.resolve().label, bench.MEASUREMENT)

    def test_a_failed_step_makes_the_run_fail(self):
        for status, code in (("ok", 0), ("skipped", 0), ("failed", 1)):
            with tempfile.TemporaryDirectory() as out, \
                    mock.patch.object(bench.Bench, "run", lambda b: b.record("build", "app", "host", "noop", 1, status)), \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                argv = ["run", "--quick", "--allow-contaminated", "--scion-bin", "/usr/bin/true", "--out", out]
                self.assertEqual(bench.main(argv), code, status)

    def test_labels_and_edited_files_match_the_repository(self):
        self.assertEqual(bench.VALIDATION, summarize.VALIDATION)
        self.assertEqual(bench.SCHEMA, summarize.SCHEMA)
        for edits in bench.EDITS.values():
            for path in edits.values():
                if path.startswith("framework/"):
                    self.assertTrue((bench.REPO / path[len("framework/"):]).is_file(), path)
        templates = bench.REPO / "crates/scion-cli/templates/workspace/home_screen.rs"
        self.assertIn(bench.HOT_TEXT, templates.read_text())
        self.assertIn(bench.WEB_TEXT, (bench.REPO / bench.WEB_FILE[len("framework/"):]).read_text())


if __name__ == "__main__":
    unittest.main()
