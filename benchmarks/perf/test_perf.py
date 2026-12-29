"""python3 -m unittest discover -s benchmarks/perf"""

import copy
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

import perf

PIXEL = {"ro.product.model": "Pixel 8", "ro.build.fingerprint": "google/shiba/shiba:16/BP1A/1:user/release-keys", "ro.hardware": "shiba"}
EMULATOR = {"ro.product.model": "Android SDK built for arm64", "ro.build.fingerprint": "Android/sdk_phone64/emu64a", "ro.hardware": "ranchu",
            "ro.boot.qemu": "1"}
COLUMNS = ["frame", "vsync_us", "budget_us", "interval_us", "state_us", "layout_us", "encode_us", "mount_us", "motion_us",
           "ops", "views", "heap_bytes", "hw_total_us", "hw_layout_us", "hw_draw_us", "hw_sync_us", "input_us", "cpu_permille"]


def frames(count=480, budget=16_667, late=(), **values):
    """A window of raw rows; `late` maps a frame to its interval."""
    late, rows, at = dict(late), [], 1_000_000
    for i in range(count):
        interval = late.get(i, budget)
        at += interval
        row = dict.fromkeys(COLUMNS, 0) | {"frame": i + 1, "vsync_us": at, "budget_us": budget, "interval_us": interval} | values
        rows.append([row[c] for c in COLUMNS])
    return rows


def report(facts, runs=5):
    raw = [{"columns": COLUMNS, "rows": frames(late={9: 16_667 * (2 + n % 3)})} for n in range(runs)]
    done = [{"run": n + 1, "workload": "list_scroll", "arm": "custom", "at": perf.now(), "metrics": perf.display_metrics(COLUMNS, r["rows"])}
            for n, r in enumerate(raw)]
    made = perf.document("frames", facts, None, "a" * 40, {}, done, [], ["list_scroll:custom"])
    return made | {"android_runner": {"android_dex_sha256": "f" * 64}}, raw


def saved(folder, made, raw):
    return perf.save(pathlib.Path(folder) / "x.json", made, raw)


