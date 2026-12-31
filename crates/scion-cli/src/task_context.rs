//! `scion docs --task`: the part of the guide and of the public API that one task needs.
//!
//! Nothing here is a second source of facts. Recipes are the guide's own files, signatures come
//! from the API index (`crate::api`), platform support from its capability rows, permissions from
//! `crate::sdk_modules`, plugins from the plugin catalog, and failures from `crate::diagnose` and
//! `crate::knowledge`. The tables below only map words to names in those sources; the tests check
//! that every name they point to exists.
//!
//! Ranking is BM25 over the guide's references and over item names with the first paragraph of
//! their docs. It is deterministic and uses no model, network or file outside the arguments.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::api::{self, contains_word};
use crate::api_index::ApiItem;
use crate::diagnose::{SIGNATURES, diagnose, link_knowledge};
use crate::knowledge::KnowledgeBase;
use crate::sdk_modules::{self, SdkModule};
use crate::skills;

const USAGE: &str = "usage: scion docs --task <text|file|-> [--budget <tokens>] [--error <log|text>] [--have <name,..>] [--json]
       scion docs --section <name,..>          parts of the guide: form, lists, rules, test, themes/liquid-glass, ...
       scion docs --guide                      the whole guide";

/// Flags that make `scion docs` answer from here.
const FLAGS: &[&str] = &["--task", "--section", "--guide", "--error"];

/// Tokens a pack may use when the caller names no budget.
pub const DEFAULT_BUDGET: usize = 3000;
/// The smallest pack that can still hold an answer and say what it left out.
pub const MIN_BUDGET: usize = 500;
/// Bytes per token, times ten. Measured on this guide and Rust code with usage counters from real
/// sessions; the common "four bytes per token" would understate a pack by 40 percent.
const BYTES_PER_TOKEN_X10: usize = 24;
/// Bytes kept free for the list of what was left out.
const FOOTER: usize = 520;
/// Budget from which the test helpers of recipe 18 are included, in tokens.
/// The test helpers are an identical 900-byte block in every pack; they come when the budget is
/// above the default, or on request (`--section test`).
const TESTS_FROM: usize = 3001;

/// Names almost every accepted app used and the generated project does not show. An app's `AGENTS.md` has them, and an answer
/// repeats them only where there is none.
const BASICS: &[&str] = &[
    "UiContext::text_input",
    "UiContext::screen",
    "NodeBuilder::placeholder",
    "NodeBuilder::a11y_label",
    "NodeBuilder::test_id",
    "NodeBuilder::min_height",
    "Theme::min_hit",
    "Signal::with",
    "Signal::get_untracked",
    "UiContext::use_derived",
    "UiContext::use_effect",
    "NodePatch::set_hidden",
    "Runtime::get_node",
    "Runtime::enter_text",
    "Runtime::advance_clock",
    "Runtime::create_signal",
    "Runtime::enter",
];

/// What generated screens get wrong when they fail to compile (entry 0034): the code's shape.
const SHAPE_TITLE: &str = "## Shape (what fails to compile)";
const SHAPE: &str = "## Shape (what fails to compile)
- Create every signal before the tree: `let n = cx.use_state(0i32);` then `cx.vstack(move |cx| ..)`. A closure (`on_tap`, `reactive`, `use_derived`) captures signals, never `cx`.
- `signal.get()` is the value, not a reference: `score.get() > best.get()`, never `*score.get()`. Only `update(|n| *n += 1)` has a `&mut`.
- Tap is `.on_tap(move || ..)`; `on_click`, `on_press`, `child`, `label(..)` do not exist. `button(cx, label, ButtonVariant::Primary, theme)` takes four.
";

/// The example plan whose shape is nearest the task, so the pointer names a screen worth starting from.
fn nearest_example(task: &str) -> &'static str {
    const NEAR: &[(&str, &[&str])] = &[
        ("validated_form", &["form", "sign up", "signup", "sign-up", "log in", "login", "register", "password", "e-mail", "email", "valid", "check"]),
        ("search_filter", &["search", "filter", "query"]),
        ("responsive_cards", &["grid", "card", "tablet", "responsive", "column"]),
        ("score", &["score", "points", "best"]),
    ];
    let task = task.to_lowercase();
    NEAR.iter().find(|(_, words)| words.iter().any(|w| task.contains(w))).map_or("counter", |(name, _)| name)
}

/// [`SHAPE`] with the pointer to the nearest plan.
fn shape_for(task: &str) -> String {
    format!("{SHAPE}- A whole screen from a plan: `scion compose --example {}`, `--schema`.\n", nearest_example(task))
}

/// What every task needs, for the file that somebody has read before the first one: the app's `AGENTS.md`.
pub(crate) fn standing() -> String {
    let lines = BASICS.iter().filter_map(|name| names().by_short.get(name)).map(|item| signature(item));
    format!("{SHAPE}\n## Nearly always needed\n```text\n{}\n```\n", lines.collect::<Vec<_>>().join("\n"))
}

/// Whether the project at `root`, or the workspace around it, has an `AGENTS.md` with [`standing`] in it.
fn told(root: Option<&Path>) -> bool {
    let has = |dir: &Path| ["AGENTS.md", "AGENTS.scion.md"].iter().any(|name| std::fs::read_to_string(dir.join(name)).is_ok_and(|text| text.contains(SHAPE_TITLE)));
    root.is_some_and(|root| root.ancestors().take(5).any(has))
}

/// Parts of the guide's core file: name, heading.
const CORE_PARTS: &[(&str, &str)] = &[
    ("start", "## Start here"),
    ("rules", "## Rules"),
    ("workflow", "## Workflow"),
    ("skeleton", "### 1. App skeleton"),
    ("test", "### 18. Test a screen without a device"),
];

/// References that are only ranked when the task uses one of these words. The empty ones are never
/// ranked: `--error` and `--section` reach them.
const GATED: &[(&str, &[&str])] = &[
    (
        "motion",
        &[
            "animate", "animation", "motion", "fade", "slide", "drag", "swipe", "spring", "transition",
            "entrance", "exit", "parallax", "bounce",
        ],
    ),
    ("brownfield", &["brownfield", "existing", "embed", "swift", "kotlin"]),
    ("ios-deploy", &["deploy", "sign", "provisioning", "testflight", "install"]),
    ("text-fit", &["cut", "clip", "clipped", "overlap", "truncated", "ellipsis", "squeezed", "wrap"]),
    ("native-capabilities", &[]),
    // The words of `MADE` bring these.
    ("signing-in", &[]),
    ("starting-again", &["restart", "relaunch", "killed", "restore", "resume"]),
    ("notifications", &[]),
    ("purchases", &[]),
    ("widgets", &[]),
    ("errors-and-fixes", &[]),
    ("checks-and-tools", &[]),
    ("testing", &[]),
];

/// Everyday words for what the guide calls something else. The rows of `docs/MIGRATION.md` add the
/// React Native and Flutter names.
const SYNONYMS: &[(&str, &str)] = &[
    ("input", "text_input placeholder form"),
    ("field", "text_input form_field"),
    ("search", "text_input derived"),
    ("filter", "derived text_input"),
    ("form", "form_field validation"),
    ("email", "form validation"),
    ("invalid", "validation"),
    ("error", "fail"),
    ("saved", "storage kv"),
    ("persist", "storage kv"),
    ("restart", "storage kv"),
    ("storage", "kv"),
    ("column", "grid responsive"),
    ("phone", "responsive"),
    ("tablet", "responsive"),
    ("wide", "responsive"),
    ("tab", "tab_dock"),
    ("detail", "back"),
    ("page", "router route stack"),
    ("navigation", "router route"),
    ("popup", "dialog alert"),
    ("asking", "dialog confirm"),
    ("confirm", "dialog"),
    ("panel", "sheet"),
    ("dangerous", "destructive"),
    ("message", "toast"),
    ("undo", "toast"),
    ("list", "virtual row"),
    ("row", "virtual list"),
    ("scroll", "virtual"),
    ("server", "fetch query http"),
    ("json", "fetch query"),
    ("loading", "query"),
    ("load", "query fetch"),
    ("retry", "query"),
    ("request", "fetch"),
    ("event", "bloc dispatch"),
    ("machine", "bloc store reduce"),
    ("animate", "motion entering exiting"),
    ("fade", "entering exiting motion"),
    ("slide", "layout_transition motion"),
    ("dark", "theme preset"),
    ("switch", "toggle_switch"),
    ("expand", "accordion"),
    ("collapse", "accordion"),
    ("picture", "image"),
    ("photo", "image"),
    ("circle", "corner_radius"),
    ("round", "corner_radius"),
    ("refresh", "pull_to_refresh"),
    ("live", "sse ws"),
    ("chat", "ws"),
    ("map", "platform_view"),
];

/// Phrases whose single words say little: phrase, the guide's words for it.
const PHRASES: &[(&str, &str)] = &[
    ("opened again", "storage kv"),
    ("next launch", "storage kv"),
    ("still there", "storage kv"),
    ("reopen", "storage kv"),
    ("side by side", "split_pane master_detail"),
    ("next to", "split_pane master_detail"),
];

