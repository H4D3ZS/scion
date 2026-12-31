//! `scion skills` — list and install Project Scion's official AI-agent skills
//! (open `SKILL.md` standard, with on-demand `references/` guides) into a project's
//! agent toolchain directories (`.claude/`, `.codex/`, `.agents/`), plus the lean
//! root `AGENTS.md` generator used by `scion new --with-skills`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// An on-demand reference guide bundled alongside a skill.
#[derive(Clone, Copy, Debug)]
pub struct BundledReference {
    /// File name under the skill's `references/` directory (e.g. `motion-and-gestures.md`).
    pub name: &'static str,
    /// Full markdown body.
    pub body: &'static str,
}

/// A single bundled skill: slug, one-line description, `SKILL.md` body, and references.
#[derive(Clone, Copy, Debug)]
pub struct BundledSkill {
    /// Skill slug, used as the `skills/<name>/` directory name and `name:` key.
    pub name: &'static str,
    /// One-line description (progressive-disclosure trigger shown by `scion skills list`).
    pub description: &'static str,
    /// Full `SKILL.md` contents (YAML frontmatter + markdown body).
    pub body: &'static str,
    /// On-demand reference guides written under `references/`.
    pub references: &'static [BundledReference],
}

/// The seven official skills shipped inside the `scion` binary: the app-writing skill (`scion`,
/// whose recipes compile as doctests), four craft/architecture skills and the two migration
/// skills. The same files live under `skills/` in the repository for `npx skills add`.
pub const BUNDLED_SKILLS: &[BundledSkill] = &[
    BundledSkill {
        name: "scion",
        description: "Write and verify a Scion app or screen: rules, workflow, and one reference per topic (compiled recipes, error table, motion, six theme recipes). Read before generating any app code.",
        body: include_str!("../bundled/skills/scion/SKILL.md"),
        references: &[
            BundledReference {
                name: "state.md",
                body: include_str!("../bundled/skills/scion/references/state.md"),
            },
            BundledReference {
                name: "form.md",
                body: include_str!("../bundled/skills/scion/references/form.md"),
            },
            BundledReference {
                name: "region.md",
                body: include_str!("../bundled/skills/scion/references/region.md"),
            },
            BundledReference {
                name: "lists.md",
                body: include_str!("../bundled/skills/scion/references/lists.md"),
            },
            BundledReference {
                name: "saved-list.md",
                body: include_str!("../bundled/skills/scion/references/saved-list.md"),
            },
            BundledReference {
                name: "responsive.md",
                body: include_str!("../bundled/skills/scion/references/responsive.md"),
            },
            BundledReference {
                name: "text-fit.md",
                body: include_str!("../bundled/skills/scion/references/text-fit.md"),
            },
            BundledReference {
                name: "tabs.md",
                body: include_str!("../bundled/skills/scion/references/tabs.md"),
            },
            BundledReference {
                name: "navigation.md",
                body: include_str!("../bundled/skills/scion/references/navigation.md"),
            },
            BundledReference {
                name: "signing-in.md",
                body: include_str!("../bundled/skills/scion/references/signing-in.md"),
            },
            BundledReference {
                name: "starting-again.md",
                body: include_str!("../bundled/skills/scion/references/starting-again.md"),
            },
            BundledReference {
                name: "theme.md",
                body: include_str!("../bundled/skills/scion/references/theme.md"),
            },
            BundledReference {
                name: "glass-and-shaders.md",
                body: include_str!("../bundled/skills/scion/references/glass-and-shaders.md"),
            },
            BundledReference {
                name: "bloc-store.md",
                body: include_str!("../bundled/skills/scion/references/bloc-store.md"),
            },
            BundledReference {
                name: "fetch.md",
                body: include_str!("../bundled/skills/scion/references/fetch.md"),
            },
            BundledReference {
                name: "sse.md",
                body: include_str!("../bundled/skills/scion/references/sse.md"),
            },
            BundledReference {
                name: "websocket.md",
                body: include_str!("../bundled/skills/scion/references/websocket.md"),
            },
            BundledReference {
                name: "sheets-and-dialogs.md",
                body: include_str!("../bundled/skills/scion/references/sheets-and-dialogs.md"),
            },
            BundledReference {
                name: "native-capabilities.md",
                body: include_str!("../bundled/skills/scion/references/native-capabilities.md"),
            },
            BundledReference {
                name: "notifications.md",
                body: include_str!("../bundled/skills/scion/references/notifications.md"),
            },
            BundledReference {
                name: "purchases.md",
                body: include_str!("../bundled/skills/scion/references/purchases.md"),
            },
            BundledReference {
                name: "widgets.md",
                body: include_str!("../bundled/skills/scion/references/widgets.md"),
            },
            BundledReference {
                name: "platform-view.md",
                body: include_str!("../bundled/skills/scion/references/platform-view.md"),
            },
            BundledReference {
                name: "brownfield.md",
                body: include_str!("../bundled/skills/scion/references/brownfield.md"),
            },
            BundledReference {
                name: "motion.md",
                body: include_str!("../bundled/skills/scion/references/motion.md"),
            },
            BundledReference {
                name: "testing.md",
                body: include_str!("../bundled/skills/scion/references/testing.md"),
            },
            BundledReference {
                name: "markdown-and-composer.md",
                body: include_str!("../bundled/skills/scion/references/markdown-and-composer.md"),
            },
            BundledReference {
                name: "ios-deploy.md",
                body: include_str!("../bundled/skills/scion/references/ios-deploy.md"),
            },
            BundledReference {
                name: "checks-and-tools.md",
                body: include_str!("../bundled/skills/scion/references/checks-and-tools.md"),
            },
            BundledReference {
                name: "errors-and-fixes.md",
                body: include_str!("../bundled/skills/scion/references/errors-and-fixes.md"),
            },
            BundledReference {
                name: "themes/liquid-glass.md",
                body: include_str!("../bundled/skills/scion/references/themes/liquid-glass.md"),
            },
            BundledReference {
                name: "themes/material-crisp.md",
                body: include_str!("../bundled/skills/scion/references/themes/material-crisp.md"),
            },
            BundledReference {
                name: "themes/editorial-paper.md",
                body: include_str!("../bundled/skills/scion/references/themes/editorial-paper.md"),
            },
            BundledReference {
                name: "themes/dark-forge.md",
                body: include_str!("../bundled/skills/scion/references/themes/dark-forge.md"),
            },
            BundledReference {
                name: "themes/high-contrast-utility.md",
                body: include_str!("../bundled/skills/scion/references/themes/high-contrast-utility.md"),
            },
            BundledReference {
                name: "themes/warm-commerce.md",
                body: include_str!("../bundled/skills/scion/references/themes/warm-commerce.md"),
            },
        ],
    },
    BundledSkill {
        name: "scion-ui-craft",
        description: "Anti-slop native screens: token-only color, 4/8pt spacing, 4-state async, thumb-zone ergonomics, 120-200 FPS motion. Read before any UI screen/component.",
        body: include_str!("../bundled/skills/scion-ui-craft/SKILL.md"),
        references: &[BundledReference {
            name: "motion-and-gestures.md",
            body: include_str!("../bundled/skills/scion-ui-craft/references/motion-and-gestures.md"),
        }],
    },
    BundledSkill {
        name: "scion-rust-ddd",
        description: "Clean Architecture / DDD: pure domain crates, app-ports, infra ACLs, thin UI; i64 money, newtypes, closed enums, no unwrap. Read before designing crates/domain/BLoCs.",
        body: include_str!("../bundled/skills/scion-rust-ddd/SKILL.md"),
        references: &[BundledReference {
            name: "bloc-and-ports.md",
            body: include_str!("../bundled/skills/scion-rust-ddd/references/bloc-and-ports.md"),
        }],
    },
    BundledSkill {
        name: "scion-ai-patterns",
        description: "Zero-bridge local & hybrid AI: LlmEngine + AiEffect::stream_chat + HybridRouterEngine, thinking_budget, CancelToken, memory sizing, confirmation-gated tool calls. Read before any AI feature.",
        body: include_str!("../bundled/skills/scion-ai-patterns/SKILL.md"),
        references: &[BundledReference {
            name: "mobile-memory-and-ota.md",
            body: include_str!("../bundled/skills/scion-ai-patterns/references/mobile-memory-and-ota.md"),
        }],
    },
    BundledSkill {
        name: "scion-ship-audit",
        description: "Pre-release checklist: scion check/verify/identity, Redacted<T>+SecureStorage hygiene, OTA anti-downgrade, PrivacyInfo.xcprivacy, 16 KB Android alignment. Read before cutting a release.",
        body: include_str!("../bundled/skills/scion-ship-audit/SKILL.md"),
        references: &[],
    },
    BundledSkill {
        name: "migrate-from-react-native",
        description: "Port a React Native / Expo app to Scion behind scion verify + scion mcp parity gates.",
        body: include_str!("../bundled/skills/migrate-from-react-native/SKILL.md"),
        references: &[],
    },
    BundledSkill {
        name: "migrate-from-flutter",
        description: "Port a Flutter app to Scion behind scion verify + scion mcp parity gates.",
        body: include_str!("../bundled/skills/migrate-from-flutter/SKILL.md"),
        references: &[],
    },
];

