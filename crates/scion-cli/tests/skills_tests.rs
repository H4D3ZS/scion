use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::skills::{
    BUNDLED_SKILLS, SkillTarget, generate_agents_md, install_selected, install_skills,
};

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

const ALL_SKILLS: [&str; 7] = [
    "scion",
    "scion-ui-craft",
    "scion-rust-ddd",
    "scion-ai-patterns",
    "scion-ship-audit",
    "migrate-from-react-native",
    "migrate-from-flutter",
];

#[test]
fn scion_skills_install_writes_all_six_skill_md_files_with_valid_frontmatter() {
    let tmp = unique_temp_dir("skills");

    let installed = install_skills(
        &tmp,
        &[SkillTarget::Claude, SkillTarget::Codex, SkillTarget::Agents],
    )
    .expect("install skills");

    // Seven skills across three targets => twenty-one written SKILL.md files.
    assert_eq!(BUNDLED_SKILLS.len(), 7);
    assert_eq!(installed.len(), 21);

    for root in [".claude", ".codex", ".agents"] {
        for name in ALL_SKILLS {
            let path = tmp.join(root).join("skills").join(name).join("SKILL.md");
            assert!(path.is_file(), "expected {} to exist", path.display());

            let body = fs::read_to_string(&path).expect("read SKILL.md");
            let fm = parse_frontmatter(&body);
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
            assert_eq!(name_val, name, "frontmatter name mismatch in {}", path.display());

            // SKILL.md entrypoints stay lean (< 140 lines); `scion` carries the 14 compiled
            // recipes and the error table, so it is the one long skill.
            assert!(
                name == "scion" || body.lines().count() < 140,
                "{} SKILL.md must be < 140 lines, got {}",
                name,
                body.lines().count()
            );
        }
    }

    // References are installed alongside the skills that ship them.
    for (skill, reference) in [
        ("scion", "themes/liquid-glass.md"),
        ("scion", "themes/warm-commerce.md"),
        ("scion-ui-craft", "motion-and-gestures.md"),
        ("scion-rust-ddd", "bloc-and-ports.md"),
        ("scion-ai-patterns", "mobile-memory-and-ota.md"),
    ] {
        let path = tmp
            .join(".claude/skills")
            .join(skill)
            .join("references")
            .join(reference);
        assert!(path.is_file(), "expected reference {} to exist", path.display());
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_skills_install_single_target_writes_six() {
    let tmp = unique_temp_dir("skills_claude");

    let targets = SkillTarget::parse("claude").expect("parse target");
    let installed = install_skills(&tmp, &targets).expect("install skills");
    assert_eq!(installed.len(), 7);
    assert!(
        tmp.join(".claude/skills/scion-ui-craft/SKILL.md")
            .is_file()
    );
    assert!(!tmp.join(".codex").exists());

    assert!(SkillTarget::parse("all").is_ok());
    assert!(SkillTarget::parse("bogus").is_err());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_skills_install_single_skill_filter() {
    let tmp = unique_temp_dir("skills_one");
    let one = [*scion_cli::skills::find_skill("scion-ship-audit").expect("skill exists")];
    let installed =
        install_selected(&tmp, &[SkillTarget::Agents], &one).expect("install one skill");
    assert_eq!(installed.len(), 1);
    assert!(
        tmp.join(".agents/skills/scion-ship-audit/SKILL.md")
            .is_file()
    );
    assert!(!tmp.join(".agents/skills/scion-ui-craft").exists());
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn generated_agents_md_is_under_100_lines_and_covers_invariants_and_triggers() {
    let agents = generate_agents_md();
    let line_count = agents.lines().count();
    assert!(
        line_count < 100,
        "AGENTS.md must be strictly under 100 lines, got {line_count}"
    );
    // Core invariants + commands.
    for needle in [
        "forbid(unsafe_code)",
        "minor units",
        "SCION009",
        "SCION012",
        "scion verify",
        "scion identity",
    ] {
        assert!(agents.contains(needle), "AGENTS.md missing `{needle}`");
    }
    // Progressive-disclosure triggers naming every skill.
    for skill in ALL_SKILLS {
        assert!(agents.contains(skill), "AGENTS.md missing trigger for `{skill}`");
    }
}
