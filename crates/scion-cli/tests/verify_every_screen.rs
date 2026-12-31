//! `scion verify` opens every screen an app declares and finds what is wrong on each, and says so when it
//! has not looked.
//!
//! Until it did, a report was about the screen the app launches on, one of twenty-six in each lab, and
//! nothing in it said so. So the app below has a clean launch screen and a fault of every kind behind it.
//! `Page<true>` lists its screens; `Page<false>` is the same app without the list, which is what every
//! report used to be about.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_cli::scaffold::ScionSource;
use scion_cli::verify::{
    OpenedBy, RouteReport, VerifyOutcome, VerifyReport, VerifyScope, ViolationKind, run_verify_scoped, run_verify_with_builder,
};
use scion_ui::prelude::*;
use serde_json::Value;

/// Screens with one fault each, and the kind it is. None of them is the one the app opens on.
const PLANTED: &[(&str, ViolationKind)] = &[
    ("zero-area", ViolationKind::ZeroArea),
    ("overflow", ViolationKind::HorizontalOverflow),
    ("tiny-target", ViolationKind::TouchTargetTooSmall),
    ("unnamed", ViolationKind::MissingA11yLabel),
    ("hint", ViolationKind::RedundantA11yHint),
    ("truncated", ViolationKind::TextTruncation),
    ("faint", ViolationKind::LowContrast),
    ("placeholder", ViolationKind::PlaceholderCopy),
    ("repeated", ViolationKind::DuplicatedBoilerplate),
    ("siblings", ViolationKind::SiblingOverlap),
    ("controls", ViolationKind::InteractiveOverlap),
    ("blank", ViolationKind::BlankScreen),
    ("redirected", ViolationKind::RouteNotShown),
    ("empty-label", ViolationKind::ZeroArea),
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Page<const LISTED: bool>(&'static str);

/// Every id there is, so that a route can be made from one.
const IDS: &[&str] = &[
    "home", "settings", "zero-area", "overflow", "tiny-target", "unnamed", "hint", "truncated", "faint", "placeholder",
    "repeated", "siblings", "controls", "blank", "redirected", "empty-label",
];

impl<const LISTED: bool> Route for Page<LISTED> {
    fn route_id(&self) -> String {
        self.0.to_string()
    }

    fn from_route_id(id: &str) -> Option<Self> {
        IDS.iter().find(|known| **known == id).map(|known| Self(known))
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        if LISTED { IDS.iter().map(|id| Self(id).into()).collect() } else { Vec::new() }
    }
}

fn planted_screen(cx: &mut UiContext<'_>, id: &str) {
    match id {
        "zero-area" => {
            cx.text("Accounts");
            cx.text("Balance").width(0.0).height(20.0);
        }
        "overflow" => {
            cx.view(|_| {}).width(900.0).height(20.0);
            cx.text("Wide");
        }
        "tiny-target" => {
            cx.view(|_| {}).width(20.0).height(20.0).a11y_label("Go").on_tap(|| {});
        }
        "unnamed" => {
            cx.button("").width(60.0).height(60.0);
        }
        "hint" => {
            cx.button("Send").a11y_hint("Send").min_height(48.0);
        }
        "truncated" => {
            // Wide enough for every word at every size, so that the height is its one fault.
            cx.text("Three things to do before the end of the month").width(280.0).height(10.0);
        }
        "faint" => {
            cx.vstack(|cx| {
                cx.text("Due today").text_color(0xEEEE_EEFF);
            })
            .background(0xFFFF_FFFF);
        }
        "placeholder" => {
            cx.text("Lorem ipsum dolor");
        }
        "repeated" => {
            for _ in 0..4 {
                cx.vstack(|cx| {
                    cx.text("Revenue");
                });
            }
        }
        "siblings" => {
            cx.hstack(|cx| {
                cx.view(|_| {}).width(100.0).height(40.0);
                cx.view(|_| {}).width(100.0).height(40.0).margin_start(-60.0);
            });
            cx.text("Above");
        }
        "controls" => {
            cx.zstack(|cx| {
                cx.button("Save").width(280.0).height(80.0);
                cx.button("Cancel").width(280.0).height(80.0);
            })
            .width(280.0)
            .height(100.0);
        }
        "empty-label" => {
            // In a row, where it is as wide as its words. In a column it would be as wide as the column.
            cx.hstack(|cx| {
                cx.text("Hello, ");
                cx.text("");
            });
        }
        "blank" => {}
        other => {
            cx.text(other.to_string());
        }
    }
}

fn app<const LISTED: bool>(rt: &mut Runtime) {
    rt.build(|cx| {
        let router = Router::create_with_tabs(cx, vec![Page::<LISTED>("home"), Page("settings")]);
        RouterHost::new(router).transition_style(TransitionStyle::None).mount(cx, move |cx, page: &Page<LISTED>| {
            if page.0 == "redirected" {
                // What a guard inside a screen does: the router was asked for this one and shows another.
                router.replace(Page("home"));
            }
            let id = page.0;
            cx.screen(move |cx| planted_screen(cx, id));
        });
    });
}

fn detail<'a>(report: &'a VerifyReport, name: &str) -> &'a RouteReport {
    report.routes.details.iter().find(|route| route.requested == name).unwrap_or_else(|| panic!("no `{name}` in {:?}", report.routes))
}

