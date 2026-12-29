//! `scion new --architecture <profile>`: which crates an app starts with.
//!
//! Each profile adds crates to the one before it. The names give the crates their layers
//! ([`crate::context_layers`]), and `scion check` holds them to those (SCION026, SCION027).

use std::fmt;

use super::member_manifest;
use crate::context_layers::Layer;

/// The Home screen of [`Architecture::Standard`].
pub(super) const STANDARD_HOME: &str = include_str!("../../templates/architecture/home_standard.rs");

/// How many layers an app starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Architecture {
    /// Screens, tokens and the shell: what `scion new` makes without a profile.
    #[default]
    Starter,
    /// And the rules, in a `domain` crate that knows of no screen.
    Standard,
    /// And `app-core`, the steps and the ports they need, and `infra-device`, the stores behind them. From
    /// here on what a screen shows is apart from how it looks, and the workspace sets itself limits.
    Enterprise,
    /// And a server: `backend`, the `api-contract` it shares with the app, and `infra-api`, its client.
    Fullstack,
}

/// A crate that a profile adds.
pub(super) struct Member {
    pub(super) package: &'static str,
    /// Written in its manifest, so that it still has one when it is renamed.
    layer: Layer,
    /// The lines below `[dependencies]`.
    dependencies: &'static str,
    /// Its files, by path from its directory.
    files: &'static [(&'static str, &'static str)],
}

/// What a profile adds to the manifests of the crates that every app has.
#[derive(Default)]
pub(super) struct Manifests {
    pub(super) members: String,
    pub(super) paths: String,
    /// `[dev-dependencies]` of the root package.
    pub(super) dev: String,
    pub(super) home: String,
    pub(super) shell: String,
    /// Tables of the workspace.
    pub(super) limits: &'static str,
}

/// What the larger profiles allow of a file and of modules (SCION029, SCION030).
const LIMITS: &str = "
[workspace.metadata.scion.limits]
# What `scion check` allows at most (SCION029, SCION030). They are yours to change.
file_lines = 500
module_cycles = 0
";

const DOMAIN: Member = Member {
    package: "domain",
    layer: Layer::Domain,
    dependencies: "",
    files: &[("src/lib.rs", include_str!("../../templates/architecture/domain.rs"))],
};

const APP_CORE: Member = Member {
    package: "app-core",
    layer: Layer::App,
    dependencies: "domain.workspace = true\n",
    files: &[
        ("src/lib.rs", include_str!("../../templates/architecture/app_core.rs")),
        ("src/ports.rs", include_str!("../../templates/architecture/app_ports.rs")),
        ("src/counters.rs", include_str!("../../templates/architecture/app_counters.rs")),
        ("tests/counters.rs", include_str!("../../templates/architecture/app_core_test.rs")),
    ],
};

/// [`APP_CORE`] with the port of the server.
const APP_CORE_FULLSTACK: Member = Member {
    files: &[
        (
            "src/lib.rs",
            concat!(include_str!("../../templates/architecture/app_core.rs"), "pub use ports::goals;\n"),
        ),
        (
            "src/ports.rs",
            concat!(
                include_str!("../../templates/architecture/app_ports.rs"),
                "\n/// The daily goal, which the server knows.\npub mod goals;\n"
            ),
        ),
        ("src/ports/goals.rs", include_str!("../../templates/architecture/goals.rs")),
        ("src/counters.rs", include_str!("../../templates/architecture/app_counters.rs")),
        ("tests/counters.rs", include_str!("../../templates/architecture/app_core_test.rs")),
    ],
    ..APP_CORE
};

const INFRA_DEVICE: Member = Member {
    package: "infra-device",
    layer: Layer::Infra,
    dependencies: "scion.workspace = true\napp-core.workspace = true\ndomain.workspace = true\n",
    files: &[
        ("src/lib.rs", include_str!("../../templates/architecture/infra_device.rs")),
        ("tests/device_store.rs", include_str!("../../templates/architecture/infra_device_test.rs")),
    ],
};

const INFRA_API: Member = Member {
    package: "infra-api",
    layer: Layer::Infra,
    dependencies: "scion.workspace = true\napi-contract.workspace = true\napp-core.workspace = true\ndomain.workspace = true\n",
    files: &[("src/lib.rs", include_str!("../../templates/architecture/infra_api.rs"))],
};

const API_CONTRACT: Member = Member {
    package: "api-contract",
    layer: Layer::Contract,
    dependencies: "serde.workspace = true\n\n[dev-dependencies]\nserde_json.workspace = true\n",
    files: &[
        ("src/lib.rs", include_str!("../../templates/architecture/api_contract.rs")),
        ("wire/goal.json", include_str!("../../templates/architecture/wire_goal.json")),
    ],
};

