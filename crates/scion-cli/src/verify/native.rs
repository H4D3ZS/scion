//! `scion verify --native`: every screen of an app in the real UIKit host, on this Mac.
//!
//! The headless audit measures text with a mock and mounts nothing. Here Apple's text, controls and materials are what
//! is judged. A small program is generated, which opens each declared route in each of the [`LOOKS`] and writes a
//! picture and the tree of native views; [`findings`] reads the trees and [`baseline`] compares the pictures.
//!
//! It is UIKit in a window of a Mac, not an iPhone: what it says is of the tier "catalyst". The same program shows the
//! same screens on a Simulator that is booted (`--device sim`), at the size that phone has: tier "simulator". Bars,
//! sheets, dialogs and the colours of system controls are to be judged there.

pub mod baseline;
pub mod findings;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use super::{AuditViolation, HarnessSlot, TierSummary, VerifyOutcome, ViolationKind};
use crate::mac_host::{self, WINDOWS, Window};
use crate::xcode::adapters::{self, Target};

/// One way a screen is looked at.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Its name, and that of the files.
    pub name: &'static str,
    /// Which of [`WINDOWS`].
    window: usize,
    dark: bool,
    font_scale: f32,
    rtl: bool,
}

const fn look(name: &'static str, window: usize, dark: bool, font_scale: f32, rtl: bool) -> Look {
    Look { name, window, dark, font_scale, rtl }
}

/// The largest text of an iPhone: a body of 53 points instead of 17.
const LARGEST: f32 = 53.0 / 17.0;

/// Chosen, not multiplied out: every size once in its usual state, the usual phone in every state, and enlarged text
/// where it has least room.
pub const LOOKS: [Look; 11] = [
    look("phone-light", 0, false, 1.0, false),
    look("phone-dark", 0, true, 1.0, false),
    look("phone-light-1.75x", 0, false, 1.75, false),
    look("phone-light-largest", 0, false, LARGEST, false),
    look("phone-dark-largest", 0, true, LARGEST, false),
    look("phone-light-rtl", 0, false, 1.0, true),
    look("small-light", 1, false, 1.0, false),
    look("small-dark-1.75x", 1, true, 1.75, false),
    look("large-light", 2, false, 1.0, false),
    look("tablet-light", 3, false, 1.0, false),
    look("tablet-dark-1.75x", 3, true, 1.75, false),
];

/// The file that marks a home as one the program may empty. It empties no other.
const MARK: &str = ".scion-verify-may-empty-this";

/// How long a screen may keep the program from saying anything.
const SILENCE: Duration = Duration::from_secs(45);

/// UIKit takes a text size for one window from iOS 17 on, and that is what this macOS has.
const OLDEST_MACOS: u32 = 14;

/// Why the looks cannot be shown on macOS `version`. One that cannot be read is believed.
fn too_old(version: &str) -> Option<String> {
    let major = version.split('.').next()?.parse::<u32>().ok()?;
    (major < OLDEST_MACOS).then(|| {
        format!("`scion verify --native` needs macOS {OLDEST_MACOS} or later, and this is {version}: UIKit takes no text size for a window there")
    })
}

/// What to look at.
#[derive(Clone, Debug, Default)]
pub struct NativeOptions {
    /// One route by its id, or by its name with the state: `goals [empty]`.
    pub screen: Option<String>,
    /// The names of some of [`LOOKS`]; all of them when it is empty.
    pub looks: Vec<String>,
    /// Where the pictures and trees go.
    pub out: Option<PathBuf>,
    /// Pictures to compare with.
    pub baseline: Option<PathBuf>,
    /// Write the pictures to [`Self::baseline`] instead of comparing.
    pub write_baseline: bool,
    /// On the booted Simulator, and not on this Mac.
    pub simulator: bool,
}

/// Where the program runs.
enum Host {
    /// In windows on this Mac, from this bundle.
    Mac(PathBuf),
    /// On the Simulator with this id, as an app of its own with this bundle id.
    Simulator { udid: String, app: String },
}

/// What stands behind the bundle id of an app in that of the program that shows its screens. The two are different apps to a
/// Simulator: the copy a developer has there stays, with everything it saved.
const OF_ITS_OWN: &str = ".scion-verify";