#[test]
fn a_fault_behind_the_launch_screen_is_found_on_the_screen_it_is_on() {
    let report = run_verify_with_builder("planted", app::<true>);
    for (id, kind) in PLANTED {
        let kinds: BTreeSet<_> =
            report.violations.iter().filter(|v| v.route.as_deref() == Some(*id)).map(|v| v.kind).collect();
        assert_eq!(kinds, [*kind].into(), "on `{id}`");
        // And whoever reads only the scenario is told as well.
        let scenarios = report.violations.iter().filter(|v| v.route.as_deref() == Some(*id));
        assert!(scenarios.map(|v| &v.scenario).all(|scenario| scenario.starts_with(&format!("{id} on "))));
    }
    // The clean ones are clean, so it is not the audit that fails everything.
    let clean: Vec<&str> = report.routes.verified.iter().map(String::as_str).collect();
    assert_eq!(clean, ["home", "settings", "hint"], "a hint that repeats its label is told and does not block");
    assert_eq!(report.routes.requested, IDS);
    assert_eq!(report.routes.failed.len(), PLANTED.len() - 1);
    assert!(!report.routes.observed.contains(&"redirected".to_string()));
    assert_eq!(report.routes.outcome, VerifyOutcome::Failed);
    assert!(!report.passed);
    assert_eq!(report.routes.launch.as_deref(), Some("home"));
    assert_eq!(report.total_scenarios, 24 * IDS.len());
}

/// The same app and the same faults, seen the way every report used to see them.
#[test]
fn the_launch_screen_alone_finds_none_of_them_and_says_that_it_is_alone() {
    let report = run_verify_with_builder("planted", app::<false>);
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    assert!(report.passed, "nothing it looked at is wrong");
    assert_eq!(report.routes.outcome, VerifyOutcome::NotExecuted, "and that is not `passed`");
    assert!(report.routes.verified.is_empty() && report.routes.requested.is_empty());
    assert!(report.not_judged.iter().any(|line| line.contains("only the launch screen")), "{:?}", report.not_judged);

    // Who asks for all of them is not answered with one.
    let asked = run_verify_scoped("planted", app::<false>, &VerifyScope::AllScreens, None);
    assert!(!asked.passed && asked.error.is_some_and(|error| error.contains("every_route")));
}

