"""Seed prompt banks (`prompts/*.jsonl`): one JSON object per line.

`{"id": "train-001", "category": "screen", "prompt": "...", "input_code": "..."}` where
`input_code` (refactor and bug-fix tasks only) is the current `src/screens/generated.rs`.
"""

from __future__ import annotations

import json
import re
from pathlib import Path

CATEGORIES = {"screen", "flow", "network", "state", "layout", "theme", "motion", "refactor", "bugfix"}


def load_seeds(path: Path) -> list[dict]:
    seeds = []
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if not line.strip():
            continue
        seed = json.loads(line)
        missing = {"id", "category", "prompt"} - seed.keys()
        if missing:
            raise ValueError(f"{path}:{number}: missing {sorted(missing)}")
        if seed["category"] not in CATEGORIES:
            raise ValueError(f"{path}:{number}: unknown category {seed['category']!r}")
        seeds.append(seed)
    ids = [s["id"] for s in seeds]
    if len(ids) != len(set(ids)):
        raise ValueError(f"{path}: duplicate ids")
    return seeds


def prompt_key(seed: dict) -> str:
    return re.sub(r"[^a-z0-9]+", " ", seed["prompt"].lower()).strip()