/// Words that name a device capability, per `scion::sdk` module. The module's own name counts too.
const CAPABILITY_WORDS: &[(&str, &[&str])] = &[
    ("permissions", &["permission", "permissions"]),
    ("notifications", &["notification", "notifications", "reminder", "remind", "icon badge"]),
    ("push", &["push notification", "push notifications", "remote notification", "device token"]),
    ("background-push", &["silent push", "background push"]),
    ("transfers", &["background download", "background upload", "download in the background"]),
    ("app-group", &["home screen widget", "app group", "share extension"]),
    ("camera", &["take a photo", "take a picture", "qr", "barcode", "torch", "flashlight", "selfie"]),
    ("photos", &["photo library", "photo picker", "gallery", "avatar", "profile picture", "choose a photo", "pick a photo"]),
    ("media-library", &["gallery", "save to photos", "to the photo library", "to the gallery"]),
    ("audio", &["sound", "microphone", "music", "voice memo", "record audio"]),
    ("video", &["movie", "video clip", "videos"]),
    ("secure-store", &["encrypted", "keychain", "keystore", "access code", "api key", "secret", "secrets", "auth token", "access token", "session token", "token safe", "keep the token", "keeps the token"]),
    ("sqlite", &["sql", "database"]),
    ("haptics", &["haptic", "vibrate", "vibration", "vibrates"]),
    ("clipboard", &["pasteboard", "copies", "paste", "copy"]),
    ("device", &["device model", "os version", "battery"]),
    ("filesystem", &["save a file", "read a file", "write a file"]),
    ("network", &["offline", "online", "connectivity", "wi-fi", "wifi"]),
    ("biometrics", &["biometric", "face id", "touch id", "fingerprint", "faceid"]),
    ("location", &["gps", "latitude", "geolocation", "current position", "where the user is"]),
    ("share", &["share sheet", "shares"]),
    ("browser", &["web page", "website", "open a link", "url"]),
    ("system-ui", &["brightness", "status bar", "screen awake", "keep awake"]),
    ("document-picker", &["document", "documents", "pdf", "pick a file", "choose a file"]),
    ("background-tasks", &["background task", "background fetch", "background sync", "background refresh", "app is closed"]),
];

/// Something apps ask for that no public Scion name provides.
struct Missing {
    /// What the task asks for.
    what: &'static str,
    /// Words that ask for it.
    words: &'static [&'static str],
    /// Catalog plugins that carry its permissions and call shape.
    plugins: &'static [&'static str],
    /// What to do beyond the plugins.
    note: &'static str,
}

const NATIVE_VIEW: &str = "To show a native SDK view inside a screen, use `cx.platform_view(..)`: `scion docs --section platform-view`.";
const NATIVE_TARGET: &str = "It is a separate native target, which Scion does not build: write it in Swift or Kotlin in the native \
     project (`scion docs --section brownfield`).";

/// The stores' rule for the row below. An app that takes the wrong way is rejected; the recipe `purchases` has the rule for what is
/// used inside the app. Sources: `docs/evidence/framework-09/commerce`.
const PHYSICAL_GOODS: &str = "**Store rule: only for what is used outside the app** (shipped goods, food, tickets, rides; App Store \
     guideline 3.1.3(e)). A feature, content, credits or a digital subscription has to be an in-app purchase, or the app is \
     rejected. Charge on your server, never with a secret key in the app.";

const MISSING: &[Missing] = &[
    Missing { what: "Bluetooth", words: &["bluetooth", "ble"], plugins: &["ble"], note: "" },
    Missing { what: "NFC", words: &["nfc", "contactless"], plugins: &["nfc"], note: "" },
    Missing {
        what: "Health data",
        words: &["healthkit", "health connect", "step count", "heart rate", "health data"],
        plugins: &["healthkit", "health-connect"],
        note: "",
    },
    Missing {
        what: "Augmented reality",
        words: &["augmented reality", "arkit", "arcore", "in ar", "ar view"],
        plugins: &["ar-view"],
        note: NATIVE_VIEW,
    },
    Missing {
        what: "Card payments",
        words: &["credit card", "card payment", "card payments", "apple pay", "google pay", "stripe"],
        plugins: &["stripe"],
        note: PHYSICAL_GOODS,
    },
    Missing {
        what: "The device address book",
        words: &["address book", "device contacts", "phone contacts", "phone's contacts"],
        plugins: &["contacts"],
        note: "",
    },
    Missing {
        what: "The device calendar",
        words: &["device calendar", "system calendar", "calendar event", "calendar events", "phone's calendar"],
        plugins: &["calendar"],
        note: "",
    },
    Missing {
        what: "Reading text aloud",
        words: &["text to speech", "text-to-speech", "read aloud", "reads aloud"],
        plugins: &["text-to-speech"],
        note: "",
    },
    Missing {
        what: "Watch apps",
        words: &["apple watch", "watchos", "wear os", "watch app"],
        plugins: &[],
        note: NATIVE_TARGET,
    },
];

/// What Scion has and no name of the API says: an app adds a package for it, or a command makes it.
struct Made {
    what: &'static str,
    /// Words that ask for it.
    words: &'static [&'static str],
    /// The command it begins with.
    how: &'static str,
    /// Its recipe.
    section: &'static str,
    /// The `scion::sdk` module that the recipe covers.
    module: &'static str,
}

const MADE: &[Made] = &[
    Made {
        what: "Selling inside the app",
        words: &["in-app purchase", "in-app purchases", "in app purchase", "in app purchases", "paywall", "paywalls", "subscription", "subscriptions", "restore purchases", "storekit", "play billing", "app store purchase"],
        how: "`scion plugin add store`",
        section: "purchases",
        module: "",
    },
    Made {
        what: "Widgets, Live Activities, the share sheet and Siri, on iOS",
        words: &["home screen widget", "home screen widgets", "home-screen widget", "lock screen widget", "widgetkit", "live activity", "live activities", "dynamic island", "share extension", "siri", "app intent"],
        how: "`scion open ios --new-extension <name> --kind widget`",
        section: "widgets",
        module: "app-group",
    },
    Made {
        what: "Signing in and out",
        words: &["sign in", "sign-in", "signs in", "signed in", "sign out", "log in", "login", "log out", "logout", "logged in"],
        how: "`scion add secure-store`, and `router.gate(..)`",
        section: "signing-in",
        module: "secure-store",
    },
    Made {
        what: "Opening a screen from a link",
        words: &["deep link", "deep links", "deep-link", "from a link", "from the link", "universal link", "app link", "url scheme"],
        how: "`[links] scheme` in scion.toml, and `Route::parse_deep_link`",
        section: "navigation",
        module: "",
    },
    Made {
        what: "Notifications",
        words: &["notification", "notifications", "reminder", "remind"],
        how: "`scion add notifications`, and `scion add push` for those from a server",
        section: "notifications",
        module: "notifications",
    },
];

/// Where to begin with something that is no name of the API, if Scion has it.
pub(crate) fn made_with(words: &str) -> Option<String> {
    let made = MADE.iter().find(|m| asks_for(&flat(words), m.words))?;
    Some(format!("{}: {}. The recipe: `scion docs --section {}`", made.what, made.how, made.section))
}

/// Words that say nothing about which API a task needs.
const STOP: &str = " a add an and are as at be been but by do does each for from has have if in into is it its keep more \
no not of on one or other same so than that the then there these they this to under up what when where which while \
with without after before again replace home app show shows read reading test id text exactly must work fresh made \
set only current small new first named itself way time contain stay already both any all button label \
design screen platform platforms them their your you over open keeping per build next ";

/// Methods that are also in the standard library, where a call says nothing about Scion.
const STD: &str = " push pop len iter contains map is_empty clone cloned trim to_string into get_mut insert remove retain \
extend join collect filter find any all and_then unwrap_or unwrap_or_default unwrap_or_else ok err is_some is_none \
as_str as_ref clear take replace split first last chars count rev enumerate next then then_some copied flatten \
to_lowercase to_owned starts_with new default from eq fmt min max id name title label path kind text_len drain sort \
position is_ok is_err ok_or resolve state Vec String Option Some None Ok Err Box Rc Arc Self Default Clone Debug \
PartialEq Eq Copy Result Fn FnOnce FnMut Ordering ";

/// Types a screen holds values of, likeliest first: a method call is credited to the first that has it.
const RECEIVERS: &[&str] = &[
    "NodeBuilder", "UiContext", "NodePatch", "Signal", "Derived", "TextStyle", "Theme", "PageScaffold", "VirtualList",
    "VirtualListBuilder", "ResponsiveGrid", "MotionModifiers", "KvStore", "Router", "Store", "Query",
    "Response", "WebSocket",
];

/// Modules and types no screen calls. `scion api show` still finds them.
const INTERNAL: &[&str] = &[
    "devtools", "hot", "motion_probe", "motion_wire", "bench", "bridge", "reconnect", "scion_layout", "scion_platform",
    "speech", "display", "Runtime", "UiNode", "MutationOp", "MotionEngine", "MotionHost", "MotionKind", "MotionFrame",
    "OtaSession", "OtaManager", "OtaPatch", "WidgetKind", "LayoutEngine", "LayoutStyle", "RouterState", "RouterBloc",
    "VirtualClock", "Command", "ResolvedPreset", "PresetTrack",
];

/// Types every screen already uses; listing them again explains nothing.
const FAMILIAR: &[&str] = &["NodeBuilder", "UiContext", "Theme", "Runtime", "Signal", "NodePatch", "Self"];

/// Weight of a word in an item's or section's name, against 1 in its text.
const NAME_WEIGHT: f64 = 3.0;
const SYNONYM_WEIGHT: f64 = 0.5;
/// Sections below this share of the best score are left out.
const RELATIVE: f64 = 0.45;
/// The same for API names.
const SYMBOL_RELATIVE: f64 = 0.6;
/// The least share of an item's own name that the task has to ask for, where a word that stands for another counts half: `product_detail`
/// is half of what a task about products asks for, and `add_months` has nothing to do with one that adds a screen.
const NAME_ASKED: f64 = 0.5;
/// Or how many of the words in its name and first sentence.
const WORDS_ASKED: f64 = 1.5;
/// The same for the best symbol of one word of the task.
const WORD_RELATIVE: f64 = 0.35;
const MAX_SECTIONS: usize = 3;
/// API names listed before the ones a recipe's text mentions.
const BEST_SYMBOLS: usize = 6;
/// Names taken from the text of the recipes.
const MAX_MENTIONED: usize = 12;
const MAX_SYMBOLS: usize = 24;
/// What a query word still counts for once a chosen section covers it.
const COVERED: f64 = 0.25;

// --- Request and answer -----------------------------------------------------------------------

/// What to look up.
#[derive(Clone, Debug)]
pub struct Request {
    /// The task, in plain words. May be empty when `error` is not.
    pub task: String,
    /// The most tokens the answer may use.
    pub budget: usize,
    /// A failure log, an error message or a diagnostic code.
    pub error: Option<String>,
    /// Sections and names the caller already has, which are not repeated.
    pub have: Vec<String>,
}

