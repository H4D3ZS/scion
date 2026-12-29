//! What an app says about its own screens, so that something other than a person can open each of them.

use scion_core::Runtime;

/// What a screen is showing when [`RouteFixture`] opens it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScreenState {
    /// What it is for: the data is there.
    #[default]
    Content,
    /// There is no data yet.
    Empty,
    /// The data is on its way.
    Loading,
    /// The data could not be had, or what the route names is gone.
    Error,
}

impl ScreenState {
    /// Every state, in the order they are reported.
    pub const ALL: [Self; 4] = [Self::Content, Self::Empty, Self::Loading, Self::Error];

    /// Its name in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Empty => "empty",
            Self::Loading => "loading",
            Self::Error => "error",
        }
    }
}

/// One screen of an app and what it takes to open it, listed by [`Route::every_route`](crate::Route::every_route).
///
/// A route without parameters is its own fixture (`Page::Home.into()`). One with parameters carries the
/// values to open it with.
///
/// ```
/// # use scion_router::{Route, RouteFixture, ScreenState};
/// # #[derive(Clone, PartialEq, Eq)]
/// # enum Page { SignIn, Home, Order(u32), Filters }
/// # impl Route for Page {
/// #     fn route_id(&self) -> String { String::new() }
/// fn every_route() -> Vec<RouteFixture<Self>> {
///     vec![
///         RouteFixture::new(Self::SignIn).signed_out(),
///         Self::Home.into(),
///         RouteFixture::new(Self::Order(1)).deep_link("shop://orders/1"),
///         RouteFixture::new(Self::Order(0)).state(ScreenState::Error),
///         RouteFixture::new(Self::Filters).modal(),
///     ]
/// }
/// # }
/// # assert_eq!(Page::every_route().len(), 5);
/// ```
///
/// This is a description and opens nothing. Only [`crate::probe`] acts on it, which a release build does
/// not have.
#[derive(Clone, Debug)]
pub struct RouteFixture<R> {
    /// The route, with the parameters to open it with.
    pub route: R,
    pub(crate) state: ScreenState,
    pub(crate) modal: bool,
    pub(crate) signed_out: bool,
    pub(crate) deep_link: Option<String>,
    pub(crate) prepare: Option<fn(&mut Runtime)>,
    pub(crate) unsupported: Option<String>,
}

impl<R> RouteFixture<R> {
    /// `route`, pushed onto the tabs of a signed-in app and showing its content.
    #[must_use]
    pub const fn new(route: R) -> Self {
        Self {
            route,
            state: ScreenState::Content,
            modal: false,
            signed_out: false,
            deep_link: None,
            prepare: None,
            unsupported: None,
        }
    }

    /// The state this fixture shows the screen in. A state other than [`ScreenState::Content`] needs
    /// something that brings it about: parameters that name nothing, or [`Self::prepare`].
    #[must_use]
    pub const fn state(mut self, state: ScreenState) -> Self {
        self.state = state;
        self
    }

    /// The app presents this route ([`Router::present`](crate::Router::present)) and does not push it.
    #[must_use]
    pub const fn modal(mut self) -> Self {
        self.modal = true;
        self
    }

    /// This screen is what someone without access sees: a sign-in, an introduction, a lock. It is opened
    /// with the app's gate closed. Every other route is opened with the gate out of the way.
    #[must_use]
    pub const fn signed_out(mut self) -> Self {
        self.signed_out = true;
        self
    }

    /// A URL that has to lead to this screen, and, while the gate is closed, has to not lead past it.
    #[must_use]
    pub fn deep_link(mut self, url: impl Into<String>) -> Self {
        self.deep_link = Some(url.into());
        self
    }

    /// Runs on the built app before the route is opened, to put its stores in the state this fixture
    /// shows. What it changes ends with that build.
    #[must_use]
    pub const fn prepare(mut self, prepare: fn(&mut Runtime)) -> Self {
        self.prepare = Some(prepare);
        self
    }

    /// This screen cannot be shown without a device, for the reason given. It is reported as unsupported,
    /// so it is neither forgotten nor counted as seen.
    #[must_use]
    pub fn unsupported(mut self, why: impl Into<String>) -> Self {
        self.unsupported = Some(why.into());
        self
    }

    /// The state this fixture shows the screen in.
    #[must_use]
    pub const fn screen_state(&self) -> ScreenState {
        self.state
    }
}

impl<R> From<R> for RouteFixture<R> {
    fn from(route: R) -> Self {
        Self::new(route)
    }
}
