//! How `scion verify` finds the routers an app creates and opens every route they declare.
//!
//! The verifier is given an app as `fn(&mut Runtime)` and cannot name its route type. So a [`Router`]
//! created while [`record`] runs hands out a [`RouterProbe`], in which the type is gone.
//!
//! **A release build has none of this.** Opening a declared route takes the app's gate out of the way,
//! which is right for an audit and is a way past a sign-in for anyone else. With `debug_assertions` off
//! [`record`] never returns a probe, and the code that opens a route is not compiled.
//!
//! Nothing here says that a screen was shown. [`RouterProbe::open`] moves the router; whether the app
//! followed is read from the tree it mounted.

use scion_core::Runtime;

use crate::ScreenState;
#[cfg(debug_assertions)]
use crate::{GatePredicate, Route, RouteFixture, Router, RouterEvent};

/// Whether this build can open the routes an app declares.
pub const AVAILABLE: bool = cfg!(debug_assertions);

/// A [`RouteFixture`](crate::RouteFixture) without its route type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredRoute {
    /// The route's [`Route::route_id`](crate::Route::route_id).
    pub id: String,
    /// The state its fixture shows it in.
    pub state: ScreenState,
    /// The tab it is the root of.
    pub tab: Option<usize>,
    /// Whether the app presents it.
    pub modal: bool,
    /// Whether it is opened with the gate closed.
    pub signed_out: bool,
    /// Whether the fixture changes the app before the route is opened.
    pub prepared: bool,
    /// The URL that leads to it.
    pub deep_link: Option<String>,
    /// Why it cannot be shown without a device.
    pub unsupported: Option<String>,
    /// Whether [`Route::from_route_id`](crate::Route::from_route_id) gives this route back for its id.
    /// Without that, a restart does not return to it.
    pub restores: bool,
}

type Ask<T> = Box<dyn Fn(&Runtime) -> T>;
type Try = Box<dyn Fn(&mut Runtime, &str) -> bool>;
type Open = Box<dyn Fn(&mut Runtime, usize)>;

/// One router of an app, for a caller that does not know its route type.
pub struct RouterProbe {
    route_type: &'static str,
    declared: Ask<Vec<DeclaredRoute>>,
    is_gated: Ask<bool>,
    open: Open,
    open_id: Try,
    follow: Try,
    lift: Box<dyn Fn(&mut Runtime) -> bool>,
}

impl std::fmt::Debug for RouterProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouterProbe").field("route_type", &self.route_type).finish_non_exhaustive()
    }
}

impl RouterProbe {
    /// The name of the app's route type.
    #[must_use]
    pub const fn route_type(&self) -> &'static str {
        self.route_type
    }

    /// What the app lists in [`Route::every_route`](crate::Route::every_route).
    #[must_use]
    pub fn declared(&self, rt: &Runtime) -> Vec<DeclaredRoute> {
        (self.declared)(rt)
    }

    /// Whether the app's gate is closed.
    #[must_use]
    pub fn is_gated(&self, rt: &Runtime) -> bool {
        (self.is_gated)(rt)
    }

    /// Opens the declared route at `index`: prepares the app for it, takes the gate out of the way unless
    /// the screen is a signed-out one, and navigates as the app would.
    pub fn open(&self, rt: &mut Runtime, index: usize) {
        (self.open)(rt, index);
    }

    /// Opens a route that is not declared, by its id. `false` when the app does not know the id.
    pub fn open_id(&self, rt: &mut Runtime, id: &str) -> bool {
        (self.open_id)(rt, id)
    }

    /// Hands `url` to the router as the system would. `false` when it matches no route.
    pub fn follow(&self, rt: &mut Runtime, url: &str) -> bool {
        (self.follow)(rt, url)
    }

    /// Takes a closed gate out of the way, as a sign-in would. `false` when it was not closed.
    pub fn lift_gate(&self, rt: &mut Runtime) -> bool {
        (self.lift)(rt)
    }
}

