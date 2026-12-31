use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::skills::{
    BUNDLED_SKILLS, BundledSkill, SkillTarget, full_guide, generate_agents_md, guide_parts, install_selected, install_skills,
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

/// The pages under `folder` that nobody who has only the installed skill would find: `skills.rs` does not install them, or the
/// `SKILL.md` over them does not name them. And how many pages there are.
fn pages_nobody_finds(folder: &Path, skill: &BundledSkill) -> (Vec<String>, usize) {
    let (mut lost, mut pages, mut folders) = (Vec::new(), 0, vec![folder.to_path_buf()]);
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|why| panic!("{}: {why}", dir.display())) {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            pages += 1;
            let name = path.strip_prefix(folder).expect("inside of it").to_string_lossy().replace('\\', "/");
            let body = fs::read_to_string(&path).expect("a page");
            if !skill.references.iter().any(|held| held.name == name && held.body == body) {
                lost.push(format!("{name}: `skills.rs` does not install it, or installs another page under its name"));
            }
            let of_a_kind = name.rsplit_once('/').map(|(kind, _)| format!("references/{kind}/*.md"));
            let is_named = skill.body.contains(&format!("references/{name}")) || of_a_kind.is_some_and(|all| skill.body.contains(&all));
            if !is_named {
                lost.push(format!("{name}: `SKILL.md` does not name it"));
            }
        }
    }
    (lost, pages)
}

/// The other way round of [`the_guide_core_lists_exactly_its_references`]: a page that is only put into its folder is in no list, so
/// nothing that compares lists misses it.
#[test]
fn every_page_in_a_folder_can_be_found_by_whoever_installs_the_skill() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
    let (mut lost, mut pages) = (Vec::new(), 0);
    for entry in fs::read_dir(&root).expect("the skills of this repository") {
        let dir = entry.expect("an entry").path();
        if !dir.is_dir() {
            continue;
        }
        let slug = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Some(skill) = BUNDLED_SKILLS.iter().find(|skill| skill.name == slug) else {
            lost.push(format!("{slug}: the whole skill is not in `BUNDLED_SKILLS`"));
            continue;
        };
        let folder = dir.join("references");
        if folder.is_dir() {
            let (of_it, count) = pages_nobody_finds(&folder, skill);
            lost.extend(of_it.into_iter().map(|line| format!("{slug}/{line}")));
            pages += count;
        }
    }
    assert!(lost.is_empty(), "nobody will find:\n{}", lost.join("\n"));
    // A folder that was moved would leave nothing to look at, and nothing to find wrong.
    assert!(pages >= 30, "only {pages} pages were looked at");
}

/// That the test above can fail: a page more in the folder, and one that says something else than what is installed.
#[test]
fn a_page_that_is_only_put_into_the_folder_is_noticed() {
    let guide = BUNDLED_SKILLS.iter().find(|skill| skill.name == "scion").expect("the guide");
    let folder = unique_temp_dir("pages");
    let known = &guide.references[0];
    fs::write(folder.join(known.name), known.body).expect("a page");
    assert_eq!(pages_nobody_finds(&folder, guide), (Vec::new(), 1));
    fs::write(folder.join("forgotten.md"), "Nobody reads this.").expect("a page");
    let (lost, pages) = pages_nobody_finds(&folder, guide);
    assert_eq!((lost.len(), pages), (2, 2), "neither installed nor named: {lost:?}");
    fs::remove_file(folder.join("forgotten.md")).expect("it is there");
    fs::write(folder.join(known.name), "Another text.").expect("a page");
    assert_eq!(pages_nobody_finds(&folder, guide).0.len(), 1);
    let _ = fs::remove_dir_all(&folder);
}
