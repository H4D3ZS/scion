//! Every screen an app declares ([`Route::every_route`](scion_router::Route::every_route)), opened one at a
//! time and audited like the one it launches on.
//!
//! A request proves nothing about what is on the screen, and neither does the router: it can be moved while
//! the app goes on showing something else. So a route counts as shown when its container is visible in the
//! mounted tree. `RouterHost` tags that container with the route it built it for, and nothing else is read.

use std::collections::BTreeMap;
use std::path::Path;

use scion_core::{FRAME_BUDGET_P99_MS, ROUTE_TAG, Runtime, Viewport, WidgetKind};
use scion_layout::LayoutEngine;
use scion_router::ScreenState;
use scion_router::probe::{self, DeclaredRoute, RouterProbe};
use serde::Serialize;

use super::{AuditViolation, ScreenAudit, VerifyOutcome, ViolationKind, audit_screen, device_matrix, run_frame_budget};

/// Which screens to verify.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VerifyScope {
    /// The launch screen and every route the app declares. An app that declares none is verified on its launch
    /// screen, and the report says that this is all it was.
    #[default]
    Declared,
    /// The same, and an app that declares no routes does not pass.
    AllScreens,
    /// The route with this id and nothing else. It does not pass unless it was seen.
    Screen(String),
}

/// How a route was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenedBy {
    /// The app launches on it.
    Launch,
    /// Its tab was selected.
    Tab,
    /// It was pushed.
    Push,
    /// It was presented.
    Modal,
    /// It was not.
    Nothing,
}

/// What became of the URL a route declares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkReport {
    /// The URL.
    pub url: String,
    /// `passed` when it leads to the route, and not past a closed gate.
    pub outcome: VerifyOutcome,
}

/// One declared route: what was asked for, what was seen, and what that says.
#[derive(Clone, Debug, Serialize)]
pub struct RouteReport {
    /// The route's id, with its state when that is not `content`: `goals [empty]`.
    pub requested: String,
    /// The state it was to be shown in.
    pub state: &'static str,
    /// How it was opened.
    pub opened_by: OpenedBy,
    /// Whether it was opened with the app's gate closed.
    pub signed_out: bool,
    /// The routes whose screens were visible, read from the mounted tree. `None` when there was no such screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed: Option<String>,
    /// What this says about the route.
    pub outcome: VerifyOutcome,
    /// Why it is not `passed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// How many scenarios it was audited in.
    pub scenarios: usize,
    /// Those with a blocking finding.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed_scenarios: Vec<String>,
    /// Blocking findings on it.
    pub violations: usize,
    /// P99 frame cost on it, in milliseconds of CPU time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p99_frame_ms: Option<f64>,
    /// Whether the app gets back to it after a restart, by [`Route::from_route_id`](scion_router::Route::from_route_id).
    pub restores: bool,
    /// The URL that leads to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deep_link: Option<LinkReport>,
    /// Whether its own screen was visible in every scenario.
    #[serde(skip)]
    seen: bool,
    /// What was to be read on it.
    #[serde(skip)]
    shows: String,
}

/// Which screens of an app were verified. The lists hold the names in [`RouteReport::requested`].
#[derive(Clone, Debug, Serialize)]
pub struct RouteCoverage {
    /// `passed` when every declared route that can be shown here was seen and has no blocking finding.
    /// `not-executed` when the app declares none, `unsupported` when it has no router, and in both cases
    /// only the launch screen was looked at.
    pub outcome: VerifyOutcome,
    /// What was verified, in one line.
    pub summary: String,
    /// Why it is not `passed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The route the app launches on, read from the mounted tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<String>,
    /// Every route that was to be verified.
    pub requested: Vec<String>,
    /// Those that were seen on the screen, in every scenario.
    pub observed: Vec<String>,
    /// Those that were seen and have no blocking finding.
    pub verified: Vec<String>,
    /// Those that were seen and have one, and those in whose place another screen was seen.
    pub failed: Vec<String>,
    /// Those the app says cannot be shown without a device.
    pub unsupported: Vec<String>,
    /// Those of which nothing can be said.
    pub inconclusive: Vec<String>,
    /// How many of the routes show each state. A zero is a state nobody looked at.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<&'static str, usize>,
    /// Each route.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<RouteReport>,
}

