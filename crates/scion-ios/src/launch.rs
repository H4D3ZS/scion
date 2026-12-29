//! What opens the app, on its way from UIKit to the runtime and the router. An opening can come
//! before there is a runtime (a cold launch) and one tap can come twice (to the notification delegate
//! and in the scene's connection options), so everything passes through [`arrive`].

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2_foundation::{NSUserActivity, NSUserActivityTypeBrowsingWeb};
use scion_core::{Arrivals, LaunchReason};

thread_local! {
    static ARRIVALS: RefCell<Arrivals> = const { RefCell::new(Arrivals::new()) };
    /// Whether a runtime was built in this process before.
    static OPENED: Cell<bool> = const { Cell::new(false) };
}

/// Leaves an opening for the runtime and delivers it if there is one. `false` when `claim` names
/// one that came before.
pub(crate) fn arrive(reason: LaunchReason, claim: Option<&str>) -> bool {
    let new = ARRIVALS.with(|arrivals| arrivals.borrow_mut().arrive(reason, claim));
    if new && crate::app::runtime_booted() {
        crate::app::deliver_launches();
    }
    new
}

/// What the tree about to be built is opened for. A scene that says nothing was opened by the user,
/// or is one iOS disconnected to save memory and connects again. A screen `embedded` in a host app is
/// opened by the host each time.
pub(crate) fn begin(embedded: bool) -> LaunchReason {
    let again = OPENED.with(|opened| opened.replace(true));
    ARRIVALS.with(|arrivals| {
        let mut arrivals = arrivals.borrow_mut();
        if arrivals.first().is_none() {
            arrivals.arrive(if again && !embedded { LaunchReason::Restored } else { LaunchReason::User }, None);
        }
        arrivals.first().cloned().unwrap_or_default()
    })
}

/// Takes the openings that wait.
pub(crate) fn take() -> Vec<LaunchReason> {
    ARRIVALS.with(|arrivals| arrivals.borrow_mut().take())
}

/// A universal link, which comes as a browsing activity and not as an open-URL context.
pub(crate) fn arrive_activity(activity: &NSUserActivity) {
    // SAFETY: a constant string of Foundation.
    let browsing = unsafe { NSUserActivityTypeBrowsingWeb };
    let url = (*activity.activityType() == *browsing)
        .then(|| activity.webpageURL())
        .flatten()
        .and_then(|url| url.absoluteString());
    if let Some(url) = url {
        arrive(LaunchReason::Link { url: url.to_string() }, None);
    }
}

/// Reads `options` of a scene that connects. The generated accessors say that the sets are there, but
/// UIKit gives `nil` on an ordinary launch, so they are read as what they are.
pub(crate) fn arrive_connection(options: &objc2_ui_kit::UISceneConnectionOptions) {
    use objc2::msg_send;
    use objc2_foundation::NSSet;
    use objc2_ui_kit::UIOpenURLContext;

    // SAFETY: a nullary getter of `UISceneConnectionOptions` that returns this type or `nil`.
    let contexts: Option<Retained<NSSet<UIOpenURLContext>>> = unsafe { msg_send![options, URLContexts] };
    // SAFETY: as above.
    let activities: Option<Retained<NSSet<NSUserActivity>>> = unsafe { msg_send![options, userActivities] };
    #[cfg(feature = "sdk-push")]
    {
        // SAFETY: as above; `nil` unless a notification opened the scene.
        let response: Option<Retained<objc2_user_notifications::UNNotificationResponse>> =
            unsafe { msg_send![options, notificationResponse] };
        if let Some(response) = response {
            crate::sdk::push::arrive(&response);
        }
    }
    if let Some(contexts) = contexts {
        arrive_urls(&contexts);
    }
    for activity in activities.iter().flat_map(|activities| activities.to_vec()) {
        arrive_activity(&activity);
    }
}

/// Every URL of an open-URL context set, at launch or later.
pub(crate) fn arrive_urls(contexts: &objc2_foundation::NSSet<objc2_ui_kit::UIOpenURLContext>) {
    for context in contexts.to_vec() {
        if let Some(url) = context.URL().absoluteString() {
            arrive(LaunchReason::Link { url: url.to_string() }, None);
        }
    }
}