impl Default for Request {
    fn default() -> Self {
        Self { task: String::new(), budget: DEFAULT_BUDGET, error: None, have: Vec::new() }
    }
}

/// Something relevant that is not in the answer, and the command that prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Omitted {
    /// What it is.
    pub what: String,
    /// Its size in tokens.
    pub tokens: usize,
    /// How to get it.
    pub get: String,
}

/// The answer to one [`Request`].
#[derive(Clone, Debug, Default)]
pub struct Pack {
    /// The answer, as Markdown.
    pub context: String,
    /// The budget it was built for.
    pub budget: usize,
    /// Guide sections in `context`, or named in `have`.
    pub sections: Vec<String>,
    /// `scion::sdk` modules in `context`.
    pub modules: Vec<String>,
    /// API names in `context`: listed, or used by its code.
    pub names: Vec<String>,
    /// Requests nothing in Scion covers.
    pub unsupported: Vec<String>,
    /// Task words that no guide section, API name or synonym mentions.
    pub unknown: Vec<String>,
    /// What was left out.
    pub omitted: Vec<Omitted>,
}

impl Pack {
    /// The size of [`Pack::context`] in tokens, estimated as bytes / 2.4.
    #[must_use]
    pub fn tokens(&self) -> usize {
        tokens(self.context.len())
    }

    /// The answer as JSON. `names` is left out unless asked for: every name is in `context`.
    #[must_use]
    pub fn to_json(&self, with_names: bool) -> Value {
        let mut out = json!({
            "context": self.context,
            "estimated_tokens": self.tokens(),
            "budget": self.budget,
            "sections": self.sections,
        });
        let lists = [("sdk_modules", &self.modules), ("unsupported", &self.unsupported), ("unknown_words", &self.unknown)];
        for (key, list) in lists.into_iter().filter(|(_, list)| !list.is_empty()) {
            out[key] = json!(list);
        }
        if with_names {
            out["names"] = json!(self.names);
            out["omitted"] =
                self.omitted.iter().map(|o| json!({ "what": o.what, "tokens": o.tokens, "get": o.get })).collect();
        }
        out
    }
}

fn tokens(bytes: usize) -> usize {
    (bytes * 10).div_ceil(BYTES_PER_TOKEN_X10)
}

// --- The guide --------------------------------------------------------------------------------

/// One part of the guide.
struct Section {
    name: &'static str,
    title: &'static str,
    text: &'static str,
}

impl Section {
    /// Its Rust blocks.
    fn code(&self) -> String {
        let mut inside = false;
        let mut out = String::new();
        for line in self.text.lines() {
            if line.starts_with("```") {
                inside = !inside && line.starts_with("```rust");
            } else if inside {
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

}

/// The code quoted in the prose of a guide section, one statement per line. Tables come first: a
/// table cell says what to call, the text around it explains.
fn quoted_code(text: &str) -> Vec<String> {
    let mut inside = false;
    let (mut table, mut prose) = (Vec::new(), Vec::new());
    for line in text.lines() {
        if line.starts_with("```") {
            inside = !inside;
        } else if !inside {
            let quotes = line.split('`').skip(1).step_by(2).map(|quote| format!("{quote};"));
            if line.starts_with('|') { table.extend(quotes) } else { prose.extend(quotes) }
        }
    }
    table.append(&mut prose);
    table
}

/// `### 3. Form with validation` as `Form with validation`.
fn title_of(text: &'static str) -> &'static str {
    let line = text.lines().next().unwrap_or_default().trim_start_matches(['#', ' ']);
    match line.split_once(". ") {
        Some((number, title)) if number.bytes().all(|b| b.is_ascii_digit()) => title,
        _ => line,
    }
}

/// Every part of the guide: the core's, the references, then the themes.
fn sections() -> &'static [Section] {
    static SECTIONS: OnceLock<Vec<Section>> = OnceLock::new();
    SECTIONS.get_or_init(|| {
        let (core, references) = skills::guide_parts();
        let mut out = Vec::new();
        for (name, heading) in CORE_PARTS {
            let Some(text) = core.find(heading).map(|at| &core[at..]) else { continue };
            let end = text[heading.len()..].find("\n##").map_or(text.len(), |at| heading.len() + at + 1);
            out.push(Section { name, title: title_of(text), text: &text[..end] });
        }
        for reference in references {
            let name = reference.name.trim_end_matches(".md");
            out.push(Section { name, title: title_of(reference.body), text: reference.body });
        }
        let themes = skills::find_skill("scion").map(|s| s.references).unwrap_or_default();
        for theme in themes.iter().filter(|r| r.name.starts_with("themes/")) {
            let name = theme.name.trim_end_matches(".md");
            out.push(Section { name, title: title_of(theme.body), text: theme.body });
        }
        out
    })
}

/// The names `--section` and `--have` accept.
#[must_use]
pub fn section_names() -> Vec<&'static str> {
    sections().iter().map(|s| s.name).collect()
}

fn section(name: &str) -> Option<&'static Section> {
    let name = name.trim().trim_start_matches("references/").trim_end_matches(".md");
    sections().iter().find(|s| s.name == name)
}

/// The text of one or more parts of the guide, by name.
///
/// # Errors
/// When a name is unknown; the message lists the real ones.
pub fn section_text(names: &str) -> Result<String, String> {
    let mut out = String::new();
    for name in names.split(',').filter(|n| !n.trim().is_empty()) {
        let found = section(name)
            .ok_or_else(|| format!("no guide section `{}`; sections: {}", name.trim(), section_names().join(" ")))?;
        out.push_str(found.text);
        out.push('\n');
    }
    if out.is_empty() { Err(format!("--section takes a name: {}", section_names().join(" "))) } else { Ok(out) }
}

/// Whether the task may be answered with this reference.
fn rankable(section: &Section, body: &str) -> bool {
    let is_reference = !CORE_PARTS.iter().any(|(name, _)| *name == section.name) && !section.name.starts_with("themes/");
    let wanted = terms(body);
    is_reference
        && GATED
            .iter()
            .find(|(name, _)| *name == section.name)
            .is_none_or(|(_, words)| words.iter().any(|w| wanted.contains(&stem(w))))
}

// --- Words ------------------------------------------------------------------------------------

fn listed(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// `validation`, `validate` and `validates` do not all meet, but plurals and verb endings do.
fn stem(word: &str) -> String {
    // It would be `local`, and a local notification has nothing to do with a language.
    if matches!(word, "locale" | "locales") {
        return "locale".to_string();
    }
    for suffix in ["ing", "ed", "es", "s"] {
        if let Some(root) = word.strip_suffix(suffix)
            && root.len() >= 4
            && !word.ends_with("ss")
        {
            let root = if suffix == "s" { &word[..word.len() - 1] } else { root };
            return root.trim_end_matches('e').to_string();
        }
    }
    if word.len() > 4 { word.trim_end_matches('e').to_string() } else { word.to_string() }
}

/// Lowercase words of prose or of an identifier: `VirtualList` and `virtual_list` give the same two.
fn raw_terms(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut previous = ' ';
    let text = text.replace("pop-up", "popup").replace("Pop-up", "popup");
    for c in text.chars().chain([' ']) {
        let camel = c.is_ascii_uppercase() && (previous.is_ascii_lowercase() || previous.is_ascii_digit());
        if (camel || !c.is_ascii_alphanumeric()) && !word.is_empty() {
            // A word starts with a letter: `16px` is `px`.
            let kept = word.trim_start_matches(|c: char| c.is_ascii_digit());
            if kept.len() > 1 && !listed(STOP, kept) {
                out.push(kept.to_string());
            }
            word.clear();
        }
        if c.is_ascii_alphanumeric() {
            word.push(c.to_ascii_lowercase());
        }
        previous = c;
    }
    out
}

fn terms(text: &str) -> Vec<String> {
    raw_terms(text).iter().map(|w| stem(w)).collect()
}

/// The task without what every task says, split into prose and the identifiers it quotes.
///
/// A paragraph about where to work or which command must pass is dropped, and so are quoted UI
/// strings, whose words describe the content and not the API. "Replace the Home tab" says where
/// too: the project made by `scion new` has one.
fn read_task(task: &str) -> (String, Vec<String>) {
    let about_work = |p: &&str| !["src/", "cargo ", "`scion check"].iter().any(|w| p.contains(w));
    let normal = task.replace("\r\n", "\n");
    let kept = normal.split("\n\n").filter(about_work).collect::<Vec<_>>().join("\n");
    let mut prose = String::new();
    let mut quoted = Vec::new();
    // `shop://product/42` is a link into the app, whatever the words around it say.
    let of_the_app = |word: &str| word.split_once("://").is_some_and(|(scheme, _)| {
        let scheme = scheme.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        !scheme.is_empty() && !matches!(scheme, "http" | "https" | "ws" | "wss" | "file")
    });
    if kept.split_whitespace().any(of_the_app) {
        prose.push_str("deep link. ");
    }
    for (i, part) in kept.split('`').enumerate() {
        if i % 2 == 0 {
            prose.push_str(part);
            continue;
        }
        prose.push(' ');
        // An address says how the data comes, unlike other quoted text.
        if part.starts_with("wss://") {
            prose.push_str("websocket ");
        } else if part.starts_with("http") && (part.ends_with(".json") || part.contains("/api")) {
            prose.push_str("fetch json ");
        }
        let name = part.trim_start_matches('.').split('(').next().unwrap_or_default();
        if name.len() > 3 && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            quoted.push(name.to_string());
        }
    }
    (prose.replace("Home tab", ""), quoted)
}

/// Stemmed everyday word to the Scion words it stands for.
fn synonyms() -> &'static HashMap<String, Vec<String>> {
    static TABLE: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for (word, scion) in SYNONYMS {
            out.insert(stem(word), terms(scion));
        }
        for line in include_str!("../bundled/MIGRATION.md").lines() {
            let line = line.replace("\\|", " ");
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let [_, native, flutter, scion, _] = cells[..] else { continue };
            if !scion.contains('`') {
                continue;
            }
            let to: Vec<String> = terms(scion).into_iter().filter(|t| t.len() > 2).take(4).collect();
            for word in terms(native).into_iter().chain(terms(flutter)) {
                out.entry(word).or_insert_with(|| to.clone());
            }
        }
        out
    })
}