fn simctl(args: &[&str]) -> Result<String, String> {
    let ran = Command::new("xcrun").arg("simctl").args(args).stdin(Stdio::null()).output().map_err(|e| format!("cannot run xcrun: {e}"))?;
    if ran.status.success() {
        Ok(String::from_utf8_lossy(&ran.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&ran.stderr).trim().to_string())
    }
}

/// Gives the staged `bundle` a bundle id of its own, made from the one it has, and signs it again. Returns the new one.
fn rename(bundle: &Path) -> Result<String, String> {
    let plist = bundle.join("Info.plist");
    let run = |program: &str, args: &[&str], at: &Path| {
        let ran = Command::new(program).args(args).arg(at).stdin(Stdio::null()).output().map_err(|e| format!("cannot run {program}: {e}"))?;
        let said = String::from_utf8_lossy(if ran.status.success() { &ran.stdout } else { &ran.stderr }).trim().to_string();
        if ran.status.success() { Ok(said) } else { Err(format!("{}: {said}", at.display())) }
    };
    let id = run("plutil", &["-extract", "CFBundleIdentifier", "raw", "-o", "-"], &plist)? + OF_ITS_OWN;
    run("plutil", &["-replace", "CFBundleIdentifier", "-string", &id], &plist)?;
    run("codesign", &["--force", "--sign", "-"], bundle)?;
    Ok(id)
}

/// Whether the app `id`, whose saved data is in `home`, may be replaced and emptied: only what an earlier run left behind.
fn is_ours(id: &str, home: &Path) -> Result<(), String> {
    if home.join(MARK).is_file() {
        return Ok(());
    }
    Err(format!("the Simulator has an app `{id}` that `scion verify --native` did not make, so it is left alone; remove it or rename it"))
}

/// Puts the program on the Simulator `udid`, beside the app itself.
fn install(udid: &str, app: &super::ProjectApp, bin: &Path) -> Result<Host, String> {
    let bundle = crate::dev::stage_ios_app(&app.root, &app.package, bin)?;
    let id = rename(&bundle)?;
    match simctl(&["get_app_container", udid, &id, "data"]) {
        Ok(home) => {
            is_ours(&id, Path::new(&home))?;
            simctl(&["uninstall", udid, &id])?;
        }
        // So it says that there is none.
        Err(why) if why.contains("No such file") => {}
        Err(why) => return Err(format!("cannot see whether the Simulator has `{id}`: {why}")),
    }
    simctl(&["install", udid, &bundle.display().to_string()]).map_err(|why| format!("the app cannot be installed on the Simulator: {why}"))?;
    // From here on it is removed again, whatever happens.
    let host = Host::Simulator { udid: udid.to_string(), app: id.clone() };
    let home = PathBuf::from(simctl(&["get_app_container", udid, &id, "data"])?);
    mark(&home)?;
    Ok(host)
}

/// Says in `home` that it may be emptied.
fn mark(home: &Path) -> Result<(), String> {
    fs::write(home.join(MARK), "`scion verify --native` made this home and empties it.\n").map_err(|e| format!("{}: {e}", home.display()))
}

impl Drop for Host {
    /// Nobody needs the program afterwards, and macOS offers every app it has seen to whoever looks for one by its name.
    fn drop(&mut self) {
        match self {
            Self::Mac(bundle) => drop(fs::remove_dir_all(bundle)),
            Self::Simulator { udid, app } => drop(simctl(&["uninstall", udid, app])),
        }
    }
}

/// One screen in one look.
#[derive(Clone, Debug, Serialize)]
pub struct NativeScenario {
    /// `<screen> on <look>`.
    pub name: String,
    /// The route.
    pub route: String,
    /// The picture. The tree is beside it, as `.json`.
    pub picture: String,
    /// `passed`, `failed`, also for one that ended the app, or `inconclusive` for one that never held still.
    pub outcome: VerifyOutcome,
    /// Why it did not pass, when no finding says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Whether it passed.
    pub passed: bool,
    /// Blocking findings on it.
    pub violation_count: usize,
}

