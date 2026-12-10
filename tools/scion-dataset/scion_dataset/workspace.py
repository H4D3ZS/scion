"""The verification workspace: a two-crate Cargo workspace reused across samples.

- `app/` holds the generated screen at `src/screens/generated.rs` behind a fixed `lib.rs` that
  denies warnings and forbids `unsafe`. The `screens/` path is what turns on the UI lints of
  `scion check` (SCION009-SCION011).
- `verifier/` runs the real `scion verify` audit (`scion_cli::verify::run_verify_with_builder`)
  against `app::build_app` and prints the JSON report.

Stages, in order, each run only if the previous one passed:

1. `cargo check` of `app` (warnings are errors),
2. `scion check --strict --json app`,
3. `cargo run -p scion-gen-verifier` (the device-matrix layout / a11y / frame-budget audit).
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
from dataclasses import dataclass, field
from pathlib import Path

from . import REPO_ROOT

GENERATED_REL = Path("app/src/screens/generated.rs")
MAX_FEEDBACK_CHARS = 6000

APP_LIB = """\
//! Harness crate for one generated Scion screen. Fixed: only `screens/generated.rs` changes.
#![deny(warnings)]
#![forbid(unsafe_code)]

pub mod screens;

pub use screens::generated::build_app;
"""

SCREENS_MOD = "pub mod generated;\n"

VERIFIER_MAIN = """\
//! Runs the `scion verify` device-matrix audit against the generated app.
fn main() {
    let report = scion_cli::verify::run_verify_with_builder("generated", scion_gen_app::build_app);
    println!("{}", serde_json::to_string(&report).expect("verify report serializes"));
    std::process::exit(if report.passed { 0 } else { 1 });
}
"""


def _workspace_manifest() -> str:
    return '[workspace]\nresolver = "2"\nmembers = ["app", "verifier"]\n\n[profile.dev]\ndebug = 0\n\n[profile.dev.package."*"]\nopt-level = 1\n'


def _app_manifest(repo: Path) -> str:
    return f"""[package]
