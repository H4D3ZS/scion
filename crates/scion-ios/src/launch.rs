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
    /// Whether [`install`] has done it in this process.
    static READY: Cell<bool> = const { Cell::new(false) };
}

/// The class of the app's delegate. Only an app with push has the one with the methods Apple's push service
/// answers in: Apple asks about an app that has them and no entitlement.
pub(crate) fn app_delegate() -> &'static objc2::runtime::AnyClass {
    use objc2::ClassType;
    #[cfg(feature = "sdk-push")]
    return crate::sdk::push::ScionPushAppDelegate::class();
    #[cfg(not(feature = "sdk-push"))]
    BelowPush::class()
}

/// The delegate that push builds on.
#[cfg(feature = "sdk-transfers")]
pub(crate) type BelowPush = crate::sdk::transfers::ScionTransferAppDelegate;
/// The delegate that push builds on.
#[cfg(not(feature = "sdk-transfers"))]
pub(crate) type BelowPush = crate::app::ScionAppDelegate;

/// Makes the process ready, once and before the launch is over: iOS may have started it for a background task, a
/// button of a notification or a silent push, with no scene to follow. Their handlers are promised storage and the
/// network, and iOS wants to know the notification delegate and the tasks by now.
pub(crate) fn ready() {
    install(true);
}

/// The same in a host app that embeds a screen and has its own delegate: with the first screen, or with the first push
/// that it passes on, whichever comes first. Without the tasks, which iOS takes only before the launch is over.
pub(crate) fn ready_in_a_host() {
    install(false);
}

fn install(is_launching: bool) {
    if READY.with(|ready| ready.replace(true)) {
        return;
    }
    scion_core::crash::install_panic_hook();
    crate::net::install();
    crate::secure_storage::KeychainStorage::install();
    #[cfg(feature = "sdk-filesystem")]
    scion_platform::sdk::filesystem::install(crate::sdk::filesystem::IosDirs);
    #[cfg(feature = "sdk-app-group")]
    crate::sdk::install_app_group();
    // A sign-out makes what iOS keeps of the screens worthless.
    crate::restoration::install();
    // And the pictures that were loaded for the last person.
    crate::images::install();
    // And the photos, videos and documents that the last person gave the app, or a plugin made for them.
    match crate::images::caches() {
        Some(caches) => scion_platform::sdk::taken::install(caches),
        None => scion_core::forgets(scion_platform::sdk::taken::PART, || {
            Err(scion_core::Failure::NotExecuted("the system names no home for the app".to_owned()))
        }),
    }
    // The handler of a silent push may have a widget drawn again, which is a plugin's.
    crate::embed::plugins::install();
    #[cfg(feature = "sdk-transfers")]
    crate::sdk::transfers::install();
    #[cfg(feature = "background")]
    if is_launching {
        crate::background::install();
    }
    #[cfg(not(feature = "background"))]
    let _ = is_launching;
    // The last: it gives again at once what an earlier process has not finished, to a handler that may use all of the above.
    #[cfg(feature = "sdk-notifications")]
    crate::sdk::push::install();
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
    let again = OPENED.with(|opened| opened.replace(true)) || crate::restoration::waits();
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
    #[cfg(feature = "sdk-notifications")]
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
