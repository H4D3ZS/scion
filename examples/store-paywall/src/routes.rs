//! The screens. All but the first are the states of the paywall, for a debug build.

use scion::prelude::{Route as RouteTrait, RouteFixture};

#[cfg(debug_assertions)]
use crate::states::State;

/// One screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// What an app shows.
    Shop,
    /// The paywall in one state, over the fake store.
    #[cfg(debug_assertions)]
    State(State),
}

impl RouteTrait for Route {
    fn route_id(&self) -> String {
        match self {
            Self::Shop => "shop".to_owned(),
            #[cfg(debug_assertions)]
            Self::State(state) => format!("state/{}", state.name()),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        Self::every_route().into_iter().map(|fixture| fixture.route).find(|route| route.route_id() == id)
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        let mut routes = vec![Self::Shop.into()];
        #[cfg(debug_assertions)]
        routes.extend(State::ALL.map(|state| RouteFixture::new(Self::State(state)).state(state.kind())));
        routes
    }
}
