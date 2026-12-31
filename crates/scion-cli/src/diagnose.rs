//! `scion diagnose` — deterministic classification of a development failure.
//!
//! Input is a captured log (cargo, rustc, codesign, NDK, adb, a panic), `cargo
//! --message-format=json` output, or the JSON of `scion check` / `doctor` / `verify`. Output names a
//! root-cause class, the exact lines that matched, a remediation and matching knowledge entries.
//!
//! The rule that matters most: an inferred cause is never presented as fact. [`Verification`] says
//! whether the evidence proves the cause (`verified`), only fits it (`probable`), or matches no
//! known signature (`unknown`, which quotes the first real error and stops). There is no model, no
//! network and no scoring here: the same input always gives the same report.
//!
//! See `docs/SCION_INTELLIGENCE.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::BTreeSet;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::check::LINTS;
use crate::incidents::{Incident, IncidentStore, fingerprint};
use crate::knowledge::{KnowledgeBase, shorten};
use crate::verify::ViolationKind;

// One copy of the rules for what a credential looks like: an app's snapshots and this program's reports
// hide the same things.
pub(crate) use scion_core::secrets::{bare_tokens, mask_secrets, names_a_secret};

const USAGE: &str = "usage: scion diagnose [--log <file>|-] [--json] [--full] [--save] [--root <dir>]
Reads a captured failure (default: stdin) and classifies it. Accepts plain logs, cargo
--message-format=json output, and the --json output of scion check, doctor and verify.
--full lifts the three-diagnosis / three-evidence-line limit.
--save also keeps each diagnosis shown as a local, unverified incident (`scion knowledge incidents`).";

/// Diagnoses and evidence lines shown without `--full`.
const COMPACT: usize = 3;

/// Root-cause class of a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// The app's own logic, tests or a Scion guardrail it breaks.
    ApplicationSource,
    /// Code inside a Scion framework crate.
    FrameworkInternals,
    /// The Rust compiler rejected application code.
    RustCompilation,
    /// Native linking, manifests, or host/platform glue.
    NativePlatformIntegration,
    /// Cargo could not resolve, or a crate does not provide what was asked of it.
    DependencyIncompatibility,
    /// Artifacts on disk are missing, stale or damaged.
    BuildArtifactCorruption,
    /// Two builds interfering with each other.
    ConcurrentCompilation,
    /// Geometry findings: overflow, overlap, truncation.
    LayoutConstraints,
    /// The motion engine.
    MotionRuntime,
    /// The OS refused access.
    Permissions,
    /// A toolchain, SDK, target or host resource is missing.
    SdkConfiguration,
    /// Signing, provisioning, devices and store gates.
    SigningDeployment,
    /// An API that Scion does not have.
    UnsupportedApi,
    /// No signature matched.
    Unknown,
}

/// How far the evidence supports the stated cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// The matched lines themselves state or prove the cause.
    Verified,
    /// The matched lines fit the cause but would also fit another one.
    Probable,
    /// No known signature; no cause is claimed.
    Unknown,
}

/// Whose code the failure is located in, from its path or crate name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The app being built.
    Application,
    /// A Scion framework crate.
    Framework,
    /// A third-party crate.
    Dependency,
    /// The Rust standard library or toolchain.
    Toolchain,
    /// The input does not say.
    Unknown,
}

/// A source position quoted by the failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Location {
    /// Path exactly as printed.
    pub file: String,
    /// 1-based line, when printed.
    pub line: Option<u32>,
    /// Column, when printed.
    pub column: Option<u32>,
}

/// One matched line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Evidence {
    /// 1-based line in the input (absent for a field of a JSON report).
    pub line: Option<usize>,
    /// The line itself.
    pub text: String,
}

/// One classified failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diagnosis {
    /// Stable diagnostic id, e.g. `build.cargo-race` or `rustc.E0499`.
    pub id: String,
    /// Root-cause class.
    pub class: Class,
    /// Part of the toolchain or framework involved.
    pub subsystem: String,
    /// How far the evidence supports `cause`.
    pub status: Verification,
    /// Whose code it is located in.
    pub origin: Origin,
    /// Source position, when the failure prints one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    /// The exact lines that matched.
    pub evidence: Vec<Evidence>,
    /// What went wrong, worded no more strongly than `status` allows.
    pub cause: String,
    /// What to do next.
    pub remediation: String,
    /// For a `probable` cause, how to confirm or rule it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    /// Real names to use instead, taken from the compiler's own suggestions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<String>,
    /// The test that covers this failure, or the failing test itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regression_test: Option<String>,
    /// Matching knowledge entries (`scion knowledge show <id>`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub knowledge: Vec<String>,
    /// How many times it occurred in the input.
    pub occurrences: usize,
}

/// Result of diagnosing one input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiagnoseReport {
    /// Version of this output shape.
    pub schema_version: u32,
    /// Status of the first diagnosis.
    pub status: Verification,
    /// Classified failures: recognised ones first, then unrecognised, each in input order.
    pub diagnoses: Vec<Diagnosis>,
    /// Diagnoses left out by [`DiagnoseReport::compact`].
    pub omitted: usize,
}

impl DiagnoseReport {
    /// Trims the report for a small context window: three diagnoses, three short evidence lines.
    #[must_use]
    pub fn compact(mut self) -> Self {
        self.omitted += self.diagnoses.len().saturating_sub(COMPACT);
        self.diagnoses.truncate(COMPACT);
        for d in &mut self.diagnoses {
            d.cause = shorten(&d.cause, 600);
            d.remediation = shorten(&d.remediation, 600);
            if let Some(at) = &mut d.location {
                at.file = shorten(&at.file, 300);
            }
            if let Some(test) = &mut d.regression_test {
                *test = shorten(test, 200);
            }
            d.evidence.truncate(COMPACT);
            for e in &mut d.evidence {
                e.text = shorten(&e.text, 200);
            }
        }
        self
    }
}

/// Looks up real API names near a missing one.
pub type NameLookup<'a> = &'a dyn Fn(&str) -> Vec<String>;

/// Classifies `input`, naming real APIs from the source-backed index where the compiler suggests none.
pub fn diagnose(input: &str) -> DiagnoseReport {
    diagnose_with(input, &misspelled)
}

/// Real APIs spelled almost like `name`. `nearest_names` also matches on meaning, which suits a
/// search but would send a fix after an unrelated item here.
fn misspelled(name: &str) -> Vec<String> {
    let wanted = name.to_lowercase();
    let mut near = crate::api::nearest_names(name, 10);
    near.retain(|path| {
        let last = path.rsplit("::").next().unwrap_or(path).to_lowercase();
        crate::api::edit_distance(&wanted, &last) * 5 <= wanted.chars().count()
    });
    near.truncate(3);
    near
}

/// Classifies `input`, asking `nearest` for names when the compiler suggests none.
pub fn diagnose_with(input: &str, nearest: NameLookup<'_>) -> DiagnoseReport {
    let input = &mask_secrets(input);
    let mut found = match serde_json::from_str::<Value>(input.trim()) {
        Ok(doc) if doc.get("reason").is_none() && doc.is_object() => from_report(&doc),
        _ => from_log(input),
    };
    if found.is_empty() {
        found.push(unrecognised(input));
    }
    let mut merged: Vec<Diagnosis> = Vec::new();
    for d in found {
        match merged.iter_mut().find(|m| same_failure(m, &d)) {
            Some(same) => same.occurrences += d.occurrences,
            None => merged.push(d),
        }
    }
    // Cargo prints a sweep before the run's own failure, but nothing in the log ties the two.
    merged.sort_by_key(|d| {
        let line = d.evidence.first().and_then(|e| e.line).unwrap_or_default();
        (d.status == Verification::Unknown, d.id == "build.gc-sweep", line)
    });
    for d in &mut merged {
        // A diagnosis built outside the signature table names its own entries.
        if d.knowledge.is_empty() {
            d.knowledge = knowledge_for(&d.id).iter().map(ToString::to_string).collect();
        }
        if d.class == Class::UnsupportedApi && d.suggestions.is_empty() {
            let missing = d
                .evidence
                .first()
                .and_then(|e| backticked(&e.text).first().map(ToString::to_string));
            let missing = missing.filter(|name| name.len() <= MAX_NAME);
            d.suggestions = missing.map(|name| nearest(&name)).unwrap_or_default();
        }
    }
    let status = merged.first().map_or(Verification::Unknown, |d| d.status);
    DiagnoseReport { schema_version: 1, status, diagnoses: merged, omitted: 0 }
}

/// Causes that stop many steps of one run, so every occurrence is the same failure.
const RUN_WIDE: &[&str] = &[
    "build.cargo-race",
    "build.lock-wait",
    "build.gc-sweep",
    "host.disk-full",
];

/// Whether two diagnoses report one failure. Without a location, the quoted lines tell two apart;
/// a finding of a JSON report has no line and is counted per kind.
fn same_failure(a: &Diagnosis, b: &Diagnosis) -> bool {
    a.id == b.id
        && a.location == b.location
        && a.id != UNKNOWN_ID
        && (a.location.is_some()
            || RUN_WIDE.contains(&a.id.as_str())
            || a.evidence.iter().all(|e| e.line.is_none())
            || a.evidence
                .iter()
                .map(|e| &e.text)
                .eq(b.evidence.iter().map(|e| &e.text)))
}

/// Adds entries that declare one of the reported ids in their own `diagnostics` list, or were
/// recorded from the same failure.
pub fn link_knowledge(report: &mut DiagnoseReport, kb: &KnowledgeBase) {
    for d in &mut report.diagnoses {
        for id in kb.declaring(&d.id) {
            if !d.knowledge.contains(&id) {
                d.knowledge.push(id);
            }
        }
        // An entry recorded from this very failure is the best lead there is.
        for id in kb.with_incident(&fingerprint(d)) {
            d.knowledge.retain(|known| *known != id);
            d.knowledge.insert(0, id);
        }
    }
}

/// A failure's diagnosis with the knowledge that explains it: what every command that sees a
/// failure (`check`, `dev`, `diagnose`, `docs --task --error`, the MCP tools) hands on. The report
/// is compact; the cards are the entries' corrections with their verification, never applied.
#[derive(Clone, Debug, Serialize)]
pub struct Retrieval {
    /// The compact report.
    pub report: DiagnoseReport,
    /// One card per entry the diagnoses name, each once.
    pub knowledge: Vec<crate::knowledge::Card>,
}

impl Retrieval {
    /// Text for a terminal or a log: the report, then the cards.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = render(&self.report);
        if !self.knowledge.is_empty() {
            out.push('\n');
            out.push_str(&crate::knowledge::render_cards(&self.knowledge));
        }
        out
    }

    /// Whether anything was recognised.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.report.diagnoses.iter().all(|d| d.id == "unknown")
    }
}

/// Diagnoses `log` and retrieves the knowledge for it from the bundled entries plus the project's
/// at `root`. Deterministic; reads only `ai/knowledge`.
#[must_use]
pub fn retrieve(log: &str, root: Option<&Path>) -> Retrieval {
    let kb = crate::knowledge::KnowledgeBase::load(root);
    let mut report = diagnose(log);
    link_knowledge(&mut report, &kb);
    let report = report.compact();
    let ids: Vec<String> = report.diagnoses.iter().flat_map(|d| d.knowledge.iter().cloned()).collect();
    let knowledge = kb.cards_for(&ids);
    Retrieval { report, knowledge }
}

/// Knowledge entries that explain a diagnostic id.
pub fn knowledge_for(id: &str) -> &'static [&'static str] {
    SIGNATURES.iter().find(|s| s.id == id).map(|s| s.knowledge).unwrap_or_default()
}

// --- Signature table ---------------------------------------------------------------------------

