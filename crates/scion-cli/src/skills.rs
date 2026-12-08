//! `scion skills install` — Install Project Scion's official AI-agent migration
//! skills (following the open `SKILL.md` standard) into a project's agent
//! toolchain directories (`.claude/`, `.codex/`, `.agents/`).

use std::fs;
use std::path::{Path, PathBuf};

/// Embedded `SKILL.md` body for the React Native / Expo migration skill.
pub const MIGRATE_FROM_REACT_NATIVE: &str =
    include_str!("../../../skills/migrate-from-react-native/SKILL.md");

/// Embedded `SKILL.md` body for the Flutter migration skill.
pub const MIGRATE_FROM_FLUTTER: &str = include_str!("../../../skills/migrate-from-flutter/SKILL.md");

/// A single bundled migration skill: its slug (directory name) and `SKILL.md` body.
#[derive(Clone, Copy, Debug)]
pub struct BundledSkill {
    /// Skill slug, used as the `skills/<name>/` directory name and `name:` key.
    pub name: &'static str,
    /// Full `SKILL.md` contents (YAML frontmatter + markdown body).
    pub body: &'static str,
}

/// The two official migration skills shipped inside the `scion` binary.
pub const MIGRATION_SKILLS: &[BundledSkill] = &[
    BundledSkill {
        name: "migrate-from-react-native",
        body: MIGRATE_FROM_REACT_NATIVE,
    },
    BundledSkill {
        name: "migrate-from-flutter",
        body: MIGRATE_FROM_FLUTTER,
    },
];

/// Target agent toolchain whose `skills/` directory receives the `SKILL.md` files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillTarget {
    /// `.claude/skills/<name>/SKILL.md`
    Claude,
    /// `.codex/skills/<name>/SKILL.md`
    Codex,
    /// `.agents/skills/<name>/SKILL.md`
    Agents,
}

impl SkillTarget {
    /// Top-level agent toolchain directory for this target (e.g. `.claude`).
    pub fn root_dir(self) -> &'static str {
        match self {
            SkillTarget::Claude => ".claude",
            SkillTarget::Codex => ".codex",
            SkillTarget::Agents => ".agents",
        }
    }

    /// Parses a `--target` value into the targets to install into.
    ///
    /// Accepts `claude`, `codex`, `agents`, or `all` (the default elsewhere).
    pub fn parse(raw: &str) -> Result<Vec<SkillTarget>, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" => Ok(vec![SkillTarget::Claude]),
            "codex" => Ok(vec![SkillTarget::Codex]),
            "agents" => Ok(vec![SkillTarget::Agents]),
            "all" => Ok(vec![
                SkillTarget::Claude,
                SkillTarget::Codex,
                SkillTarget::Agents,
            ]),
            other => Err(format!(
                "invalid skills target '{other}' (expected claude|codex|agents|all)"
            )),
        }
    }
}

/// One installed `SKILL.md` file produced by [`install_skills`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledSkill {
    /// Agent toolchain root directory it was written under (e.g. `.claude`).
    pub target: String,
    /// Skill slug (e.g. `migrate-from-react-native`).
    pub name: String,
    /// Absolute path of the written `SKILL.md`.
    pub path: PathBuf,
}

/// Installs both migration skills into each requested target under `project_root`,
/// writing `<target>/skills/<name>/SKILL.md` and creating directories as needed.
///
/// Overwrites existing `SKILL.md` files so re-running picks up newer bundled copies.
/// Returns one [`InstalledSkill`] per file written, in `(target, skill)` order.
pub fn install_skills(
    project_root: &Path,
    targets: &[SkillTarget],
) -> Result<Vec<InstalledSkill>, String> {
    let mut installed = Vec::with_capacity(targets.len() * MIGRATION_SKILLS.len());
    for target in targets {
        for skill in MIGRATION_SKILLS {
            let dir = project_root
                .join(target.root_dir())
                .join("skills")
                .join(skill.name);
            fs::create_dir_all(&dir)
                .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
            let path = dir.join("SKILL.md");
            fs::write(&path, skill.body)
                .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
            installed.push(InstalledSkill {
                target: target.root_dir().to_string(),
                name: skill.name.to_string(),
                path,
            });
        }
    }
    Ok(installed)
}
