use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::skills::{
    BUNDLED_SKILLS, SkillTarget, full_guide, generate_agents_md, guide_parts, install_selected, install_skills,
    write_agents_md,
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

            // SKILL.md entrypoints stay lean. `scion` carries two whole recipes, so it is measured
            // in bytes; its other recipes and the error table are references.
            let (size, limit) = if name == "scion" { (body.len(), 12_500) } else { (body.lines().count(), 139) };
            assert!(size <= limit, "{name} SKILL.md must stay under {limit}, got {size}");
        }
    }

    // References are installed alongside the skills that ship them.
    for (skill, reference) in [
        ("scion", "form.md"),
        ("scion", "errors-and-fixes.md"),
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
    // Every name of a theme in it is one, and nobody is sent to a guide before the first task.
    for field in agents.split("`theme.").skip(1).filter_map(|rest| rest.split('`').next()) {
        assert_eq!(scion_cli::api::resolve(&format!("Theme::{field}")).len(), 1, "theme.{field}");
    }
    assert!(!agents.contains("ThemeStyle") && !agents.contains("read `scion` first"));
    assert!(agents.len() < 8_000, "it is read before every task: {} bytes", agents.len());
    // Progressive-disclosure triggers naming every skill.
    for skill in ALL_SKILLS {
        assert!(agents.contains(skill), "AGENTS.md missing trigger for `{skill}`");
    }
}

/// It replaced whatever a team had written there, without a word.
#[test]
fn an_agents_md_the_team_wrote_is_never_overwritten() {
    let tmp = unique_temp_dir("agents_md");
    let ours = tmp.join("AGENTS.md");
    assert_eq!(write_agents_md(&tmp).unwrap(), ours);
    assert_eq!(fs::read_to_string(&ours).unwrap(), generate_agents_md());
    // Its own text is not a conflict.
    assert_eq!(write_agents_md(&tmp).unwrap(), ours);
    assert!(!tmp.join("AGENTS.scion.md").exists());

    fs::write(&ours, "# Our rules\n").unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(["skills", "install", "--target", "claude", "--skill", "scion-ship-audit"])
        .arg(&tmp)
        .output()
        .unwrap();
    assert!(run.status.success());
    assert_eq!(fs::read_to_string(&ours).unwrap(), "# Our rules\n");
    assert_eq!(fs::read_to_string(tmp.join("AGENTS.scion.md")).unwrap(), generate_agents_md());
    assert!(String::from_utf8_lossy(&run.stderr).contains("AGENTS.md was not changed"));
    let _ = fs::remove_dir_all(&tmp);
}

/// The website, the dataset tooling and the recipe doctests read the guide from `ai/SKILL.md`.
#[test]
fn the_one_file_guide_is_the_core_and_its_references() {
    let committed = include_str!("../../../ai/SKILL.md");
    assert!(
        committed == full_guide(),
        "ai/SKILL.md is stale: run `scion docs --guide > ai/SKILL.md`"
    );
}

/// A reference nobody lists is never opened, and a listed one that is missing sends the agent nowhere.
#[test]
fn the_guide_core_lists_exactly_its_references() {
    let (core, references) = guide_parts();
    let listed: Vec<&str> = core
        .lines()
        .filter_map(|line| line.strip_prefix("| `references/")?.split_once('`').map(|(name, _)| name))
        .filter(|name| !name.starts_with("themes/"))
        .collect();
    assert_eq!(listed, references.iter().map(|r| r.name).collect::<Vec<_>>());
}