/// A known failure text.
///
/// `needles` must appear in order, on one line or on following lines of the same error block (or
/// within [`WINDOW`] lines of free text). A leading `^` anchors a needle to the start of the line,
/// after any `error:` prefix.
#[derive(Clone, Copy, Debug)]
pub struct Signature {
    /// Diagnostic id.
    pub id: &'static str,
    /// Root-cause class.
    pub class: Class,
    /// Subsystem label.
    pub subsystem: &'static str,
    /// What a match establishes.
    pub status: Verification,
    /// Ordered texts that must appear.
    pub needles: &'static [&'static str],
    /// Stated cause.
    pub cause: &'static str,
    /// Next step.
    pub fix: &'static str,
    /// How to confirm a probable cause.
    pub confirm: Option<&'static str>,
    /// Knowledge entries that explain it.
    pub knowledge: &'static [&'static str],
    /// Test covering the underlying defect.
    pub regression_test: Option<&'static str>,
    /// Reported only when nothing else explains the input.
    pub fallback: bool,
}

/// Lines a multi-line signature may span outside an error block.
const WINDOW: usize = 12;

const BASE: Signature = Signature {
    id: "",
    class: Class::Unknown,
    subsystem: "",
    status: Verification::Verified,
    needles: &[],
    cause: "",
    fix: "",
    confirm: None,
    knowledge: &[],
    regression_test: None,
    fallback: false,
};

const ARTIFACTS: &[&str] = &["0001-build-artifact-lifecycle"];
const MOTION: &[&str] = &["0002-cross-platform-motion-runtime"];