#[test]
fn one_screen_is_verified_by_itself_and_only_if_it_was_seen() {
    let screen = |id: &str| run_verify_scoped("planted", app::<true>, &VerifyScope::Screen(id.into()), None);
    let clean = screen("settings");
    assert!(clean.passed, "{:?} {:?}", clean.violations, clean.routes);
    assert_eq!(clean.routes.requested, ["settings"]);
    assert_eq!((clean.scenarios.len(), detail(&clean, "settings").opened_by), (24, OpenedBy::Tab));
    let faulty = screen("overflow");
    assert!(!faulty.passed && faulty.violations.iter().all(|v| v.route.as_deref() == Some("overflow")));

    // The router knows no such screen, so the app stays where it is. That is not the screen asked for.
    let unknown = screen("checkout");
    assert!(!unknown.passed);
    assert_eq!(unknown.routes.failed, ["checkout"]);
    assert_eq!(detail(&unknown, "checkout").observed.as_deref(), Some("home"));

    // One the app forgot to list still opens, by its id.
    let unlisted = run_verify_scoped("planted", app::<false>, &VerifyScope::Screen("settings".into()), None);
    assert!(unlisted.passed, "{:?}", unlisted.routes);
}

// --- Gates, modals, links and states ------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shop {
    SignIn,
    Lock,
    Orders,
    Order(u32),
    Filters,
    Scanner,
    /// Behind the gate, with a link that is sent to the wrong place.
    Refund,
}

/// An app's own state, that a fixture reaches through the runtime.
struct Orders;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    Ready,
    None,
    Loading,
}

impl Bloc for Orders {
    type State = Load;
    type Event = Load;

    fn reduce(state: &mut Load, event: Load) -> Effect<Load> {
        *state = event;
        Effect::none()
    }
}

thread_local! {
    static SIGNED_IN: Cell<bool> = const { Cell::new(false) };
}

fn set(rt: &mut Runtime, load: Load) {
    rt.enter(|| rt.use_store::<Orders>().dispatch(load));
}

impl Route for Shop {
    fn route_id(&self) -> String {
        match self {
            Self::SignIn => "sign-in".into(),
            Self::Lock => "lock".into(),
            Self::Orders => "orders".into(),
            Self::Order(id) => format!("order/{id}"),
            Self::Filters => "filters".into(),
            Self::Scanner => "scanner".into(),
            Self::Refund => "refund".into(),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        match url.strip_prefix("shop://")? {
            "refund" => Some(Self::Orders),
            other => other.strip_prefix("order/")?.parse().ok().map(Self::Order),
        }
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![
            RouteFixture::new(Self::SignIn).signed_out(),
            RouteFixture::new(Self::Lock).signed_out(),
            Self::Orders.into(),
            RouteFixture::new(Self::Orders).state(ScreenState::Empty).prepare(|rt| set(rt, Load::None)),
            RouteFixture::new(Self::Orders).state(ScreenState::Loading).prepare(|rt| set(rt, Load::Loading)),
            // Says that it is an error and does nothing to bring one about.
            RouteFixture::new(Self::Orders).state(ScreenState::Error),
            RouteFixture::new(Self::Order(1)).deep_link("shop://order/1"),
            // Does something, and the screen is the same for it.
            RouteFixture::new(Self::Order(1)).state(ScreenState::Loading).prepare(|rt| set(rt, Load::Loading)),
            RouteFixture::new(Self::Order(999)).state(ScreenState::Error),
            RouteFixture::new(Self::Filters).modal(),
            RouteFixture::new(Self::Scanner).unsupported("needs a camera"),
            RouteFixture::new(Self::Refund).deep_link("shop://refund"),
        ]
    }
}

fn shop(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        cx.create_store::<Orders>(Load::Ready);
        let router = Router::create_with_tabs(cx, vec![Shop::Orders]);
        router.gate(|| SIGNED_IN.get(), Shop::SignIn);
        RouterHost::new(router).transition_style(TransitionStyle::None).mount_with_tabs(
            cx,
            &[("bag", "Orders")],
            theme,
            move |cx, route| {
                let line = match (route, cx.use_store::<Orders>().with_state(|state| *state)) {
                    (Shop::Orders, Load::None) => "No orders yet".to_string(),
                    (Shop::Orders, Load::Loading) => "Fetching your orders".to_string(),
                    (Shop::Order(999), _) => "This order is gone".to_string(),
                    (route, _) => format!("The page of {}", route.route_id()),
                };
                cx.screen(move |cx| {
                    cx.text(line).text_color(theme.ink);
                });
            },
        );
    });
}