class Evidence(unittest.TestCase):
    def test_only_a_system_that_looks_like_a_phone_is_one(self):
        self.assertEqual(perf.android_class(PIXEL), "device")
        self.assertEqual(perf.android_class(EMULATOR), "emulator")
        self.assertEqual(perf.android_class({}), "unknown")
        for trace in ({"ro.boot.qemu": "1"}, {"ro.hardware": "goldfish"}, {"ro.product.model": "sdk_gphone64_arm64"}):
            self.assertEqual(perf.android_class(PIXEL | trace), "emulator", trace)

    def test_the_facts_of_the_app_are_the_facts_of_the_collector(self):
        source = (perf.HERE / "app/src/evidence.rs").read_text()
        for fact in perf.ANDROID_FACTS:
            self.assertIn(f'"{fact}"', source)

    def test_an_ios_build_without_facts_is_not_a_phone(self):
        self.assertEqual(perf.derive_class({"os": "ios"}), "simulator")
        self.assertEqual(perf.derive_class({"os": "ios", "simulator_target": False}), "device")

    def test_every_metric_and_the_file_carry_the_class(self):
        made, raw = report({"os": "android", "properties": EMULATOR})
        with tempfile.TemporaryDirectory() as folder:
            path = saved(folder, made, raw)
            self.assertEqual(path.name, "emulator-x.json")
            self.assertEqual(perf.problems(json.loads(path.read_text()), folder), [])
        self.assertTrue(all(name.startswith("emulator.") for m in made["metrics"].values() for name in m))

    def test_relabelling_an_emulator_as_a_phone_is_caught(self):
        made, raw = report({"os": "android", "properties": EMULATOR})
        with tempfile.TemporaryDirectory() as folder:
            whole = json.loads(saved(folder, made, raw).read_text())
            label = copy.deepcopy(whole) | {"evidence": "device"}
            self.assertIn("its facts say 'emulator'", perf.problems(label, folder)[0])
            # A forger who renames every metric and swaps the facts still has the raw frames against them.
            facts = copy.deepcopy(whole) | {"evidence": "device", "facts": {"os": "android", "properties": PIXEL}}
            facts["metrics"] = perf.summarize("device", facts["runs"])
            facts["unmeasured"] = perf.unmeasured("device", "frames", facts["runs"])
            self.assertEqual(perf.problems(facts, folder), ["the raw frames come from another class of machine"])

    def test_a_number_that_does_not_follow_from_the_frames_is_caught(self):
        made, raw = report({"os": "android", "properties": PIXEL})
        with tempfile.TemporaryDirectory() as folder:
            whole = json.loads(saved(folder, made, raw).read_text())
            whole["runs"][0]["metrics"]["interval_ms.p95"] = 1.0
            whole["metrics"] = perf.summarize("device", whole["runs"])
            self.assertEqual(perf.problems(whole, folder), ["list_scroll:custom run 1: its metrics do not follow from its frames"])

    def test_a_host_has_no_frame_times(self):
        made, _ = report({"os": "macos"})
        self.assertTrue(any("a host has no display" in p for p in perf.problems(made)))

    def test_only_a_phone_meets_a_target(self):
        for facts in ({"os": "android", "properties": EMULATOR}, {"os": "macos"}, {"os": "ios"}):
            self.assertIn("NOT ASSESSED", perf.targets(report(facts)[0])[0])
        self.assertIn("meets 60 Hz", perf.targets(report({"os": "android", "properties": PIXEL})[0])[0])

    def test_a_run_without_a_date_is_not_evidence(self):
        made, _ = report({"os": "android", "properties": PIXEL})
        del made["runs"][2]["at"]
        made["metrics"] = perf.summarize("device", made["runs"])
        self.assertTrue(any("1 runs have no date" in p for p in perf.problems(made)))

    def test_what_was_not_measured_is_said(self):
        made, _ = report({"os": "android", "properties": PIXEL})
        said = made["unmeasured"]["list_scroll:custom"]
        self.assertEqual(said["device.hwui.frame_ms.p95"], "in 0 of 5 runs")
        self.assertNotIn("device.interval_ms.p95", said)
        # One run without a counter takes it out of the summary, and has to say so.
        made["runs"][0]["metrics"].pop("interval_ms.p99")
        self.assertIn("it does not say which numbers it lacks", perf.problems(made))
        # The CPU clock of a platform that has none is no reading, and not a process that used none.
        self.assertNotIn("cpu_pct_of_core", perf.display_metrics(COLUMNS, frames()))
        self.assertEqual(perf.startup({"startup_ms": 0.0}), {})

    def test_a_case_that_never_ran_is_caught(self):
        made, _ = report({"os": "android", "properties": PIXEL})
        made["cases"].append("sheet:custom")
        self.assertIn("sheet:custom was asked for, and nothing says what became of it", perf.problems(made))
        made["refused"] = ["sheet:custom run 5: the screen is off"]
        self.assertEqual(perf.problems(made), [])

    def test_an_android_report_names_its_runner(self):
        made, _ = report({"os": "android", "properties": EMULATOR})
        self.assertEqual(perf.problems(made), [])
        self.assertIn("it does not say which Android runner mounted the views", perf.problems(made | {"android_runner": None}))

    def test_a_binary_of_unknown_source_is_not_evidence(self):
        made, _ = report({"os": "android", "properties": PIXEL})
        self.assertIn("its binary does not say which commit it was built from", perf.problems(made | {"source": "unknown"}))

    def test_an_apk_with_another_runner_than_the_lock_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            apk = pathlib.Path(folder) / "old.apk"
            with zipfile.ZipFile(apk, "w") as archive:
                archive.writestr("classes.dex", b"an older runner")
            with self.assertRaisesRegex(perf.Refused, "build the APK again"):
                perf.apk_runner(apk)

    def test_few_runs_are_not_a_measurement(self):
        self.assertTrue(any("fewer than" in p for p in perf.problems(report({"os": "android", "properties": PIXEL}, runs=2)[0])))


