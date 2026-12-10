#!/usr/bin/env python3
"""Score a model on the held-out Scion eval seeds.

    SCION_GEN_BASE_URL=... SCION_GEN_MODEL=... python3 tools/scion-dataset/eval_scion.py --system skill

`--system` picks what the model is told: `skill` (llms.txt + ai/SKILL.md, a prompted base model),
`compact` (the short production header a fine-tuned `scion-dev` LoRA is trained with) or `none`.
Prints, for first answers (pass@1) and after up to `--max-repairs` repair turns, the share of
samples passing `cargo check`, `scion check --strict` and `scion verify`, plus average repair
turns and output tokens. Per-sample results go to `--out`.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from scion_dataset import TOOL_DIR  # noqa: E402
from scion_dataset.llm import ChatClient  # noqa: E402
from scion_dataset.loop import COMPACT_HEADER, Trajectory, load_system_context, run_trajectory  # noqa: E402
from scion_dataset.seeds import load_seeds  # noqa: E402
from scion_dataset.workspace import Workspace  # noqa: E402

STAGES = [("cargo_check", "cargo check"), ("scion_check", "scion check --strict"), ("scion_verify", "scion verify")]


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--seeds", type=Path, default=TOOL_DIR / "prompts/eval_seeds.jsonl")
    parser.add_argument("--system", choices=["skill", "compact", "none"], default="skill")
    parser.add_argument("--out", type=Path, default=None, help="per-sample JSONL (default out/eval-<model>-<system>.jsonl)")
    parser.add_argument("--workdir", type=Path, default=Path("/tmp/scion-dataset-ws"))
    parser.add_argument("--max-repairs", type=int, default=3)
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--temperature", type=float, default=0.0)
    parser.add_argument("--max-tokens", type=int, default=8192)
    return parser.parse_args(argv)


def system_prompt(kind: str) -> str:
    return {"skill": load_system_context(), "compact": COMPACT_HEADER, "none": ""}[kind]


def stage_pass(trajectory: Trajectory, stage: str, final: bool) -> bool:
    verification = trajectory.final_verification() if final else trajectory.first_verification()
    return bool(verification and verification.stage_passed(stage))


def summarize(trajectories: list[Trajectory]) -> dict:
    n = len(trajectories) or 1
    summary = {"samples": len(trajectories)}
    for stage, _ in STAGES:
        summary[f"{stage}_pass1"] = sum(stage_pass(t, stage, False) for t in trajectories) / n
        summary[f"{stage}_final"] = sum(stage_pass(t, stage, True) for t in trajectories) / n
    summary["avg_repair_turns"] = sum(t.repairs for t in trajectories) / n
    summary["avg_output_tokens"] = sum(sum(turn.completion.output_tokens for turn in t.turns) for t in trajectories) / n
    summary["tokens_estimated"] = any(turn.completion.tokens_estimated for t in trajectories for turn in t.turns)
    return summary


def format_table(summary: dict, label: str) -> str:
    lines = [
        f"{label}  ({summary['samples']} samples)",
        f"{'stage':24} {'pass@1':>8} {'after repair':>13}",
    ]
    for stage, name in STAGES:
        lines.append(f"{name:24} {summary[f'{stage}_pass1']:>7.0%} {summary[f'{stage}_final']:>13.0%}")
    lines.append(f"{'avg repair turns':24} {summary['avg_repair_turns']:>8.2f}")
    estimated = " (estimated: server sent no usage)" if summary["tokens_estimated"] else ""
    lines.append(f"{'avg output tokens':24} {summary['avg_output_tokens']:>8.0f}{estimated}")
    return "\n".join(lines)


def run(args: argparse.Namespace, client=None, verifier=None) -> dict:
    client = client or ChatClient.from_env(temperature=args.temperature, max_tokens=args.max_tokens)
    verifier = verifier or Workspace(args.workdir)
    model = getattr(client, "model", "unknown")
    seeds = load_seeds(args.seeds)
    if args.limit:
        seeds = seeds[: args.limit]
    out = args.out or TOOL_DIR / "out" / f"eval-{model.replace('/', '_')}-{args.system}.jsonl"
    out.parent.mkdir(parents=True, exist_ok=True)
    system = system_prompt(args.system)
    trajectories = []
    with out.open("w") as f:
        for seed in seeds:
            trajectory = run_trajectory(seed, client, verifier, system, args.max_repairs)
            trajectories.append(trajectory)
            f.write(json.dumps({"model": model, "system": args.system, **trajectory.to_json()}, ensure_ascii=False) + "\n")
            print(f"  {seed['id']}: {'pass' if trajectory.accepted else 'FAIL'} after {trajectory.repairs} repair(s)", flush=True)
    summary = summarize(trajectories)
    print()
    print(format_table(summary, f"{model} / system={args.system}"))
    print(f"\nper-sample results: {out}")
    return summary


if __name__ == "__main__":
    run(parse_args())