/// Every known failure text, most specific first: a line claimed by one signature is not offered
/// to the next. Several rows may share an id when tools word the same failure differently.
pub const SIGNATURES: &[Signature] = &[
    // The ways application code written from memory goes wrong (0034): named first, so the
    // correction comes with the compiler's words.
    Signature {
        id: "app.signal-value-dereferenced",
        class: Class::RustCompilation,
        subsystem: "app",
        status: Verification::Probable,
        needles: &["cannot be dereferenced"],
        cause: "In Scion code this is nearly always `*signal.get()`: `Signal::get()` returns the value itself (a copy or clone), not a reference, and the code put `*` in front of it.",
        fix: "Drop the `*`: `score.get() > best.get()`, `best.set(score.get_untracked())`. Only inside `update(|n| ..)` is `n` a `&mut T`, so `*n += 1` belongs there and nowhere else.",
        confirm: Some("Look at the quoted line: the dereferenced expression ends in `.get()` or `.get_untracked()` on a signal. If it is something else, the general E0614 explanation applies."),
        knowledge: &["0034-local-model-failure-mechanisms"],
        regression_test: Some("compose::tests::the_known_model_mistakes_are_refused_before_the_compiler"),
        ..BASE
    },
    Signature {
        id: "app.cx-inside-closure",
        class: Class::RustCompilation,
        subsystem: "app",
        status: Verification::Verified,
        needles: &["cannot move out of `cx` because it is borrowed"],
        cause: "A handler or reactive closure uses `cx`. `cx` is the mutable borrow that builds the tree and lives only while it is built; a closure runs later and can capture only `Copy` signals.",
        fix: "Create state before the tree (`let count = cx.use_state(0i32);`) and set or read the signal inside the closure. Text that follows state is `cx.reactive_text(move || ..)` placed in the tree, never created inside a handler. `scion compose` renders this shape.",
        knowledge: &["0034-local-model-failure-mechanisms"],
        regression_test: Some("compose::tests::the_known_model_mistakes_are_refused_before_the_compiler"),
        ..BASE
    },
    Signature {
        id: "app.cx-inside-closure",
        class: Class::RustCompilation,
        subsystem: "app",
        status: Verification::Verified,
        needles: &["`cx` escapes the closure body here"],
        cause: "A closure that outlives the build (a handler, a reactive patch, a derived value) holds `cx`, which lives only while the tree is built.",
        fix: "Capture signals, not `cx`: create every signal before the tree and let the closure `move` them in. `scion compose` renders this shape.",
        knowledge: &["0034-local-model-failure-mechanisms"],
        regression_test: Some("compose::tests::the_known_model_mistakes_are_refused_before_the_compiler"),
        ..BASE
    },
    Signature {
        id: "app.handler-name",
        class: Class::RustCompilation,
        subsystem: "app",
        status: Verification::Verified,
        needles: &["no method named `on_click` found for struct `scion::prelude::NodeBuilder"],
        cause: "Scion's tap handler is `on_tap`. `on_click` does not exist, and rustc's nearest name (`on_link`) is not it.",
        fix: "`.on_tap(move || ..)`; the closure takes no argument. A long press is `.on_long_press`; a text change is a `Signal<String>` bound through `cx.text_input(signal)`.",
        knowledge: &["0034-local-model-failure-mechanisms"],
        regression_test: Some("compose::tests::the_known_model_mistakes_are_refused_before_the_compiler"),
        ..BASE
    },
    Signature {
        id: "app.handler-name",
        class: Class::RustCompilation,
        subsystem: "app",
        status: Verification::Verified,
        needles: &["no method named `on_press` found for struct `scion::prelude::NodeBuilder"],
        cause: "Scion's tap handler is `on_tap`. `on_press` does not exist, and rustc's nearest name (`on_long_press`) changes the gesture.",
        fix: "`.on_tap(move || ..)`; the closure takes no argument.",
        knowledge: &["0034-local-model-failure-mechanisms"],
        regression_test: Some("compose::tests::the_known_model_mistakes_are_refused_before_the_compiler"),
        ..BASE
    },
    Signature {
        id: "app.cx-borrowed-twice",
        class: Class::RustCompilation,
        subsystem: "app",
        status: Verification::Verified,
        needles: &["cannot borrow `*cx` as mutable more than once at a time"],
        cause: "Two builder calls on `cx` are alive at once: a hook or builder was written inside another call's arguments (`cx.text_input(cx.use_state(..))`), or two builders were kept in variables and used later.",
        fix: "One `cx` call per statement: `let name = cx.use_state(String::new());` on its own line, then `cx.text_input(name)`. Finish a builder chain before starting the next node.",
        ..BASE
    },
    Signature {
        id: "build.out-dir-missing",
        class: Class::BuildArtifactCorruption,
        subsystem: "cargo",
        status: Verification::Probable,
        needles: &["^couldn't read `", "/build/", "/out/", "No such file or directory (os error 2)"],
        cause: "rustc or rustdoc was given a build-script output directory (`OUT_DIR`) that does not exist: something removed it after Cargo had planned the build. Scion's hourly cleanup did this when a test run by `cargo test` built the same workspace through an older Scion.",
        fix: "Run the same command again; Cargo then runs the build script and the file appears. If it repeats with the current Scion, look for another process that cleans the build directory while Cargo runs.",
        confirm: Some("Run the same command once more. If it passes without any source change, the build directory was incomplete, not the code."),
        knowledge: &["0035-doctest-out-dir-missing"],
        regression_test: Some("storage_tests::a_scion_that_a_test_starts_leaves_the_build_of_the_cargo_running_it"),
        ..BASE
    },
    Signature {
        id: "android.jni-export-missing",
        class: Class::NativePlatformIntegration,
        subsystem: "android",
        status: Verification::Verified,
        needles: &["UnsatisfiedLinkError: No implementation found for", "dev.scion.runner.ScionHost.native"],
        cause: "The runner called a native method the app's library does not export. The library was built without that entry point (a `#[cfg]` or feature left it out, or an old library was packaged); the app dies at the first call.",
        fix: "Build and package again with the current framework; `scion ship` refuses such a library (SCION024) and `scripts/package-android-apk.sh` checks the exports. If it persists, the framework's `jni_bridge.rs` lost the entry point: report it with the method name.",
        confirm: None,
        knowledge: &["0032-dangling-cfg-dropped-a-jni-export"],
        regression_test: Some("release_audit::tests::a_library_without_the_runners_natives_is_refused"),
        ..BASE
    },
    Signature {
        id: "build.cargo-race",
        class: Class::ConcurrentCompilation,
        subsystem: "cargo",
        status: Verification::Probable,
        needles: &["^test failed, to rerun", "could not execute process", "(never executed)", "No such file or directory (os error 2)"],
        cause: "Cargo linked a test binary that was gone when it tried to run it, so no test ran. The one cause reproduced so far is the Cargo fork's `build.gc`, run by a build of another project, deleting this one's artifacts.",
        fix: "Set `enabled = false` under `[build.gc]` in `.cargo/config.toml`, and `CARGO_BUILD_GC_ENABLED = \"false\"` under `[env]` so builds started by tests inherit it. Then re-run the tests, through `scion build-lock run -- <command>` if other Scion builds or cleanups may run.",
        confirm: Some("Re-run the same tests with `CARGO_BUILD_GC_ENABLED=false`. If the failure stops, automatic cleanup is the likely cause; if it continues, something else deletes artifacts."),
        knowledge: &["0003-atomic-build-coordination"],
        regression_test: Some("build_lock_tests::many_processes_never_overlap"),
        ..BASE
    },
    Signature {
        id: "toolchain.wrapper-missing",
        class: Class::SdkConfiguration,
        subsystem: "cargo",
        needles: &["^could not execute process", "rustc -vV`", "(never executed)", "No such file or directory (os error 2)"],
        cause: "Cargo could not start the compiler or the wrapper named in the message: that program does not exist.",
        fix: "Check RUSTC_WRAPPER, RUSTC and `build.rustc-wrapper`, then install the named program or unset the setting.",
        ..BASE
    },
    Signature {
        id: "permissions.not-executable",
        class: Class::Permissions,
        subsystem: "filesystem",
        needles: &["could not execute process", "(never executed)", "Permission denied (os error 13)"],
        cause: "The OS refused to execute the program named in the message. It exists but is not runnable.",
        fix: "Restore its execute permission, or rebuild it. This is not the missing-binary cargo race.",
        ..BASE
    },
    Signature {
        id: "permissions.denied",
        class: Class::Permissions,
        subsystem: "filesystem",
        needles: &["Permission denied (os error 13)"],
        cause: "The OS refused access to a path this command needs.",
        fix: "Check the owner and mode of the path in the message. Do not re-run the build as root: that leaves root-owned artifacts behind.",
        ..BASE
    },
    Signature {
        id: "permissions.denied",
        class: Class::Permissions,
        subsystem: "filesystem",
        needles: &["Operation not permitted (os error 1)"],
        cause: "The OS refused an operation this command needs.",
        fix: "Check the owner and mode of the path in the message and, on macOS, the terminal's privacy permissions.",
        ..BASE
    },
    Signature {
        id: "host.disk-full",
        class: Class::SdkConfiguration,
        subsystem: "host",
        needles: &["No space left on device (os error 28)"],
        cause: "The disk holding the build output is full.",
        fix: "Run `scion storage inspect`, then `scion storage clean --build` and, if that is not enough, `--cargo`. Do not delete `shared-deps` or the cargo registry.",
        knowledge: ARTIFACTS,
        ..BASE
    },
    Signature {
        id: "host.disk-full",
        class: Class::SdkConfiguration,
        subsystem: "host",
        needles: &["^linking with `", "No space left on device"],
        cause: "The disk holding the build output is full.",
        fix: "Run `scion storage inspect`, then `scion storage clean --build` and, if that is not enough, `--cargo`. Do not delete `shared-deps` or the cargo registry.",
        knowledge: ARTIFACTS,
        ..BASE
    },
    Signature {
        id: "host.disk-full",
        class: Class::SdkConfiguration,
        subsystem: "host",
        needles: &["LLVM ERROR: ", "No space left on device"],
        cause: "The disk holding the build output is full.",
        fix: "Run `scion storage inspect`, then `scion storage clean --build` and, if that is not enough, `--cargo`. Do not delete `shared-deps` or the cargo registry.",
        knowledge: ARTIFACTS,
        ..BASE
    },
    Signature {
        id: "host.disk-full",
        class: Class::SdkConfiguration,
        subsystem: "host",
        needles: &["java.io.IOException: No space left on device"],
        cause: "The disk holding the build output is full.",
        fix: "Run `scion storage inspect`, then `scion storage clean --build` and, if that is not enough, `--cargo`. Do not delete `shared-deps` or the cargo registry.",
        knowledge: ARTIFACTS,
        ..BASE
    },
    Signature {
        id: "build.gc-sweep",
        class: Class::BuildArtifactCorruption,
        subsystem: "cargo",
        needles: &["Cleaned ", " stale build units", "build.gc"],
        cause: "The cargo fork's automatic garbage collection deleted build units, which can belong to other targets.",
        fix: "Set `[build.gc] enabled = false` in `.cargo/config.toml` and bound disk use with `scion storage clean --cargo`.",
        knowledge: ARTIFACTS,
        regression_test: Some("storage::tests::gc_disabled_detected_as_table_and_dotted_key"),
        ..BASE
    },
    Signature {
        id: "build.corrupt-artifact",
        class: Class::BuildArtifactCorruption,
        subsystem: "rustc",
        needles: &["^found invalid metadata files for crate"],
        cause: "A compiled dependency on disk is damaged or truncated.",
        fix: "Rebuild just that crate: `cargo clean -p <crate>`, then build again with nothing else running.",
        knowledge: ARTIFACTS,
        ..BASE
    },
    Signature {
        id: "build.stale-artifact",
        class: Class::BuildArtifactCorruption,
        subsystem: "rustc",
        needles: &["^found crate `", "compiled by an incompatible version of rustc"],
        cause: "A compiled dependency was produced by a different compiler version.",
        fix: "Run `cargo clean -p <crate>` and rebuild with the current toolchain.",
        knowledge: ARTIFACTS,
        ..BASE
    },
    Signature {
        id: "toolchain.target-missing",
        class: Class::SdkConfiguration,
        subsystem: "rustup",
        needles: &["^can't find crate for `", "target may not be installed"],
        cause: "The Rust standard library for the requested target is not installed.",
        fix: "Install it with the `rustup target add <target>` command quoted in the message; `scion doctor` lists every target Scion needs.",
        ..BASE
    },
    Signature {
        id: "toolchain.target-unknown",
        class: Class::SdkConfiguration,
        subsystem: "rustc",
        needles: &["could not find specification for target"],
        cause: "The requested target triple does not exist.",
        fix: "Use a real triple: `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `aarch64-linux-android` or `wasm32-unknown-unknown`.",
        ..BASE
    },
    Signature {
        id: "android.ndk-linker-missing",
        class: Class::SdkConfiguration,
        subsystem: "android-ndk",
        needles: &["^linker `", "linux-android", "` not found"],
        cause: "The NDK linker configured for this Android target is not on PATH.",
        fix: "Point CARGO_TARGET_<TRIPLE>_LINKER at the absolute NDK clang path, or build through `scion dev` / `scion ship`, which locate the NDK. `scion doctor` checks `android:ndk`.",
        ..BASE
    },
    Signature {
        id: "native.linker-missing",
        class: Class::SdkConfiguration,
        subsystem: "linker",
        needles: &["^linker `", "` not found"],
        cause: "The linker named in the message is not installed or not on PATH.",
        fix: "Install it (on macOS: `xcode-select --install`), or correct the `linker` setting for this target.",
        ..BASE
    },
    Signature {
        id: "android.host-linker-used",
        class: Class::SdkConfiguration,
        subsystem: "android-ndk",
        needles: &["^linking with `cc` failed", "linux-android"],
        cause: "The host `cc` was asked to link an Android library: no NDK linker is configured for this target.",
        fix: "Build through `scion dev` / `scion ship`, or set CARGO_TARGET_<TRIPLE>_LINKER to the NDK clang.",
        ..BASE
    },
    Signature {
        id: "native.undefined-symbol",
        class: Class::NativePlatformIntegration,
        subsystem: "linker",
        needles: &[
            "^linking with `",
            "Undefined symbols for architecture",
            "\", referenced from:",
        ],
        cause: "The linker found no definition for the symbols it lists.",
        fix: "Link the framework or library that defines the symbol, or remove the `extern` declaration. For an SDK module, enable it with `scion add <module>`.",
        ..BASE
    },
    Signature {
        id: "native.undefined-symbol",
        class: Class::NativePlatformIntegration,
        subsystem: "linker",
        needles: &["^linking with `", "Undefined symbols for architecture"],
        cause: "The linker found no definition for the symbols it lists.",
        fix: "Link the framework or library that defines the symbol, or remove the `extern` declaration. For an SDK module, enable it with `scion add <module>`.",
        ..BASE
    },
    Signature {
        id: "native.undefined-symbol",
        class: Class::NativePlatformIntegration,
        subsystem: "linker",
        needles: &["^linking with `", "undefined symbol:"],
        cause: "The linker found no definition for the symbols it lists.",
        fix: "Link the library that defines the symbol, or remove the `extern` declaration.",
        ..BASE
    },
    Signature {
        id: "native.link-failed",
        class: Class::NativePlatformIntegration,
        subsystem: "linker",
        status: Verification::Probable,
        needles: &["^linking with `", "failed"],
        cause: "The native link step failed for a reason this tool does not recognise.",
        fix: "Read the linker's own message in the last `= note:` of the block.",
        confirm: Some("Re-run with `--verbose` and run the printed linker command by hand."),
        ..BASE
    },
    Signature {
        id: "android.manifest-invalid",
        class: Class::NativePlatformIntegration,
        subsystem: "aapt2",
        needles: &["AndroidManifest.xml:", ": error: "],
        cause: "aapt2 rejected the Android manifest at the quoted line.",
        fix: "Correct that line; for a Scion app, fix the source in `scion.toml` rather than the generated manifest.",
        ..BASE
    },
    Signature {
        id: "web.missing-host-import",
        class: Class::NativePlatformIntegration,
        subsystem: "web-loader",
        needles: &["LinkError", "host_net"],
        cause: "The browser loader does not provide the `scion_host.host_net` import the guest links against. Loaders generated by older versions omit it.",
        fix: "Rebuild the web bundle so the loader is regenerated.",
        knowledge: MOTION,
        regression_test: Some("web_tests::the_generated_loader_is_valid_javascript"),
        ..BASE
    },
    Signature {
        id: "web.missing-host-import",
        class: Class::NativePlatformIntegration,
        subsystem: "web-loader",
        needles: &["LinkError", "host_storage"],
        cause: "The browser loader does not provide the `scion_host.host_storage` import the guest links against. Loaders generated by older versions omit it.",
        fix: "Rebuild the web bundle so the loader is regenerated.",
        knowledge: MOTION,
        regression_test: Some("web_tests::the_generated_loader_is_valid_javascript"),
        ..BASE
    },
    Signature {
        id: "web.missing-host-import",
        class: Class::NativePlatformIntegration,
        subsystem: "web-loader",
        needles: &["This Scion build needs host imports the browser shell does not provide"],
        cause: "The guest imports host functions the browser loader does not provide; the message names them.",
        fix: "Rebuild the web bundle with a CLI of the same version as the framework.",
        knowledge: MOTION,
        regression_test: Some("web_tests::the_generated_loader_is_valid_javascript"),
        ..BASE
    },
    Signature {
        id: "signing.no-identity",
        class: Class::SigningDeployment,
        subsystem: "codesign",
        needles: &[": no identity found"],
        cause: "The keychain has no signing identity with the requested name.",
        fix: "List identities with `security find-identity -v -p codesigning`, or pass `--p12` and `--profile`.",
        ..BASE
    },
    Signature {
        id: "signing.unsigned",
        class: Class::SigningDeployment,
        subsystem: "codesign",
        needles: &["code object is not signed at all"],
        cause: "The binary carries no signature.",
        fix: "Sign it before installing: `scion deploy --ios` signs as part of the deploy.",
        ..BASE
    },
    Signature {
        id: "signing.profile-mismatch",
        class: Class::SigningDeployment,
        subsystem: "provisioning",
        needles: &["bundle identifier '", "does not match provisioning profile"],
        cause: "The app's bundle identifier is not covered by the provisioning profile.",
        fix: "Pass a matching `--bundle-id`, or a profile issued for this identifier.",
        ..BASE
    },
    Signature {
        id: "signing.profile-mismatch",
        class: Class::SigningDeployment,
        subsystem: "provisioning",
        needles: &["CFBundleIdentifier '", "does not match provisioning profile"],
        cause: "The identifier in the app's Info.plist is not covered by the provisioning profile.",
        fix: "Pass a matching `--bundle-id`, or a profile issued for this identifier.",
        ..BASE
    },
    Signature {
        id: "signing.identity-unreadable",
        class: Class::SigningDeployment,
        subsystem: "provisioning",
        status: Verification::Probable,
        needles: &["failed to parse PKCS#12 identity"],
        cause: "The .p12 signing identity could not be opened, most often because of a wrong password.",
        fix: "Check the password, then re-export the identity from Keychain Access if it still fails.",
        confirm: Some("`openssl pkcs12 -info -in <file> -noout` separates a wrong password from a damaged file."),
        ..BASE
    },
    Signature {
        id: "signing.missing-credential",
        class: Class::SigningDeployment,
        subsystem: "provisioning",
        needles: &["^missing --p12 <path>"],
        cause: "Signing was requested without an identity.",
        fix: "Pass `--p12 <file>` and `--profile <file>`.",
        ..BASE
    },
    Signature {
        id: "signing.missing-credential",
        class: Class::SigningDeployment,
        subsystem: "provisioning",
        needles: &["^missing --profile <path>"],
        cause: "Signing was requested without a provisioning profile.",
        fix: "Pass `--profile <file>.mobileprovision`.",
        ..BASE
    },
    Signature {
        id: "signing.missing-credential",
        class: Class::SigningDeployment,
        subsystem: "app-store-connect",
        needles: &["missing ASC_", " environment variable"],
        cause: "An App Store Connect credential is not set.",
        fix: "Export the variable named in the message.",
        ..BASE
    },
    Signature {
        id: "signing.keystore-unreadable",
        class: Class::SigningDeployment,
        subsystem: "apksigner",
        needles: &["Failed to load signer \"", "(No such file or directory)"],
        cause: "The Android keystore named in the message does not exist.",
        fix: "Correct the keystore path.",
        ..BASE
    },
    Signature {
        id: "signing.apk-malformed",
        class: Class::SigningDeployment,
        subsystem: "apksigner",
        needles: &["Malformed APK: not a ZIP archive"],
        cause: "The file given to apksigner is not an APK.",
        fix: "Rebuild the package; an interrupted build leaves a truncated file.",
        ..BASE
    },
    Signature {
        id: "deploy.store-guideline",
        class: Class::SigningDeployment,
        subsystem: "release-audit",
        needles: &["App Store Guideline 2.5.2 release audit failed"],
        cause: "The release binary links an interpreter or dynamic code loader, which the store gate refuses.",
        fix: "Ship the AOT app package, not a development host. The gate is an acceptance criterion: do not bypass it.",
        ..BASE
    },
    Signature {
        id: "deploy.release-binary",
        class: Class::SigningDeployment,
        subsystem: "release-audit",
        needles: &["^store preflight failed: ", "SCION016: "],
        cause: "A binary in the package holds an interpreter, a code loader or the DevTools server, or could not be inspected.",
        fix: "Find what adds it: the `ota`, `hot-reload` and `devtools` features, or a dependency. Then build again. Do not bypass the audit.",
        knowledge: &["0011-release-evidence-names-its-binary"],
        ..BASE
    },
    Signature {
        id: "deploy.release-binary-ios",
        class: Class::SigningDeployment,
        subsystem: "release-audit",
        needles: &["guideline 2.5.2 (SCION016)"],
        cause: "A binary in the app holds an interpreter, a code loader or the DevTools server.",
        fix: "Find what adds it: the `ota`, `hot-reload` and `devtools` features, or a dependency. Then build again. Do not bypass the audit.",
        knowledge: &["0011-release-evidence-names-its-binary"],
        ..BASE
    },
    Signature {
        id: "deploy.no-device",
        class: Class::SigningDeployment,
        subsystem: "device",
        needles: &["^No devices are booted."],
        cause: "No iOS Simulator is running.",
        fix: "Boot one, or target a physical device; `scion devices --ios` lists what is available.",
        ..BASE
    },
    Signature {
        id: "deploy.no-device",
        class: Class::SigningDeployment,
        subsystem: "device",
        needles: &["The specified device was not found"],
        cause: "The requested iOS device is not connected or not paired.",
        fix: "Check the cable, pairing and identifier; `scion devices --ios` lists what is available.",
        ..BASE
    },
    Signature {
        id: "deploy.no-device",
        class: Class::SigningDeployment,
        subsystem: "device",
        needles: &["adb: no devices", " found"],
        cause: "adb sees no Android device or emulator.",
        fix: "Connect a device with USB debugging enabled, or start an emulator; `adb devices` must list it.",
        ..BASE
    },
    Signature {
        id: "sdk.apple-sdk-missing",
        class: Class::SdkConfiguration,
        subsystem: "xcode",
        needles: &["SDK \"", "\" cannot be located"],
        cause: "The active Xcode installation has no SDK with that name.",
        fix: "List SDKs with `xcodebuild -showsdks`, and check `xcode-select -p`.",
        ..BASE
    },
    Signature {
        id: "sdk.android-home-missing",
        class: Class::SdkConfiguration,
        subsystem: "android-sdk",
        needles: &["ANDROID_HOME not found"],
        cause: "The Android SDK location is not configured.",
        fix: "Install the SDK and export ANDROID_HOME; `scion doctor` checks it.",
        ..BASE
    },
    Signature {
        id: "android.ndk-linker-missing",
        class: Class::SdkConfiguration,
        subsystem: "android-ndk",
        needles: &["Android NDK clang linker not found for ABI"],
        cause: "No NDK clang was found for the requested ABI.",
        fix: "Install an NDK through the SDK manager; `scion doctor` checks `android:ndk`.",
        ..BASE
    },
    Signature {
        id: "deps.version-unavailable",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["^failed to select a version for the requirement"],
        cause: "No available release of the crate satisfies the version requirement.",
        fix: "Use a version from the `candidate versions` line. If the log mentions offline mode, a newer release may only be missing from the local index.",
        ..BASE
    },
    Signature {
        id: "deps.unknown-feature",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["^failed to select a version for", "with feature `", "does not have that feature"],
        cause: "The manifest enables a cargo feature the crate does not have.",
        fix: "Pick one from the `available features` line. SDK modules are enabled with `scion add <module>`.",
        ..BASE
    },
    Signature {
        id: "deps.version-conflict",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["^failed to select a version for", "which could resolve this conflict"],
        cause: "Two requirements on the same crate cannot be satisfied together.",
        fix: "Align the version requirements listed in the message.",
        ..BASE
    },
    Signature {
        id: "deps.package-not-found",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["^no matching package named `"],
        cause: "No package with that name exists where the manifest points.",
        fix: "Use the package name from cargo's `help:` line. The framework is `scion = { package = \"scion-framework\", .. }`.",
        ..BASE
    },
    Signature {
        id: "deps.manifest-missing",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["^failed to load manifest for dependency", "No such file or directory (os error 2)"],
        cause: "A `path` dependency points at a directory with no Cargo.toml.",
        fix: "Correct the path quoted in the message.",
        ..BASE
    },
    Signature {
        id: "deps.lockfile-out-of-date",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["lock file", "because --locked was passed"],
        cause: "Cargo.lock is missing or does not match Cargo.toml, and `--locked` forbids updating it.",
        fix: "Run `scion lock`: it brings Cargo.lock along and shows what comes in. Look at it, and commit Cargo.lock.",
        ..BASE
    },
    Signature {
        id: "deps.duplicate-crate-versions",
        class: Class::DependencyIncompatibility,
        subsystem: "cargo",
        needles: &["^mismatched types", "different versions of crate `"],
        cause: "Two versions of one crate are in the graph, and a type from one was passed to the other.",
        fix: "Find both with `cargo tree -d` and align them on one version.",
        ..BASE
    },
    Signature {
        id: "build.lock-wait",
        class: Class::ConcurrentCompilation,
        subsystem: "cargo",
        needles: &["^Blocking waiting for file lock on"],
        cause: "Another cargo process held the lock, so this one waited. Waiting is not itself a failure.",
        fix: "Let the other build finish. If none is running, look for a stuck cargo or rust-analyzer process.",
        fallback: true,
        ..BASE
    },
];