/// Query words with their weights, in a fixed order so that sums are reproducible.
fn query(prose: &str) -> BTreeMap<String, f64> {
    let mut out: BTreeMap<String, f64> = terms(prose).into_iter().map(|t| (t, 1.0)).collect();
    let flat = flat(prose);
    let phrases: Vec<_> = PHRASES.iter().filter(|(phrase, _)| contains_word(&flat, phrase)).collect();
    // What a phrase means replaces its words: "the next launch" is about storage, not `on_launch`.
    let rest = terms(&phrases.iter().fold(flat.clone(), |rest, (phrase, _)| rest.replace(phrase, " ")));
    for term in phrases.iter().flat_map(|(phrase, _)| terms(phrase)).filter(|term| !rest.contains(term)) {
        out.remove(&term);
    }
    for (_, words) in phrases {
        for term in terms(words) {
            out.entry(term).or_insert(1.0);
        }
    }
    for word in out.keys().cloned().collect::<Vec<_>>() {
        for synonym in synonyms().get(&word).into_iter().flatten() {
            out.entry(synonym.clone()).or_insert(SYNONYM_WEIGHT);
        }
    }
    out
}

// --- Ranking ----------------------------------------------------------------------------------

struct Hit {
    score: f64,
    /// Query words found.
    words: usize,
    index: usize,
}

/// BM25 over documents of a weighted name and a text.
struct Ranker {
    docs: Vec<HashMap<String, f64>>,
    lengths: Vec<f64>,
    average: f64,
    frequency: HashMap<String, usize>,
}

impl Ranker {
    fn new<'a>(docs: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        let docs: Vec<HashMap<String, f64>> = docs
            .map(|(name, text)| {
                let mut counts = HashMap::new();
                for (part, weight) in [(name, NAME_WEIGHT), (text, 1.0)] {
                    for term in terms(part) {
                        *counts.entry(term).or_insert(0.0) += weight;
                    }
                }
                counts
            })
            .collect();
        let lengths: Vec<f64> = docs.iter().map(|d| d.values().sum()).collect();
        let average = lengths.iter().sum::<f64>() / lengths.len().max(1) as f64;
        let mut frequency = HashMap::new();
        for term in docs.iter().flat_map(HashMap::keys) {
            *frequency.entry(term.clone()).or_insert(0) += 1;
        }
        Self { docs, lengths, average, frequency }
    }

    fn known(&self, term: &str) -> bool {
        self.frequency.contains_key(term)
    }

    /// Matching documents, best first; equal scores keep document order.
    fn rank(&self, query: &BTreeMap<String, f64>) -> Vec<Hit> {
        const K1: f64 = 1.2;
        const B: f64 = 0.75;
        let count = self.docs.len() as f64;
        let mut hits = Vec::new();
        for (index, doc) in self.docs.iter().enumerate() {
            let mut hit = Hit { score: 0.0, words: 0, index };
            for (term, weight) in query {
                let Some(&found) = doc.get(term) else { continue };
                let holders = self.frequency.get(term).copied().unwrap_or_default() as f64;
                let rarity = (1.0 + (count - holders + 0.5) / (holders + 0.5)).ln();
                let length = 1.0 - B + B * self.lengths[index] / self.average.max(1.0);
                hit.score += weight * rarity * found * (K1 + 1.0) / (found + K1 * length);
                hit.words += 1;
            }
            if hit.words > 0 {
                hits.push(hit);
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.index.cmp(&b.index)));
        hits
    }
}

// --- API names --------------------------------------------------------------------------------

/// `Owner::name`, `module::function` for an SDK function, or the bare name.
fn short(item: &ApiItem) -> &str {
    if item.kind == "fn" && item.path.starts_with("scion::sdk::") {
        let mut cuts = item.path.rmatch_indices("::");
        cuts.next();
        return cuts.next().map_or(item.path.as_str(), |(at, _)| &item.path[at + 2..]);
    }
    item.short_name()
}

/// The names an app can write, and an index over the ones worth suggesting.
struct Names {
    by_short: HashMap<&'static str, &'static ApiItem>,
    /// Every type by its bare name, the prelude's first.
    types: HashMap<&'static str, Vec<&'static ApiItem>>,
    pool: Vec<&'static ApiItem>,
    ranker: Ranker,
}

fn internal(item: &ApiItem) -> bool {
    item.path.contains("Mock")
        || item.path.contains("Provider")
        || item.path.split("::").any(|part| INTERNAL.contains(&part))
        || (!item.requires.is_empty() && !item.path.starts_with("scion::sdk::"))
        || (item.kind == "method" && listed(STD, item.name()))
}

fn first_paragraph(item: &'static ApiItem) -> &'static str {
    item.docs.split("\n\n").next().unwrap_or_default()
}

fn names() -> &'static Names {
    static NAMES: OnceLock<Names> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut items: Vec<&ApiItem> = api::index().items.iter().filter(|i| i.kind != "module").collect();
        // Several types may share a short name; the prelude's is the one a screen means.
        items.sort_by_key(|i| !i.path.starts_with("scion::prelude::"));
        let mut by_short = HashMap::new();
        let mut types: HashMap<&str, Vec<&ApiItem>> = HashMap::new();
        let mut pool = Vec::new();
        for item in items {
            if matches!(item.kind.as_str(), "struct" | "enum" | "type") {
                types.entry(item.name()).or_default().push(item);
            }
            if by_short.contains_key(short(item)) {
                continue;
            }
            by_short.insert(short(item), item);
            let field = item.kind == "field" && !item.short_name().starts_with("Theme::");
            // A variant is found through its enum, whose line shows them all.
            let part = field || matches!(item.kind.as_str(), "variant" | "const");
            if !part && !internal(item) && !item.path.starts_with("scion::sdk::") {
                pool.push(item);
            }
        }
        let ranker = Ranker::new(pool.iter().map(|&i| (short(i), first_paragraph(i))));
        Names { by_short, types, pool, ranker }
    })
}

/// Rust code without comments, string contents and `use` lines.
fn bare_code(code: &str) -> String {
    let mut out = String::new();
    for line in code.lines() {
        let line = line.split("//").next().unwrap_or_default();
        if line.trim_start().starts_with("use ") {
            continue;
        }
        let mut quoted = false;
        let mut previous = ' ';
        for c in line.chars() {
            if c == '"' && previous != '\\' {
                quoted = !quoted;
            }
            if !quoted || c == '"' {
                out.push(c);
            }
            previous = c;
        }
        out.push('\n');
    }
    out
}

/// The API names that `code` uses. A method is credited to the likeliest receiver that has it.
fn names_in(code: &str) -> BTreeSet<&'static str> {
    let known = &names().by_short;
    let code = bare_code(code);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut idents: Vec<(usize, &str)> = Vec::new();
    let mut start = None;
    for (at, c) in code.char_indices().chain([(code.len(), ' ')]) {
        match (start, word(c)) {
            (None, true) => start = Some(at),
            (Some(from), false) => {
                idents.push((from, &code[from..at]));
                start = None;
            }
            _ => {}
        }
    }
    let declares = |w: &str| matches!(w, "fn" | "struct" | "enum" | "const" | "static" | "mod" | "trait" | "type");
    let own: BTreeSet<&str> = idents.windows(2).filter(|w| declares(w[0].1)).map(|w| w[1].1).collect();
    let mut out = BTreeSet::new();
    let mut add = |name: &str| {
        if let Some((name, _)) = known.get_key_value(name) {
            out.insert(*name);
        }
    };
    for (i, &(at, name)) in idents.iter().enumerate() {
        let before = code[..at].trim_end();
        let after = code[at + name.len()..].trim_start();
        let called = after.starts_with('(') || after.starts_with("::<");
        let previous = i.checked_sub(1).map(|p| idents[p].1).unwrap_or_default();
        if before.ends_with("::") {
            let path = format!("{previous}::{name}");
            if known.contains_key(path.as_str()) {
                if !own.contains(previous) {
                    add(&path);
                }
            } else if known.get(name).is_some_and(|i| i.path.ends_with(&format!("::{path}"))) {
                // `ws::connect`, whose short name is `connect`.
                add(name);
            }
        } else if before.ends_with('.') {
            if previous == "theme" && !called {
                add(&format!("Theme::{name}"));
            } else if before.ends_with("kv().") {
                add(&format!("KvStore::{name}"));
            } else if called && !listed(STD, name) {
                let owned = RECEIVERS.iter().map(|r| format!("{r}::{name}"));
                if let Some(found) = owned.into_iter().find(|n| known.get(n.as_str()).is_some_and(|i| i.kind == "method")) {
                    add(&found);
                }
            }
        } else if !own.contains(name) && !listed(STD, name) {
            let kind = known.get(name).map(|i| i.kind.as_str()).unwrap_or_default();
            if matches!(kind, "struct" | "enum" | "trait" | "type") || (kind == "fn" && called) {
                add(name);
            }
        }
    }
    out
}

/// Names the project made by `scion new` already shows.
fn scaffold_names() -> &'static BTreeSet<&'static str> {
    static SCAFFOLD: OnceLock<BTreeSet<&'static str>> = OnceLock::new();
    SCAFFOLD.get_or_init(|| names_in(concat!(
            include_str!("../templates/workspace/home_screen.rs"),
            include_str!("../templates/workspace/app_shell.rs"),
            include_str!("../templates/workspace/design_tokens.rs"),
            include_str!("../templates/workspace/app_test.rs"),
        )))
}

/// The declaration as an app writes the call: `NodeBuilder::test_id(id: impl Into<String>) -> Self`.
fn signature(item: &ApiItem) -> String {
    let text = item.signature.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut text = text.trim_start_matches("pub ").trim_end_matches(',').to_string();
    match item.kind.as_str() {
        "fn" | "method" => {
            text = text.trim_start_matches("const ").trim_start_matches("async ").trim_start_matches("fn ").to_string();
            for own in ["&mut self", "&self", "mut self", "self"] {
                text = text.replacen(&format!("({own}, "), "(", 1).replacen(&format!("({own})"), "()", 1);
            }
            text.replacen(item.name(), short(item), 1)
        }
        "field" => text.replacen(item.name(), short(item), 1),
        _ => text,
    }
}

