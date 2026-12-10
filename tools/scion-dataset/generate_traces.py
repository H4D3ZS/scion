#!/usr/bin/env python3
"""Generate compiler-verified Scion trajectories for LoRA training.

    SCION_GEN_BASE_URL=http://127.0.0.1:8080/v1 SCION_GEN_MODEL=teacher \\
      python3 tools/scion-dataset/generate_traces.py --samples 2

For every seed in `prompts/train_seeds.jsonl` (x `--samples`), the teacher writes a screen with
`llms.txt` + `ai/SKILL.md` as system context; the harness workspace runs `cargo check`,
`scion check --strict` and the `scion verify` audit; failures go back to the teacher for up to
`--max-repairs` turns. Only trajectories that end with all three clean are exported:

- `out/sft_clean.jsonl`     single-turn prompt -> verified answer
- `out/agent_traces.jsonl`  multi-turn diagnostic -> fix loops
- `out/raw/*.json`          every trajectory, accepted or not, for auditing
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from scion_dataset import TOOL_DIR  # noqa: E402
from scion_dataset.export import JsonlSink, agent_record, sft_record  # noqa: E402
from scion_dataset.llm import ChatClient  # noqa: E402
from scion_dataset.loop import load_system_context, run_trajectory  # noqa: E402
from scion_dataset.seeds import load_seeds  # noqa: E402
from scion_dataset.workspace import Workspace  # noqa: E402


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--seeds", type=Path, default=TOOL_DIR / "prompts/train_seeds.jsonl")
    parser.add_argument("--out", type=Path, default=TOOL_DIR / "out")
    parser.add_argument("--workdir", type=Path, default=Path("/tmp/scion-dataset-ws"), help="harness workspace (reused; keeps its build cache)")
    parser.add_argument("--samples", type=int, default=1, help="trajectories per seed")
    parser.add_argument("--max-repairs", type=int, default=3)
    parser.add_argument("--limit", type=int, default=0, help="only the first N seeds (0 = all)")
    parser.add_argument("--temperature", type=float, default=0.4)
    parser.add_argument("--max-tokens", type=int, default=8192)
    parser.add_argument("--resume", action="store_true", help="skip seed/sample pairs already in out/raw")
    return parser.parse_args(argv)


def run(args: argparse.Namespace, client=None, verifier=None) -> dict:
    client = client or ChatClient.from_env(temperature=args.temperature, max_tokens=args.max_tokens)
    verifier = verifier or Workspace(args.workdir)
    model = getattr(client, "model", "unknown")
    seeds = load_seeds(args.seeds)
    if args.limit:
        seeds = seeds[: args.limit]
    system = load_system_context()
    raw_dir = args.out / "raw"
    raw_dir.mkdir(parents=True, exist_ok=True)
    sft = JsonlSink(args.out / "sft_clean.jsonl")
    agent = JsonlSink(args.out / "agent_traces.jsonl")
    stats = {"trajectories": 0, "accepted": 0, "rejected": 0, "sft": 0, "agent": 0, "duplicates": 0}
    for seed in seeds:
        for sample in range(args.samples):
            raw_path = raw_dir / f"{seed['id']}-{sample}.json"
            if args.resume and raw_path.exists():
                continue
            trajectory = run_trajectory(seed, client, verifier, system, args.max_repairs)
            raw_path.write_text(json.dumps({"model": model, **trajectory.to_json()}, indent=1, ensure_ascii=False))
            stats["trajectories"] += 1
            if trajectory.accepted:
                stats["accepted"] += 1
                stats["sft"] += sft.add(sft_record(trajectory, model))
                stats["agent"] += agent.add(agent_record(trajectory, model))
            else:
                stats["rejected"] += 1
            final = trajectory.final_verification()
            status = "ACCEPT" if trajectory.accepted else "reject"
            where = "" if trajectory.accepted else f" ({final.failed_stage.name if final and final.failed_stage else 'no code'})"
            print(f"[{status}] {seed['id']}#{sample} repairs={trajectory.repairs}{where} {trajectory.seconds:.0f}s", flush=True)
    stats["duplicates"] = sft.duplicates + agent.duplicates
    print(json.dumps(stats))
    return stats


if __name__ == "__main__":
    run(parse_args())
