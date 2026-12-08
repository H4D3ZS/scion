use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::skills::{SkillTarget, install_skills};

fn unique_temp_dir(prefix: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_cli_{prefix}_{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Minimal YAML frontmatter parse: returns the `(key, value)` pairs inside the
/// leading `---` / `---` fence, enough to assert `name:` and `description:`.
fn parse_frontmatter(src: &str) -> Vec<(String, String)> {
    let mut lines = src.lines();
    assert_eq!(lines.next(), Some("---"), "SKILL.md must open with `---`");
    let mut pairs = Vec::new();
    for line in lines {
        if line.trim() == "---" {
            return pairs;
        }
        if let Some((k, v)) = line.split_once(':') {
            pairs.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    panic!("unterminated YAML frontmatter (missing closing `---`)");
}

#[test]
fn scion_skills_install_writes_both_migration_skill_md_files_with_valid_frontmatter() {
    let tmp = unique_temp_dir("skills");

    let installed = install_skills(
        &tmp,
        &[SkillTarget::Claude, SkillTarget::Codex, SkillTarget::Agents],
    )
    .expect("install skills");

    // Two skills across three targets => six written files.
    assert_eq!(installed.len(), 6);

    for root in [".claude", ".codex", ".agents"] {
        for name in ["migrate-from-react-native", "migrate-from-flutter"] {
            let path = tmp.join(root).join("skills").join(name).join("SKILL.md");
            assert!(path.is_file(), "expected {} to exist", path.display());

            let body = fs::read_to_string(&path).expect("read SKILL.md");
            let fm = parse_frontmatter(&body);

            // Frontmatter carries both required keys.
            let name_val = fm
                .iter()
                .find(|(k, _)| k == "name")
                .map(|(_, v)| v.as_str())
                .expect("frontmatter `name:` key");
            assert!(
                fm.iter().any(|(k, _)| k == "description"),
                "frontmatter missing `description:` key in {}",
                path.display()
            );

            // The `name` value matches the skill slug / directory.
            assert_eq!(name_val, name, "frontmatter name mismatch in {}", path.display());
        }
    }

    // Spot-check the exact slugs the standard requires.
    let names: Vec<&str> = installed.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"migrate-from-react-native"));
    assert!(names.contains(&"migrate-from-flutter"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_skills_install_default_claude_only_target_parses() {
    let tmp = unique_temp_dir("skills_claude");

    let targets = SkillTarget::parse("claude").expect("parse target");
    let installed = install_skills(&tmp, &targets).expect("install skills");
    assert_eq!(installed.len(), 2);
    assert!(
        tmp.join(".claude/skills/migrate-from-react-native/SKILL.md")
            .is_file()
    );
    assert!(
        tmp.join(".claude/skills/migrate-from-flutter/SKILL.md")
            .is_file()
    );
    assert!(!tmp.join(".codex").exists());

    assert!(SkillTarget::parse("all").is_ok());
    assert!(SkillTarget::parse("bogus").is_err());

    let _ = fs::remove_dir_all(&tmp);
}