/// The report of `scion verify --native`. The parts it shares with the headless one have the same names.
#[derive(Clone, Debug, Serialize)]
pub struct NativeReport {
    /// No blocking finding, and every screen was seen.
    pub passed: bool,
    /// What kind of evidence this is.
    pub tier: &'static str,
    /// The app.
    pub app: String,
    /// The system UIKit came from.
    pub system: String,
    /// Where the pictures and trees are.
    pub pictures: String,
    /// Screens the app declares.
    pub screens: Vec<String>,
    /// Those it says cannot be shown without a device, and why.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unsupported: BTreeMap<String, String>,
    /// Pictures taken.
    pub total_scenarios: usize,
    /// Blocking findings.
    pub total_violations: usize,
    /// Findings of each tier.
    pub tiers: TierSummary,
    /// Findings of each kind, blocking or not.
    pub kinds: BTreeMap<&'static str, usize>,
    /// Each screen in each look.
    pub scenarios: Vec<NativeScenario>,
    /// Every finding.
    pub violations: Vec<AuditViolation>,
    /// Every text that is drawn smaller than the user asked for, and how far.
    pub held_back: Vec<findings::HeldBack>,
    /// Where the mock that the headless audit measures with, and Apple, disagree.
    pub measuring: findings::Measuring,
    /// The comparison with stored pictures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<baseline::Comparison>,
    /// What this cannot show or did not look at.
    pub not_judged: Vec<String>,
}

/// How a picture was taken.
#[derive(Clone, Copy)]
struct Ended {
    /// Two in a row were equal.
    still: bool,
    /// The app still waited for something when the patience of the program ended.
    waited: bool,
    /// Tasks of the app that had not ended.
    tasks: u64,
}

impl Ended {
    /// Why nobody can say from it how the screen is.
    fn doubt(self) -> Option<String> {
        if self.waited {
            Some("it still waited for a request, a picture or a task after three seconds, so this shows it loading".to_string())
        } else {
            (!self.still).then(|| "it never held still, so its picture is one of many".to_string())
        }
    }
}

/// What a line of the generated program says.
#[derive(Default)]
struct Told {
    /// Name, route id and directory of each declared screen.
    declared: Vec<(String, Option<String>, String)>,
    unsupported: BTreeMap<String, String>,
    /// The pictures that were taken, and what each may not show.
    ended: BTreeMap<usize, Ended>,
    /// The one that was begun last.
    begun: Option<usize>,
    /// Those the program did not survive, and how it ended.
    lost: BTreeMap<usize, String>,
    done: bool,
}