// --- Log parsing -------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Line {
    no: usize,
    text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Error,
    Warning,
    Free,
}

/// A run of lines that belong together: one compiler or cargo message, or the text between them.
#[derive(Clone, Debug)]
struct Block {
    kind: Kind,
    lines: Vec<Line>,
    /// Absolute path of the crate root being compiled, from cargo JSON.
    crate_src: Option<String>,
    /// Printed while a test binary ran, so its text may come from the test itself.
    output: bool,
}

/// Longest line kept. Nothing a signature or a report needs comes later in a line.
const MAX_LINE: usize = 16_000;
/// Longest API name worth looking up or repeating.
const MAX_NAME: usize = 100;

const CARGO_STATUS: &[&str] = &[
    "Blocking", "Checking", "Compiling", "Doc-tests", "Downloaded", "Downloading", "Finished", "Fresh", "Locking",
    "Running", "Updating",
];

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for end in chars.by_ref() {
                if end.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn clean(raw: &str) -> String {
    let mut text = strip_ansi(raw);
    if let Some((end, _)) = text.char_indices().nth(MAX_LINE) {
        text.truncate(end);
    }
    text
}

/// The texts of one line: a progress bar rewrites its line with `\r`, and an error may follow it.
fn segments(raw: &str) -> Vec<String> {
    let raw = raw.trim_end_matches('\r');
    let rewritten = raw.contains('\r');
    raw.split('\r')
        .filter(|part| !rewritten || !part.is_empty())
        .map(clean)
        .collect()
}

fn blocks(input: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open = false;
    let mut after_blank = false;
    let mut in_tests = false;
    for (i, raw) in input.lines().enumerate() {
        let no = i + 1;
        if raw.starts_with("{\"reason\":")
            && let Ok(message) = serde_json::from_str::<Value>(raw)
        {
            open = false;
            after_blank = false;
            out.extend(json_block(&message, no));
            continue;
        }
        for text in segments(raw) {
            in_tests = (in_tests && !leaves_tests(&text)) || starts_tests(&text);
            let output = in_tests;
            in_tests &= !text.starts_with("test result: ");
            let detached =
                after_blank && !text.starts_with(char::is_whitespace) && !continues_message(&text);
            after_blank = text.trim().is_empty();
            let kind = if text.starts_with("error: ") || text.starts_with("error[") {
                Some(Kind::Error)
            } else if text.starts_with("warning: ") || text.starts_with("warning[") {
                Some(Kind::Warning)
            } else if !open || (detached && !after_blank) || ends_block(&text) {
                Some(Kind::Free)
            } else {
                None
            };
            let extends_free = kind == Some(Kind::Free)
                && !open
                && out
                    .last()
                    .is_some_and(|b| b.kind == Kind::Free && b.output == output);
            match (kind, out.last_mut()) {
                (None, Some(last)) => last.lines.push(Line { no, text }),
                (Some(Kind::Free), Some(last)) if extends_free => {
                    last.lines.push(Line { no, text })
                }
                (kind, _) => {
                    let kind = kind.unwrap_or(Kind::Free);
                    open = kind != Kind::Free;
                    out.push(Block {
                        kind,
                        lines: vec![Line { no, text }],
                        crate_src: None,
                        output,
                    });
                }
            }
        }
    }
    out
}

/// `running 3 tests`: the test harness starts.
fn starts_tests(text: &str) -> bool {
    text.strip_prefix("running ")
        .and_then(|rest| {
            rest.strip_suffix(" tests")
                .or_else(|| rest.strip_suffix(" test"))
        })
        .is_some_and(|count| count.parse::<u32>().is_ok())
}

/// Cargo speaks again after a test binary that printed no `test result:`.
fn leaves_tests(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    (text.starts_with(' ') && matches!(first, "Running" | "Doc-tests"))
        || [
            "error: test failed",
            "error: doctest failed",
            "error: could not compile",
        ]
        .iter()
        .any(|p| text.starts_with(p))
}

/// Unindented text that cargo and rustc print after a blank line inside one message.
fn continues_message(text: &str) -> bool {
    is_quoted_source(text)
        || [
            "Caused by:",
            "help:",
            "note:",
            "package `",
            "the package `",
            "failed to select a version for",
            "all possible versions conflict",
        ]
        .iter()
        .any(|p| text.starts_with(p))
}

/// Whether a line can only come after the current compiler message has ended.
fn ends_block(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    (text.starts_with(' ') && CARGO_STATUS.contains(&first))
        || ["For more information about", "Some errors have detailed", "running ", "test ", "---- ", "thread '", "exit: "]
            .iter()
            .any(|p| text.starts_with(p))
        || text == "--"
}

fn json_block(message: &Value, no: usize) -> Option<Block> {
    let body = message.get("message")?;
    let kind = match body.get("level").and_then(Value::as_str)? {
        "error" | "error: internal compiler error" => Kind::Error,
        _ => Kind::Warning,
    };
    let rendered = body.get("rendered").and_then(Value::as_str)?;
    Some(Block {
        kind,
        lines: rendered
            .lines()
            .map(|l| Line { no, text: clean(l) })
            .collect(),
        crate_src: message
            .pointer("/target/src_path")
            .and_then(Value::as_str)
            .map(str::to_string),
        output: false,
    })
}

/// Source text quoted by the compiler (`12 | code`, `12 + code`) is not a message about a failure.
fn is_quoted_source(text: &str) -> bool {
    let t = text.trim_start();
    let rest = t.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.trim_start().starts_with('|') || (rest.len() < t.len() && (rest.starts_with(" - ") || rest.starts_with(" + ")))
}

/// A passing test's name may contain any words at all.
fn is_passing_test(text: &str) -> bool {
    text.starts_with("test ") && (text.ends_with("... ok") || text.ends_with("... ignored"))
}

/// The line without indentation and without an `error:` / `error[E0000]:` prefix.
fn message_of(text: &str) -> &str {
    let t = text.trim_start();
    for prefix in ["error: ", "Error: ", "ERROR: "] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return rest;
        }
    }
    match t.strip_prefix("error[").and_then(|r| r.split_once("]: ")) {
        Some((_, rest)) => rest,
        None => t,
    }
}

/// Lines matched by `needles`, starting the search at `from`.
fn match_needles(
    lines: &[Line],
    mut from: usize,
    needles: &[&str],
    window: usize,
) -> Option<Vec<usize>> {
    loop {
        match match_first(lines, from, needles, window) {
            Ok(hits) => return Some(hits),
            Err(retry) => from = retry?,
        }
    }
}

/// Matches from the first line that holds the first needle. `Err` says where to try again: when the
/// window cut that attempt short, a later line may still begin a full match.
fn match_first(
    lines: &[Line],
    from: usize,
    needles: &[&str],
    window: usize,
) -> Result<Vec<usize>, Option<usize>> {
    let mut hits: Vec<usize> = Vec::new();
    let mut at = from;
    let mut rest: Option<&str> = None;
    let mut last_line = lines.len();
    for needle in needles {
        loop {
            if at >= last_line {
                return Err(hits
                    .first()
                    .filter(|_| last_line < lines.len())
                    .map(|first| first + 1));
            }
            let line = &lines[at].text;
            let usable = !is_quoted_source(line) && !is_passing_test(line);
            let fresh = rest.is_none();
            let hay = rest.unwrap_or(line);
            let found = match needle.strip_prefix('^') {
                Some(n) if usable && fresh => {
                    message_of(hay).strip_prefix(n)
                }
                None if usable => hay.find(needle).map(|p| &hay[p + needle.len()..]),
                _ => None,
            };
            if let Some(after) = found {
                if hits.last() != Some(&at) {
                    hits.push(at);
                }
                if hits.len() == 1 {
                    last_line = lines.len().min(hits[0] + window);
                }
                rest = Some(after);
                break;
            }
            at += 1;
            rest = None;
        }
    }
    Ok(hits)
}