/// One line: signature, what is special about it, first sentence of the docs.
pub(crate) fn api_line(item: &'static ApiItem) -> String {
    let fields = (item.kind == "struct").then(|| type_line(item)).flatten().filter(|line| line.starts_with("struct "));
    let mut out = fields.map_or_else(|| signature(item), |line| line.trim_end().to_string());
    let sdk = item.path.starts_with("scion::sdk::");
    if !item.requires.is_empty() && !sdk {
        let _ = write!(out, "  [needs {}]", item.requires);
    }
    let missing: BTreeSet<&str> =
        api::support(item).iter().filter(|c| !api::is_table(c) && c.area != "sdk").flat_map(|c| api::gaps(c)).collect();
    if !missing.is_empty() {
        let _ = write!(out, "  [not on {}]", missing.into_iter().collect::<Vec<_>>().join(", "));
    }
    let doc = api::summary(item).replace("[`", "`").replace("`]", "`");
    if !doc.is_empty() {
        let _ = write!(out, "  // {doc}");
    }
    out.push('\n');
    out
}

/// The type with its public fields or variants, or `None` when there is nothing to show.
fn type_line(item: &'static ApiItem) -> Option<String> {
    let text = match item.kind.as_str() {
        "enum" | "type" => signature(item),
        "struct" => {
            let prefix = format!("{}::", item.path);
            let own = |i: &&ApiItem| i.path.strip_prefix(&prefix).is_some_and(|rest| !rest.contains("::"));
            let members: Vec<&ApiItem> = api::index().items.iter().filter(own).collect();
            let fields: Vec<&str> = members
                .iter()
                .filter(|i| i.kind == "field")
                .map(|i| i.signature.trim_start_matches("pub ").trim_end_matches(','))
                .collect();
            if fields.is_empty() {
                signature(members.iter().find(|i| i.name() == "new")?)
            } else {
                format!("struct {} {{ {} }}", item.name(), fields.join(", "))
            }
        }
        _ => return None,
    };
    // Two types can share a name; the one that is not in the prelude needs its path.
    let hidden = names().by_short.get(short(item)).is_some_and(|known| known.path != item.path);
    Some(if hidden { format!("{text}  // {}\n", item.path) } else { format!("{text}\n") })
}

/// Framework types named in a function's or alias's declaration, in order.
fn types_in(item: &ApiItem) -> Vec<&'static ApiItem> {
    let mut out: Vec<&'static ApiItem> = Vec::new();
    let declaration = match item.kind.as_str() {
        // An alias also names itself.
        "type" => item.signature.split_once('=').map_or("", |(_, to)| to),
        "fn" | "method" => item.signature.as_str(),
        _ => return out,
    };
    for word in declaration.split(|c: char| !c.is_alphanumeric() && c != '_') {
        // The one declared in a file of the same name (`motion.rs` of two crates), then the nearest
        // one; `max_by_key` keeps the last of equals, and the prelude's is first.
        let near = |t: &&&ApiItem| {
            let same_name = t.file.rsplit('/').next() == item.file.rsplit('/').next();
            (same_name, t.file.split('/').zip(item.file.split('/')).take_while(|(a, b)| a == b).count())
        };
        let Some(found) = names().types.get(word).and_then(|same| same.iter().rev().max_by_key(near)) else {
            continue;
        };
        if !FAMILIAR.contains(&word) && !out.iter().any(|t| t.path == found.path) {
            out.push(found);
        }
    }
    out
}

// --- Choosing ---------------------------------------------------------------------------------

/// Everything the task calls for, before the budget is applied.
struct Choice {
    sections: Vec<&'static Section>,
    modules: Vec<&'static SdkModule>,
    symbols: Vec<&'static ApiItem>,
    missing: Vec<&'static Missing>,
    made: Vec<&'static Made>,
    unknown: Vec<String>,
}

fn section_ranker() -> &'static Ranker {
    static RANKER: OnceLock<Ranker> = OnceLock::new();
    RANKER.get_or_init(|| {
        let named: Vec<String> = sections().iter().map(|s| format!("{} {}", s.name, s.title)).collect();
        Ranker::new(named.iter().zip(sections()).map(|(name, s)| (name.as_str(), s.text)))
    })
}

/// Sections, best first. A word one chosen section covers counts less for the next, so the second
/// answers the rest of the task and does not repeat the first. A section needs a word in its name:
/// recipes are full apps, so their text alone matches almost any task.
fn choose_sections(prose: &str, query: &BTreeMap<String, f64>, needed_words: usize) -> Vec<&'static Section> {
    let ranker = section_ranker();
    let mut left = query.clone();
    let mut chosen: Vec<usize> = Vec::new();
    let mut best = None;
    let named = |index: usize| {
        query.keys().any(|term| ranker.docs[index].get(term).is_some_and(|weight| *weight >= NAME_WEIGHT))
    };
    while chosen.len() < MAX_SECTIONS {
        let next = ranker.rank(&left).into_iter().find(|hit| {
            hit.words >= needed_words
                && named(hit.index)
                && !chosen.contains(&hit.index)
                && rankable(&sections()[hit.index], prose)
        });
        let Some(next) = next else { break };
        if next.score < RELATIVE * *best.get_or_insert(next.score) {
            break;
        }
        for (term, weight) in &mut left {
            if ranker.docs[next.index].contains_key(term) {
                *weight *= COVERED;
            }
        }
        chosen.push(next.index);
    }
    chosen.into_iter().map(|i| &sections()[i]).collect()
}

/// Whether `item` is about the task and does not only share a word with it.
fn is_asked_for(item: &ApiItem, query: &BTreeMap<String, f64>) -> bool {
    let asked = |words: &BTreeSet<String>| words.iter().map(|word| query.get(word).copied().unwrap_or_default().min(1.0)).sum::<f64>();
    let whole = short(item);
    let own = match whole.rsplit_once("::") {
        // `new` and `mount` are what their type is.
        Some((owner, "new" | "mount")) => owner,
        // What everything is built with says nothing by itself. Elsewhere the type counts too: `FocusManager::order` is about focus.
        Some((owner, name)) if FAMILIAR.contains(&owner) => name,
        _ => whole,
    };
    let own: BTreeSet<String> = terms(own).into_iter().collect();
    let all: BTreeSet<String> = terms(whole).into_iter().chain(terms(&api::summary(item))).collect();
    asked(&own) >= NAME_ASKED * own.len().max(1) as f64 || asked(&all) >= WORDS_ASKED
}

fn choose_symbols(query: &BTreeMap<String, f64>, quoted: &[String]) -> Vec<&'static ApiItem> {
    let names = names();
    let mut out: Vec<&ApiItem> = Vec::new();
    let mut add = |item: &'static ApiItem| {
        if !out.iter().any(|i| i.path == item.path) {
            out.push(item);
        }
    };
    for name in quoted {
        for owner in ["NodeBuilder::", "UiContext::", ""] {
            if let Some(item) = names.by_short.get(format!("{owner}{name}").as_str()) {
                add(item);
                break;
            }
        }
    }
    let ranked = names.ranker.rank(query);
    let best = ranked.first().map(|h| h.score).unwrap_or_default();
    // The best item named after each word, rarest word first.
    let mut words: Vec<&String> = query.keys().collect();
    words.sort_by_key(|w| (names.ranker.frequency.get(*w).copied().unwrap_or_default(), *w));
    for word in words {
        let named = |hit: &&Hit| hit.score >= WORD_RELATIVE * best && names.ranker.docs[hit.index].get(word).is_some_and(|n| *n >= NAME_WEIGHT);
        if let Some(hit) = ranked.iter().filter(named).find(|hit| is_asked_for(names.pool[hit.index], query)) {
            add(names.pool[hit.index]);
        }
    }
    for hit in ranked.iter().take(MAX_SYMBOLS).filter(|h| h.score >= SYMBOL_RELATIVE * best && is_asked_for(names.pool[h.index], query)) {
        add(names.pool[hit.index]);
    }
    out
}

/// Lowercase, on one line.
fn flat(prose: &str) -> String {
    prose.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`flat`] without what the task rules out: `no videos`, `not a camera`.
fn wanted(prose: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let flat = flat(prose);
    let mut words = flat.split(' ').peekable();
    while let Some(word) = words.next() {
        if matches!(word, "no" | "not" | "never" | "without") {
            words.next_if(|w| matches!(*w, "a" | "an" | "the" | "any" | "in"));
            words.next();
        } else {
            out.push(word);
        }
    }
    out.join(" ")
}

fn asks_for(prose: &str, words: &[&str]) -> bool {
    words.iter().any(|w| contains_word(prose, w))
}

fn choose(task: &str) -> Choice {
    let (prose, quoted) = read_task(task);
    let everything = flat(&prose);
    let flat = wanted(&prose);
    let missing: Vec<&Missing> = MISSING.iter().filter(|m| asks_for(&flat, m.words)).collect();
    let mut modules: Vec<&SdkModule> = sdk_modules::WAVE1_MODULES
        .iter()
        .filter(|m| {
            let words = CAPABILITY_WORDS.iter().find(|(name, _)| *name == m.name).map(|(_, w)| *w).unwrap_or_default();
            // These two names are also everyday words.
            let own = !matches!(m.name, "device" | "filesystem");
            // "When there is no network" is about the network.
            let flat = if m.name == "network" { &everything } else { &flat };
            asks_for(flat, words)
                || (own && asks_for(flat, &[m.name, &m.name.replace('-', " "), &m.name.replace('-', "_")]))
        })
        .collect();
    let made: Vec<&Made> = MADE.iter().filter(|m| asks_for(&flat, m.words)).collect();
    // Their recipes say what the row of the module would.
    modules.retain(|module| !made.iter().any(|m| m.module == module.name));
    let query = query(&prose);
    // A task about something Scion lacks shares only small talk with the guide, and one with a recipe of its own not much more.
    let needed_words = if !missing.is_empty() || !made.is_empty() { 4 } else if !modules.is_empty() { 3 } else { 2 };
    let mut sections: Vec<&Section> = made.iter().filter_map(|m| section(m.section)).collect();
    for found in choose_sections(&prose, &query, needed_words) {
        if !sections.iter().any(|s| s.name == found.name) {
            sections.push(found);
        }
    }
    let symbols = if missing.is_empty() { choose_symbols(&query, &quoted) } else { Vec::new() };
    let mut unknown: Vec<String> = Vec::new();
    for word in raw_terms(&prose) {
        let term = stem(&word);
        let known = section_ranker().known(&term) || names().ranker.known(&term) || synonyms().contains_key(&term);
        if word.len() > 3 && !known && !unknown.contains(&word) {
            unknown.push(word);
        }
    }
    Choice { sections, modules, symbols, missing, made, unknown }
}

