//! Compiles the import map that `llms.txt` and `ai/SKILL.md` give coding agents, so a renamed or
//! removed export fails the build instead of shipping a stale name.
#![cfg(all(feature = "full", feature = "net"))]

#[path = "../../../ai/imports.rs"]
mod imports;

#[test]
fn import_map_compiles() {}