fn from_log(input: &str) -> Vec<Diagnosis> {
    let blocks = blocks(input);
    let failed_crates: BTreeSet<&str> = blocks
        .iter()
        .flat_map(|b| &b.lines)
        .filter_map(|l| l.text.split_once("could not compile `")?.1.split('`').next())
        .collect();

    let mut found = Vec::new();
    let mut fallback = Vec::new();
    for block in blocks.iter().filter(|b| b.kind != Kind::Warning) {
        // A test may print any text at all. Only an error with a position, as in a doctest, counts.
        if block.output {
            if block.kind == Kind::Error && block.location().is_some() {
                found.extend(from_error_block(block, &failed_crates));
            }
            continue;
        }
        let claimed = match_signatures(block, &failed_crates, &mut found, &mut fallback);
        if block.kind == Kind::Error && !claimed {
            found.extend(from_error_block(block, &failed_crates));
        }
        if block.kind == Kind::Free {
            found.extend(from_scion_text(block));
        }
    }
    let lines: Vec<&Line> = blocks.iter().filter(|b| b.kind == Kind::Free).flat_map(|b| &b.lines).collect();
    found.extend(panics_and_tests(&lines));
    if found.is_empty() {
        return fallback;
    }
    // `scion check` prints SCION014 above the compiler errors it wraps; keep only the errors.
    if found.iter().any(|d| d.id != "scion.SCION014" && d.status != Verification::Unknown) {
        found.retain(|d| d.id != "scion.SCION014");
    }
    found
}

fn match_signatures(
    block: &Block,
    failed: &BTreeSet<&str>,
    found: &mut Vec<Diagnosis>,
    fallback: &mut Vec<Diagnosis>,
) -> bool {
    let mut claimed: BTreeSet<usize> = BTreeSet::new();
    let window = if block.kind == Kind::Error { block.lines.len() } else { WINDOW };
    for sig in SIGNATURES {
        let mut from = 0;
        while let Some(hits) = match_needles(&block.lines, from, sig.needles, window) {
            from = hits[0] + 1;
            if hits.iter().any(|h| claimed.contains(h)) {
                continue;
            }
            claimed.extend(&hits);
            let location = block.location();
            let d = Diagnosis {
                id: sig.id.to_string(),
                class: sig.class,
                subsystem: sig.subsystem.to_string(),
                status: sig.status,
                origin: location.as_ref().map_or(Origin::Unknown, |l| origin_of(&l.file, block, failed)),
                location,
                evidence: hits.iter().map(|h| evidence(&block.lines[*h])).collect(),
                cause: sig.cause.to_string(),
                remediation: sig.fix.to_string(),
                confirm: sig.confirm.map(str::to_string),
                suggestions: Vec::new(),
                regression_test: sig.regression_test.map(str::to_string),
                knowledge: Vec::new(),
                occurrences: 1,
            };
            if sig.fallback { fallback.push(d) } else { found.push(d) }
            // One error block reports one failure.
            if block.kind == Kind::Error {
                return !sig.fallback;
            }
        }
    }
    !claimed.is_empty()
}

fn evidence(line: &Line) -> Evidence {
    Evidence { line: Some(line.no), text: line.text.trim().to_string() }
}

impl Block {
    /// The primary `--> file:line:col` span.
    fn location(&self) -> Option<Location> {
        self.lines.iter().find_map(|l| parse_position(l.text.trim_start().strip_prefix("--> ")?))
    }

    fn contains(&self, text: &str) -> bool {
        self.lines.iter().any(|l| !is_quoted_source(&l.text) && l.text.contains(text))
    }

    fn line_with(&self, text: &str) -> Option<&Line> {
        self.lines.iter().find(|l| !is_quoted_source(&l.text) && l.text.contains(text))
    }
}

/// Parses `path:line:col`, tolerating a trailing `:`.
fn parse_position(text: &str) -> Option<Location> {
    let mut parts = text.trim().trim_end_matches(':').rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    let file = parts.next()?.to_string();
    Some(Location { file, line: Some(line), column: Some(column) })
}

/// Directory (and package) names of the framework crates under `crates/`.
pub const FRAMEWORK_CRATES: &[&str] = &[
    "scion", "scion-agent-cockpit", "scion-agent-protocol", "scion-ai", "scion-android", "scion-cli", "scion-codesign",
    "scion-core", "scion-ios", "scion-ios-deploy", "scion-layout", "scion-net", "scion-ota", "scion-platform", "scion-plugin",
    "scion-router", "scion-ui", "scion-wasm-abi", "scion-web",
];

fn is_framework_crate(name: &str) -> bool {
    name == "scion-framework" || FRAMEWORK_CRATES.contains(&name)
}

/// Whose file `path` is, by path alone. `None` when a relative path does not say.
fn origin_of_path(path: &str) -> Option<Origin> {
    let path = path.replace('\\', "/");
    let parts: Vec<&str> = path.split('/').collect();
    if parts.windows(2).any(|w| w[0] == "crates" && FRAMEWORK_CRATES.contains(&w[1])) {
        return Some(Origin::Framework);
    }
    if path.starts_with("/rustc/") || path.contains("/rustlib/") {
        return Some(Origin::Toolchain);
    }
    if let Some((_, rest)) = path.split_once("/registry/src/") {
        // `<index>/<crate>-<version>/..`
        let package = rest.split('/').nth(1).and_then(|dir| dir.rsplit_once('-')).map(|(name, _)| name);
        return Some(if package.is_some_and(is_framework_crate) { Origin::Framework } else { Origin::Dependency });
    }
    if path.contains("/git/checkouts/") {
        return Some(Origin::Dependency);
    }
    // The cargo fork prints a dependency's files as `./src/..`, without saying which crate.
    if path.starts_with("./") {
        return Some(Origin::Unknown);
    }
    path.starts_with('/').then_some(Origin::Application)
}

fn origin_of(path: &str, block: &Block, failed: &BTreeSet<&str>) -> Origin {
    // Cargo JSON names the crate root absolutely; prefer it over a relative span.
    if let Some(origin) = block.crate_src.as_deref().and_then(origin_of_path) {
        return origin;
    }
    // A relative path is relative to the crate that failed. With several, it may be any of them.
    let framework = failed.iter().filter(|name| is_framework_crate(name)).count();
    origin_of_path(path).unwrap_or(match framework {
        0 => Origin::Application,
        n if n == failed.len() => Origin::Framework,
        _ => Origin::Unknown,
    })
}

/// Text between backticks, in order.
fn backticked(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

// --- Compiler errors ---------------------------------------------------------------------------

/// Cargo and rustc lines that only say an error printed elsewhere stopped the build.
const WRAPPERS: &[&str] = &[
    "could not compile `", "aborting due to", "build failed", "test failed, to rerun", "process didn't exit successfully",
    "failed to run custom build command", "doctest failed", "target failed", "targets failed",
];

fn is_wrapper(text: &str) -> bool {
    let message = message_of(text);
    WRAPPERS.iter().any(|w| message.contains(w))
}

fn from_error_block(block: &Block, failed: &BTreeSet<&str>) -> Option<Diagnosis> {
    let header = block.lines.first()?;
    let location = block.location();
    let code = header
        .text
        .strip_prefix("error[")
        .and_then(|r| r.split_once(']'))
        .map(|(code, _)| code);
    let code = code.filter(|c| {
        c.len() == 5 && c.starts_with('E') && c[1..].bytes().all(|b| b.is_ascii_digit())
    });
    let Some(location) = location else {
        if is_wrapper(&header.text) {
            return None;
        }
        return Some(match code {
            Some(code) => rustc_diagnosis(block, header, code, None, Origin::Unknown),
            None => unknown_from(header),
        });
    };
    let origin = origin_of(&location.file, block, failed);
    if origin == Origin::Application
        && let Some(code) = code
        && let Some(api) = api_diagnosis(block, header, code, &location)
    {
        return Some(api);
    }
    let clippy = block.lines.iter().find_map(|l| {
        let rest = l.text.split_once("clippy::")?.1;
        let lint = rest
            .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .next()?;
        (lint.len() <= MAX_NAME).then(|| lint.replace('-', "_"))
    });
    let id = match (code, clippy) {
        (Some(code), _) => code.to_string(),
        (None, Some(lint)) => format!("clippy.{lint}"),
        (None, None) => "error".to_string(),
    };
    Some(rustc_diagnosis(block, header, &id, Some(location), origin))
}

fn rustc_diagnosis(block: &Block, header: &Line, code: &str, location: Option<Location>, origin: Origin) -> Diagnosis {
    let clippy = code.starts_with("clippy.");
    let (class, status, whose) = match origin {
        Origin::Framework => (Class::FrameworkInternals, Verification::Verified, "a Scion framework crate"),
        Origin::Dependency => (Class::DependencyIncompatibility, Verification::Probable, "a third-party crate"),
        Origin::Toolchain => (Class::SdkConfiguration, Verification::Probable, "the Rust toolchain"),
        Origin::Application => (Class::RustCompilation, Verification::Verified, "application code"),
        Origin::Unknown => (Class::RustCompilation, Verification::Verified, "this code"),
    };
    let help = block.lines.iter().find_map(|l| {
        let t = l.text.trim_start().trim_start_matches("= ");
        t.strip_prefix("help: ")
            .filter(|h| !h.starts_with("for further information"))
            .map(|_| l)
    });
    let closure = block.contains("closure")
        || block
            .lines
            .iter()
            .any(|l| l.text.contains("value captured here"));
    let mut quoted = vec![evidence(header)];
    let remediation = match (origin, rustc_fix(code, closure), help) {
        (Origin::Framework, ..) => {
            "The error is in the framework, not the app. In an app, check that the framework version matches; in a framework checkout, fix the quoted span.".to_string()
        }
        (Origin::Dependency, ..) => {
            "Check the crate's supported Rust version and features, and try the version recorded in Cargo.lock.".to_string()
        }
        (_, Some(fix), _) => fix.to_string(),
        (_, None, Some(help)) => {
            quoted.push(evidence(help));
            "Fix the quoted span. The compiler's own suggestion is the `help` line in the evidence: check it before applying it.".to_string()
        }
        (_, None, None) if clippy || code == "error" => "Fix the quoted span.".to_string(),
        (_, None, None) => format!("Fix the quoted span; `rustc --explain {code}` describes the rule."),
    };
    Diagnosis {
        id: if clippy { code.to_string() } else { format!("rustc.{code}") },
        class,
        subsystem: if clippy { "clippy" } else { "rustc" }.to_string(),
        status,
        origin,
        location,
        evidence: quoted,
        cause: format!(
            "The compiler rejected {whose}: {}",
            shorten(message_of(&header.text), 400)
        ),
        remediation,
        confirm: (status == Verification::Probable)
            .then(|| "Build that crate alone; if it fails the same way, the app is not involved.".to_string()),
        suggestions: Vec::new(),
        regression_test: None,
        knowledge: Vec::new(),
        occurrences: 1,
    }
}

/// Fixes for the errors Scion apps hit most (the table in `skills/scion/SKILL.md`).
fn rustc_fix(code: &str, closure: bool) -> Option<&'static str> {
    Some(match code {
        "E0499" => {
            "A `NodeBuilder` borrows `cx`. End the chain with `;` (or keep `.id()`) before using `cx` again, and call hooks on their own line."
        }
        "E0597" if !closure => {
            "The value is dropped while a borrow of it is still used. Declare it before the borrow, or keep an owned value (`clone`, `to_string`) instead."
        }
        "E0597" | "E0373" => {
            "Add `move` to the closure and to every enclosing child closure. Signals and `Theme` are `Copy`."
        }
        "E0382" => "Clone the value once per closure, or keep the data in a `Signal`.",
        "E0507" => "Handlers run many times: clone inside the closure, or read from a signal.",
        "E0277" => "Implement or derive the missing trait. For `signal.get()` on a non-`Clone` type, borrow with `.with(|v| ..)`.",
        _ => return None,
    })
}

// --- APIs that do not exist --------------------------------------------------------------------

/// The compile-verified import map; every capitalised or snake_case word in it that is not a
/// comment names something real in `scion`.
const IMPORT_MAP: &str = include_str!("../bundled/imports.rs");