// --- Writing ----------------------------------------------------------------------------------

/// The parts of an answer, filled while they fit.
struct Writer {
    parts: Vec<(usize, String)>,
    left: usize,
    omitted: Vec<Omitted>,
}

impl Writer {
    /// Adds `text` at `place` in the reading order if it fits.
    fn add(&mut self, place: usize, text: String) -> bool {
        // One more byte for the blank line between parts.
        let fits = text.len() < self.left;
        if fits {
            self.left -= text.len() + 1;
            self.parts.push((place, text));
        }
        fits
    }

    fn omit(&mut self, what: String, bytes: usize, get: String) {
        self.omitted.push(Omitted { what, tokens: tokens(bytes), get });
    }

    /// Adds a heading and as many of `lines` as fit in `limit` bytes; returns how many.
    fn add_lines(&mut self, place: usize, heading: &str, lines: &[String], limit: usize) -> usize {
        let mut text = format!("{heading}\n");
        let mut count = 0;
        for line in lines {
            if text.len() + line.len() >= limit.min(self.left) {
                break;
            }
            text.push_str(line);
            count += 1;
        }
        if count > 0 {
            self.add(place, text);
        }
        count
    }
}

/// The rows of the motion table that the task's words match, with the text around the table.
fn motion_view(section: &Section, query: &BTreeMap<String, f64>) -> String {
    let rows: Vec<&str> = section.text.lines().filter(|l| l.starts_with("| ") && !l.starts_with("| WHEN") && !l.starts_with("| ---")).collect();
    let ranker = Ranker::new(rows.iter().map(|row| (row.split('|').nth(1).unwrap_or_default(), *row)));
    let kept: BTreeSet<&str> = ranker.rank(query).iter().take(4).map(|hit| rows[hit.index]).collect();
    let mut out = String::new();
    for line in section.text.lines() {
        if !rows.contains(&line) || kept.contains(line) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The part of recipe 17 that matches how a module answers: at once, or from an OS callback.
fn capability_recipe(calls_back: bool) -> Option<String> {
    let code = section("native-capabilities")?.code();
    let sync = code.find("/// Sync capabilities")?;
    let answers = code.find("/// Photos, documents")?;
    let body = if calls_back { &code[answers..] } else { &code[sync..answers] };
    Some(format!("```rust\n{}{}\n```\n", &code[..sync], body.trim_end()))
}

/// The functions of an SDK module that apps call, the ones the task mentions first.
fn module_items(module: &SdkModule, query: &BTreeMap<String, f64>) -> Vec<&'static ApiItem> {
    let prefix = format!("scion::sdk::{}::", module.name.replace('-', "_"));
    let app_facing = |i: &&ApiItem| {
        let name = i.name();
        i.path.starts_with(&prefix)
            && !i.docs.contains("host only")
            && !i.docs.contains("Native code calls")
            && !name.starts_with("install")
            && (matches!(i.kind.as_str(), "fn" | "const") || (i.kind == "method" && i.docs.len() > 1 && !internal(i)))
    };
    let items: Vec<&ApiItem> = api::index().items.iter().filter(app_facing).collect();
    let ranker = Ranker::new(items.iter().map(|&i| (short(i), first_paragraph(i))));
    let mut order: Vec<usize> = ranker.rank(query).iter().map(|h| h.index).collect();
    for i in 0..items.len() {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    // Free functions first: methods belong to the values those return.
    order.sort_by_key(|i| items[*i].kind == "method");
    order.into_iter().map(|i| items[i]).collect()
}

/// What `scion add` has to declare for a module, and what the guide says it cannot do.
fn module_facts(module: &SdkModule) -> String {
    let api_name = module.name.replace('-', "_");
    let mut out = format!("`scion add {}`: {} Call it as `scion::sdk::{api_name}::..`.\n", module.name, module.summary);
    let rows = api::index().capabilities.iter().filter(|c| c.area == "sdk" && c.name == api_name);
    for row in rows {
        let _ = writeln!(out, "Backends: iOS {}, Android {}, web {}.", row.ios, row.android, row.web);
    }
    let usage: Vec<&str> = module.ios_usage.iter().map(|u| u.key).collect();
    if !usage.is_empty() {
        let _ = writeln!(out, "Set in `[sdk.usage]` of scion.toml: {}.", usage.join(", "));
    }
    let permissions: Vec<&str> = module.android_permissions.iter().map(|p| p.trim_start_matches("android.permission.")).collect();
    if !permissions.is_empty() {
        let _ = writeln!(out, "Android permissions it adds: {}.", permissions.join(", "));
    }
    let gaps = section("native-capabilities").and_then(|s| s.text.split_once("Platform gaps:")).map(|(_, gaps)| gaps);
    for gap in gaps.unwrap_or_default().lines().filter(|l| l.contains(&format!("{api_name}::"))) {
        let _ = writeln!(out, "Platform gap{}", gap.trim_start_matches('-'));
    }
    out
}

fn missing_text(missing: &Missing) -> String {
    let mut out = format!("- {}: Scion has no API for this.", missing.what);
    let catalog = scion_plugin::PluginCatalog::builtin().ok();
    for entry in missing.plugins.iter().filter_map(|slug| catalog.and_then(|c| c.get(slug))) {
        let (slug, standing) = (&entry.slug, entry.standing());
        if !standing.can_be_added() {
            // An agent that is sent to a plugin `add` refuses loses a turn finding that out.
            let _ = write!(
                out,
                " The `{slug}` plugin ({}) cannot be added, and `scion plugin info {slug}` says why: {}.",
                entry.name,
                standing.text()
            );
            continue;
        }
        let _ = write!(
            out,
            " The `{slug}` plugin ({}) has the permissions and the calls: `scion plugin info {slug}`, then `scion plugin add {slug}`.",
            entry.name
        );
        if entry.tier.letter() != "A" {
            if scion_plugin::generator::written_android(entry).is_some() {
                out.push_str(" Its Android half is written, and `scion dev` and `scion ship` compile it into the app.");
            } else if entry.platforms.android {
                out.push_str(
                    " It is a contract without a native half. For Android write it in Java or Kotlin in `native/android/` of \
                     the plugin's crate, where every Android build compiles it; `scion plugin lock` pins its Maven libraries.",
                );
            }
            if entry.platforms.ios {
                out.push_str(if scion_plugin::generator::written_ios(entry).is_some() {
                    " Its iOS half is written, and every iOS build compiles it into the app."
                } else {
                    " For iOS write it in Swift in `native/ios/`, where every iOS build compiles it with Xcode."
                });
            }
            out.push_str(" Where there is no adapter in the app every call ends as blocked (`PluginError::NotLinked`).");
        }
        if matches!(standing, scion_plugin::Standing::Defective(_)) {
            let _ = write!(out, " The entry is {}.", standing.text());
        }
    }
    if !missing.note.is_empty() {
        let _ = write!(out, " {}", missing.note);
    }
    out.push('\n');
    out
}

/// Error codes and check names in a text: `E0499`, `SCION009`, `low_contrast`.
fn codes(text: &str) -> BTreeSet<&str> {
    let numbered = |w: &str, prefix: &str, digits: usize| {
        w.strip_prefix(prefix).is_some_and(|n| n.len() == digits && n.bytes().all(|b| b.is_ascii_digit()))
    };
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| numbered(w, "E", 4) || numbered(w, "SCION", 3) || (w.contains('_') && w.len() > 6))
        .collect()
}

/// The diagnosis of a failure, in short form, and the guide's rows about its codes.
fn failure_text(log: &str, root: Option<&Path>) -> String {
    let kb = KnowledgeBase::load(root);
    let known = |out: &mut String, id: &str| {
        let title = kb.find(id).and_then(|e| e.value.get("title")).and_then(Value::as_str).unwrap_or_default();
        let _ = writeln!(out, "Known: {title} (`scion knowledge show {id}`)");
    };
    let mut out = String::from("## The failure\n");
    // A bare code or diagnostic id is a question about it, not a log to classify.
    let bare = !log.trim().contains(char::is_whitespace);
    let mut report = diagnose(if bare { "" } else { log });
    if bare {
        report.diagnoses.clear();
        let signature = SIGNATURES.iter().find(|s| s.id == log.trim());
        if let Some(s) = signature {
            let _ = writeln!(out, "`{}`: {}\nFix: {}", s.id, s.cause, s.fix);
        }
        let declared = kb.declaring(log.trim());
        let listed = signature.map(|s| s.knowledge).unwrap_or_default().iter().map(ToString::to_string);
        for id in listed.chain(declared).collect::<BTreeSet<_>>() {
            known(&mut out, &id);
        }
    }
    link_knowledge(&mut report, &kb);
    let report = report.compact();
    for d in &report.diagnoses {
        let status = serde_json::to_value(d.status).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let _ = writeln!(out, "`{}` ({status}): {}", d.id, d.cause);
        if !d.remediation.is_empty() {
            let _ = writeln!(out, "Fix: {}", d.remediation);
        }
        if let Some(confirm) = &d.confirm {
            let _ = writeln!(out, "Confirm: {confirm}");
        }
    }
    let ids: Vec<String> = report.diagnoses.iter().flat_map(|d| d.knowledge.iter().cloned()).collect();
    let cards = kb.cards_for(&ids);
    if !cards.is_empty() {
        out.push_str(&crate::knowledge::render_cards(&cards));
    }
    let wanted = codes(log);
    let words: BTreeSet<String> = terms(log).into_iter().collect();
    let table = section("errors-and-fixes").map(|s| s.text).unwrap_or_default();
    let mut rows: Vec<(usize, &str)> = table
        .lines()
        .filter(|line| line.starts_with("| "))
        .filter_map(|line| {
            let symptom = line.replace("\\|", " ");
            let symptom = symptom.split('|').nth(1)?.to_string();
            let shared = terms(&symptom).iter().filter(|t| words.contains(*t)).count();
            codes(&symptom).iter().any(|code| wanted.contains(code)).then_some((shared, line))
        })
        .collect();
    rows.sort_by_key(|(shared, _)| std::cmp::Reverse(*shared));
    // Several rows share a code; the ones whose words the log lacks are other mistakes.
    let best = rows.first().map(|(shared, _)| *shared).unwrap_or_default();
    for (_, row) in rows.into_iter().filter(|(shared, _)| shared * 2 > best || best == 0).take(3) {
        let _ = writeln!(out, "Guide: {}", row.trim_matches(['|', ' ']).replace("\\|", "\u{1}").replace(" | ", ": ").replace('\u{1}', "|"));
    }
    if bare && out.lines().count() == 1 {
        let _ = writeln!(out, "`{}` is not a code or diagnostic id with an entry. Pass the whole log instead.", log.trim());
    }
    if report.diagnoses.iter().any(|d| d.id == "unknown") {
        let _ = writeln!(out, "Past investigations: `scion knowledge search <symptom>`.");
    }
    out
}

/// The test helpers of recipe 18, without the example app around them.
fn test_helpers() -> Option<String> {
    let code = section("test")?.code();
    let from = code.find("fn settle(")?;
    let to = code.find("fn adding_counts_the_tap")?;
    Some(format!(
        "## Test it (`tests/app.rs`, no device; whole example: `scion docs --section test`)\n```rust\n{}\n```\n",
        code[from..to].trim_end()
    ))
}

const HEADER: usize = 0;
const UNSUPPORTED: usize = 1;
const FAILURE: usize = 2;
const BASIC: usize = 3;
const RECIPE: usize = 4;
const DEVICE: usize = 5;
const DEVICE_TYPES: usize = 6;
const API: usize = 7;
const TYPES: usize = 8;
const TESTS: usize = 9;

/// Builds the answer. `root` is the project whose own knowledge entries are used too.
///
/// # Errors
/// When the task is empty, or nothing in Scion matches it.
pub fn build(request: &Request, root: Option<&Path>) -> Result<Pack, String> {
    let has_task = !request.task.trim().is_empty();
    if !has_task && request.error.as_deref().unwrap_or_default().trim().is_empty() {
        return Err(format!("nothing to look up\n{USAGE}"));
    }
    if request.budget < MIN_BUDGET {
        return Err(format!("--budget must be at least {MIN_BUDGET} tokens"));
    }
    if api::index().items.is_empty() {
        return Err("this CLI was packaged without an API index".to_string());
    }
    let choice = choose(&request.task);
    if has_task
        && request.error.is_none()
        && choice.sections.is_empty()
        && choice.modules.is_empty()
        && choice.missing.is_empty()
        && choice.symbols.is_empty()
    {
        return Err(format!(
            "no match: nothing in the guide or the API index fits this task (unknown words: {}). \
             Describe the screen in other words, or list the guide with `scion docs --section`",
            choice.unknown.join(", ")
        ));
    }
    let (prose, _) = read_task(&request.task);
    let query = query(&prose);
    let have = |name: &str| request.have.iter().any(|h| h == name);
    let cap = request.budget * BYTES_PER_TOKEN_X10 / 10;
    let mut w = Writer { parts: Vec::new(), left: cap - FOOTER, omitted: Vec::new() };
    let mut pack = Pack { budget: request.budget, unknown: choice.unknown, ..Pack::default() };
    let title: String = request.task.trim().lines().next().unwrap_or("a failure").trim_start_matches(['#', ' ']).chars().take(80).collect();
    w.add(HEADER, format!("# Scion context: {title}\nSignatures, support and recipes come from the framework source; recipes are compiled. `use scion::prelude::*;` covers every name without a path.\n"));

    // What this project has in progress. Without `[sdlc]` there is nothing.
    let stories: Vec<String> = root.map(crate::sdlc::brief).unwrap_or_default().iter().map(|line| format!("- {line}\n")).collect();
    if !stories.is_empty() {
        w.add_lines(HEADER, "## In progress here (docs/sdlc)", &stories, w.left);
    }

    if !choice.missing.is_empty() {
        let lines: Vec<String> = choice.missing.iter().map(|m| missing_text(m)).collect();
        pack.unsupported = choice.missing.iter().map(|m| m.what.to_string()).collect();
        let shown = w.add_lines(UNSUPPORTED, "## Not in Scion", &lines, w.left);
        for m in &choice.missing[shown..] {
            w.omit(m.what.to_string(), 0, "scion plugin search <words>".to_string());
        }
    }
    if let Some(log) = request.error.as_deref().filter(|log| !log.trim().is_empty()) {
        let text = failure_text(log, root);
        let size = text.len();
        // A failure is short by construction, but the budget may be smaller still.
        if !w.add(FAILURE, text) {
            w.omit("the diagnosis".into(), size, "scion diagnose --log <file>".into());
        }
    }

    let mut shown_code = String::new();
    // Device modules: what to declare, then the recipe that fits how the first one answers.
    let mut types: Vec<&'static ApiItem> = Vec::new();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    let mut listed_names: Vec<&'static str> = Vec::new();
    if !choice.modules.is_empty() {
        // One that answers later decides: how its answer reaches the screen is what nobody guesses.
        let calls_back = choice.modules.iter().any(|m| module_items(m, &query).first().is_some_and(|i| i.signature.contains("allback")));
        if !have("native-capabilities")
            && let Some(recipe) = capability_recipe(calls_back)
        {
            let text = format!("## Recipe: native capabilities\n{recipe}");
            let size = text.len();
            if size < w.left * 7 / 10 && w.add(RECIPE, text) {
                shown_code.push_str(&recipe);
            } else {
                w.omit("recipe `native-capabilities`".into(), size, "scion docs --section native-capabilities".into());
            }
        }
        pack.sections.push("native-capabilities".to_string());
        for module in &choice.modules {
            let mut text = format!("## Device: {}\n{}", module.name, module_facts(module));
            for item in module_items(module, &query).into_iter().take(8) {
                if have(short(item)) {
                    continue;
                }
                text.push_str(&api_line(item));
                listed_names.push(short(item));
                types.extend(types_in(item));
            }
            let size = text.len();
            if w.add(DEVICE, text) {
                pack.modules.push(module.name.to_string());
            } else {
                w.omit(format!("device module `{}`", module.name), size, format!("scion docs --task \"{}\"", module.name));
            }
        }
        let shown = names_in(&shown_code);
        let familiar = |name: &str| shown.contains(name) || have(name);
        listed_names.extend(add_types(&mut w, DEVICE_TYPES, std::mem::take(&mut types), &mut seen, &familiar));
    }

    // The closest recipe may use most of the space, all of them together three fifths.
    let recipe_space = w.left * 3 / 5;
    let mut used = 0;
    let mut quoted: Vec<String> = Vec::new();
    for (i, s) in choice.sections.iter().enumerate() {
        pack.sections.push(s.name.to_string());
        if have(s.name) {
            continue;
        }
        let body = if s.name == "motion" { motion_view(s, &query) } else { s.text.to_string() };
        let mentions = quoted_code(&body);
        let text = format!("## Recipe: {}\n{}", s.name, body.split_once('\n').map_or("", |(_, rest)| rest).trim_start());
        let size = text.len();
        // Beside something Scion lacks, a recipe is a guess and only named, unless the task asks for it by name.
        let sure = choice.missing.is_empty() || choice.made.iter().any(|m| m.section == s.name);
        let fits = sure && (used + size <= recipe_space || (i == 0 && size < w.left * 19 / 20));
        if fits && w.add(RECIPE, text) {
            used += size;
            shown_code.push_str(&s.code());
            quoted.extend(mentions);
        } else {
            pack.sections.pop();
            w.omit(format!("recipe `{}` ({})", s.name, s.title), size, format!("scion docs --section {}", s.name));
        }
    }
    // Without a recipe, the shortest compiled example of the best match.
    if shown_code.is_empty()
        && choice.sections.is_empty()
        && let Some(item) = choice.symbols.iter().find(|i| !i.snippet.is_empty())
    {
        let text = format!("## Example ({})\n```rust\n{}\n```\n", item.snippet_source, item.snippet.trim_end());
        if text.len() < recipe_space && w.add(RECIPE, text) {
            shown_code.push_str(&item.snippet);
        }
    }
    let in_code = names_in(&shown_code);

    if has_task && choice.missing.is_empty() && request.budget >= TESTS_FROM && !have("test") && !have("tests") {
        if let Some(text) = test_helpers() {
            let size = text.len();
            if !w.add(TESTS, text) {
                w.omit("test helpers".into(), size, "scion docs --section test".into());
            }
        }
    } else if has_task && !have("test") {
        let size = section("test").map(|s| s.text.len()).unwrap_or_default();
        w.omit("how to test a screen".into(), size, "scion docs --section test".into());
    }

    let told = told(root);
    if has_task && told && nearest_example(&request.task) != "counter" {
        w.add(BASIC, format!("A whole screen from a plan: `scion compose --example {}`, `--schema`.\n", nearest_example(&request.task)));
    }
    if has_task && !told && choice.missing.is_empty() && !have("basics") {
        let lines: Vec<String> = BASICS
            .iter()
            .filter(|name| !in_code.contains(*name) && !have(name))
            .filter_map(|name| names().by_short.get(name))
            .map(|item| format!("{}\n", signature(item)))
            .collect();
        w.add_lines(BASIC, "## Nearly always needed", &lines, w.left);
        // The three measured ways generated screens fail to compile (knowledge 0034). Short, so it
        // fits beside any recipe; a whole screen can be rendered from a plan instead.
        let shape = shape_for(&request.task);
        let size = shape.len();
        if !have("shape") && !w.add(BASIC, shape) {
            w.omit("the three shape rules".into(), size, "scion knowledge show 0034".into());
        }
    }

    // Names the chosen sections only mention, then the names the task's words match.
    let prose_names: Vec<&str> = quoted.iter().flat_map(|quote| names_in(quote)).collect();
    let mentioned = prose_names.iter().copied().filter_map(|name| names().by_short.get(name).copied());
    let familiar = |name: &str| in_code.contains(name) || scaffold_names().contains(name) || have(name);
    let mut candidates: Vec<&'static ApiItem> = Vec::new();
    // The best matches come before what the recipes mention, the weaker ones after.
    let (best, others) = choice.symbols.split_at(choice.symbols.len().min(BEST_SYMBOLS));
    for item in best.iter().copied().chain(mentioned.take(MAX_MENTIONED)).chain(others.iter().copied()) {
        let name = short(item);
        // A variant is shown with its type.
        if item.kind == "variant" {
            let owner = item.path.rsplit_once("::").map_or("", |(owner, _)| owner);
            types.extend(names().types.values().flatten().find(|t| t.path == owner));
        } else if !familiar(name) && !BASICS.contains(&name) && !FAMILIAR.contains(&name) && !candidates.iter().any(|i| i.path == item.path) {
            candidates.push(item);
            // A component is used through its constructor and `mount`.
            let component = match item.kind.as_str() {
                "struct" => name,
                "type" => item.signature.rsplit("= ").next().unwrap_or_default().trim_end_matches(';'),
                _ => continue,
            };
            if names().by_short.contains_key(format!("{component}::mount").as_str()) {
                let calls = ["new", "mount"].map(|call| names().by_short.get(format!("{component}::{call}").as_str()));
                for call in calls.into_iter().flatten().filter(|i| !familiar(short(i))) {
                    if !candidates.iter().any(|i| i.path == call.path) {
                        candidates.push(call);
                    }
                }
            }
        }
    }
    let lines: Vec<String> = candidates.iter().map(|i| api_line(i)).collect();
    // A fifth is kept for the types those signatures need.
    let space = w.left - w.left / 5;
    let shown = w.add_lines(API, "## API", &lines, space);
    if shown < lines.len() {
        let rest: Vec<&str> = candidates[shown..].iter().take(6).map(|i| short(i)).collect();
        let size = lines[shown..].iter().map(String::len).sum();
        w.omit(format!("{} more names ({}, ..)", lines.len() - shown, rest.join(", ")), size, "scion api show <name>".into());
    }
    for item in &candidates[..shown] {
        listed_names.push(short(item));
        types.extend(types_in(item));
    }
    seen.extend(candidates[..shown].iter().map(|i| i.path.as_str()));
    listed_names.extend(add_types(&mut w, TYPES, types, &mut seen, &familiar));

    let basics = names_in_lines(&w.parts, BASIC);
    pack.names = in_code.iter().copied().chain(prose_names).chain(listed_names).chain(basics).map(str::to_string).collect::<BTreeSet<_>>().into_iter().collect();
    finish(w, pack, cap)
}

/// The basic names whose line was written.
fn names_in_lines(parts: &[(usize, String)], place: usize) -> Vec<&'static str> {
    let text: String = parts.iter().filter(|(p, _)| *p == place).map(|(_, t)| t.as_str()).collect();
    BASICS.iter().copied().filter(|name| text.lines().any(|l| l.strip_prefix(name).is_some_and(|r| r.starts_with(['(', '<', ':'])))).collect()
}