const BACKEND: Member = Member {
    package: "backend",
    layer: Layer::Backend,
    dependencies: "api-contract.workspace = true\ndomain.workspace = true\nserde_json.workspace = true\n",
    files: &[
        ("src/lib.rs", include_str!("../../templates/architecture/backend.rs")),
        ("src/main.rs", include_str!("../../templates/architecture/backend_main.rs")),
    ],
};

/// The store the shell opens.
const DEVICE_COUNTERS: &str = "\
fn device_counters() -> Counters {
    // After an edit, `scion dev` runs the app as a wasm guest, which has no disk.
    if cfg!(target_arch = \"wasm32\") {
        Counters::new(MemoryCounterStore::default())
    } else {
        Counters::new(DeviceCounterStore::open())
    }
}
";

impl Architecture {
    /// Every profile, smallest first.
    pub const ALL: [Self; 4] = [Self::Starter, Self::Standard, Self::Enterprise, Self::Fullstack];

    /// The name for `--architecture`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Starter => "starter",
            Self::Standard => "standard",
            Self::Enterprise => "enterprise",
            Self::Fullstack => "fullstack",
        }
    }

    /// The profile called `name`.
    ///
    /// # Errors
    /// When there is none, with the names there are.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL.into_iter().find(|profile| profile.name() == name).ok_or_else(|| {
            let known = Self::ALL.map(Self::name).join(", ");
            format!("unknown architecture '{name}' (expected one of: {known})")
        })
    }

    pub(super) const fn members(self) -> &'static [Member] {
        match self {
            Self::Starter => &[],
            Self::Standard => &[DOMAIN],
            Self::Enterprise => &[DOMAIN, APP_CORE, INFRA_DEVICE],
            Self::Fullstack => &[DOMAIN, APP_CORE_FULLSTACK, INFRA_DEVICE, API_CONTRACT, INFRA_API, BACKEND],
        }
    }

    pub(super) fn manifests(self) -> Manifests {
        let inherit = |names: &[&str]| names.iter().map(|name| format!("{name}.workspace = true\n")).collect::<String>();
        let packages = self.members().iter().map(|member| member.package);
        let mut added = Manifests {
            members: packages.clone().map(|name| format!(", \"crates/{name}\"")).collect(),
            // No crate depends on the server.
            paths: packages
                .filter(|name| *name != BACKEND.package)
                .map(|name| format!("{name} = {{ path = \"crates/{name}\" }}\n"))
                .collect(),
            ..Manifests::default()
        };
        match self {
            Self::Starter => {}
            Self::Standard => added.home = inherit(&["domain"]),
            Self::Enterprise => {
                added.limits = LIMITS;
                added.home = inherit(&["app-core", "domain"]);
                added.shell = inherit(&["app-core", "infra-device"]);
                added.dev = format!("\n[dev-dependencies]\n{}", inherit(&["app-core", "infra-device"]));
            }
            Self::Fullstack => {
                added.limits = LIMITS;
                added.paths += "serde = { version = \"1\", features = [\"derive\"] }\nserde_json = \"1\"\n";
                added.home = inherit(&["app-core", "domain"]);
                added.shell = inherit(&["app-core", "infra-api", "infra-device"]);
                added.dev = format!("\n[dev-dependencies]\n{}", inherit(&["app-core", "domain", "infra-device"]));
            }
        }
        added
    }

    /// Adds the crates of this profile to the files of the workspace, and writes Home, the shell, the
    /// test and the README for them.
    pub(super) fn apply(
        self,
        files: &mut Vec<(String, String)>,
        render: impl Fn(&str) -> String,
    ) -> Result<(), String> {
        if self == Self::Starter {
            return Ok(());
        }
        for member in self.members() {
            let library = member.package.replace('-', "_");
            let mut manifest = member_manifest(member.package, &library, member.dependencies);
            let layer = format!("[package.metadata.scion]\nlayer = \"{}\"\n\n[dependencies]\n", member.layer.name());
            swap(&mut manifest, "[dependencies]\n", &layer)?;
            files.push((in_crate(member.package, "Cargo.toml"), manifest));
            files.extend(member.files.iter().map(|(file, text)| (in_crate(member.package, file), render(text))));
        }

        let home = "crates/features/home/src/screens/home.rs";
        let (screen, layered) = match self {
            Self::Starter | Self::Standard => (STANDARD_HOME, None),
            Self::Enterprise => (
                include_str!("../../templates/architecture/home_enterprise.rs"),
                Some((
                    include_str!("../../templates/architecture/home_state.rs"),
                    include_str!("../../templates/architecture/app_test_layered.rs"),
                )),
            ),
            Self::Fullstack => (
                include_str!("../../templates/architecture/home_fullstack.rs"),
                Some((
                    include_str!("../../templates/architecture/home_state_fullstack.rs"),
                    include_str!("../../templates/architecture/app_test_fullstack.rs"),
                )),
            ),
        };
        *text_of(files, home)? = render(screen);
        if let Some((state, test)) = layered {
            const DENY: &str = "#![deny(unsafe_code)]\n";
            files.push(("crates/features/home/src/state.rs".to_string(), render(state)));
            swap(text_of(files, "crates/features/home/src/lib.rs")?, DENY, &format!("{DENY}\nmod state;\n"))?;
            *text_of(files, "tests/app.rs")? = render(test);
        }
        for (before, after) in self.shell_edits() {
            swap(text_of(files, "crates/app-shell/src/lib.rs")?, before, &after)?;
        }
        swap(text_of(files, "README.md")?, "- **Add to it:**", &format!("{}- **Add to it:**", self.guide()))
    }

    /// What the shell needs to hand the stores to the screens, as text of the template and its
    /// replacement.
    fn shell_edits(self) -> Vec<(&'static str, String)> {
        // What `build_with` takes after the runtime, and how `build_app` and a screen get it.
        let (imports, parameters, arguments, clones, screen) = match self {
            Self::Starter | Self::Standard => return Vec::new(),
            Self::Enterprise => (
                "use app_core::Counters;\nuse infra_device::{DeviceCounterStore, MemoryCounterStore};\nuse scion::prelude::*;\n",
                "counters: Counters",
                "device_counters()",
                "let counters = counters.clone();",
                "&counters",
            ),
            Self::Fullstack => (
                "use std::rc::Rc;\n\nuse app_core::Counters;\nuse app_core::goals::GoalSource;\nuse infra_api::ApiGoalSource;\n\
                 use infra_device::{DeviceCounterStore, MemoryCounterStore};\nuse scion::prelude::*;\n\n\
                 /// The server: `cargo run -p backend` on this computer. Put the `https://` address of yours here.\n\
                 const SERVER: &str = \"http://127.0.0.1:8787\";\n",
                "counters: Counters, goals: Rc<dyn GoalSource>",
                "device_counters(), Rc::new(ApiGoalSource::new(SERVER))",
                "let (counters, goals) = (counters.clone(), Rc::clone(&goals));",
                "&counters, &goals",
            ),
        };
        const TREE: &str = "/// Constructs the root UI tree: `RouterHost` + `TabDock` around the feature screens.\n";
        const PAGE: &str = "                    PageScaffold::new(theme).mount(";
        vec![
            ("use scion::prelude::*;\n", imports.to_string()),
            (
                concat!(
                    "/// Constructs the root UI tree: `RouterHost` + `TabDock` around the feature screens.\n",
                    "pub fn build_app(rt: &mut Runtime) {\n"
                ),
                format!(
                    "/// Starts the app. This is the one place that says where its data is.\n\
                     pub fn build_app(rt: &mut Runtime) {{\n    build_with(rt, {arguments});\n}}\n\n{DEVICE_COUNTERS}\n\
                     {TREE}pub fn build_with(rt: &mut Runtime, {parameters}) {{\n"
                ),
            ),
            (PAGE, format!("                    {clones}\n{PAGE}")),
            ("feature_home::home_screen(cx, theme);", format!("feature_home::home_screen(cx, theme, {screen});")),
        ]
    }

    /// The crates of this profile, for the README.
    fn guide(self) -> String {
        let mut guide = format!(
            "- **Layers (`{self}` architecture):** dependencies point one way, and `scion check` reads the\n  manifests to prove it (SCION026, SCION027).\n  \
             - `crates/domain`: the rules, as plain functions and values. No screen, disk or network.\n"
        );
        if matches!(self, Self::Enterprise | Self::Fullstack) {
            guide += "  - `crates/features/home`: `state.rs` is what the screen shows and what a tap does, `screens/home.rs`\n    \
                      how it looks.\n  \
                      - `crates/app-core`: the steps the app takes, and in `ports.rs` the traits for what they need.\n  \
                      - `crates/infra-device`: the stores behind those traits.\n  \
                      - `crates/app-shell` puts them together, so a screen or a test never knows which store it has.\n";
        }
        if self == Self::Fullstack {
            guide += "  - `crates/backend`: the server, with the same rules. `cargo run -p backend` starts it here.\n  \
                      - `crates/api-contract`: what goes over the network, for both sides. A server in another language\n    \
                      is tested against the examples in its `wire/`.\n  \
                      - `crates/infra-api`: the server as the app sees it.\n";
        }
        guide
    }
}

impl fmt::Display for Architecture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

fn in_crate(package: &str, file: &str) -> String {
    format!("crates/{package}/{file}")
}

fn text_of<'a>(files: &'a mut [(String, String)], file: &str) -> Result<&'a mut String, String> {
    files.iter_mut().find(|(name, _)| name == file).map(|(_, text)| text).ok_or_else(|| format!("the template has no {file}"))
}

/// Replaces `before`, which has to be in `text` once: otherwise the template has changed.
fn swap(text: &mut String, before: &str, after: &str) -> Result<(), String> {
    if text.matches(before).count() != 1 {
        return Err(format!("the template no longer has this once: {before}"));
    }
    *text = text.replacen(before, after, 1);
    Ok(())
}