#[cfg(debug_assertions)]
thread_local! {
    static CREATED: std::cell::RefCell<Option<Vec<RouterProbe>>> = const { std::cell::RefCell::new(None) };
    /// What the gate that replaces the app's own answers.
    static LIFTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `build` and returns the routers it created, in order.
pub fn record<T>(build: impl FnOnce() -> T) -> (T, Vec<RouterProbe>) {
    #[cfg(debug_assertions)]
    {
        CREATED.set(Some(Vec::new()));
        let built = build();
        (built, CREATED.take().unwrap_or_default())
    }
    #[cfg(not(debug_assertions))]
    {
        (build(), Vec::new())
    }
}

/// Hands `router` to the [`record`] that is running, if one is.
#[cfg(debug_assertions)]
pub(crate) fn note<R: Route>(router: Router<R>) {
    CREATED.with_borrow_mut(|created| {
        if let Some(created) = created {
            created.push(of(router));
        }
    });
}

#[cfg(debug_assertions)]
fn of<R: Route>(router: Router<R>) -> RouterProbe {
    RouterProbe {
        route_type: std::any::type_name::<R>(),
        declared: Box::new(move |rt| rt.enter(|| R::every_route().iter().map(|fixture| describe(router, fixture)).collect())),
        is_gated: Box::new(move |rt| rt.enter(|| router.is_gated())),
        open: Box::new(move |rt, index| {
            if let Some(fixture) = R::every_route().into_iter().nth(index) {
                open(router, rt, fixture);
            }
        }),
        open_id: Box::new(move |rt, id| {
            let route = R::from_route_id(id);
            let known = route.is_some();
            if let Some(route) = route {
                open(router, rt, RouteFixture::new(route));
            }
            known
        }),
        follow: Box::new(move |rt, url| rt.enter(|| router.handle_deep_link(url))),
        lift: Box::new(move |rt| rt.enter(|| lift(router))),
    }
}

#[cfg(debug_assertions)]
fn root_tab<R: Route>(router: Router<R>, route: &R) -> Option<usize> {
    router.store().with_state(|state| {
        (0..state.tab_count()).find(|&tab| state.tab_entries(tab).first().is_some_and(|root| root.route == *route))
    })
}

#[cfg(debug_assertions)]
fn describe<R: Route>(router: Router<R>, fixture: &RouteFixture<R>) -> DeclaredRoute {
    let id = fixture.route.route_id();
    DeclaredRoute {
        restores: R::from_route_id(&id).as_ref() == Some(&fixture.route),
        tab: root_tab(router, &fixture.route),
        id,
        state: fixture.state,
        modal: fixture.modal,
        signed_out: fixture.signed_out,
        prepared: fixture.prepare.is_some(),
        deep_link: fixture.deep_link.clone(),
        unsupported: fixture.unsupported.clone(),
    }
}

#[cfg(debug_assertions)]
fn open<R: Route>(router: Router<R>, rt: &mut Runtime, fixture: RouteFixture<R>) {
    if let Some(prepare) = fixture.prepare {
        prepare(rt);
    }
    rt.enter(|| {
        // Preparing the app may have signed someone in or out.
        router.refresh_gate();
        if !fixture.signed_out {
            lift(router);
        }
        if router.current() == fixture.route {
            return;
        }
        match root_tab(router, &fixture.route) {
            // Behind a closed gate a change of tab shows nothing.
            Some(tab) if !router.is_gated() => {
                router.switch_tab(tab);
                router.pop_to_root(false);
            }
            _ if fixture.modal => router.present_animated(fixture.route, false),
            _ => router.push_animated(fixture.route, false),
        }
    });
}

/// Opens a closed gate the way a sign-in does. Swapping the predicate alone would leave the router showing
/// the fallback, because only a gate that was closed and is evaluated again uncovers the tabs. So the
/// app's gate is replaced with one that is closed, and that one is opened.
#[cfg(debug_assertions)]
fn lift<R: Route>(router: Router<R>) -> bool {
    let fallback = router.store().with_state(|state| state.gate.as_ref().filter(|gate| gate.active).map(|gate| gate.fallback.clone()));
    let Some(fallback) = fallback else { return false };
    let answer: fn() -> bool = || LIFTED.get();
    LIFTED.set(false);
    router.store().dispatch(RouterEvent::InstallGate { predicate: GatePredicate(answer), fallback });
    LIFTED.set(true);
    router.refresh_gate();
    true
}