/// Adds a line for each type not `seen` or `familiar` yet, and returns the names that fitted.
fn add_types(
    w: &mut Writer,
    place: usize,
    mut types: Vec<&'static ApiItem>,
    seen: &mut BTreeSet<&'static str>,
    familiar: &dyn Fn(&str) -> bool,
) -> Vec<&'static str> {
    // One level: a callback alias also brings what it delivers.
    for alias in types.clone().into_iter().filter(|t| t.kind == "type") {
        types.extend(types_in(alias));
    }
    let lines: Vec<(&'static str, String)> = types
        .into_iter()
        .filter(|t| {
            let same = names().by_short.get(short(t)).is_some_and(|known| known.path == t.path);
            // Without public fields its line would be `new`, which may be listed already.
            let made = seen.contains(format!("{}::new", t.path).as_str());
            !(same && familiar(short(t))) && !made && seen.insert(&t.path)
        })
        .filter_map(|t| type_line(t).map(|line| (short(t), line)))
        .collect();
    let texts: Vec<String> = lines.iter().map(|(_, line)| line.clone()).collect();
    let count = w.add_lines(place, "## Types in those signatures", &texts, w.left);
    lines[..count].iter().map(|(name, _)| *name).collect()
}

/// Puts the parts in reading order and adds what was left out.
fn finish(mut w: Writer, mut pack: Pack, cap: usize) -> Result<Pack, String> {
    w.parts.sort_by_key(|(place, _)| *place);
    let mut out = w.parts.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>().join("\n");
    let mut foot = String::from("\n## Left out\n");
    if !pack.unknown.is_empty() {
        let words: Vec<&str> = pack.unknown.iter().take(6).map(String::as_str).collect();
        let _ = writeln!(foot, "- Neither the guide nor the API has: {}. If one is something a phone can do: `scion plugin search <word>`.", words.join(", "));
    }
    // The pointers to everything else are worth their bytes only when something was left out.
    let always = if w.omitted.is_empty() && pack.unknown.is_empty() {
        ""
    } else {
        "- Rules: `scion docs --section rules`. One name: `scion api show <name>`. Everything: `scion docs --guide`.\n"
    };
    for o in &w.omitted {
        let line = format!("- {} (~{} tokens): `{}`\n", o.what, o.tokens, o.get);
        if out.len() + foot.len() + line.len() + always.len() < cap {
            foot.push_str(&line);
        }
    }
    foot.push_str(always);
    if foot.trim_end() == "## Left out" {
        foot.clear();
    }
    if out.len() + foot.len() <= cap {
        out.push_str(&foot);
    }
    pack.context = out;
    pack.omitted = w.omitted;
    Ok(pack)
}