name = "scion-gen-app"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
scion = {{ path = "{repo / 'crates/scion'}" }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
"""


def _verifier_manifest(repo: Path) -> str:
    return f"""[package]
name = "scion-gen-verifier"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
scion-gen-app = {{ path = "../app" }}
scion-cli = {{ path = "{repo / 'crates/scion-cli'}" }}
serde_json = "1"
"""


@dataclass
class StageResult:
    name: str
    passed: bool
    feedback: str = ""
    detail: dict = field(default_factory=dict)


@dataclass
class Verification:
    stages: list[StageResult]

    @property
    def passed(self) -> bool:
        return len(self.stages) == 3 and all(s.passed for s in self.stages)

    @property
    def failed_stage(self) -> StageResult | None:
        return next((s for s in self.stages if not s.passed), None)

    def stage_passed(self, name: str) -> bool:
        return any(s.name == name and s.passed for s in self.stages)

    def to_json(self) -> dict:
        return {
            "passed": self.passed,
            "stages": [{"name": s.name, "passed": s.passed, "detail": s.detail} for s in self.stages],
        }


class Workspace:
    """Writes generated code into the harness and runs the three verification stages."""

    def __init__(self, root: Path, repo: Path = REPO_ROOT, scion_bin: str | None = None) -> None:
        self.root = root
        self.repo = repo
        self.scion_bin = scion_bin or default_scion_bin(repo)
        self.env = os.environ.copy()
        # The scion CLI expects these (see AGENTS.md); this cargo always builds into ./target.
        self.env.pop("CARGO_TARGET_DIR", None)
        self.env["SCION_LOCAL_TARGET"] = "1"
        self.env.setdefault("CARGO_BUILD_JOBS", "4")
        self.env["CARGO_TERM_COLOR"] = "never"

    def init(self) -> None:
        files = {
            "Cargo.toml": _workspace_manifest(),
            "app/Cargo.toml": _app_manifest(self.repo),
            "app/src/lib.rs": APP_LIB,
            "app/src/screens/mod.rs": SCREENS_MOD,
            "verifier/Cargo.toml": _verifier_manifest(self.repo),
            "verifier/src/main.rs": VERIFIER_MAIN,
        }
        for rel, text in files.items():
            path = self.root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            if not path.exists() or path.read_text() != text:
                path.write_text(text)
        lock = self.root / "Cargo.lock"
        if not lock.exists() and (self.repo / "Cargo.lock").exists():
            # Same dependency versions as the Scion workspace: no resolution, no surprise updates.
            shutil.copy(self.repo / "Cargo.lock", lock)
        generated = self.root / GENERATED_REL
        if not generated.exists():
            generated.write_text("use scion::prelude::*;\n\npub fn build_app(_rt: &mut Runtime) {}\n")

    def write(self, code: str) -> None:
        (self.root / GENERATED_REL).write_text(code if code.endswith("\n") else code + "\n")

    def verify(self, code: str) -> Verification:
        self.init()
        self.write(code)
        stages: list[StageResult] = []
        for stage in (self._cargo_check, self._scion_check, self._scion_verify):
            result = stage()
            stages.append(result)
            if not result.passed:
                break
        return Verification(stages)

    # ---- stages ----------------------------------------------------------------------------

    def _run(self, args: list[str], timeout: int) -> subprocess.CompletedProcess:
        try:
            return subprocess.run(
                args, cwd=self.root, env=self.env, capture_output=True, text=True, timeout=timeout
            )
        except subprocess.TimeoutExpired as error:
            return subprocess.CompletedProcess(args, 124, error.stdout or "", f"timed out after {timeout}s")

    def _cargo_check(self) -> StageResult:
        out = self._run(["cargo", "check", "-p", "scion-gen-app", "--color", "never"], timeout=1800)
        if out.returncode == 0:
            return StageResult("cargo_check", True)
        errors = rustc_errors(out.stderr)
        return StageResult(
            "cargo_check",
            False,
            "`cargo check` failed (warnings are errors):\n```\n" + clip(errors) + "\n```",
            {"error_count": count_errors(out.stderr)},
        )

    def _scion_check(self) -> StageResult:
        out = self._run([self.scion_bin, "check", "--strict", "--json", "app"], timeout=1800)
        try:
            report = json.loads(out.stdout)
        except json.JSONDecodeError:
            return StageResult("scion_check", False, "`scion check --strict` crashed:\n" + clip(out.stderr), {"crashed": True})
        # Zero diagnostics of any severity: warnings are rejected too.
        diagnostics = [d for d in report.get("diagnostics", []) if not d["file"].startswith("verifier")]
        if report.get("passed") and not diagnostics:
            return StageResult("scion_check", True)
        lines = [f"{d['severity']} [{d['code']}] {d['file']}: {d['message']}" for d in diagnostics]
        return StageResult(
            "scion_check",
            False,
            "`scion check --strict` reported:\n```\n" + clip("\n".join(lines)) + "\n```",
            {"codes": sorted({d["code"] for d in diagnostics})},
        )

    def _scion_verify(self) -> StageResult:
        out = self._run(["cargo", "run", "-q", "-p", "scion-gen-verifier", "--color", "never"], timeout=1800)
        try:
            report = json.loads(out.stdout.strip().splitlines()[-1])
        except (json.JSONDecodeError, IndexError):
            message = rustc_errors(out.stderr) or out.stderr
            return StageResult("scion_verify", False, "`scion verify` crashed (a panic in `build_app`?):\n```\n" + clip(message) + "\n```", {"crashed": True})
        if report.get("passed") and report.get("total_violations", 0) == 0:
            return StageResult("scion_verify", True, detail={"scenarios": report.get("total_scenarios")})
        return StageResult(
            "scion_verify",
            False,
            "`scion verify` found layout / accessibility problems:\n" + summarize_verify(report),
            {"kinds": sorted({v["kind"] for v in report.get("violations", [])}), "violations": report.get("total_violations", 0)},
        )


def default_scion_bin(repo: Path) -> str:
    """`SCION_BIN`, else the debug build of this checkout, else `scion` on `PATH`."""
    if os.environ.get("SCION_BIN"):
        return os.environ["SCION_BIN"]
    local = repo / "target/debug/scion"
    return str(local) if local.exists() else "scion"


def rustc_errors(stderr: str) -> str:
    """The rustc diagnostics in `stderr` without cargo's progress lines."""
    noise = ("Compiling ", "Checking ", "Finished ", "Blocking ", "Running ", "warning: ignoring the configured target directory")
    kept = [line for line in stderr.splitlines() if not line.strip().startswith(noise)]
    return "\n".join(kept).strip()


def count_errors(stderr: str) -> int:
    return len(re.findall(r"^error(\[E\d+\])?:", stderr, flags=re.M)) - len(re.findall(r"^error: could not compile", stderr, flags=re.M))


def summarize_verify(report: dict) -> str:
    """One line per (kind, tag, node) problem with the number of scenarios it shows up in."""
    groups: dict[tuple, dict] = {}
    for v in report.get("violations", []):
        key = (v["kind"], v.get("tag"), v.get("node_id"))
        entry = groups.setdefault(key, {"count": 0, "example": v})
        entry["count"] += 1
    lines = []
    for (kind, tag, _), entry in sorted(groups.items(), key=lambda item: -item[1]["count"]):
        where = f" tag={tag}" if tag else ""
        example = entry["example"]
        lines.append(f"- {kind}{where} in {entry['count']} scenario(s), e.g. {example['scenario']}: {example['message']}")
    for name in ("parity", "interaction", "perf"):
        part = report.get(name) or {}
        if part and not part.get("passed", True):
            lines.append(f"- {name} audit failed: {json.dumps(part)[:400]}")
    return clip("\n".join(lines) or json.dumps(report)[:1000])


def clip(text: str, limit: int = MAX_FEEDBACK_CHARS) -> str:
    text = text.strip()
    return text if len(text) <= limit else text[:limit] + "\n… (truncated)"
