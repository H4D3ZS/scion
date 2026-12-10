"""Tests for the trace generator and eval runner. No API credits are spent.

    python3 -m unittest discover -s tools/scion-dataset/tests            # fast: fakes only
    SCION_DATASET_E2E=1 python3 -m unittest discover -s tools/scion-dataset/tests
        # also drives a local stub OpenAI-compatible server through the real cargo check,
        # `scion check --strict` and `scion verify` harness (needs a built `scion` CLI)
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import os
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

TOOL = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(TOOL))

import eval_scion  # noqa: E402
import generate_traces  # noqa: E402
from scion_dataset.export import JsonlSink, agent_record, normalize_code, sft_record  # noqa: E402
from scion_dataset.llm import ChatClient, Completion, parse_completion  # noqa: E402
from scion_dataset.loop import COMPACT_HEADER, extract_code, run_trajectory, user_prompt  # noqa: E402
from scion_dataset.seeds import load_seeds, prompt_key  # noqa: E402
from scion_dataset.workspace import StageResult, Verification  # noqa: E402

# ---- fixtures: real Scion code -------------------------------------------------------------

GOOD = """use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let count = cx.use_state(0);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || format!("Count: {}", count.get()))
                .text_style(TextStyle::title(theme));
            button(cx, "Add", ButtonVariant::Primary, theme).on_tap(move || count.update(|n| *n += 1));
        });
    });
}
"""

# E0597: the closures borrow `count` instead of moving the Copy handle.
NO_MOVE = GOOD.replace("move |cx|", "|cx|").replace("reactive_text(move ||", "reactive_text(||").replace(
    "on_tap(move ||", "on_tap(||"
)

# Compiles, but SCION009: a raw hex color in a screens/ module.
HEX = GOOD.replace(".text_style(TextStyle::title(theme));", ".text_color(0x1E293BFF);")


def fenced(code: str, prose: str = "Here is the screen.") -> str:
    return f"{prose}\n\n```rust\n{code}```\n"


class FakeChat:
    def __init__(self, answers: list[str], reasoning: str | None = None) -> None:
        self.answers = list(answers)
        self.reasoning = reasoning
        self.calls: list[list[dict]] = []
        self.model = "fake-teacher"

    def chat(self, messages):
        self.calls.append([dict(m) for m in messages])
        content = self.answers.pop(0)
        return Completion(content, self.reasoning, 100, False)


class FakeVerifier:
    """Passes exactly the code in `good`; reports a compile error otherwise."""

    def __init__(self, good: set[str]) -> None:
        self.good = {normalize_code(c) for c in good}

    def verify(self, code):
        if normalize_code(code) in self.good:
            return Verification([StageResult(n, True) for n in ("cargo_check", "scion_check", "scion_verify")])
        return Verification([StageResult("cargo_check", False, "error[E0373]: closure may outlive the current function")])


SEED = {"id": "t-1", "category": "screen", "prompt": "Build a counter."}


# ---- fast tests ----------------------------------------------------------------------------


class SeedBankTests(unittest.TestCase):
    def test_sizes_categories_and_disjointness(self):
        train = load_seeds(TOOL / "prompts/train_seeds.jsonl")
        evals = load_seeds(TOOL / "prompts/eval_seeds.jsonl")
        self.assertEqual(len(train), 100)
        self.assertEqual(len(evals), 20)
        self.assertFalse({s["id"] for s in train} & {s["id"] for s in evals})
        self.assertFalse({prompt_key(s) for s in train} & {prompt_key(s) for s in evals})
        self.assertFalse({s.get("input_code") for s in train if s.get("input_code")} & {s.get("input_code") for s in evals if s.get("input_code")})
        for seeds in (train, evals):
            self.assertGreaterEqual(len({s["category"] for s in seeds}), 8)

    def test_no_seed_relies_on_mock_only_capabilities(self):
        # See ai/API_FREEZE_CHECKLIST.md: these traits have no device implementation yet.
        banned = ("securestorage", "keychain", "biometric", "face id", "camera", "location", "push notification")
        for name in ("train_seeds.jsonl", "eval_seeds.jsonl"):
            for seed in load_seeds(TOOL / "prompts" / name):
                text = (seed["prompt"] + seed.get("input_code", "")).lower()
                self.assertFalse([b for b in banned if b in text], seed["id"])


class ParsingTests(unittest.TestCase):
    def test_extract_code_takes_the_last_block_that_defines_build_app(self):
        content = "Plan.\n```toml\n[dependencies]\n```\n```rust\nfn helper() {}\n```\n" + fenced(GOOD)
        self.assertEqual(extract_code(content), GOOD)
        self.assertIsNone(extract_code("no code here"))

    def test_parse_completion_keeps_reasoning_and_usage(self):
        payload = {
            "choices": [{"message": {"content": "x", "reasoning_content": "think"}}],
            "usage": {"completion_tokens": 42},
        }
        c = parse_completion(payload)
        self.assertEqual((c.content, c.reasoning, c.output_tokens, c.tokens_estimated), ("x", "think", 42, False))
        self.assertTrue(parse_completion({"choices": [{"message": {"content": "abcd" * 10}}]}).tokens_estimated)

    def test_user_prompt_carries_input_code_and_contract(self):
        prompt = user_prompt({**SEED, "input_code": "fn old() {}"})
        self.assertIn("fn old() {}", prompt)
        self.assertIn("pub fn build_app(rt: &mut Runtime)", prompt)


class LoopAndExportTests(unittest.TestCase):
    def test_fail_once_then_fix_exports_both_formats(self):
        chat = FakeChat([fenced(NO_MOVE), fenced(GOOD, "Added `move` so the closures own the signal.")])
        t = run_trajectory(SEED, chat, FakeVerifier({GOOD}), "BIG SYSTEM PROMPT", max_repairs=3)
        self.assertTrue(t.accepted)
        self.assertEqual(t.repairs, 1)
        # The repair request carried the exact diagnostic.
        self.assertIn("E0373", chat.calls[1][-1]["content"])

        sft = sft_record(t, "teacher")
        self.assertEqual([m["role"] for m in sft["messages"]], ["system", "user", "assistant"])
        self.assertEqual(sft["messages"][0]["content"], COMPACT_HEADER)
        self.assertEqual(sft["messages"][2]["content"], f"```rust\n{GOOD}```")
        self.assertNotIn("reasoning_content", sft["messages"][2])

        agent = agent_record(t, "teacher")
        self.assertEqual([m["role"] for m in agent["messages"]], ["system", "user", "assistant", "user", "assistant"])
        self.assertNotIn("BIG SYSTEM PROMPT", json.dumps(agent))
        self.assertIn("E0373", agent["messages"][3]["content"])
        self.assertEqual(agent["meta"]["failed_stages"], ["cargo_check"])

    def test_first_try_keeps_the_teachers_reasoning(self):
        t = run_trajectory(SEED, FakeChat([fenced(GOOD)], reasoning="plan the counter"), FakeVerifier({GOOD}), "S")
        sft = sft_record(t, "teacher")
        self.assertEqual(sft["messages"][2]["reasoning_content"], "plan the counter")
        self.assertIsNone(agent_record(t, "teacher"))

    def test_repeated_and_codeless_turns_are_dropped(self):
        answers = [fenced(NO_MOVE), "I am not sure.", fenced(NO_MOVE, "Same again."), fenced(GOOD)]
        t = run_trajectory(SEED, FakeChat(answers), FakeVerifier({GOOD}), "S", max_repairs=3)
        self.assertTrue(t.accepted)
        agent = agent_record(t, "teacher")
        self.assertEqual(agent["meta"]["turns_total"], 4)
        self.assertEqual(agent["meta"]["turns_kept"], 2)
        self.assertEqual(sum(m["role"] == "assistant" for m in agent["messages"]), 2)

    def test_never_fixed_is_rejected_and_not_exported(self):
        t = run_trajectory(SEED, FakeChat([fenced(NO_MOVE)] * 4), FakeVerifier({GOOD}), "S", max_repairs=3)
        self.assertFalse(t.accepted)
        self.assertEqual(len(t.turns), 4)
        self.assertIsNone(sft_record(t, "teacher"))
        self.assertIsNone(agent_record(t, "teacher"))

    def test_sink_dedupes_by_prompt_and_code(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sft.jsonl"
            sink = JsonlSink(path)
            make = lambda code: run_trajectory(SEED, FakeChat([fenced(code)]), FakeVerifier({GOOD}), "S")
            self.assertTrue(sink.add(sft_record(make(GOOD), "m")))
            # Same code with different comments / whitespace is a duplicate.
            self.assertFalse(sink.add(sft_record(make(GOOD.replace("    rt.build", "    // root\n    rt.build")), "m")))
            self.assertEqual(JsonlSink(path).seen, sink.seen)
            self.assertEqual((sink.written, sink.duplicates), (1, 1))

    def test_eval_summary(self):
        ok = run_trajectory(SEED, FakeChat([fenced(GOOD)]), FakeVerifier({GOOD}), "S")
        fixed = run_trajectory(SEED, FakeChat([fenced(NO_MOVE), fenced(GOOD)]), FakeVerifier({GOOD}), "S")
        s = eval_scion.summarize([ok, fixed])
        self.assertEqual((s["cargo_check_pass1"], s["cargo_check_final"]), (0.5, 1.0))
        self.assertEqual(s["avg_repair_turns"], 0.5)
        self.assertEqual(s["avg_output_tokens"], 150)
        self.assertIn("pass@1", eval_scion.format_table(s, "m"))


# ---- end to end: stub server + real harness -------------------------------------------------


class StubTeacher(BaseHTTPRequestHandler):
    """OpenAI-compatible stub: the answer depends on the seed tag in the prompt and the turn."""

    script = {
        "[seed:fix]": [fenced(NO_MOVE), fenced(GOOD, "Moved the signal into the closures.")],
        "[seed:hex]": [fenced(HEX)] * 4,
        "[seed:clean]": [fenced(GOOD)],
    }

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        messages = body["messages"]
        prompt = next(m["content"] for m in messages if m["role"] == "user")
        tag = next(t for t in self.script if t in prompt)
        turn = sum(m["role"] == "assistant" for m in messages)
        answers = self.script[tag]
        message = {"role": "assistant", "content": answers[min(turn, len(answers) - 1)]}
        if tag == "[seed:clean]":
            message["reasoning_content"] = "A Copy signal and a button are enough."
        payload = json.dumps({"choices": [{"message": message}], "usage": {"completion_tokens": 321}}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *args):
        pass


@unittest.skipUnless(os.environ.get("SCION_DATASET_E2E"), "set SCION_DATASET_E2E=1 to run the real harness")
class EndToEndTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), StubTeacher)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.client = ChatClient(f"http://127.0.0.1:{cls.server.server_port}/v1", "stub-teacher", retries=0)
        cls.tmp = tempfile.TemporaryDirectory()
        cls.seeds = Path(cls.tmp.name) / "seeds.jsonl"
        cls.seeds.write_text(
            "\n".join(
                json.dumps({"id": i, "category": "screen", "prompt": f"Build a counter. {tag}"})
                for i, tag in [("e2e-fix", "[seed:fix]"), ("e2e-hex", "[seed:hex]"), ("e2e-clean", "[seed:clean]")]
            )
        )
        cls.workdir = Path(os.environ.get("SCION_DATASET_WORKDIR", "/tmp/scion-dataset-ws"))

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.tmp.cleanup()

    def test_generate_filters_on_the_real_checks_and_exports_jsonl(self):
        out = Path(self.tmp.name) / "out"
        args = generate_traces.parse_args(["--seeds", str(self.seeds), "--out", str(out), "--workdir", str(self.workdir)])
        with contextlib.redirect_stdout(io.StringIO()):
            stats = generate_traces.run(args, client=self.client)
        self.assertEqual((stats["accepted"], stats["rejected"]), (2, 1))

        raw = {p.stem: json.loads(p.read_text()) for p in (out / "raw").glob("*.json")}
        fix = raw["e2e-fix-0"]
        first = fix["turns"][0]["verification"]["stages"]
        self.assertEqual([(st["name"], st["passed"]) for st in first], [("cargo_check", False)])
        self.assertGreaterEqual(first[0]["detail"]["error_count"], 1)
        # rustc's real diagnostic for a non-`move` closure capturing a signal.
        self.assertIn("E0597", fix["turns"][0]["feedback"])
        hex_run = raw["e2e-hex-0"]
        self.assertFalse(hex_run["accepted"])
        self.assertEqual(len(hex_run["turns"]), 4)
        self.assertEqual(hex_run["turns"][-1]["verification"]["stages"][1]["detail"], {"codes": ["SCION009"]})
        self.assertEqual(raw["e2e-clean-0"]["turns"][0]["verification"]["stages"][2]["detail"], {"scenarios": 22})

        sft = [json.loads(l) for l in (out / "sft_clean.jsonl").read_text().splitlines()]
        agent = [json.loads(l) for l in (out / "agent_traces.jsonl").read_text().splitlines()]
        # fix and clean end with the same code for the same prompt text minus the tag: both kept.
        self.assertEqual(sorted(r["meta"]["seed_id"] for r in sft), ["e2e-clean", "e2e-fix"])
        self.assertEqual([r["meta"]["seed_id"] for r in agent], ["e2e-fix"])
        self.assertNotIn("SCION009", json.dumps(sft) + json.dumps(agent))
        clean = next(r for r in sft if r["meta"]["seed_id"] == "e2e-clean")
        self.assertEqual(clean["messages"][2]["reasoning_content"], "A Copy signal and a button are enough.")
        for record in sft + agent:
            self.assertEqual(record["messages"][0], {"role": "system", "content": COMPACT_HEADER})
            self.assertTrue(all(set(m) <= {"role", "content", "reasoning_content"} for m in record["messages"]))

        # Running again adds nothing: every record is a duplicate.
        with contextlib.redirect_stdout(io.StringIO()):
            again = generate_traces.run(args, client=self.client)
        self.assertEqual((again["sft"], again["agent"], again["duplicates"]), (0, 0, 3))

    def test_eval_table(self):
        out = Path(self.tmp.name) / "eval.jsonl"
        args = eval_scion.parse_args(["--seeds", str(self.seeds), "--out", str(out), "--workdir", str(self.workdir), "--system", "compact"])
        buffer = io.StringIO()
        with contextlib.redirect_stdout(buffer):
            summary = eval_scion.run(args, client=self.client)
        self.assertAlmostEqual(summary["cargo_check_pass1"], 2 / 3)
        self.assertAlmostEqual(summary["scion_check_pass1"], 1 / 3)
        self.assertAlmostEqual(summary["scion_verify_final"], 2 / 3)
        self.assertAlmostEqual(summary["avg_repair_turns"], (1 + 3 + 0) / 3)
        self.assertEqual(summary["avg_output_tokens"], 321 * (2 + 4 + 1) / 3)
        self.assertIn("scion check --strict", buffer.getvalue())
        print("\n" + buffer.getvalue().split("\n\n", 1)[-1])


if __name__ == "__main__":
    unittest.main()