/// Shows and audits the app at `root`.
///
/// # Errors
/// When this is no Mac with the target, the app cannot be built, or its program says nothing at all.
pub fn verify_native(root: &Path, options: &NativeOptions) -> Result<NativeReport, String> {
    let simulator = if options.simulator {
        let booted = crate::device::list_ios_simulators().into_iter().find(|simulator| simulator.booted);
        Some(booted.ok_or("no Simulator is booted; `scion device list` shows them, and `scion device boot --id <id>` starts one")?)
    } else {
        mac_host::check_target()?;
        if let Some(why) = too_old(&mac_host::macos_version()) {
            return Err(why);
        }
        None
    };
    if options.write_baseline && options.baseline.is_none() {
        return Err("--write-baseline needs --baseline <dir>, the directory to write to".to_string());
    }
    let looks: Vec<Look> = LOOKS
        .into_iter()
        .filter(|l| options.looks.is_empty() || options.looks.iter().any(|n| n == l.name))
        // A phone has one size.
        .filter(|l| simulator.is_none() || l.window == 0)
        .collect();
    if let Some(unknown) = options.looks.iter().find(|name| !LOOKS.iter().any(|look| look.name == **name)) {
        let names: Vec<&str> = LOOKS.iter().map(|look| look.name).collect();
        return Err(format!("--look has no `{unknown}`; it is one of {}", names.join(", ")));
    }
    if looks.is_empty() {
        return Err("a Simulator has one size: --look takes the names that begin with `phone-` there".to_string());
    }
    let app = super::project_app(root)?;
    let (host, _slot) = build(&app, simulator.as_ref().map(|simulator| simulator.id.as_str()))?;
    let out = options.out.clone().unwrap_or_else(|| app.kept_in.join(if options.simulator { "simulator" } else { "native" }));
    let out = std::path::absolute(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;

    let told = photograph(&host, &looks, options.screen.as_deref(), &out)?;
    if told.declared.is_empty() {
        return Err(match &options.screen {
            Some(screen) => format!("the app declares no screen `{screen}`"),
            None => "the app declares no screen that can be shown".to_string(),
        });
    }
    let mut report = judge(&app.package, &looks, &told, &out, options);
    if let Some(simulator) = simulator {
        report.tier = "simulator";
        report.system = format!("{}, {}", simulator.name, simulator.version);
        report.not_judged[0] = "an iPhone in a hand: this is the Simulator, whose speed is that of the Mac".to_string();
    }
    let page = out.join("index.html");
    fs::write(&page, album(&report, &looks)).map_err(|e| format!("{}: {e}", page.display()))?;
    Ok(report)
}

/// All pictures on one page, a row for each screen, with what was found on each below it.
fn album(report: &NativeReport, looks: &[Look]) -> String {
    let safe = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    let mut page = format!(
        "<!doctype html><meta charset=utf-8><title>{0}</title><style>body{{font:13px system-ui;margin:24px}}h2{{margin:28px 0 8px}}\
         .row{{display:flex;gap:14px;overflow-x:auto}}figure{{margin:0;flex:none;width:240px}}img{{width:100%;border:1px solid #8888}}\
         .failed img{{border-color:#c00}}li{{color:#c00}}li.note{{color:#777}}ul{{padding-left:16px}}</style><h1>{0}</h1>\
         <p>{1}. {2} pictures, {3} blocking findings.\n",
        safe(&report.app),
        safe(&match report.tier {
            "simulator" => format!("The Simulator: {}", report.system),
            _ => format!("UIKit in a window of a Mac ({}), not an iPhone", report.system),
        }),
        report.total_scenarios,
        report.total_violations
    );
    for row in report.scenarios.chunks(looks.len().max(1)) {
        page.push_str(&format!("<h2>{}</h2><div class=row>\n", safe(row.first().map_or("", |scenario| &scenario.route))));
        for scenario in row {
            let class = if scenario.passed { "passed" } else { "failed" };
            let look = scenario.name.rsplit(" on ").next().unwrap_or_default();
            page.push_str(&format!(
                "<figure class={class}><a href=\"{0}\"><img loading=lazy src=\"{0}\"></a><figcaption>{1}<ul>",
                safe(&scenario.picture),
                safe(look)
            ));
            page.extend(scenario.reason.iter().map(|reason| format!("<li>{}</li>", safe(reason))));
            for found in report.violations.iter().filter(|found| found.scenario == scenario.name) {
                let class = if found.blocks() { "fault" } else { "note" };
                page.push_str(&format!("<li class={class}>{}: {}</li>", found.kind, safe(&found.message)));
            }
            page.push_str("</ul></figcaption></figure>\n");
        }
        page.push_str("</div>\n");
    }
    page
}

/// Generates the program, builds it, and puts it in a bundle or on the Simulator `udid`. The slot is held for as long as
/// the bundle is used.
fn build(app: &super::ProjectApp, udid: Option<&str>) -> Result<(Host, HarnessSlot), String> {
    let slots = crate::storage::reclaim::harness_dir().join("native");
    let slot = HarnessSlot::take(&slots).map_err(|e| format!("{}: {e}", slots.display()))?;
    let harness = &slot.dir;
    let _slot_lock = crate::build_lock::hold_directory(harness, "scion verify --native")?;
    let krate = |name: &str| format!("{name} = {{ path = {:?} }}\n", app.checkout.join("crates").join(name).display().to_string());
    let manifest = format!(
        "# Generated by `scion verify --native`: shows `{package}::build_app` in the UIKit host on a Mac.\n\
         [package]\nname = \"scion-verify-harness\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [workspace]\n\n[dependencies]\n{package} = {{ path = {:?} }}\n{}{}{}\n\
         [profile.dev]\ndebug = 0\n\n[profile.dev.package.\"*\"]\nopt-level = 1\n",
        app.root.display().to_string(),
        krate("scion-core"),
        krate("scion-ios"),
        krate("scion-router"),
        package = app.package,
    );
    let main = include_str!("native/harness.rs.txt").replace("{{app}}", &app.lib).replace("{{mark}}", MARK);
    super::write_harness(harness, &manifest, &main)?;
    super::take_versions(app, harness)?;

    let mut cargo = crate::lockfile::cargo();
    let target = if udid.is_some() { crate::dev::SIMULATOR_TARGET } else { mac_host::TARGET };
    // The native halves of the app's plugins, as in the app itself. Without them a screen over a plugin shows that it is blocked.
    let adapters = adapters::prepare("scion verify --native", &app.root, &app.package, Target::new(target, false))?;
    cargo.args([adapters.verb(), "--quiet", "--target", target, "--manifest-path"]).arg(harness.join("Cargo.toml")).current_dir(harness);
    adapters.finish(&mut cargo, "scion-verify-harness");
    let bin = {
        let _lock = crate::build_lock::hold(harness, None, "scion verify --native")?;
        crate::ship::cargo_artifact(&mut cargo, "scion-verify-harness", None, "the app does not build for UIKit here")?
    };
    let host = match udid {
        None => Host::Mac(mac_host::stage_as(&app.root, &app.package, &bin, &harness.join(format!("{}.app", app.package)))?),
        Some(udid) => install(udid, app, &bin)?,
    };
    Ok((host, slot))
}

/// Runs the program until it has taken every picture. When a screen ends it, the next one begins a new run.
fn photograph(host: &Host, looks: &[Look], screen: Option<&str>, out: &Path) -> Result<Told, String> {
    let mut told = Told::default();
    let mut skip = 0;
    loop {
        let mut args: Vec<String> = vec!["--out".into(), out.display().to_string(), "--skip".into(), skip.to_string()];
        for look in looks {
            let Window { width, height, top, bottom } = match host {
                Host::Mac(_) => WINDOWS[look.window].1,
                // Nought is what the device has.
                Host::Simulator { .. } => Window { width: 0.0, height: 0.0, top: 0.0, bottom: 0.0 },
            };
            let (dark, rtl) = (u8::from(look.dark), u8::from(look.rtl));
            args.push("--look".into());
            args.push(format!("{};{width};{height};{top};{bottom};{dark};{};{rtl}", look.name, look.font_scale));
        }
        if let Some(screen) = screen {
            args.extend(["--screen".into(), screen.to_string()]);
        }
        told.begun = None;
        let ending = run_once(host, &args, &mut told)?;
        if told.done {
            return Ok(told);
        }
        // It ended in the middle of a picture. That one is lost, and the ones after it are not.
        let Some(at) = told.begun else { return Err(format!("the app ended before it showed a screen: {ending}")) };
        told.lost.insert(at, ending);
        skip = at + 1;
    }
}

/// One run of the program. Returns how it ended.
fn run_once(host: &Host, args: &[String], told: &mut Told) -> Result<String, String> {
    let mut command = match host {
        Host::Mac(bundle) => {
            let (mut program, home) = (mac_host::command(bundle, WINDOWS[0].1)?, mac_host::home_of(bundle));
            mark(&home)?;
            program.arg("--home").arg(home);
            program
        }
        Host::Simulator { udid, app } => {
            let mut launch = Command::new("xcrun");
            // It stays until the app has ended, and passes on what the app writes.
            launch.args(["simctl", "launch", "--console", "--terminate-running-process", udid, app]).stdin(Stdio::null());
            launch
        }
    };
    command.args(args).env("SCION_DEVTOOLS", "0").env("SIMCTL_CHILD_SCION_DEVTOOLS", "0").env_remove(super::INITIAL_SCREEN_ENV);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the app: {e}"))?;
    let (tx, lines) = mpsc::channel();
    let out = child.stdout.take();
    std::thread::spawn(move || {
        for line in out.into_iter().flat_map(|out| BufReader::new(out).lines()).map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let err = child.stderr.take();
    // The end of what it complains about says why it ended.
    let complaints = std::thread::spawn(move || {
        let mut last = Vec::new();
        for line in err.into_iter().flat_map(|err| BufReader::new(err).split(b'\n')).map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line).into_owned();
            if line.contains("panicked") || line.contains("Terminating app") {
                last.clear();
            }
            if last.len() < 6 && !line.trim().is_empty() {
                last.push(line);
            }
        }
        last.join(" ")
    });
    let hung = loop {
        match lines.recv_timeout(SILENCE) {
            Ok(line) => told.hear(&line),
            Err(RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                break true;
            }
            Err(RecvTimeoutError::Disconnected) => break false,
        }
    };
    let status = child.wait().map_err(|e| format!("the app was lost: {e}"))?;
    let complaints = complaints.join().unwrap_or_default();
    Ok(if hung {
        format!("it said nothing for {} seconds and was ended", SILENCE.as_secs())
    } else {
        format!("the app ended with {status}: {complaints}")
    })
}

impl Told {
    fn hear(&mut self, line: &str) {
        let Ok(line) = serde_json::from_str::<Value>(line) else { return };
        let number = |key: &str| line[key].as_u64().and_then(|n| usize::try_from(n).ok());
        if let Some(name) = line["declared"].as_str() {
            if let Some(why) = line["unsupported"].as_str() {
                self.unsupported.insert(name.to_string(), why.to_string());
            } else if !self.declared.iter().any(|(known, ..)| known == name) {
                let id = line["id"].as_str().map(str::to_string);
                self.declared.push((name.to_string(), id, line["dir"].as_str().unwrap_or("launch").to_string()));
            }
        } else if let Some(at) = number("begin") {
            self.begun = Some(at);
        } else if let Some(at) = number("end") {
            self.ended.insert(at, Ended { still: line["still"] == true, waited: line["waited"] == true, tasks: line["tasks"].as_u64().unwrap_or(0) });
            if let Some(error) = line["error"].as_str() {
                self.lost.insert(at, error.to_string());
            }
        } else if line["done"] == true {
            self.done = true;
        }
    }
}

/// Reads what was written and makes the report of it.
fn judge(app: &str, looks: &[Look], told: &Told, out: &Path, options: &NativeOptions) -> NativeReport {
    let mut violations: Vec<AuditViolation> = Vec::new();
    let mut scenarios = Vec::new();
    let mut measuring = findings::Measuring::default();
    let (mut unreached, mut sheets, mut shortened, mut rich) = (0, 0, 0, 0);
    let mut held_back = Vec::new();
    let working = told.ended.values().filter(|ended| ended.tasks > 0 && !ended.waited).count();
    let mut pictures = Vec::new();
    for (at, (name, id, dir)) in told.declared.iter().enumerate() {
        for (look_at, look) in looks.iter().enumerate() {
            let number = at * looks.len() + look_at;
            let scenario = format!("{name} on {}", look.name);
            let picture = Path::new(dir).join(format!("{}.png", look.name));
            let tree = fs::read_to_string(out.join(&picture).with_extension("json")).ok();
            let tree = tree.and_then(|text| serde_json::from_str::<Value>(&text).ok()).filter(Value::is_object);
            let mut found = Vec::new();
            let reason = match (told.lost.get(&number), told.ended.get(&number), &tree) {
                (Some(why), ..) => Some(why.clone()),
                (None, None, _) => Some("no picture was taken".to_string()),
                (None, Some(_), None) => Some("its tree of views cannot be read".to_string()),
                (None, Some(ended), Some(tree)) => {
                    let read = findings::read(&scenario, id.as_deref(), tree);
                    found = read.violations;
                    unreached += read.unreached;
                    sheets += read.sheets;
                    shortened += read.shortened;
                    rich += read.rich;
                    held_back.extend(read.held_back.into_iter().map(|held| findings::HeldBack { route: name.clone(), ..held }));
                    measuring.add(read.measured);
                    pictures.push((scenario.clone(), name.clone(), picture.clone()));
                    ended.doubt()
                }
            };
            for violation in &mut found {
                violation.route = Some(name.clone());
            }
            let count = found.iter().filter(|v| v.blocks()).count();
            let outcome = match (&reason, count) {
                (_, 1..) => VerifyOutcome::Failed,
                // The app did not survive this screen, or the picture could not be written.
                (Some(_), 0) if told.lost.contains_key(&number) => VerifyOutcome::Failed,
                (Some(_), 0) => VerifyOutcome::Inconclusive,
                (None, 0) => VerifyOutcome::Passed,
            };
            violations.append(&mut found);
            scenarios.push(NativeScenario {
                name: scenario,
                route: name.clone(),
                picture: picture.display().to_string(),
                outcome,
                reason,
                passed: outcome == VerifyOutcome::Passed,
                violation_count: count,
            });
        }
    }
    measuring.finish();

    let comparison = options.baseline.as_ref().map(|dir| {
        if options.write_baseline { baseline::write(dir, out, &pictures) } else { baseline::compare(dir, out, &pictures) }
    });
    for changed in comparison.iter().flat_map(|comparison| &comparison.changed) {
        let mut violation = AuditViolation::new(&changed.scenario, ViolationKind::PictureChanged, 0, None, changed.message());
        violation.route = Some(changed.route.clone());
        if let Some(scenario) = scenarios.iter_mut().find(|scenario| scenario.name == changed.scenario) {
            (scenario.outcome, scenario.passed) = (VerifyOutcome::Failed, false);
            scenario.violation_count += 1;
        }
        violations.push(violation);
    }

    let mut kinds = BTreeMap::new();
    for violation in &violations {
        *kinds.entry(violation.kind.as_str()).or_insert(0) += 1;
    }
    let mut not_judged = vec![
        "an iPhone: this is UIKit in a window of a Mac, with the idiom of an iPad. No keyboard comes up, the status bar and \
         the home indicator are not drawn, and nothing here says how fast a phone is"
            .to_string(),
        "what moves: motion has ended before a picture is taken, and a material shows what lies behind it at rest".to_string(),
    ];
    if unreached > 0 {
        not_judged.push(format!(
            "touch on {unreached} controls over all scenarios that lie outside the window, under a bar or behind a row until \
             something is scrolled or swiped; their frames, texts and labels were judged"
        ));
    }
    if sheets > 0 {
        not_judged.push(format!(
            "the size and the heights of {sheets} sheets: on a Mac UIKit shows a sheet in a window of its own, as large as it \
             likes; what is in it was judged, and its picture ends in .sheet.png"
        ));
    }
    if shortened > 0 {
        not_judged.push(format!(
            "whether {shortened} texts over all scenarios may lose their end: they are names and the like, they have a limit of \
             lines of their own, and they end in an ellipsis"
        ));
    }
    if working > 0 {
        not_judged.push(format!(
            "whether {working} pictures show all there will be: a task that the app spawned had not ended, and nothing tells one \
             that still brings something from one that watches as long as the screen is open"
        ));
    }
    if rich > 0 {
        not_judged.push(format!(
            "where words break in {rich} texts of several styles over all scenarios; whether they fit was judged"
        ));
    }
    let total_violations = violations.iter().filter(|v| v.blocks()).count();
    let baseline_holds = comparison.as_ref().is_none_or(baseline::Comparison::holds);
    NativeReport {
        passed: total_violations == 0 && baseline_holds && scenarios.iter().all(|scenario| scenario.passed),
        tier: "catalyst",
        app: app.to_string(),
        system: mac_host::device().map(|device| device.version).unwrap_or_default(),
        pictures: out.display().to_string(),
        screens: told.declared.iter().map(|(name, ..)| name.clone()).collect(),
        unsupported: told.unsupported.clone(),
        total_scenarios: scenarios.len(),
        total_violations,
        tiers: TierSummary::of(&violations),
        kinds,
        scenarios,
        violations,
        held_back: findings::held_back(held_back),
        measuring,
        baseline: comparison,
        not_judged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Anybody can open the program like any other, with a double click or with "Reopen" after a crash. It then runs in their own
    /// home, and used to delete their documents and settings.
    #[test]
    #[ignore = "slow: builds an app for this Mac"]
    fn the_program_empties_no_home_but_the_one_made_for_it() {
        if let Err(why) = mac_host::check_target() {
            assert!(std::env::var_os("SCION_REQUIRE_IOS").is_none(), "SCION_REQUIRE_IOS is set, and nothing was executed: {why}");
            eprintln!("not executed: {why}");
            return;
        }
        let rows = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native-rows");
        let app = super::super::project_app(&rows).unwrap();
        let (host, _slot) = build(&app, None).unwrap();
        let Host::Mac(bundle) = &host else { panic!("it was built for a Mac") };
        let program = bundle.join("Contents/MacOS").join(bundle.file_stem().unwrap());

        let somebody = crate::ship::TempDirGuard::new("somebodys_home").unwrap();
        let kept = ["Documents/letter.txt", "Library/Preferences/com.example.plist"].map(|name| somebody.path().join(name));
        for file in &kept {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "mine").unwrap();
        }
        let home = somebody.path().display().to_string();
        let look = "phone-light;393;852;59;34;0;1;0";
        for args in [&[][..], &["--look", look, "--out", &home], &["--look", look, "--out", &home, "--home", &home]] {
            let ended = Command::new(&program).args(args).env("HOME", &home).stdin(Stdio::null()).output().unwrap();
            let said = String::from_utf8_lossy(&ended.stderr);
            assert!(kept.iter().all(|file| file.is_file()), "{args:?} deleted something: {said}");
            assert!(ended.status.code() == Some(2) && said.contains("scion verify --native"), "{args:?}: {} {said}", ended.status);
        }
        // Where Scion starts it, the home is its own and has the mark.
        run_once(&host, &["--out".into(), home.clone(), "--screen".into(), "none".into()], &mut Told::default()).unwrap();
        assert!(mac_host::home_of(bundle).join(MARK).is_file());
        let bundle = bundle.clone();
        drop(host);
        assert!(!bundle.exists(), "nothing is left that somebody could open");
    }

    /// What was asked of a server that never answers shows its spinner. That was passed, as the screen.
    #[test]
    fn a_picture_of_a_screen_that_still_waits_says_nothing_about_it() {
        let out = crate::ship::TempDirGuard::new("native_judge").unwrap();
        let looks = ["done", "waits", "moves"].map(|name| look(name, 0, false, 1.0, false));
        let mut told = Told::default();
        for line in [
            r#"{"declared":"home","id":"home","dir":"home"}"#,
            r#"{"end":0,"still":true,"waited":false,"error":null}"#,
            r#"{"end":1,"still":true,"waited":true,"error":null}"#,
            r#"{"end":2,"still":false,"waited":false,"error":null}"#,
            r#"{"done":true}"#,
        ] {
            told.hear(line);
        }
        fs::create_dir_all(out.path().join("home")).unwrap();
        let text = r#"{"class":"UILabel","frame":[0,0,90,20],"node":{"id":2,"kind":"Text","text":"Total","type":[1.35,3.1]}}"#;
        let tree = format!(
            r#"{{"window":[393,852],"tree":{{"class":"UIView","frame":[0,0,393,852],"node":{{"id":1,"kind":"View","tag":"scion:route:home"}},"children":[{text}]}}}}"#
        );
        for look in &looks {
            fs::write(out.path().join("home").join(format!("{}.json", look.name)), &tree).unwrap();
        }
        let report = judge("app", &looks, &told, out.path(), &NativeOptions::default());
        let outcomes: Vec<_> = report.scenarios.iter().map(|scenario| scenario.outcome).collect();
        assert_eq!(outcomes, [VerifyOutcome::Passed, VerifyOutcome::Inconclusive, VerifyOutcome::Inconclusive]);
        assert!(report.scenarios[1].reason.as_ref().unwrap().contains("still waited"));
        assert!(!report.passed);
        // One text of one route is one entry, however many pictures it is in.
        let held: Vec<_> = report.held_back.iter().map(|held| (held.route.as_str(), held.text.as_str(), held.pictures)).collect();
        assert_eq!(held, [("home", "Total", 3)]);
    }

    /// It had the id of the app itself: it replaced the developer's copy on the Simulator, and emptied what that had saved.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_program_is_an_app_of_its_own_on_a_simulator() {
        let dir = crate::ship::TempDirGuard::new("native_identity").unwrap();
        let bundle = dir.path().join("Mine.app");
        fs::create_dir_all(&bundle).unwrap();
        fs::copy("/usr/bin/true", bundle.join("mine")).unwrap();
        let plist = |id: &str| {
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>mine</string><key>CFBundleIdentifier</key><string>{id}</string></dict></plist>\n")
        };
        fs::write(bundle.join("Info.plist"), plist("com.example.mine")).unwrap();
        assert_eq!(rename(&bundle).unwrap(), "com.example.mine.scion-verify");
        assert!(fs::read_to_string(bundle.join("Info.plist")).unwrap().contains("<string>com.example.mine.scion-verify</string>"));

        // An app with that id that somebody else made keeps what it has.
        let home = dir.path().join("home");
        fs::create_dir_all(&home).unwrap();
        assert!(is_ours("com.example.mine.scion-verify", &home).unwrap_err().contains("com.example.mine.scion-verify"));
        mark(&home).unwrap();
        assert_eq!(is_ours("com.example.mine.scion-verify", &home), Ok(()));
    }

    #[test]
    fn a_macos_without_text_sizes_is_refused_by_name() {
        assert!(too_old("13.6.1").is_some_and(|why| why.contains("macOS 14") && why.contains("13.6.1")));
        for fits in ["14.0", "26.2", ""] {
            assert_eq!(too_old(fits), None, "{fits}");
        }
    }
}