#[test]
fn a_route_is_opened_the_way_the_app_opens_it_and_reported_as_what_was_seen() {
    let report = run_verify_with_builder("shop", shop);
    let routes = &report.routes;
    let opened = |name: &str| detail(&report, name).opened_by;
    assert_eq!(routes.launch.as_deref(), Some("sign-in"), "this app opens on its gate");
    assert_eq!((opened("sign-in"), opened("lock"), opened("filters")), (OpenedBy::Launch, OpenedBy::Push, OpenedBy::Modal));
    assert_eq!((opened("orders"), opened("order/1"), opened("scanner")), (OpenedBy::Tab, OpenedBy::Push, OpenedBy::Nothing));

    assert_eq!(
        routes.verified,
        ["sign-in", "lock", "orders", "orders [empty]", "orders [loading]", "order/1", "order/999 [error]", "filters"],
        "{:?}",
        routes.details
    );
    assert_eq!(routes.unsupported, ["scanner"]);
    assert_eq!(detail(&report, "scanner").reason.as_deref(), Some("needs a camera"));
    // A state that nothing brings about, and one that looks like the content, are not known to be shown.
    assert_eq!(routes.inconclusive, ["orders [error]", "order/1 [loading]"]);
    assert!(detail(&report, "orders [error]").observed.is_none(), "it was not opened");
    assert!(routes.observed.contains(&"order/1 [loading]".to_string()), "this one was, and its screen seen");
    // The list and the outcome of each route agree.
    let sum = routes.verified.len() + routes.failed.len() + routes.unsupported.len() + routes.inconclusive.len();
    assert_eq!(sum, routes.requested.len());

    // The link of `refund` leads to the orders; the one of `order/1` is right and waits behind the gate.
    assert_eq!(routes.failed, ["refund"]);
    let link = |name: &str| detail(&report, name).deep_link.as_ref().map(|link| link.outcome);
    assert_eq!((link("order/1"), link("refund")), (Some(VerifyOutcome::Passed), Some(VerifyOutcome::Failed)));
    let kinds: Vec<_> = report.violations.iter().map(|v| (v.route.as_deref(), v.kind)).collect();
    assert_eq!(kinds, [(Some("refund"), ViolationKind::DeepLinkMisroutes)]);
    assert_eq!(report.violations[0].kind, "deep_link_misroutes");
    assert!(!report.passed);
    assert!(!SIGNED_IN.get(), "the screens behind the gate were opened, and nobody was signed in for it");
}

// --- An app whose links go round the gate -------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Vault<const CAREFUL: bool>(bool);

impl<const CAREFUL: bool> Route for Vault<CAREFUL> {
    fn route_id(&self) -> String {
        if self.0 { "secret".into() } else { "sign-in".into() }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        (url == "vault://secret").then_some(Self(true))
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![RouteFixture::new(Self(false)).signed_out(), RouteFixture::new(Self(true)).deep_link("vault://secret")]
    }
}

fn vault<const CAREFUL: bool>(rt: &mut Runtime) {
    rt.build(|cx| {
        let router = Router::create(cx, Vault::<CAREFUL>(true));
        router.gate(|| false, Vault(false));
        RouterHost::new(router).transition_style(TransitionStyle::None).mount(cx, move |cx, page: &Vault<CAREFUL>| {
            let secret = page.0;
            cx.screen(move |cx| {
                cx.text(if secret { "The recipe" } else { "Sign in" });
                if !secret && !CAREFUL {
                    // The sign-in shows what is waiting behind it, which is the page itself.
                    cx.view(|cx| {
                        cx.text("The recipe");
                    })
                    .tag(format!("{}secret", scion_core::ROUTE_TAG));
                }
            });
        });
    });
}