impl RouteCoverage {
    fn without_routes(outcome: VerifyOutcome, reason: String, launch: Option<String>) -> Self {
        Self {
            outcome,
            summary: format!("only the launch screen was verified: {reason}"),
            reason: Some(reason),
            launch,
            requested: Vec::new(),
            observed: Vec::new(),
            verified: Vec::new(),
            failed: Vec::new(),
            unsupported: Vec::new(),
            inconclusive: Vec::new(),
            states: BTreeMap::new(),
            details: Vec::new(),
        }
    }

    fn of(details: Vec<RouteReport>, launch: Option<String>) -> Self {
        let named = |keep: &dyn Fn(&RouteReport) -> bool| -> Vec<String> {
            details.iter().filter(|route| keep(route)).map(|route| route.requested.clone()).collect()
        };
        let ended = |outcome: VerifyOutcome| named(&|route| route.outcome == outcome);
        let (verified, failed) = (ended(VerifyOutcome::Passed), ended(VerifyOutcome::Failed));
        let (unsupported, inconclusive) = (ended(VerifyOutcome::Unsupported), ended(VerifyOutcome::Inconclusive));
        let of = |names: &[String], what: &str| {
            format!("{} of {} routes {what}: {}", names.len(), details.len(), names.join(", "))
        };
        let (outcome, reason) = if !failed.is_empty() {
            (VerifyOutcome::Failed, Some(of(&failed, "failed")))
        } else if !inconclusive.is_empty() {
            (VerifyOutcome::Inconclusive, Some(of(&inconclusive, "could not be judged")))
        } else if verified.is_empty() {
            (VerifyOutcome::Unsupported, Some(of(&unsupported, "cannot be shown without a device")))
        } else {
            (VerifyOutcome::Passed, None)
        };
        let observed = named(&|route| route.seen);
        let counted = [
            ("observed", &observed),
            ("verified", &verified),
            ("failed", &failed),
            ("inconclusive", &inconclusive),
            ("unsupported", &unsupported),
        ];
        let counts: Vec<String> = counted.iter().map(|(what, names)| format!("{} {what}", names.len())).collect();
        let summary = format!("{} routes requested: {}", details.len(), counts.join(", "));
        let count = |state: ScreenState| details.iter().filter(|route| route.state == state.name()).count();
        Self {
            outcome,
            summary,
            reason,
            launch,
            requested: named(&|_| true),
            observed,
            verified,
            failed,
            unsupported,
            inconclusive,
            states: ScreenState::ALL.into_iter().map(|state| (state.name(), count(state))).collect(),
            details,
        }
    }

    /// Whether `scope` was covered.
    #[must_use]
    pub fn satisfies(&self, scope: &VerifyScope) -> bool {
        match scope {
            VerifyScope::Declared => !matches!(self.outcome, VerifyOutcome::Failed | VerifyOutcome::Inconclusive),
            VerifyScope::AllScreens | VerifyScope::Screen(_) => self.outcome == VerifyOutcome::Passed,
        }
    }

    /// What this leaves unseen, for [`VerifyReport::not_judged`](super::VerifyReport::not_judged).
    pub(super) fn not_judged(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.outcome == VerifyOutcome::NotExecuted {
            out.push(self.summary.clone());
        }
        let missing: Vec<&str> = self.states.iter().filter(|(_, count)| **count == 0).map(|(state, _)| *state).collect();
        if !missing.is_empty() {
            out.push(format!("no route is declared in these states, so none was opened in one: {}", missing.join(", ")));
        }
        out
    }
}

/// The routes whose screens are visible in `rt`, by the containers `RouterHost` built for them.
pub(super) fn shown_routes(rt: &Runtime, layout: &LayoutEngine, vp: &Viewport) -> Vec<String> {
    rt.nodes()
        .filter(|(id, _)| !super::hidden_in_tree(rt, *id, vp))
        .filter(|(id, _)| layout.frame(*id).is_some_and(|frame| frame.width > 0.0 && frame.height > 0.0))
        .filter_map(|(_, node)| node.tag.as_deref()?.strip_prefix(ROUTE_TAG).map(str::to_string))
        .collect()
}