fn is_scion_name(name: &str) -> bool {
    IMPORT_MAP
        .lines()
        .map(|l| l.split("//").next().unwrap_or_default())
        .filter(|l| !l.trim_start().starts_with("#!["))
        .flat_map(|l| l.split(|c: char| !(c.is_alphanumeric() || c == '_')))
        .any(|word| word == name && !matches!(word, "" | "use" | "self"))
}

/// `&mut UiContext<'_>` -> `UiContext`.
fn base_type(ty: &str) -> &str {
    let ty = ty.trim_start_matches(['&', '*']).trim_start_matches("mut ").trim();
    let ty = ty.split('<').next().unwrap_or(ty);
    ty.rsplit("::").next().unwrap_or(ty)
}

/// A path that starts in a Scion crate.
fn is_scion_path(path: &str) -> bool {
    let first = path.split("::").next().unwrap_or_default().replace('_', "-");
    is_framework_crate(&first)
}

/// Only a name or path, so that no other log text passes for one.
fn is_path(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_NAME
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | ':'))
}

/// Replacement names from the compiler's similar-name help. Its other guesses (an enum variant
/// with the same name somewhere) are not about the missing API and are left out.
fn similar_names(block: &Block, missing: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        if name != missing && is_path(name) && names.len() < 8 && !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    };
    let mut in_help = false;
    let mut removed: Vec<&str> = Vec::new();
    for line in &block.lines {
        let text = line.text.as_str();
        if text.starts_with("help: ") {
            in_help = text.contains("similar name");
        }
        if !is_quoted_source(text) && (text.contains("similar name") || text.contains("similarly named")) {
            backticked(text).into_iter().for_each(&mut push);
        }
        let diff = text.trim_start().trim_start_matches(|c: char| c.is_ascii_digit());
        let split = |s: &'_ str| -> Vec<(usize, usize)> {
            let mut spans = Vec::new();
            let mut start = None;
            for (i, c) in s.char_indices().chain([(s.len(), ' ')]) {
                match (c.is_alphanumeric() || c == '_', start) {
                    (true, None) => start = Some(i),
                    (false, Some(from)) => {
                        spans.push((from, i));
                        start = None;
                    }
                    _ => {}
                }
            }
            spans
        };
        if let Some(old) = diff.strip_prefix(" - ").filter(|_| in_help) {
            removed = split(old).into_iter().map(|(a, b)| &old[a..b]).collect();
        } else if let Some(new) = diff.strip_prefix(" + ").filter(|_| in_help) {
            for (a, b) in split(new) {
                if !removed.contains(&&new[a..b]) {
                    push(&new[a..b]);
                }
            }
        }
    }
    names
}

/// The text under the first caret run of the block's first quoted source line: what rustc points at.
fn caret_target(block: &Block) -> Option<&str> {
    let lines = &block.lines;
    // `NN | code`: a numbered source line, not the bare `|` gutter lines around it.
    let numbered = |t: &str| {
        let t = t.trim_start();
        let digits = t.trim_start_matches(|c: char| c.is_ascii_digit());
        digits.len() < t.len() && digits.starts_with(" |")
    };
    let at = lines.iter().position(|l| numbered(&l.text))?;
    let code = lines[at].text.split_once('|')?.1;
    let carets = lines.get(at + 1)?.text.split_once('|')?.1;
    let start = carets.find('^')?;
    let len = carets[start..].chars().take_while(|c| *c == '^').count();
    let target = code.get(start..start + len)?.trim();
    (!target.is_empty() && target.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':')).then_some(target)
}

fn api_diagnosis(block: &Block, header: &Line, code: &str, location: &Location) -> Option<Diagnosis> {
    let quoted = backticked(&header.text);
    // An arity error quotes nothing; every other arm needs the name the compiler quoted.
    if quoted.is_empty() && code != "E0061" {
        return None;
    }
    let missing = quoted.first().copied().unwrap_or_default();
    let api = |id: &str, class: Class, status: Verification, cause: String, fix: String| Diagnosis {
        id: id.to_string(),
        class,
        subsystem: "scion-api".to_string(),
        status,
        origin: Origin::Application,
        location: Some(location.clone()),
        evidence: vec![evidence(header)],
        cause,
        remediation: fix,
        confirm: None,
        suggestions: Vec::new(),
        regression_test: None,
        knowledge: Vec::new(),
        occurrences: 1,
    };
    let with_line = |mut d: Diagnosis, text: &str| {
        d.evidence.extend(block.line_with(text).map(evidence));
        d
    };
    let find_real = "Use a name that exists: check `ai/imports.rs`, `scion docs --llms --topic <name>`, or the `scion_imports` MCP tool. Do not add a stub for it.";
    let unknown_api = |id: &str, status: Verification, cause: String| {
        let suggestions = similar_names(block, missing.rsplit("::").next().unwrap_or(missing));
        let fix = if suggestions.is_empty() {
            find_real.to_string()
        } else {
            format!(
                "The compiler suggests a similar name, listed under `suggestions`. Check that it does what you need. {find_real}"
            )
        };
        Diagnosis { suggestions, ..api(id, Class::UnsupportedApi, status, cause, fix) }
    };

    match code {
        "E0599" => {
            let ty = base_type(quoted.get(1)?);
            // The compiler labels a type defined in this crate with "not found for this struct".
            if !is_scion_name(ty) || block.lines.iter().any(|l| l.text.contains("not found for this")) {
                return None;
            }
            if block.contains("but not in scope") {
                let path = block.lines.iter().rev().find_map(|l| {
                    l.text
                        .split_once("+ use ")
                        .map(|(_, p)| p.trim().trim_end_matches(';'))
                });
                let cause = format!(
                    "`{missing}` is a real trait method on `{ty}`, but its trait is not imported."
                );
                let fix = match path {
                    Some(p) if is_path(p) && is_scion_path(p) => {
                        format!("Add `use {p};` (the prelude has every widget trait).")
                    }
                    Some(_) => {
                        "Import the trait with the `use` line the compiler prints under this error."
                            .to_string()
                    }
                    None => "Add `use scion::prelude::*;` (the prelude has every widget trait)."
                        .to_string(),
                };
                return Some(with_line(
                    api("api.trait-not-in-scope", Class::RustCompilation, Verification::Verified, cause, fix),
                    "but not in scope",
                ));
            }
            if block.contains("trait bounds were not satisfied") {
                return None;
            }
            Some(unknown_api(
                "api.unknown-method",
                Verification::Verified,
                format!("Scion's `{ty}` has no `{missing}` in the version being compiled."),
            ))
        }
        "E0061" => {
            // The carets under the quoted call mark the callee; the API index knows its signature.
            let callee = caret_target(block)?;
            let short = callee.rsplit("::").next().unwrap_or(callee);
            let item = crate::api::index().items.iter().find(|i| {
                matches!(i.kind.as_str(), "fn" | "method") && (i.path.ends_with(&format!("::{callee}")) || i.path == callee)
            })?;
            let taken = block.lines.iter().find_map(|l| l.text.strip_prefix("error[E0061]: ")).unwrap_or_default();
            let cause = format!("`{short}` was called with the wrong number of arguments ({taken}).");
            let fix = format!("The real signature is `{}`. Match it exactly; `scion api show {short}` prints it with an example.", item.signature.trim());
            Some(with_line(api("api.arity", Class::RustCompilation, Verification::Verified, cause, fix), callee))
        }
        "E0432" | "E0433" => {
            let unlinked = ["module or crate", "unlinked crate"]
                .iter()
                .any(|t| header.text.contains(t))
                || block
                    .lines
                    .iter()
                    .any(|l| l.text.contains("unlinked crate"));
            if unlinked && !missing.contains("::") && is_scion_path(missing) {
                let add = "Add `scion = { package = \"scion-framework\", .. }` to `[dependencies]`";
                let (cause, fix) = if missing == "scion" {
                    (
                        "The package does not depend on Scion.".to_string(),
                        format!("{add}."),
                    )
                } else {
                    (
                        format!("The package does not depend on the framework crate `{missing}`."),
                        format!(
                            "Apps use the facade crate. {add} if it is not there, and import through `scion::`."
                        ),
                    )
                };
                return Some(api(
                    "deps.scion-not-linked",
                    Class::DependencyIncompatibility,
                    Verification::Verified,
                    cause,
                    fix,
                ));
            }
            let scion = quoted.iter().any(|q| is_scion_path(q));
            if scion && (block.contains("configured out") || block.contains("gated behind the")) {
                let feature = block.line_with("gated behind the").and_then(|l| backticked(&l.text).first().map(ToString::to_string));
                let cause = match &feature {
                    Some(f) => format!("The item exists but is compiled out: cargo feature `{f}` is off."),
                    None => "The item exists but is compiled out by a disabled cargo feature.".to_string(),
                };
                return Some(with_line(
                    api(
                        "api.feature-disabled",
                        Class::DependencyIncompatibility,
                        Verification::Verified,
                        cause,
                        "Enable the feature on the `scion` dependency; for an SDK module, run `scion add <module>`.".to_string(),
                    ),
                    "gated behind the",
                ));
            }
            if scion {
                return Some(unknown_api(
                    "api.unknown-path",
                    Verification::Verified,
                    format!("Scion has no such item: {}.", message_of(&header.text)),
                ));
            }
            missing_import(block, missing, &api)
        }
        "E0425" | "E0412" | "E0405" | "E0422" | "E0423" | "E0531" | "E0574" => {
            if let Some(import) = missing_import(block, missing, &api) {
                return Some(import);
            }
            let similar = similar_names(block, missing);
            if !similar.iter().any(|n| is_scion_name(n)) {
                return None;
            }
            let mut d = unknown_api(
                "api.unknown-name",
                Verification::Probable,
                format!("`{missing}` is not defined here; it looks like a Scion API that does not exist under that name."),
            );
            d.confirm = Some(format!("If `{missing}` was meant to be your own item, define or import it instead."));
            Some(d)
        }
        _ => None,
    }
}

/// `help: consider importing ..` with a Scion path: the name is real, the `use` is missing.
fn missing_import(
    block: &Block,
    missing: &str,
    api: &dyn Fn(&str, Class, Verification, String, String) -> Diagnosis,
) -> Option<Diagnosis> {
    block.line_with("consider importing")?;
    let path = block.lines.iter().find_map(|l| {
        let path = l.text.split_once("+ use ")?.1.trim().trim_end_matches(';');
        (is_path(path) && is_scion_path(path)).then_some(path)
    })?;
    Some(api(
        "api.missing-import",
        Class::RustCompilation,
        Verification::Verified,
        format!("`{missing}` exists in Scion but is not imported here."),
        format!("Add `use {path};` or `use scion::prelude::*;`."),
    ))
}

// --- Panics, tests, and Scion's own reports ----------------------------------------------------

/// `thread 'name' (id) panicked at src/lib.rs:3:5:` -> name and position.
fn parse_panic(text: &str) -> Option<(&str, Option<Location>)> {
    let rest = text.trim_start().strip_prefix("thread '")?;
    let (name, rest) = rest.split_once('\'')?;
    let (_, at) = rest.split_once("panicked at ")?;
    let at = at.rsplit_once("', ").map_or(at, |(_, position)| position);
    Some((name, parse_position(at)))
}