/// Returns the skill with slug `name`, if bundled.
pub fn find_skill(name: &str) -> Option<&'static BundledSkill> {
    BUNDLED_SKILLS.iter().find(|s| s.name == name)
}

/// The slug of the skill whose references make up the guide.
const GUIDE_SKILL: &str = "scion";
/// The heading that starts the index of references in the guide's `SKILL.md`.
const REFERENCES_HEADING: &str = "## References";

/// The guide's core file and its references without the themes, in reading order.
#[must_use]
pub fn guide_parts() -> (&'static str, Vec<&'static BundledReference>) {
    let Some(skill) = find_skill(GUIDE_SKILL) else { return ("", Vec::new()) };
    (skill.body, skill.references.iter().filter(|r| !r.name.starts_with("themes/")).collect())
}

/// The whole guide as one file: the core up to its index, then every reference except the themes.
///
/// `ai/SKILL.md` is this text. The recipes compile from there, and the website serves it.
#[must_use]
pub fn full_guide() -> String {
    let (core, references) = guide_parts();
    let mut guide = core.split(REFERENCES_HEADING).next().unwrap_or(core).to_string();
    for reference in references {
        guide.push_str(reference.body);
        guide.push('\n');
    }
    guide.truncate(guide.trim_end().len());
    guide.push('\n');
    guide
}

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
    /// Skill slug (e.g. `scion-ui-craft`).
    pub name: String,
    /// Absolute path of the written `SKILL.md`.
    pub path: PathBuf,
}