/// Every text, picture and control visible on the screen of `route`, as one string. Empty when a person would
/// see nothing there.
pub(super) fn what_shows(rt: &Runtime, layout: &LayoutEngine, vp: &Viewport, route: &str) -> String {
    let mut out = Vec::new();
    let is_its_container = |tag: &str| tag.strip_prefix(ROUTE_TAG) == Some(route);
    let mut stack: Vec<_> =
        rt.nodes().filter(|(_, node)| node.tag.as_deref().is_some_and(is_its_container)).map(|(id, _)| id).collect();
    while let Some(id) = stack.pop() {
        let Some(node) = rt.get_node(id) else { continue };
        if super::hidden_in_tree(rt, id, vp) {
            continue;
        }
        let holds_others = matches!(
            node.kind,
            WidgetKind::Screen | WidgetKind::View | WidgetKind::ScrollView | WidgetKind::LazyList
        );
        let has_area = layout.frame(id).is_some_and(|frame| frame.width > 0.0 && frame.height > 0.0);
        if has_area && (!holds_others || node.is_interactive()) {
            out.push(format!("{:?} {}", node.kind, node.text.as_deref().or(node.a11y_label.as_deref()).unwrap_or("")));
        }
        stack.extend(node.children.iter().rev().copied());
    }
    out.join("|")
}

/// Which router of the app, and which of its declared routes.
type Which = (usize, usize);

/// An app and where it keeps its data while it is verified.
pub(super) struct Subject<'a> {
    pub(super) build: &'a dyn Fn(&mut Runtime),
    /// Emptied before each route, so that what one screen saved is not what the next one shows.
    pub(super) app_data: Option<&'a Path>,
}