fn panics_and_tests(lines: &[&Line]) -> Vec<Diagnosis> {
    let failed: Vec<(&str, &Line)> = lines
        .iter()
        .filter_map(|l| Some((l.text.strip_prefix("test ")?.strip_suffix(" ... FAILED")?.trim(), *l)))
        .map(|(name, line)| (name.split(" - ").next().unwrap_or(name), line))
        .collect();
    let mut found = Vec::new();
    let mut explained: BTreeSet<&str> = BTreeSet::new();
    for (i, line) in lines.iter().enumerate() {
        let Some((thread, location)) = parse_panic(&line.text) else { continue };
        let test = failed.iter().find(|(name, _)| *name == thread);
        // `#[should_panic]` and caught panics print too; in a test run only failures count.
        if test.is_none() {
            let next = lines[i + 1..]
                .iter()
                .find(|l| starts_tests(&l.text) || l.text.starts_with("test result: "));
            let result = next.and_then(|l| l.text.strip_prefix("test result: "));
            if result.is_some_and(|r| r.starts_with("ok") || !failed.is_empty()) {
                continue;
            }
        }
        explained.insert(thread);
        let mut lines_out: Vec<Evidence> = test.iter().map(|(_, l)| evidence(l)).collect();
        lines_out.push(evidence(line));
        lines_out.extend(lines.get(i + 1).filter(|l| !l.text.trim().is_empty()).map(|l| evidence(l)));
        found.push(runtime_failure(test.map(|(name, _)| *name), location, lines_out));
    }
    for (name, line) in failed.iter().filter(|(name, _)| !explained.contains(name)) {
        found.push(runtime_failure(Some(name), None, vec![evidence(line)]));
    }
    // A second borrow of a host's app state: a Rust panic line, or Android's abort message.
    if let Some(line) = lines.iter().find(|l| is_reentry(&l.text)) {
        let applying = lines.iter().rev().find_map(|l| l.text.split_once("arrived during a flush (applying ").map(|(_, rest)| rest.split(')').next().unwrap_or("").to_string()));
        found.push(reentry(evidence(line), applying));
    }
    found
}

/// `RefCell already borrowed` / `already mutably borrowed`: the host's app state borrowed a second
/// time, which only a native callback from inside a flush can do.
fn is_reentry(text: &str) -> bool {
    text.contains("already borrowed") || text.contains("already mutably borrowed")
}

fn reentry(evidence: Evidence, applying: Option<String>) -> Diagnosis {
    let during = applying.filter(|a| !a.is_empty()).map_or(String::new(), |a| format!(" The log names the native mutation being applied: `{a}`."));
    Diagnosis {
        id: "framework.reentry".to_string(),
        class: Class::FrameworkInternals,
        subsystem: "runtime".to_string(),
        status: Verification::Verified,
        origin: Origin::Framework,
        location: None,
        evidence: vec![evidence],
        cause: format!("A native callback borrowed the host's app state while a flush held it (a second `borrow_mut`, which panics in debug and aborts a release build). Every entry point goes through `scion_core::ingress`, so this comes from code that reached the state another way.{during}"),
        remediation: "Route the callback through `with_state` / `leave` (docs/EVENT_DISPATCH.md); nothing in application code causes or works around this.".to_string(),
        confirm: None,
        suggestions: Vec::new(),
        regression_test: Some("scion_core::ingress tests; benchmarks/native-input/drive.py: a scroll from code reaches the scroll handler".to_string()),
        knowledge: vec!["0029-input-inside-a-flush".to_string()],
        occurrences: 1,
    }
}

fn runtime_failure(test: Option<&str>, location: Option<Location>, evidence: Vec<Evidence>) -> Diagnosis {
    let origin = location.as_ref().map_or(Origin::Unknown, |l| origin_of_path(&l.file).unwrap_or(Origin::Application));
    let motion = location.as_ref().is_some_and(|l| {
        Path::new(&l.file).file_stem().is_some_and(|s| s.to_string_lossy().contains("motion"))
    });
    let what = if test.is_some() { "test-failed" } else { "panic" };
    let event = match test {
        Some(name) => format!("Test `{name}` failed"),
        None => "The program panicked".to_string(),
    };
    let caller = "A backtrace (`RUST_BACKTRACE=1`) shows whether the app called it incorrectly.";
    let (prefix, class, status, cause, fix) = match origin {
        Origin::Framework => (
            if motion { "motion" } else { "framework" },
            if motion { Class::MotionRuntime } else { Class::FrameworkInternals },
            Verification::Probable,
            format!("{event} inside framework code. That locates the failure; it does not prove the defect is there, since misusing an API can panic too."),
            "Read the panic message for the contract that was broken, then check the call that led to it.",
        ),
        Origin::Application => (
            "app",
            Class::ApplicationSource,
            Verification::Verified,
            format!("{event} in application code at the quoted line."),
            "Fix the condition the message describes. If a test fails, decide whether the code or the expectation is wrong before changing either.",
        ),
        Origin::Dependency | Origin::Toolchain | Origin::Unknown => (
            if test.is_some() { "test" } else { "runtime" },
            Class::ApplicationSource,
            Verification::Probable,
            format!("{event} outside the app's own files, or at a place the log does not show. The caller is the likelier cause."),
            "Get a backtrace and look for the first frame in your own code.",
        ),
    };
    Diagnosis {
        id: format!("{prefix}.{what}"),
        class,
        subsystem: if motion { "motion" } else { "runtime" }.to_string(),
        status,
        origin,
        location,
        evidence,
        cause,
        remediation: fix.to_string(),
        confirm: (status == Verification::Probable).then(|| caller.to_string()),
        suggestions: Vec::new(),
        regression_test: test.map(str::to_string),
        knowledge: Vec::new(),
        occurrences: 1,
    }
}

/// The printed (non-JSON) form of `scion check` and `scion doctor`.
fn from_scion_text(block: &Block) -> Vec<Diagnosis> {
    let mut found = Vec::new();
    for line in &block.lines {
        let text = line.text.as_str();
        if let Some((code, rest)) = text.strip_prefix("Error [").and_then(|r| r.split_once("] "))
            && let Some((file, message)) = rest.split_once(": ")
        {
            found.extend(lint_diagnosis(code, file, message, evidence(line)));
        }
        let missing = text.trim_start().strip_prefix("[MISSING]").or_else(|| text.trim_start().strip_prefix("[FAIL   ]"));
        if let Some((name, detail)) = missing.and_then(|r| r.trim().split_once(' ')) {
            found.extend(doctor_diagnosis(name, detail.trim(), evidence(line)));
        }
    }
    found
}

fn report_diagnosis(id: String, class: Class, subsystem: &str, cause: String, fix: String, evidence: Evidence) -> Diagnosis {
    Diagnosis {
        id,
        class,
        subsystem: subsystem.to_string(),
        status: Verification::Verified,
        origin: Origin::Unknown,
        location: None,
        evidence: vec![evidence],
        cause,
        remediation: fix,
        confirm: None,
        suggestions: Vec::new(),
        regression_test: None,
        knowledge: Vec::new(),
        occurrences: 1,
    }
}

/// A `scion check` rule. `None` for a code this CLI does not define.
fn lint_diagnosis(code: &str, file: &str, message: &str, evidence: Evidence) -> Option<Diagnosis> {
    let lint = LINTS.iter().find(|l| l.code == code)?;
    let class = match code {
        "SCION001" | "SCION002" => Class::DependencyIncompatibility,
        "SCION014" => Class::RustCompilation,
        "SCION015" | "SCION021" => Class::SdkConfiguration,
        "SCION016" => Class::SigningDeployment,
        _ => Class::ApplicationSource,
    };
    // `path:12` and `path` are both used.
    let (path, line) = match file.rsplit_once(':') {
        Some((path, n)) if n.parse::<u32>().is_ok() => (path, n.parse().ok()),
        _ => (file, None),
    };
    let mut d = report_diagnosis(
        format!("scion.{code}"),
        class,
        "scion-check",
        format!("`scion check` reports: {}", shorten(message, 300)),
        format!("Rule {code}: {}.", lint.summary),
        evidence,
    );
    d.origin = origin_of_path(path).unwrap_or(Origin::Application);
    d.location = Some(Location { file: path.to_string(), line, column: None });
    Some(d)
}

/// A failed `scion doctor` check. `None` when `name` is not shaped like a check name.
fn doctor_diagnosis(name: &str, detail: &str, evidence: Evidence) -> Option<Diagnosis> {
    let named = name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_'));
    if name.is_empty() || !named {
        return None;
    }
    let class = if name.starts_with("store:") {
        Class::SigningDeployment
    } else {
        Class::SdkConfiguration
    };
    let fix = doctor_fix(name)
        .unwrap_or("Install or configure what the check names, then run `scion doctor` again.");
    Some(report_diagnosis(
        format!("doctor.{name}"),
        class,
        "scion-doctor",
        format!(
            "`scion doctor` check `{name}` failed: {}",
            shorten(detail, 300)
        ),
        fix.to_string(),
        evidence,
    ))
}

/// The fixes `scion doctor` prints. They are repeated here because a log can hold any text after
/// `fix:`, and a remediation is something people and agents run.
fn doctor_fix(name: &str) -> Option<&'static str> {
    Some(match name {
        "rustup:aarch64-apple-ios-sim" => "rustup target add aarch64-apple-ios-sim",
        "rustup:aarch64-apple-ios" => "rustup target add aarch64-apple-ios",
        "rustup:aarch64-linux-android" => "rustup target add aarch64-linux-android",
        "ios:xcrun-simctl" => "xcode-select --install",
        "java:javac" => crate::doctor::JDK_FIX,
        "android:sdk" => "export ANDROID_HOME=\"$HOME/Library/Android/sdk\"",
        "android:aapt2" | "android:d8" | "android:zipalign" | "android:apksigner" => {
            "sdkmanager \"build-tools;37.0.0\""
        }
        "android:platform" => "sdkmanager \"platforms;android-36\"",
        "android:adb" => "sdkmanager \"platform-tools\"",
        "android:emulator" => "sdkmanager \"emulator\"",
        "android:ndk" => "sdkmanager \"ndk;30.0.16248370\"",
        "release:cargo-audit" => "cargo install cargo-audit",
        "release:bundletool" => crate::bundletool::INSTALL,
        "release:tart" => "brew install cirruslabs/cli/tart",
        "build:gc" => {
            "mkdir -p .cargo && printf '\\n[build.gc]\\nenabled = false\\n' >> .cargo/config.toml"
        }
        "build:eviction" => crate::doctor::EVICTION_FIX,
        "build:disk" => "scion storage clean --dry-run",
        "build:legacy-cache" => "scion storage inspect",
        "build:cargo" => "rustup toolchain install stable",
        "build:cargo-version" | "build:rustc-version" => {
            "rustup update stable && rustup default stable"
        }
        "build:target-dir" => "unset CARGO_TARGET_DIR",
        "build:rustc-wrapper" => "Install the wrapper, or unset the setting named in the evidence.",
        "build:sccache" => "unset SCION_SCCACHE",
        _ => return None,
    })
}

/// The JSON of `scion check`, `scion doctor` or `scion verify`. Empty when it is none of them.
fn from_report(doc: &Value) -> Vec<Diagnosis> {
    let list = |key: &str| doc.get(key).and_then(Value::as_array).into_iter().flatten();
    let raw = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let text = |v: &Value, key: &str| shorten(&raw(v, key), 600);
    let field = |text: String| Evidence { line: None, text };
    let mut found = Vec::new();

    for d in list("diagnostics").filter(|d| text(d, "severity") == "error") {
        let (code, file, message) = (text(d, "code"), text(d, "file"), text(d, "message"));
        let inner = if code == "SCION014" {
            from_log(&raw(d, "message"))
        } else {
            Vec::new()
        };
        if inner.iter().any(|d| d.status != Verification::Unknown) {
            found.extend(inner);
        } else {
            let line = field(format!("[{code}] {file}: {}", shorten(&message, 400)));
            found.extend(lint_diagnosis(&code, &file, &message, line));
        }
    }
    for c in list("checks") {
        let failed = c.get("ok") == Some(&Value::Bool(false)) && c.get("optional") != Some(&Value::Bool(true));
        if failed {
            let (name, detail) = (text(c, "name"), text(c, "detail"));
            let line = field(format!("{name}: {detail}"));
            found.extend(doctor_diagnosis(&name, &detail, line));
        }
    }
    for v in list("violations") {
        let tier = text(v, "tier");
        let justified = v.get("justified") == Some(&Value::Bool(true));
        if tier == "finish" || (tier == "reflex" && justified) {
            continue;
        }
        let (mut kind, message) = (text(v, "kind"), text(v, "message"));
        if !kind
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            kind = "violation".to_string();
        }
        // A report of another version can name a kind this one does not know.
        let known = ViolationKind::named(&kind);
        let class = match known {
            Some(
                ViolationKind::HorizontalOverflow
                | ViolationKind::ControlCovered
                | ViolationKind::IconOnLabel
                | ViolationKind::InteractiveOverlap
                | ViolationKind::NativeFrameDiffers
                | ViolationKind::OffScreen
                | ViolationKind::SiblingOverlap
                | ViolationKind::TextTruncation
                | ViolationKind::TouchTargetTooSmall
                | ViolationKind::ZeroArea,
            ) => Class::LayoutConstraints,
            _ => Class::ApplicationSource,
        };
        let line = field(format!("{}: {message}", text(v, "scenario")));
        let cause = format!("`scion verify` reports: {message}");
        found.push(report_diagnosis(
            format!("verify.{kind}"),
            class,
            "scion-verify",
            cause,
            known.map_or(UNKNOWN_FINDING, verify_fix).to_string(),
            line,
        ));
    }
    for failure in doc
        .pointer("/interaction/failures")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let message = shorten(failure.as_str().unwrap_or_default(), 600);
        found.push(report_diagnosis(
            "verify.interaction".to_string(),
            Class::LayoutConstraints,
            "scion-verify",
            format!("`scion verify` reports: {message}"),
            "Check keyboard avoidance and overlay placement on the failing screen.".to_string(),
            field(message),
        ));
    }
    found
}