/// Installs every bundled skill into each requested target under `project_root`.
/// See [`install_selected`].
pub fn install_skills(
    project_root: &Path,
    targets: &[SkillTarget],
) -> Result<Vec<InstalledSkill>, String> {
    install_selected(project_root, targets, BUNDLED_SKILLS)
}

/// Installs `skills` into each requested target under `project_root`, writing
/// `<target>/skills/<name>/SKILL.md` plus every `references/<file>`, creating directories as
/// needed and overwriting existing files so re-running picks up newer bundled copies.
///
/// Returns one [`InstalledSkill`] per `SKILL.md` written, in `(target, skill)` order.
pub fn install_selected(
    project_root: &Path,
    targets: &[SkillTarget],
    skills: &[BundledSkill],
) -> Result<Vec<InstalledSkill>, String> {
    let mut installed = Vec::with_capacity(targets.len() * skills.len());
    for target in targets {
        for skill in skills {
            let dir = project_root
                .join(target.root_dir())
                .join("skills")
                .join(skill.name);
            fs::create_dir_all(&dir)
                .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
            let path = dir.join("SKILL.md");
            fs::write(&path, skill.body)
                .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
            if !skill.references.is_empty() {
                let ref_dir = dir.join("references");
                fs::create_dir_all(&ref_dir)
                    .map_err(|e| format!("failed to create {}: {e}", ref_dir.display()))?;
                for reference in skill.references {
                    let ref_path = ref_dir.join(reference.name);
                    if let Some(parent) = ref_path.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                    }
                    fs::write(&ref_path, reference.body)
                        .map_err(|e| format!("failed to write {}: {e}", ref_path.display()))?;
                }
            }
            installed.push(InstalledSkill {
                target: target.root_dir().to_string(),
                name: skill.name.to_string(),
                path,
            });
        }
    }
    Ok(installed)
}