class Arithmetic(unittest.TestCase):
    def test_a_frame_that_spans_four_vsyncs_missed_three(self):
        m = perf.display_metrics(COLUMNS, frames(480, late={5: 16_667 * 4, 6: 17_500}))
        self.assertEqual((m["late_frames"], m["missed_vsyncs"]), (1, 3))
        self.assertAlmostEqual(m["missed_pct"], 100 * 3 / 483, places=2)

    def test_the_budget_is_that_of_each_frame(self):
        # A panel that drops from 120 to 60 Hz misses nothing by doing so.
        rows = frames(240, 8_333) + frames(240, 16_667)
        m = perf.display_metrics(COLUMNS, rows)
        self.assertEqual((m["missed_vsyncs"], m["refresh_hz_min"], m["refresh_hz_max"]), (0, 60.0, 120.0))

    def test_a_frame_without_an_interval_is_not_a_fast_one(self):
        m = perf.display_metrics(COLUMNS, frames(400) + frames(100, late=dict.fromkeys(range(100), 0)))
        self.assertEqual((m["frames"], m["interval_ms.p50"]), (400, 16.667))

    def test_cpu_ticks_are_averaged_over_all_frames(self):
        rows = frames(600)
        for row in rows[::6]:
            row[-1] = 600
        self.assertAlmostEqual(perf.display_metrics(COLUMNS, rows)["cpu_pct_of_core"], 10.0)

    def test_a_percentile_needs_samples_beyond_it(self):
        self.assertNotIn("x.p99", perf.tail("x", range(99)))
        self.assertIn("x.p99", perf.tail("x", range(100)))
        self.assertEqual(perf.tail("x", []), {})

    def test_overlapping_ranges_are_no_difference(self):
        a, b = perf.spread([1, 2, 3, 4, 5]), perf.spread([5, 6, 7, 8, 9])
        self.assertEqual(perf.compare(a, b), "no difference shown")
        self.assertEqual(perf.compare(a, perf.spread([6, 7, 8, 9, 10])), "higher")
        self.assertEqual(perf.compare(a, perf.spread([0.1] * 5)), "lower")
        self.assertEqual(perf.compare(a, perf.spread([9])), "too few runs")


class Runs(unittest.TestCase):
    def log(self, **start):
        head = {"event": "start", "optimized": True, "native": True, "seconds": 8, "columns": COLUMNS} | start
        rows = frames(480)
        parts = [head, {"event": "rows", "rows": rows[:200]}, {"event": "rows", "rows": rows[200:]},
                 {"event": "ui_cpu_us", "rows": [900] * 479},
                 {"event": "done", "count": 480, "first": 1, "last": 480, "ui_count": 479, "ui_waited_ms": 12.5}]
        return parts

    def check(self, parts):
        perf.check_run(*perf.parse_log("\n".join("noise " + perf.PREFIX + json.dumps(p) for p in parts)))

    def test_a_whole_run_passes(self):
        self.check(self.log())

    def test_a_run_that_measured_something_else_is_refused(self):
        for what, start in (("debug", {"optimized": False}), ("drawn one", {"native": False})):
            with self.assertRaisesRegex(perf.Refused, what):
                self.check(self.log(**start))

    def test_a_window_with_a_hole_is_refused(self):
        whole = self.log()
        with self.assertRaisesRegex(perf.Refused, "200 of 480"):
            self.check([whole[0], whole[1], whole[3], whole[4]])
        whole[4]["last"] = 481
        with self.assertRaisesRegex(perf.Refused, "missing"):
            self.check(whole)
        with self.assertRaisesRegex(perf.Refused, "did not finish"):
            self.check(whole[:4])
        with self.assertRaisesRegex(perf.Refused, "frames cover"):
            self.check(self.log(seconds=30))

    def test_the_two_clocks_have_two_names(self):
        # 3 ms of CPU over 20 ms of wall time is a frame the user saw drop, so neither may stand in for the other.
        m = perf.display_metrics(COLUMNS, frames(480, budget=16_667, late={5: 20_000})) | perf.ui_metrics([3_000] * 480, 8.0, 8)
        self.assertEqual((m["ui_cpu_ms.p95"], m["worst_interval_ms"], m["ui_cpu_ms_per_s"]), (3.0, 20.0, 180.0))

    def test_a_slow_run_is_not_refused_for_being_slow(self):
        # A stall of 2 s at the end of 8 s: the run counts, and so do the vsyncs it missed.
        parts = self.log()
        rows = frames(361, late={360: 2_000_000})
        parts[1:3] = [{"event": "rows", "rows": rows}]
        parts[-1] |= {"count": 361, "last": 361}
        self.check(parts)
        self.assertEqual(perf.display_metrics(COLUMNS, rows)["missed_vsyncs"], 119)

    def test_a_case_that_came_up_short_fails_the_command(self):
        runs = [{"workload": "sheet", "arm": "custom"}] * 4
        self.assertEqual(perf.incomplete(runs, ["sheet:custom", "idle:custom"], 5), ["sheet:custom: 4 of 5 runs", "idle:custom: 0 of 5 runs"])
        self.assertEqual(perf.incomplete(runs, ["sheet:custom"], 4), [])
        self.assertEqual(perf.incomplete([], ["pair_sheet:native"], 5, {"pair_sheet:native"}), [])
        self.assertEqual((perf.finish([]), perf.finish(["x"])), (0, 1))

    def test_a_software_renderer_has_no_gpu_numbers(self):
        text = "Total frames rendered: 400\nJanky frames: 4 (1%)\n95th percentile: 12ms\n95th gpu percentile: 7ms\n"
        self.assertEqual(perf.gfxinfo(text)["hwui.gpu_ms.p95"], 7)
        self.assertNotIn("hwui.gpu_ms.p95", perf.gfxinfo(text, perf.software({"renderer": "ANGLE (SwiftShader Device)"})))