const UNKNOWN_FINDING: &str = "Fix the node named in the message, then run `scion verify` again.";

/// Fixes for `scion verify` findings (the table in `skills/scion/SKILL.md`). A kind without one does not
/// compile.
fn verify_fix(kind: ViolationKind) -> &'static str {
    match kind {
        ViolationKind::LowContrast => {
            "Use `theme.ink` / `theme.ink_secondary` on `theme.surface*`. Text without a color defaults to #111111, which is unreadable on a dark surface."
        }
        ViolationKind::PlaceholderCopy | ViolationKind::DuplicatedBoilerplate => {
            "Write the real content, or tag the node `justify:<why>` when it is intentional."
        }
        ViolationKind::HorizontalOverflow => {
            "Drop fixed widths; use percent widths, `.flex_grow(1.0)` with `.min_width(Px(0.0))`, or `.wrap()`. A `button(..)` is 100% wide: in a row, give it `.width(Dimension::Auto)`."
        }
        ViolationKind::TouchTargetTooSmall => {
            "Set `.min_height(theme.min_hit)`, and `.min_width` for icon buttons."
        }
        ViolationKind::TextTruncation => "Never fix a text node's height; let it measure.",
        ViolationKind::ValueCut | ViolationKind::WordBroken => {
            "A row gives way by itself, so something forbids it: a `.height(..)` on the row or on a card around it (use `.min_height(..)`), `.flex_wrap(false)`, or a width of the text's own. Buttons: `row_or_column` with `Fit`. A text whose place is fixed by what it belongs to, such as a figure in a ring: `fixed_place(style, widest, width)`."
        }
        ViolationKind::SiblingOverlap | ViolationKind::InteractiveOverlap => {
            "Remove fixed sizes and negative margins; overlap only inside `Stack`."
        }
        ViolationKind::ZeroArea => {
            "Look for a full-width sibling first: in a row, a `button(..)` is 100% wide and can squeeze the others to nothing, so give it `.width(Dimension::Auto)`. Otherwise give the view a size, or remove it. A text that is empty on purpose says so with `.a11y_hidden(true)`."
        }
        ViolationKind::EmptyByDesign => "Nothing, if the blank is meant. Otherwise find out why the text is empty.",
        ViolationKind::MissingA11yLabel => "Add `.a11y_label(\"..\")` to the icon-only control.",
        ViolationKind::RedundantA11yHint => "Say in the hint what the control does, or remove it.",
        ViolationKind::RouteNotShown => {
            "Find what navigates away while the screen is built, such as a redirect. A screen that someone signed out sees needs `.signed_out()` in `Route::every_route`."
        }
        ViolationKind::BlankScreen => "Look at the arm of the `match` over the routes that builds this one: it draws nothing.",
        ViolationKind::DeepLinkMisroutes => {
            "Make `Route::parse_deep_link` (or `parse_deep_link_stack`) return this route for the URL, or correct the URL in `Route::every_route`."
        }
        ViolationKind::DeepLinkPassesGate => {
            "Open links with `Router::handle_deep_link`, which keeps them until the gate opens, and never with `Router::push`."
        }
        ViolationKind::NativeFrameDiffers => {
            "UIKit did not take the frame Rust computed. If the view is one of the app's own (`platform_view`), do not set its frame or constraints there; otherwise it is a fault of the host."
        }
        ViolationKind::OffScreen => {
            "Let the content scroll (`cx.scroll_view`), or let the row wrap: at this size it does not fit the window."
        }
        ViolationKind::ControlCovered => {
            "Look at what the message says the touch reaches: a bar, an overlay or a sheet lies over the control. Give the content room below it, or close what covers it."
        }
        ViolationKind::IconOnLabel => {
            "UIKit had less room for the control than its icon and label need. Give the bar the height the system gives it, or fewer or shorter tabs; if it has both, it is a fault of the host."
        }
        ViolationKind::PictureChanged => {
            "Look at the picture of the difference. If the change is meant, write new pictures with `scion verify --native --baseline <dir> --write-baseline`."
        }
        ViolationKind::ReleaseLinksInterpreter => {
            "Build the release without the `ota`, `hot-reload` and `devtools` features, and drop the dependency that pulls the interpreter in."
        }
    }
}

// --- Unknown -----------------------------------------------------------------------------------

const UNKNOWN_ID: &str = "unknown";

fn unknown_from(line: &Line) -> Diagnosis {
    Diagnosis {
        id: UNKNOWN_ID.to_string(),
        class: Class::Unknown,
        subsystem: "unknown".to_string(),
        status: Verification::Unknown,
        origin: Origin::Unknown,
        location: None,
        evidence: vec![evidence(line)],
        cause: "No known signature matches this error.".to_string(),
        remediation: "Read the quoted line in context. `scion knowledge search \"<its text>\"` may still find a related entry.".to_string(),
        confirm: None,
        suggestions: Vec::new(),
        regression_test: None,
        knowledge: Vec::new(),
        occurrences: 1,
    }
}

/// Quotes the first real error line, preferring an explicit error over a line that only wraps one.
fn unrecognised(input: &str) -> Diagnosis {
    let lines: Vec<Line> = input
        .lines()
        .enumerate()
        .flat_map(|(i, l)| {
            segments(l)
                .into_iter()
                .map(move |text| Line { no: i + 1, text })
        })
        .collect();
    let usable = |l: &&Line| {
        !is_quoted_source(&l.text)
            && !is_passing_test(&l.text)
            && !l.text.starts_with("test result: ok")
    };
    let explicit = |l: &&Line| {
        let t = l.text.to_lowercase();
        ["error: ", "error[", "exception", "fatal", "panicked at"].iter().any(|w| t.contains(w))
    };
    let vague = |l: &&Line| {
        let t = l.text.to_lowercase();
        ["failed", "failure", "error", "cannot ", "not found"].iter().any(|w| t.contains(w))
            && !t.contains("0 failed")
            && !t.contains("0 errors")
    };
    let pick = lines
        .iter()
        .filter(usable)
        .find(|l| explicit(l) && !is_wrapper(&l.text))
        .or_else(|| lines.iter().filter(usable).find(|l| vague(l) && !is_wrapper(&l.text)))
        .or_else(|| lines.iter().filter(usable).find(|l| explicit(l)));
    match pick {
        Some(line) => unknown_from(line),
        None => Diagnosis {
            evidence: Vec::new(),
            cause: "The input contains no recognisable error.".to_string(),
            remediation: "Capture the whole failing command, stdout and stderr: `<command> > build.log 2>&1`.".to_string(),
            ..unknown_from(&Line { no: 0, text: String::new() })
        },
    }
}

// --- CLI ---------------------------------------------------------------------------------------

fn wire<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// The report as short plain text.
pub fn render(report: &DiagnoseReport) -> String {
    let mut out = String::new();
    for d in &report.diagnoses {
        out.push_str(&format!("{}  {} ({}, {})\n", d.id, wire(&d.status), wire(&d.class), d.subsystem));
        if let Some(at) = &d.location {
            let line = at.line.map(|l| format!(":{l}")).unwrap_or_default();
            out.push_str(&format!("  at: {}{line} [{}]\n", at.file, wire(&d.origin)));
        }
        for e in &d.evidence {
            let line = e.line.map(|l| format!("{l}: ")).unwrap_or_default();
            out.push_str(&format!("  > {line}{}\n", e.text));
        }
        out.push_str(&format!("  cause: {}\n  fix: {}\n", d.cause, d.remediation));
        if let Some(confirm) = &d.confirm {
            out.push_str(&format!("  confirm: {confirm}\n"));
        }
        for (label, items) in [("use instead", &d.suggestions), ("knowledge", &d.knowledge)] {
            if !items.is_empty() {
                out.push_str(&format!("  {label}: {}\n", items.join(", ")));
            }
        }
        if let Some(test) = &d.regression_test {
            out.push_str(&format!("  test: {test}\n"));
        }
        if d.occurrences > 1 {
            out.push_str(&format!("  occurrences: {}\n", d.occurrences));
        }
    }
    if report.omitted > 0 {
        out.push_str(&format!("{} more (--full)\n", report.omitted));
    }
    out
}

/// Runs `scion diagnose`. Succeeds whenever the input was read, whatever it contained, except that
/// `--save` fails when it had to refuse an incident.
///
/// # Errors
/// On bad usage or unreadable input.
pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut log, mut root, mut json, mut full, mut save) = (None, PathBuf::from("."), false, false, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--log" => log = Some(it.next().ok_or_else(|| format!("--log needs a file or `-`\n{USAGE}"))?.clone()),
            "--root" => root = PathBuf::from(it.next().ok_or_else(|| format!("--root needs a directory\n{USAGE}"))?),
            "--json" => json = true,
            "--full" => full = true,
            "--save" => save = true,
            "-h" | "--help" | "help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let bytes = match log.as_deref().filter(|p| *p != "-") {
        Some(path) => std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?,
        None => {
            if std::io::stdin().is_terminal() {
                return Err(USAGE.into());
            }
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes)?;
            bytes
        }
    };
    let mut report = diagnose(&String::from_utf8_lossy(&bytes));
    link_knowledge(&mut report, &KnowledgeBase::load(Some(&root)));
    let shown = if full { report.diagnoses.len() } else { COMPACT };
    let saved: Vec<Result<Incident, String>> = if save {
        let store = IncidentStore::default();
        let source = crate::incidents::Source {
            name: log.as_deref().filter(|p| *p != "-").map_or("stdin".to_string(), str::to_string),
            sha256: Some(crate::go::sha256_hex(&bytes)),
        };
        report.diagnoses.iter().take(shown).map(|d| store.save_from(d, &source)).collect()
    } else {
        Vec::new()
    };
    let ids: Vec<String> = report.diagnoses.iter().take(shown).flat_map(|d| d.knowledge.iter().cloned()).collect();
    let cards = KnowledgeBase::load(Some(&root)).cards_for(&ids);
    let report = if full { report } else { report.compact() };
    if json {
        let mut value = serde_json::to_value(&report)?;
        value["knowledge_cards"] = serde_json::to_value(&cards)?;
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        print!("{}", render(&report));
        if !cards.is_empty() {
            println!();
            print!("{}", crate::knowledge::render_cards(&cards));
        }
    }
    // On stderr, so `--json` output stays one document.
    for incident in saved.iter().flatten() {
        let redacted = incident.redaction.as_ref().filter(|r| !r.counts.is_empty()).map_or(String::new(), |r| {
            let parts: Vec<String> = r.counts.iter().map(|(k, n)| format!("{n} {}", k.replace('_', " "))).collect();
            format!("; redacted {}", parts.join(", "))
        });
        eprintln!("saved incident {} (seen {}x, unverified{redacted})", incident.fingerprint, incident.count);
    }
    let refused: Vec<String> = saved.into_iter().filter_map(Result::err).collect();
    if refused.is_empty() { Ok(()) } else { Err(refused.join("\n").into()) }
}
