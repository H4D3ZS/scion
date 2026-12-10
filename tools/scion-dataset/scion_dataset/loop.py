"""Generate -> verify -> repair: one seed prompt becomes one trajectory.

The model sees `llms.txt` + `ai/SKILL.md` as system context and must answer with one Rust file
in a ```rust fence. Each answer is verified in the harness workspace; on failure the exact
diagnostics of the first failing stage go back to the model, up to `max_repairs` times.
"""

from __future__ import annotations

import re
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Protocol

from . import REPO_ROOT
from .llm import Completion
from .workspace import Verification

OUTPUT_CONTRACT = """\
Answer with exactly one Rust file in a single ```rust code block: the complete contents of
`src/screens/generated.rs`. It must `use scion::prelude::*;` and define
`pub fn build_app(rt: &mut Runtime)`. Do not write `fn main`, `android_entry!`, `unsafe` or other
files; the crate already depends on `scion`, `serde` (with `derive`) and `serde_json`. Before the
code block you may explain your plan in a few sentences."""

REPAIR_HEADER = "The code did not pass verification. Fix it and answer with the complete corrected file."

# What the fine-tuned model gets instead of the full skill: the contract, not the manual.
COMPACT_HEADER = """\
You write Scion apps: 100% Safe Rust driving native iOS/Android views. Use `scion::prelude::*`,
`pub fn build_app(rt: &mut Runtime)`, Copy `Signal<T>` state, theme tokens instead of colors,
taffy flex layout, and `cx.spawn` for async I/O. Output one complete Rust file in a ```rust block."""


class Chat(Protocol):
    def chat(self, messages: list[dict]) -> Completion: ...


class Verifier(Protocol):
    def verify(self, code: str) -> Verification: ...


@dataclass
class Turn:
    """One assistant answer and what verification said about it."""

    completion: Completion
    code: str | None
    verification: Verification | None
    feedback: str | None

    def to_json(self) -> dict:
        return {
            "content": self.completion.content,
            "reasoning": self.completion.reasoning,
            "output_tokens": self.completion.output_tokens,
            "tokens_estimated": self.completion.tokens_estimated,
            "code": self.code,
            "verification": self.verification.to_json() if self.verification else None,
            "feedback": self.feedback,
        }


@dataclass
class Trajectory:
    seed: dict
    system: str
    user: str
    turns: list[Turn] = field(default_factory=list)
    seconds: float = 0.0

    @property
    def accepted(self) -> bool:
        last = self.turns[-1] if self.turns else None
        return bool(last and last.verification and last.verification.passed)

    @property
    def repairs(self) -> int:
        return max(0, len(self.turns) - 1)

    def first_verification(self) -> Verification | None:
        return self.turns[0].verification if self.turns else None

    def final_verification(self) -> Verification | None:
        return self.turns[-1].verification if self.turns else None

    def messages(self) -> list[dict]:
        """The full conversation as it happened (system prompt included)."""
        out = [{"role": "system", "content": self.system}] if self.system else []
        out.append({"role": "user", "content": self.user})
        for turn in self.turns:
            message = {"role": "assistant", "content": turn.completion.content}
            if turn.completion.reasoning:
                message["reasoning_content"] = turn.completion.reasoning
            out.append(message)
            if turn.feedback:
                out.append({"role": "user", "content": turn.feedback})
        return out

    def to_json(self) -> dict:
        return {
            "seed": self.seed,
            "accepted": self.accepted,
            "repairs": self.repairs,
            "seconds": round(self.seconds, 2),
            "user": self.user,
            "turns": [t.to_json() for t in self.turns],
        }


def load_system_context(repo: Path = REPO_ROOT) -> str:
    """`llms.txt` (rules, import map, commands) + `ai/SKILL.md` (workflow, fixes, recipes)."""
    llms = (repo / "llms.txt").read_text()
    # The per-crate API dump and plugin list are long and not needed to write screens.
    llms = llms.split("\n## Public API by crate", 1)[0]
    skill = (repo / "ai/SKILL.md").read_text()
    return f"{llms.strip()}\n\n---\n\n{skill.strip()}\n"


def user_prompt(seed: dict) -> str:
    parts = [seed["prompt"].strip()]
    if seed.get("input_code"):
        parts.append("Current `src/screens/generated.rs`:\n```rust\n" + seed["input_code"].rstrip() + "\n```")
    parts.append(OUTPUT_CONTRACT)
    return "\n\n".join(parts)


FENCE = re.compile(r"```(?:rust|rs)?[^\n]*\n(.*?)```", re.S)


def extract_code(content: str) -> str | None:
    """The Rust file in the answer: the last fenced block that defines `build_app`."""
    blocks = FENCE.findall(content)
    for block in reversed(blocks):
        if "fn build_app" in block:
            return block.strip() + "\n"
    if not blocks and "fn build_app" in content:
        return content.strip() + "\n"
    return None


def run_trajectory(
    seed: dict,
    chat: Chat,
    verifier: Verifier,
    system: str,
    max_repairs: int = 3,
) -> Trajectory:
    started = time.monotonic()
    trajectory = Trajectory(seed=seed, system=system, user=user_prompt(seed))
    messages = [{"role": "system", "content": system}] if system else []
    messages.append({"role": "user", "content": trajectory.user})
    for attempt in range(max_repairs + 1):
        completion = chat.chat(messages)
        code = extract_code(completion.content)
        if code is None:
            verification = None
            feedback = "No ```rust code block defining `pub fn build_app` was found. " + REPAIR_HEADER
        else:
            verification = verifier.verify(code)
            failed = verification.failed_stage
            feedback = None if failed is None else f"{failed.feedback}\n\n{REPAIR_HEADER}"
        is_last = attempt == max_repairs
        turn = Turn(completion, code, verification, None if is_last else feedback)
        trajectory.turns.append(turn)
        if feedback is None or is_last:
            break
        messages.append({"role": "assistant", "content": completion.content})
        messages.append({"role": "user", "content": feedback})
    trajectory.seconds = time.monotonic() - started
    return trajectory