TOOLS = {
    "cargo": 'mkdir -p "$APP_OUT"; echo binary > "$APP_OUT/scion-perf"',
    "xcrun": """case "$*" in
        vtool*) echo " platform IOS" ;;
        *"process launch"*) n=$(($(cat "$HOME/launches" 2>/dev/null || echo 0) + 1)); echo $n > "$HOME/launches"
            [ $n = "${SILENT:-0}" ] || echo 'SCION_PERF {"event":"done"}' ;;
        *"$FAIL"*) [ -z "$FAIL" ] ;;
        esac""",
    "security": "echo '<plist/>'",
    "plutil": 'case "$*" in *application-identifier*) echo TEAM.dev.scion.perf ;; *) echo "<plist/>" > "$5" ;; esac',
    "codesign": '[ "$FAIL" != codesign ]',
    "sleep": "",
}


@unittest.skipUnless(sys.platform == "darwin", "run_ios.sh needs a Mac")
class IosRunner(unittest.TestCase):
    """run_ios.sh with a stand-in for every tool that would build, sign or reach a phone. It proves the
    script's own logic and nothing about a phone."""

    def launch(self, **env):
        with tempfile.TemporaryDirectory() as folder:
            home = pathlib.Path(folder)
            (home / "bin").mkdir()
            app = home / "repo/benchmarks/perf/app"
            app.mkdir(parents=True)
            for name in ("run_ios.sh", "perf.py"):
                shutil.copy(perf.HERE / name, app.parent)
            shutil.copytree(perf.ROOT / "templates/ios-shell.app", home / "repo/templates/ios-shell.app")
            for name, body in TOOLS.items():
                (home / "bin" / name).write_text(f"#!/bin/bash\n{body}\n")
                (home / "bin" / name).chmod(0o755)
            (home / "p").write_text("")
            done = subprocess.run(
                ["bash", str(app.parent / "run_ios.sh"), str(home / "logs"), "2", "0", "idle:custom", "sheet:custom"],
                env={"HOME": folder, "PATH": f"{home}/bin:{os.environ['PATH']}", "FAIL": "", "SCION_BENCH_PROFILE": str(home / "p"),
                     "APP_OUT": str(app / "target/aarch64-apple-ios/release"), "SCION_BENCH_IDENTITY": "x", "SCION_BENCH_DEVICE": "x"} | env,
                capture_output=True, text=True, timeout=60)
            logs = home / "logs"
            return done.returncode, sorted(p.name for p in logs.iterdir()) if logs.exists() else [], done.stderr

    def test_every_case_is_launched_in_every_round(self):
        code, logs, said = self.launch()
        self.assertEqual((code, logs), (0, ["idle-custom-1.log", "idle-custom-2.log", "sheet-custom-1.log", "sheet-custom-2.log"]), said)

    def test_a_failure_reaches_the_exit_status(self):
        for planted in ({"SILENT": "2"}, {"FAIL": "codesign"}, {"FAIL": "install"}):
            code, _, said = self.launch(**planted)
            self.assertNotEqual(code, 0, f"{planted}: {said}")


class Committed(unittest.TestCase):
    def test_every_report_in_the_repository_is_what_it_says(self):
        for path in sorted((perf.HERE / "results").glob("*.json")):
            with self.subTest(path.name):
                self.assertEqual(perf.problems(json.loads(path.read_text()), path.parent), [])


if __name__ == "__main__":
    unittest.main()