#[test]
fn a_link_that_shows_what_is_behind_a_closed_gate_is_found() {
    let kinds = |report: &VerifyReport| report.violations.iter().map(|v| v.kind.as_str()).collect::<BTreeSet<_>>();
    let careful = run_verify_with_builder("vault", vault::<true>);
    assert!(careful.passed, "{:?} {:?}", careful.violations, careful.routes);
    assert_eq!(kinds(&run_verify_with_builder("vault", vault::<false>)), ["deep_link_passes_gate"].into());
}

// --- What is not known is not a pass ------------------------------------------------------------

/// The router moves and nothing in the tree says what is on the screen: here the app draws a line of its own
/// and leaves the router alone. The router would say `settings`.
#[test]
fn a_router_that_moved_is_no_evidence_that_the_screen_did() {
    let report = run_verify_with_builder("deaf", |rt| {
        rt.build(|cx| {
            let _router = Router::create_with_tabs(cx, vec![Page::<true>("home"), Page("settings")]);
            cx.screen(|cx| {
                cx.text("Always this");
            });
        });
    });
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    assert_eq!(report.routes.inconclusive, IDS);
    assert!(report.routes.observed.is_empty() && report.routes.verified.is_empty());
    assert!(!report.passed && report.error.is_some());
    assert_eq!(report.routes.outcome, VerifyOutcome::Inconclusive);
}

/// Two pages with one id: seeing it does not say which of them it was.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Twin(u8);

impl Route for Twin {
    fn route_id(&self) -> String {
        "twin".into()
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![Self(1).into(), Self(2).into()]
    }
}

#[test]
fn routes_that_share_an_id_are_not_told_apart_and_not_passed() {
    let report = run_verify_with_builder("twins", |rt| {
        rt.build(|cx| {
            let router = Router::create(cx, Twin(1));
            RouterHost::new(router).mount(cx, |cx, twin| {
                let line = format!("Page {}", twin.0);
                cx.screen(move |cx| {
                    cx.text(line);
                });
            });
        });
    });
    assert_eq!((report.passed, report.routes.inconclusive.len()), (false, 2), "{:?}", report.routes);
}

/// What an app saved on one screen is not there for the next one, or a report would depend on the order.
#[test]
fn every_screen_is_seen_as_after_a_first_launch() {
    let dir = std::env::temp_dir().join(format!("scion-verify-data-{}", std::process::id()));
    let file = dir.join("seen");
    let build = {
        let file = file.clone();
        move |rt: &mut Runtime| {
            let visits = fs::read_to_string(&file).unwrap_or_default();
            let (here, file) = (visits.clone(), file.clone());
            rt.build(|cx| {
                let router = Router::create_with_tabs(cx, vec![Page::<true>("home"), Page("settings")]);
                RouterHost::new(router).mount(cx, move |cx, page: &Page<true>| {
                    let _ = fs::create_dir_all(file.parent().unwrap());
                    let _ = fs::write(&file, page.0);
                    // Faulty once another screen has been here.
                    let stale = !here.is_empty() && here != page.0 && here != "home";
                    cx.screen(move |cx| {
                        cx.view(|_| {}).width(if stale { 5000.0 } else { 10.0 }).height(10.0);
                        cx.text("Page");
                    });
                });
            });
        }
    };
    let stale = |report: &VerifyReport| report.violations.iter().any(|v| v.kind == ViolationKind::HorizontalOverflow);
    assert!(stale(&run_verify_scoped("data", &build, &VerifyScope::Declared, None)), "the plant does nothing");
    let _ = fs::remove_dir_all(&dir);
    assert!(!stale(&run_verify_scoped("data", &build, &VerifyScope::Declared, Some(&dir))));
    let _ = fs::remove_dir_all(&dir);
}

// --- The command --------------------------------------------------------------------------------

struct App(PathBuf);

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const FAULTY_APP: &str = r#"//! Two screens, and the second has a button nobody can hit.
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page { Home, Detail }