/// Generates the lean root `AGENTS.md` (strictly under 100 lines): how to begin, the rules that `scion check` enforces, the
/// shape of the code, and when a skill is worth opening. It is read before every task, so what is here is not said again:
/// `scion docs --task` leaves out what it finds in this file.
pub fn generate_agents_md() -> String {
    let mut s = String::from(
        r#"# AGENTS.md — Project Scion app

A 100% Safe Rust app that drives native views (UIKit, Android) at runtime. `taffy` lays them out. No Swift or
Kotlin for screens, no DSL, no proc-macros, no nested generic widget types.

## Start every task here
1. `scion docs --task "<the task>"`: the closest compiled recipe, exact signatures, platform limits, and what Scion
   does not have. This file and that answer are enough for most tasks. Open a skill only where the last section says so.
2. `scion api show <name> <name> ..` gives a line for each name you are not sure of, `scion api search <words>` finds one.
   Never search the framework's source: that takes minutes and finds less.
3. A new screen: `scion new feature <name>` (a crate, its screen, a test, a tab) or `scion new screen <name> --feature <feature>`.
   Something of the phone: `scion add <module>`. Something of a service: `scion plugin add <slug>`.
4. Something fails: `scion docs --error <log>` has the fix.

## Rules (`scion check` enforces those with a number)
- `use scion::prelude::*;` is the one import. Screens live in `crates/features/<name>/src/screens/`, the theme in
  `crates/design-tokens`, routes and tabs in `crates/app-shell`.
- No `unsafe` (SCION006): `#![forbid(unsafe_code)]`, or `deny` in the crate with `android_entry!`. No `.unwrap()` / `.expect()` outside
  tests (SCION017), no `#[allow]` without a `reason` (SCION019), no blocking call in `async` code (SCION020).
- Containers take a child closure: `cx.vstack(|cx| ..)`, `card(cx, theme, |cx| ..)`. Widgets are functions, `button(cx, .., theme)`;
  a `Name::new(..)` builder has the optional settings and ends in `.mount(cx, ..)`.
- `cx.reactive_text(move || ..)` for text that changes, `.reactive(move |patch| ..)` for any other property. Async work:
  `cx.spawn(async move { .. })`, or a `Query`, whose four states all have to be drawn (SCION011).
- A list is `VirtualList::builder(..)` or `virtual_list` (SCION011). `cx.lazy_list` draws no rows.
- Money is `i64` minor units with checked arithmetic, never `f32`/`f64` (SCION010): `money(cents, "$")` writes it.
- Colors, spacing, radii and type come from the `Theme`: `theme.ink`, `theme.ink_secondary`, `theme.accent`, `theme.surface`,
  `theme.danger`, `theme.m`, `theme.radius_card`, `TextStyle::title(theme)`. No hex literal in a screen (SCION009), no emoji as an icon.
- Every control is 44pt high (`theme.min_hit`) and has a label. No fixed width of a phone: let rows wrap or grow.
- A secret is `Redacted<T>` and kept with `scion::sdk::secure_store` (`scion add secure-store`), never in `storage::kv()` (SCION008).
- `domain-*` crates are pure Rust: no `scion_*`, IO or DTO imports (SCION012). Dependencies point inward: `domain-*` <- `app-*`
  <- `infra-*` <- `ui-*` and apps.
- Copy is real: no "Lorem ipsum", "TODO" or "Oops! Something went wrong".

"#,
    );
    s.push_str(&crate::task_context::standing());
    s.push_str(
        r#"
## Verify
```
scion verify --gate    # the tests, `scion check --strict`, and every route on phones and tablets, light, dark and large type: one answer
```
`scion identity` audits Scion's own reference app, not this one.

## Skills, in `.agents/skills/<name>/SKILL.md` and `.claude/skills/`: open one only for this
- `scion`: the whole guide, one reference for each topic, when the answer to your task was not enough.
- `scion-ui-craft`: a screen has to look better than its recipe, or needs transitions, springs and gestures.
- `scion-rust-ddd`: laying out crates, domain types, a `Store<B>` with ports.
- `scion-ai-patterns`: a language model in the app. `scion-ship-audit`: a release, TestFlight, Play.
- `migrate-from-react-native`, `migrate-from-flutter`: porting an app.

`scion skills install` brings them up to date.
"#,
    );
    s
}

/// Where [`write_agents_md`] puts its text in a project that has another `AGENTS.md`.
const AGENTS_BESIDE: &str = "AGENTS.scion.md";

/// Writes the generated [`generate_agents_md`] to `<project_root>/AGENTS.md` and returns its path.
///
/// An `AGENTS.md` that says anything else is left as it is, whoever wrote it: the text then goes to
/// `AGENTS.scion.md`, whose path is returned, and stderr says so.
pub fn write_agents_md(project_root: &Path) -> Result<PathBuf, String> {
    let fail = |path: &Path, e: io::Error| format!("failed to write {}: {e}", path.display());
    let text = generate_agents_md();
    let path = project_root.join("AGENTS.md");
    // `create_new` also refuses a symbolic link, which `write` would follow.
    match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => file.write_all(text.as_bytes()).map_err(|e| fail(&path, e))?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if fs::read(&path).is_ok_and(|on_disk| on_disk == text.as_bytes()) {
                return Ok(path);
            }
            let beside = project_root.join(AGENTS_BESIDE);
            fs::write(&beside, text).map_err(|e| fail(&beside, e))?;
            eprintln!(
                "{} was not changed: it has text that is not Scion's. The rules for a Scion app are in \
                 {AGENTS_BESIDE}; refer to that file from yours, or copy what you want.",
                path.display()
            );
            return Ok(beside);
        }
        Err(e) => return Err(fail(&path, e)),
    }
    Ok(path)
}
