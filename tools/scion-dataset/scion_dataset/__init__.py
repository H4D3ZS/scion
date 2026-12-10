"""Compiler-verified Scion trajectories: generate -> verify -> repair, then export for SFT.

Standard library only, so it runs anywhere Python 3.10+ and the Rust toolchain do.
"""

from pathlib import Path

PACKAGE_DIR = Path(__file__).resolve().parent
TOOL_DIR = PACKAGE_DIR.parent
REPO_ROOT = TOOL_DIR.parent.parent