impl Route for Page {
    fn route_id(&self) -> String {
        match self { Self::Home => "home".into(), Self::Detail => "detail".into() }
    }
    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![Self::Home.into(), Self::Detail.into()]
    }
}

/// Mounts the app.
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let router = Router::create(cx, Page::Home);
        RouterHost::new(router).mount(cx, |cx, page| {
            let size = if *page == Page::Home { 80.0 } else { 10.0 };
            cx.screen(move |cx| { cx.button("+").width(size).height(size); });
        });
    });
}
"#;

/// Compiles an app and its harness, so it is the slow one here. It is the only test in which the list is read
/// by a `scion` that was built without the app.
#[test]
fn the_command_verifies_every_screen_without_being_asked() {
    let dir = std::env::temp_dir().join(format!("scion-verify-every-screen-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let app = App(dir);
    let scion = ScionSource::built_from().unwrap().scion_dependency();
    let manifest =
        format!("[package]\nname = \"two-screens\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\n{scion}\n");
    fs::write(app.0.join("Cargo.toml"), manifest).unwrap();
    fs::write(app.0.join("src/lib.rs"), FAULTY_APP).unwrap();
    let verify = |more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(["verify", "--dir"])
            .arg(&app.0)
            .args(more)
            // Left over in a shell. It does not decide what is verified.
            .env("SCION_INITIAL_SCREEN", "home")
            .env_remove("SCION_APP_DATA_DIR")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {stderr}"));
        (out.status.success(), report, stderr)
    };
    let (ok, report, stderr) = verify(&[]);
    assert!(!ok && report["passed"] == false, "{report}");
    assert_eq!(report["routes"]["verified"], serde_json::json!(["home"]));
    assert_eq!(report["routes"]["failed"], serde_json::json!(["detail"]));
    assert!(stderr.contains("2 routes requested: 2 observed, 1 verified, 1 failed"), "{stderr}");
    let violations = report["violations"].as_array().unwrap();
    assert!(violations.iter().all(|v| v["route"] == "detail"), "{violations:?}");
    assert!(violations.iter().any(|v| v["kind"] == "touch_target_too_small"), "{violations:?}");

    let (ok, report, _) = verify(&["--screen", "/home"]);
    assert!(ok && report["routes"]["observed"] == serde_json::json!(["home"]), "{report}");
    let (ok, report, _) = verify(&["--screen", "detail"]);
    assert!(!ok && report["requested_screen"] == "detail");
    let (ok, report, _) = verify(&["--all-screens", "--summary"]);
    assert!(!ok && report["routes"]["details"].as_array().is_some_and(|details| details.len() == 1), "{report}");
    let (ok, report, _) = verify(&["--all-screens", "--screen", "home"]);
    assert!(!ok && report["error"].is_string());
    assert!(Path::new(&app.0).join("src").is_dir());
}

/// Whoever starts an app does not have to know of `every_route` for `scion verify` to look at all of it, also after a feature
/// was added. Only the launch screen was opened, and the rest never.
#[test]
fn a_new_app_is_verified_on_every_tab_it_has() {
    let home = std::env::temp_dir().join(format!("scion-verify-new-app-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let app = App(home);
    let root = scion_cli::scaffold::scaffold_project(&app.0, "fresh").unwrap().root;
    scion_cli::grow::add_feature(&root, "orders").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_scion")).args(["verify", "--all-screens", "--dir"]).arg(&root).output().unwrap();
    let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let routes = |which: &str| report["routes"][which].clone();
    assert_eq!(routes("requested"), serde_json::json!(["home", "explore", "profile", "orders"]), "a tab is not declared");
    assert_eq!(routes("observed"), routes("requested"), "a tab is declared and was not opened");
    assert_eq!(routes("failed"), serde_json::json!([]), "a tab was opened and has faults: {:#}", report["violations"]);
    assert!(out.status.success(), "{report:#}");
}