// --- Command line and MCP ---------------------------------------------------------------------

/// Whether these `scion docs` arguments are for this module.
#[must_use]
pub fn handles(args: &[String]) -> bool {
    args.iter().any(|a| FLAGS.contains(&a.as_str()))
}

/// A `--task` or `--error` value: `-` is standard input, an existing file is read, the rest is text.
fn read_argument(flag: &str, value: &str) -> Result<String, String> {
    if value == "-" {
        let mut bytes = Vec::new();
        std::io::stdin().read_to_end(&mut bytes).map_err(|e| format!("{flag} -: {e}"))?;
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    let path = Path::new(value);
    if path.is_file() {
        let bytes = std::fs::read(path).map_err(|e| format!("{flag} {value}: {e}"))?;
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    // One word with a file extension is a mistyped path, not a task.
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    if !value.contains(char::is_whitespace) && matches!(extension, "md" | "txt" | "log" | "json") {
        return Err(format!("{flag} {value}: no such file"));
    }
    Ok(value.to_string())
}

/// Runs `scion docs --task | --section | --guide | --error`.
///
/// # Errors
/// On a wrong argument, or when nothing matches.
pub fn run(args: &[String]) -> Result<(), String> {
    let mut request = Request::default();
    let (mut as_json, mut guide, mut section) = (false, false, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} takes a value\n{USAGE}"));
        match arg.as_str() {
            "--task" => request.task = read_argument(arg, &value()?)?,
            "--error" => request.error = Some(read_argument(arg, &value()?)?),
            "--budget" => {
                request.budget = value()?.parse().map_err(|_| format!("--budget takes a number of tokens\n{USAGE}"))?;
            }
            "--have" => request.have.extend(value()?.split(',').map(|s| s.trim().to_string())),
            "--section" => section = Some(rest.next().cloned().unwrap_or_default()),
            "--guide" => guide = true,
            "--json" => as_json = true,
            other => return Err(format!("unknown option `{other}`\n{USAGE}")),
        }
    }
    if guide {
        print!("{}", skills::full_guide());
        return Ok(());
    }
    if let Some(names) = section {
        print!("{}", section_text(&names)?);
        return Ok(());
    }
    let root = std::env::current_dir().ok();
    let pack = build(&request, root.as_deref())?;
    if as_json {
        println!("{}", pack.to_json(true));
    } else {
        print!("{}", pack.context);
    }
    Ok(())
}

/// The MCP tool's name.
pub const TOOL: &str = "scion_context";

/// The `tools/list` entry of [`TOOL`].
#[must_use]
pub fn tool_definition() -> Value {
    json!({
        "name": TOOL,
        "description": "What one Scion task needs, within a token budget: the closest compiled recipe, exact signatures, platform limits, test helpers, and what Scion does not have. Call it first, before reading the guide or searching source. Pass `error` to add the fix for a failure.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "task": { "type": "string", "description": "The task in plain words." },
                "budget": { "type": "integer", "minimum": MIN_BUDGET, "description": "Most tokens to return (default 3000)." },
                "error": { "type": "string", "description": "A failure log, error message or code such as E0499." },
                "have": { "type": "array", "items": { "type": "string" }, "description": "Sections and names already in your context, e.g. `form`, `test`, `basics`; they are not repeated." },
                "section": { "type": "string", "description": "Return this guide section instead, e.g. `responsive`." }
            },
            "additionalProperties": false
        }
    })
}

/// Runs [`TOOL`].
///
/// # Errors
/// As [`build`] and [`section_text`].
pub fn call(args: &Value, root: Option<&Path>) -> Result<Value, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    if let Some(name) = text("section") {
        return Ok(json!({ "context": section_text(name)? }));
    }
    let have = args.get("have").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let budget = args.get("budget").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    let request = Request {
        task: text("task").unwrap_or_default().to_string(),
        budget: budget.unwrap_or(DEFAULT_BUDGET),
        error: text("error").map(str::to_string),
        have: have.map(str::to_string).collect(),
    };
    Ok(build(&request, root)?.to_json(false))
}

#[cfg(test)]
mod tests;