impl Subject<'_> {
    /// Forgets what the app saved.
    pub(super) fn start_over(&self) {
        if let Some(dir) = self.app_data {
            // It is not there before the first launch.
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The app at launch, with its routers.
    fn launch(&self, rt: &mut Runtime) -> Vec<RouterProbe> {
        let ((), routers) = probe::record(|| (self.build)(rt));
        let _ = rt.flush_mutations();
        routers
    }

    /// What it declares, asked of an app that was built for this and is thrown away.
    pub(super) fn declared(&self) -> (Vec<RouterProbe>, Vec<(Which, DeclaredRoute)>) {
        self.start_over();
        let mut rt = Runtime::with_viewport(device_matrix().remove(0).1);
        let routers = self.launch(&mut rt);
        let mut declared = Vec::new();
        for (at, router) in routers.iter().enumerate() {
            declared.extend(router.declared(&rt).into_iter().enumerate().map(|(index, route)| ((at, index), route)));
        }
        (routers, declared)
    }

    /// The findings of following `url` to the route `id`, once signed in and once not.
    fn follow(&self, router: usize, url: &str, route: &DeclaredRoute, name: &str) -> Vec<AuditViolation> {
        let (scenario, vp) = device_matrix().remove(0);
        let shown_after = |sign_in: bool| -> Option<Vec<String>> {
            self.start_over();
            let mut rt = Runtime::with_viewport(vp);
            let routers = self.launch(&mut rt);
            let router = routers.get(router)?;
            // Without a gate there is nothing to be kept out of.
            if !sign_in && !router.is_gated(&rt) {
                return None;
            }
            if sign_in {
                router.lift_gate(&mut rt);
            }
            router.follow(&mut rt, url);
            let (layout, _) = super::lay_out(&mut rt);
            let shown = shown_routes(&rt, &layout, &vp);
            Some(shown)
        };
        let at = format!("{name} on {scenario}");
        let mut found = Vec::new();
        let list = |shown: &[String]| if shown.is_empty() { "no route".to_string() } else { shown.join(", ") };
        if let Some(shown) = shown_after(true).filter(|shown| !shown.contains(&route.id)) {
            let message = format!("`{url}` is declared to lead to `{}`, and the app shows {}", route.id, list(&shown));
            found.push(AuditViolation::new(&at, ViolationKind::DeepLinkMisroutes, 0, None, message));
        }
        if !route.signed_out && shown_after(false).is_some_and(|shown| shown.contains(&route.id)) {
            let message = format!("`{url}` shows `{}` to someone who has not passed the gate", route.id);
            found.push(AuditViolation::new(&at, ViolationKind::DeepLinkPassesGate, 0, None, message));
        }
        found
    }
}

/// What opening and auditing the declared routes gave.
pub(super) struct Routes {
    pub(super) coverage: RouteCoverage,
    pub(super) violations: Vec<AuditViolation>,
    /// The audits of the routes that were opened.
    pub(super) audits: Vec<ScreenAudit>,
    /// The slowest of them.
    pub(super) perf: Option<super::PerfReport>,
}

impl Routes {
    fn none(coverage: RouteCoverage) -> Self {
        Self { coverage, violations: Vec::new(), audits: Vec::new(), perf: None }
    }
}

/// What a declared route is called: its id, with its state when that is not `content`.
pub(crate) fn name_of(route: &DeclaredRoute) -> String {
    match route.state {
        ScreenState::Content => route.id.clone(),
        state => format!("{} [{}]", route.id, state.name()),
    }
}

/// Why opening `route` could not show what it stands for, before anything is opened.
fn undecidable(route: &DeclaredRoute, all: &[(Which, DeclaredRoute)]) -> Option<String> {
    let same: Vec<_> = all.iter().filter(|(_, other)| other.id == route.id && other.state == route.state).collect();
    if same.len() > 1 {
        return Some(format!("{} routes are declared as `{}`, so seeing one does not say which", same.len(), name_of(route)));
    }
    let content = all.iter().any(|(_, other)| other.id == route.id && other.state == ScreenState::Content);
    if route.state != ScreenState::Content && !route.prepared && content {
        return Some(format!(
            "nothing puts it in the {} state: it is opened as its content is, so give the fixture `.prepare(..)`",
            route.state.name()
        ));
    }
    None
}

/// Opens every declared route of `subject` that `scope` is about. `launch` is the audit of the screen the app
/// opens on, which stands for that route.
pub(super) fn verify_routes(
    subject: &Subject<'_>,
    scope: &VerifyScope,
    launch: Option<&ScreenAudit>,
    launch_perf: Option<f64>,
) -> Routes {
    let launched_on = launch.and_then(ScreenAudit::shown_everywhere);
    if !probe::AVAILABLE {
        let reason = "this verifier was built without debug assertions, and a release build cannot open a declared route";
        return Routes::none(RouteCoverage::without_routes(VerifyOutcome::Blocked, reason.to_string(), launched_on));
    }
    let (routers, mut declared) = subject.declared();
    if routers.is_empty() {
        let reason = "the app creates no `Router` while it is built, so it has no routes to open".to_string();
        return Routes::none(RouteCoverage::without_routes(VerifyOutcome::Unsupported, reason, launched_on));
    }
    let all = declared.clone();
    let mut undeclared = None;
    if let VerifyScope::Screen(id) = scope {
        declared.retain(|(_, route)| route.id == *id || name_of(route) == *id);
        if declared.is_empty() {
            undeclared = Some(id.as_str());
            declared.push(((0, usize::MAX), DeclaredRoute {
                id: id.clone(),
                state: ScreenState::Content,
                tab: None,
                modal: false,
                signed_out: false,
                prepared: false,
                deep_link: None,
                unsupported: None,
                restores: true,
            }));
        }
    } else if declared.is_empty() {
        let types: Vec<&str> = routers.iter().map(RouterProbe::route_type).collect();
        let reason = format!("`{}` lists no screens in `Route::every_route`", types.join("`, `"));
        return Routes::none(RouteCoverage::without_routes(VerifyOutcome::NotExecuted, reason, launched_on));
    }

    let mut out = Routes::none(RouteCoverage::without_routes(VerifyOutcome::NotExecuted, String::new(), None));
    let mut details = Vec::new();
    for ((router, index), route) in &declared {
        let name = name_of(route);
        let mut report = RouteReport {
            requested: name.clone(),
            state: route.state.name(),
            opened_by: OpenedBy::Nothing,
            signed_out: route.signed_out,
            observed: None,
            outcome: VerifyOutcome::Unsupported,
            reason: route.unsupported.clone(),
            scenarios: 0,
            failed_scenarios: Vec::new(),
            violations: 0,
            p99_frame_ms: None,
            restores: route.restores,
            deep_link: None,
            seen: false,
            shows: String::new(),
        };
        if route.unsupported.is_some() {
            details.push(report);
            continue;
        }
        if let Some(why) = undecidable(route, &all) {
            (report.outcome, report.reason) = (VerifyOutcome::Inconclusive, Some(why));
            details.push(report);
            continue;
        }

        let is_launch = launched_on.as_ref() == Some(&route.id) && route.state == ScreenState::Content && !route.prepared;
        let opened;
        let (audit, slow) = if let Some(launch) = launch.filter(|_| is_launch) {
            report.opened_by = OpenedBy::Launch;
            report.p99_frame_ms = launch_perf;
            (launch, launch_perf.filter(|ms| *ms >= FRAME_BUDGET_P99_MS))
        } else {
            report.opened_by = match route.tab {
                Some(_) => OpenedBy::Tab,
                None if route.modal => OpenedBy::Modal,
                None => OpenedBy::Push,
            };
            subject.start_over();
            let build = |rt: &mut Runtime| {
                // A fixture that changes the app may have saved that.
                if route.prepared {
                    subject.start_over();
                }
                let routers = subject.launch(rt);
                let Some(router) = routers.get(*router) else { return };
                if undeclared.is_some() {
                    router.open_id(rt, &route.id);
                } else {
                    router.open(rt, *index);
                }
            };
            opened = audit_screen(&build, Some((&name, &route.id)));
            let mut perf = run_frame_budget(&build);
            let slow = (!perf.passed).then_some(perf.p99_frame_ms);
            report.p99_frame_ms = Some(perf.p99_frame_ms);
            perf.route = Some(name.clone());
            if out.perf.as_ref().is_none_or(|worst| worst.p99_frame_ms < perf.p99_frame_ms) {
                out.perf = Some(perf);
            }
            (&opened, slow)
        };
        let mut own: Vec<AuditViolation> = Vec::new();
        if let Some(url) = &route.deep_link {
            own = subject.follow(*router, url, route, &name);
            let outcome = if own.is_empty() { VerifyOutcome::Passed } else { VerifyOutcome::Failed };
            report.deep_link = Some(LinkReport { url: url.clone(), outcome });
        }

        let elsewhere = audit.shown.iter().find(|shown| !shown.contains(&route.id));
        report.seen = elsewhere.is_none();
        report.shows.clone_from(&audit.shows);
        report.scenarios = audit.shown.iter().filter(|shown| shown.contains(&route.id)).count();
        report.observed = elsewhere.or(audit.shown.first()).filter(|shown| !shown.is_empty()).map(|shown| shown.join(", "));
        report.violations = audit.violations.iter().chain(&own).filter(|v| v.blocks()).count();
        report.failed_scenarios = audit.scenarios.iter().filter(|s| !s.passed).map(|s| s.name.clone()).collect();
        (report.outcome, report.reason) = match (elsewhere, &report.observed, slow) {
            (Some(_), None, _) => {
                let or_unknown = if undeclared.is_some() { "the app does not know this id, or it " } else { "the app " };
                let why = format!("no screen of a route is visible: {or_unknown}draws its routes without `RouterHost`");
                (VerifyOutcome::Inconclusive, Some(why))
            }
            (Some(_), Some(seen), _) => {
                let unknown = if undeclared.is_some() { ": it does not know this id" } else { "" };
                (VerifyOutcome::Failed, Some(format!("the app shows `{seen}`{unknown}")))
            }
            _ if report.violations > 0 => (VerifyOutcome::Failed, Some(format!("{} blocking findings", report.violations))),
            (_, _, Some(ms)) => (VerifyOutcome::Failed, Some(format!("a frame costs {ms:.2} ms at P99"))),
            _ => (VerifyOutcome::Passed, None),
        };
        details.push(report);
        for violation in &mut own {
            violation.route = Some(name.clone());
        }
        out.violations.append(&mut own);
        if !is_launch {
            out.violations.extend(audit.violations.iter().cloned());
            out.audits.push(audit.clone());
        }
    }
    doubt_states_that_look_like_content(&mut details);
    out.coverage = RouteCoverage::of(details, launched_on);
    out
}

/// An empty, loading or error state that shows exactly what the content of the same route shows was not
/// brought about, whatever the fixture says.
fn doubt_states_that_look_like_content(details: &mut [RouteReport]) {
    let content: BTreeMap<String, String> = details
        .iter()
        .filter(|route| route.seen && route.state == ScreenState::Content.name())
        .map(|route| (route.requested.clone(), route.shows.clone()))
        .collect();
    for route in details.iter_mut().filter(|route| route.outcome == VerifyOutcome::Passed) {
        let id = route.requested.strip_suffix(&format!(" [{}]", route.state)).unwrap_or_default();
        if content.get(id).is_some_and(|shows| *shows == route.shows) {
            route.outcome = VerifyOutcome::Inconclusive;
            route.reason = Some(format!("it shows what its content shows, so this is not known to be its {} state", route.state));
        }
    }
}
