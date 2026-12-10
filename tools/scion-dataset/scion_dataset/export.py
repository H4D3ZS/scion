"""Turn accepted trajectories into training records.

- `sft_clean.jsonl`: single turn, prompt -> verified final answer. When the first answer passed,
  the answer is kept as written, with the teacher's reasoning if it returned any. When it needed
  repairs, the answer becomes just the verified file: the repair turns' prose and reasoning talk
  about diagnostics that a single-turn prompt never showed.
- `agent_traces.jsonl`: the real diagnostic -> fix loop as a multi-turn `messages` array, for
  trajectories that needed at least one repair. Turns without code and turns that repeat the
  previous code are dropped.

Both formats replace the long system context (llms.txt + SKILL.md) with `COMPACT_HEADER`, so the
fine-tuned model learns the API instead of leaning on a huge prompt. Records are plain OpenAI-style
`messages` (+ optional `reasoning_content` on assistant turns); the trainer applies the model's
own chat template.
"""

from __future__ import annotations

import hashlib
import json
import re
from pathlib import Path

from .loop import COMPACT_HEADER, Trajectory


def normalize_code(code: str) -> str:
    """Code with comments and whitespace differences removed, for duplicate detection."""
    code = re.sub(r"//[^\n]*", "", code)
    return re.sub(r"\s+", " ", code).strip()


def dedupe_key(prompt: str, code: str) -> str:
    text = re.sub(r"\s+", " ", prompt).strip().lower() + "\0" + normalize_code(code)
    return hashlib.sha256(text.encode()).hexdigest()


def _assistant(content: str, reasoning: str | None) -> dict:
    message = {"role": "assistant", "content": content}
    if reasoning:
        message["reasoning_content"] = reasoning
    return message


def _meta(trajectory: Trajectory, model: str, kind: str) -> dict:
    return {
        "seed_id": trajectory.seed["id"],
        "category": trajectory.seed.get("category"),
        "teacher": model,
        "kind": kind,
        "repairs": trajectory.repairs,
        "failed_stages": [
            t.verification.failed_stage.name if t.verification and t.verification.failed_stage else "no_code"
            for t in trajectory.turns[:-1]
        ],
    }


def sft_record(trajectory: Trajectory, model: str) -> dict | None:
    if not trajectory.accepted:
        return None
    final = trajectory.turns[-1]
    if trajectory.repairs == 0:
        answer = _assistant(final.completion.content.strip(), final.completion.reasoning)
    else:
        answer = _assistant(f"```rust\n{final.code}```", None)
    return {
        "id": dedupe_key(trajectory.user, final.code or ""),
        "messages": [
            {"role": "system", "content": COMPACT_HEADER},
            {"role": "user", "content": trajectory.user},
            answer,
        ],
        "meta": _meta(trajectory, model, "sft_clean"),
    }


def agent_record(trajectory: Trajectory, model: str) -> dict | None:
    """Multi-turn repair loop, or `None` if it was accepted first time or collapses to one turn."""
    if not trajectory.accepted or trajectory.repairs == 0:
        return None
    kept = []
    previous = None
    for turn in trajectory.turns:
        is_final = turn is trajectory.turns[-1]
        if not is_final:
            if turn.code is None:
                continue
            normalized = normalize_code(turn.code)
            if normalized == previous:
                continue
            previous = normalized
        kept.append(turn)
    if len(kept) < 2:
        return None
    messages = [
        {"role": "system", "content": COMPACT_HEADER},
        {"role": "user", "content": trajectory.user},
    ]
    for turn in kept:
        messages.append(_assistant(turn.completion.content.strip(), turn.completion.reasoning))
        if turn.feedback and turn is not kept[-1]:
            messages.append({"role": "user", "content": turn.feedback})
    final = trajectory.turns[-1]
    return {
        "id": dedupe_key(trajectory.user, final.code or "") + "-agent",
        "messages": messages,
        "meta": {**_meta(trajectory, model, "agent_trace"), "turns_kept": len(kept), "turns_total": len(trajectory.turns)},
    }


class JsonlSink:
    """Append-only JSONL writer that skips records whose `id` is already in the file."""

    def __init__(self, path: Path) -> None:
        self.path = path
        path.parent.mkdir(parents=True, exist_ok=True)
        self.seen: set[str] = set()
        if path.exists():
            for line in path.read_text().splitlines():
                if line.strip():
                    self.seen.add(json.loads(line)["id"])
        self.written = 0
        self.duplicates = 0

    def add(self, record: dict | None) -> bool:
        if record is None:
            return False
        if record["id"] in self.seen:
            self.duplicates += 1
            return False
        self.seen.add(record["id"])
        with self.path.open("a") as f:
            f.write(json.dumps(record, ensure_ascii=False) + "\n")
        self.written += 1
        return True
