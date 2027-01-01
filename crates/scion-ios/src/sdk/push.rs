//! `scion_platform::sdk::push` over `UserNotifications` and Apple's push service. What a notification or
//! an answer *means* is decided there, in plain Rust with tests; this file asks iOS and translates.
//!
//! The two delegates are the reason for most of its shape. The notification delegate has to be there
//! before the launch is over, and an app has one. The methods that a token and a silent push arrive in
//! are the app delegate's, in a class of their own (`ScionPushAppDelegate`): an app without `push`
//! must not have them, because Apple asks why its entitlement is missing.

#[cfg(feature = "sdk-push")]
use std::cell::Cell;
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::Mutex;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{
    NSArray, NSCalendar, NSCalendarUnit, NSData, NSDate, NSDateComponents, NSDictionary, NSError,
    NSJSONReadingOptions, NSJSONSerialization, NSJSONWritingOptions, NSNumber, NSObjectProtocol, NSSet, NSString, NSURL,
};
#[cfg(feature = "sdk-push")]
use objc2_foundation::NSBundle;
use objc2_ui_kit::UIApplication;
#[cfg(feature = "sdk-push")]
use objc2_ui_kit::UIApplicationDelegate;
#[cfg(feature = "sdk-background-push")]
use objc2_ui_kit::UIBackgroundFetchResult;
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNCalendarNotificationTrigger, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationAttachment, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier,
    UNNotificationInterruptionLevel, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSetting, UNNotificationSettings, UNNotificationSound, UNNotificationTrigger, UNTextInputNotificationAction,
    UNTextInputNotificationResponse, UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use scion_core::{Failure, LaunchReason};
use scion_platform::PlatformError;
use scion_platform::sdk::push::{
    self, Action, Ask, Authorization, Button, Category, Done, Level, LocalNotification, Notification,
    PermissionStatus, Present, PushMessage, PushProvider, Response, Service, Settings, Sound, Trigger,
};

#[cfg(feature = "sdk-push")]
use crate::app::ScionAppDelegate;
#[cfg(feature = "sdk-push")]
use crate::launch::BelowPush;
use crate::sdk::notif;
#[cfg(feature = "sdk-push")]
use scion_platform::sdk::push::ApnsEnvironment;

/// The iOS push backend.
pub struct IosPush;

impl PushProvider for IosPush {
    fn request_permission(&self) -> PermissionStatus {
        notif::request()
    }

    fn permission_status(&self) -> PermissionStatus {
        notif::status()
    }

    #[cfg(not(feature = "sdk-push"))]
    fn register(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable(NO_PUSH.to_owned()))
    }

    #[cfg(not(feature = "sdk-push"))]
    fn service(&self) -> Result<Service, Failure> {
        Err(Failure::Blocked(NO_PUSH.to_owned()))
    }

    #[cfg(feature = "sdk-push")]
    fn register(&self) -> Result<(), PlatformError> {
        self.service().map_err(|why| PlatformError::Unavailable(why.message().to_owned()))?;
        on_main(|mtm| {
            if let Err(why) = token_would_arrive(mtm) {
                return push::dispatch_registration_failed(&why);
            }
            UIApplication::sharedApplication(mtm).registerForRemoteNotifications();
        });
        Ok(())
    }

    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError> {
        self.schedule_local_to(notification, None)
    }

    /// Answers what is known now. What iOS says later, it says to nobody here: `push::schedule` waits.
    fn schedule_local_to(&self, notification: &LocalNotification, link: Option<&str>) -> Result<(), PlatformError> {
        if notif::status() != PermissionStatus::Granted {
            return Err(PlatformError::PermissionDenied(NOT_ALLOWED.to_string()));
        }
        let mut full = Notification::from(notification);
        full.link = link.map(str::to_owned);
        let id = notification.id;
        add(&full, move |end| {
            if let Err(failure) = end {
                crate::app::log_unsupported_once(&format!("notification {id} was not scheduled: {}", failure.message()));
            }
        });
        Ok(())
    }

    fn cancel_local(&self, id: u32) {
        self.cancel(&id.to_string());
    }

    /// iOS says nothing of how it went.
    fn cancel_all(&self) -> Result<(), Failure> {
        let center = center();
        center.removeAllPendingNotificationRequests();
        center.removeAllDeliveredNotifications();
        Ok(())
    }

    fn set_badge(&self, count: u32) {
        // `setBadgeCount:withCompletionHandler:` is iOS 16, and the deployment floor is 15.0, so on
        // iOS 15 this selector does not exist and sending it ends the process. Every launch that
        // sets a badge would have taken the app down.
        let center = center();
        let responds: bool =
            unsafe { msg_send![&*center, respondsToSelector: sel!(setBadgeCount:withCompletionHandler:)] };
        if responds {
            center.setBadgeCount_withCompletionHandler(count as isize, None);
            return;
        }
        // iOS 15's way: deprecated in 16, which is why it is only the fallback.
        on_main(move |mtm| {
            #[allow(deprecated, reason = "iOS 15, the lowest Scion supports, has no other way to set the badge")]
            UIApplication::sharedApplication(mtm).setApplicationIconBadgeNumber(count as isize);
        });
    }

    fn authorize(&self, ask: Ask, done: Done<Authorization>) {
        let mut options = UNAuthorizationOptions::empty();
        for (wanted, option) in [
            (ask.alert, UNAuthorizationOptions::Alert),
            (ask.sound, UNAuthorizationOptions::Sound),
            (ask.badge, UNAuthorizationOptions::Badge),
            (ask.provisional, UNAuthorizationOptions::Provisional),
            (ask.critical, UNAuthorizationOptions::CriticalAlert),
        ] {
            if wanted {
                options |= option;
            }
        }
        let done = Once::new(done);
        notif::ask(options, move |error| match error {
            Some(error) => done.end(Err(failure(error))),
            None => {
                let done = done.clone();
                notif::settings(move |settings| done.end(Ok(authorization(settings.authorizationStatus()))));
            }
        });
    }

    fn settings(&self, done: Done<Settings>) {
        let done = Once::new(done);
        notif::settings(move |settings| done.end(Ok(read_settings(settings))));
    }

    fn schedule(&self, notification: &Notification, _category: Option<&Category>, done: Done<()>) {
        let done = Once::new(done);
        add(notification, move |end| done.end(end));
    }

    fn pending(&self, done: Done<Vec<String>>) {
        let done = Once::new(done);
        waiting(move |ids| done.end(Ok(ids)));
    }

    fn cancel(&self, id: &str) {
        let center = center();
        let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }

    fn set_categories(&self, categories: &[Category]) {
        let categories: Vec<_> = categories.iter().map(native_category).collect();
        // The whole set: this takes the place of every category there was.
        center().setNotificationCategories(&NSSet::from_retained_slice(&categories));
    }

    #[cfg(feature = "sdk-push")]
    fn unregister(&self, done: Done<()>) {
        on_main(|mtm| {
            UIApplication::sharedApplication(mtm).unregisterForRemoteNotifications();
            done.finish(Ok(()));
        });
    }

    #[cfg(feature = "sdk-push")]
    fn service(&self) -> Result<Service, Failure> {
        let environment = if cfg!(target_env = "sim") {
            ApnsEnvironment::Development
        } else {
            let bundle = NSBundle::mainBundle();
            let profile = bundle
                .pathForResource_ofType(Some(&NSString::from_str("embedded")), Some(&NSString::from_str("mobileprovision")))
                .and_then(|path| std::fs::read(path.to_string()).ok());
            ApnsEnvironment::of_profile(profile.as_deref())?
        };
        let topic = NSBundle::mainBundle().bundleIdentifier().map(|id| id.to_string()).unwrap_or_default();
        Ok(Service::Apns { environment, topic })
    }

    fn is_main_thread(&self) -> bool {
        MainThreadMarker::new().is_some()
    }
}

#[cfg(not(feature = "sdk-push"))]
const NO_PUSH: &str = "this app shows its own notifications only: `scion add push` brings what comes from a server";

const NOT_ALLOWED: &str = "the user has not allowed notifications: ask with `push::authorize`, or point to the Settings app after a refusal";

fn center() -> Retained<UNUserNotificationCenter> {
    UNUserNotificationCenter::currentNotificationCenter()
}

/// Runs `f` on the main thread: now if this is it.
fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    match MainThreadMarker::new() {
        Some(mtm) => f(mtm),
        None => dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                f(mtm);
            }
        }),
    }
}

/// A [`Done`] in a block, which iOS may keep, copy and, as far as the type goes, call twice.
struct Once<T>(std::sync::Arc<Mutex<Option<Done<T>>>>);

impl<T> Clone for Once<T> {
    fn clone(&self) -> Self {
        Self(std::sync::Arc::clone(&self.0))
    }
}

impl<T> Once<T> {
    fn new(done: Done<T>) -> Self {
        Self(std::sync::Arc::new(Mutex::new(Some(done))))
    }

    fn end(&self, end: Result<T, Failure>) {
        if let Some(done) = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            done.finish(end);
        }
    }
}

fn authorization(status: UNAuthorizationStatus) -> Authorization {
    match status {
        UNAuthorizationStatus::Denied => Authorization::Denied,
        UNAuthorizationStatus::Authorized => Authorization::Authorized,
        UNAuthorizationStatus::Provisional => Authorization::Provisional,
        UNAuthorizationStatus::Ephemeral => Authorization::Ephemeral,
        _ => Authorization::NotAsked,
    }
}

fn read_settings(settings: &UNNotificationSettings) -> Settings {
    let on = |setting: UNNotificationSetting| setting == UNNotificationSetting::Enabled;
    Settings {
        authorization: authorization(settings.authorizationStatus()),
        alert: on(settings.alertSetting()),
        sound: on(settings.soundSetting()),
        badge: on(settings.badgeSetting()),
        time_sensitive: on(settings.timeSensitiveSetting()),
        critical: on(settings.criticalAlertSetting()),
    }
}

/// `UNErrorDomain` 1 is "not allowed"; the others are mistakes in what was asked.
fn failure(error: &NSError) -> Failure {
    let text = error.localizedDescription().to_string();
    if error.domain().to_string() == "UNErrorDomain" && error.code() == 1 {
        return Failure::Blocked(format!("{NOT_ALLOWED} ({text})"));
    }
    Failure::Failed(format!("{text} ({} {})", error.domain(), error.code()))
}

fn waiting(then: impl Fn(Vec<String>) + 'static) {
    let handler = RcBlock::new(move |requests: NonNull<NSArray<UNNotificationRequest>>| {
        // SAFETY: the array that the center passes to its handler, alive for this call.
        let requests = unsafe { requests.as_ref() };
        then(requests.iter().map(|request| request.identifier().to_string()).collect());
    });
    center().getPendingNotificationRequestsWithCompletionHandler(&handler);
}

/// Adds `notification` if the user allows it and iOS has room for it, and says how that ended.
fn add(notification: &Notification, then: impl Fn(Result<(), Failure>) + Send + Sync + 'static) {
    let request = match request(notification) {
        Ok(request) => request,
        Err(failure) => return then(Err(failure)),
    };
    let id = notification.id.clone();
    // iOS copies the blocks and lets go of them on threads of its own.
    let then = std::sync::Arc::new(then);
    // One after the other, on the queue that iOS answers on.
    notif::settings(move |settings| {
        if !authorization(settings.authorizationStatus()).shows() {
            return then(Err(Failure::Blocked(NOT_ALLOWED.to_owned())));
        }
        let (id, request, then) = (id.clone(), request.clone(), std::sync::Arc::clone(&then));
        waiting(move |ids| {
            if let Err(full) = push::room_for(&id, &ids) {
                return then(Err(full));
            }
            let then = std::sync::Arc::clone(&then);
            let added = RcBlock::new(move |error: *mut NSError| {
                // SAFETY: null, or an error that is alive for this call.
                then(unsafe { error.as_ref() }.map_or(Ok(()), |error| Err(failure(error))));
            });
            center().addNotificationRequest_withCompletionHandler(&request, Some(&added));
        });
    });
}

fn request(notification: &Notification) -> Result<Retained<UNNotificationRequest>, Failure> {
    let text = NSString::from_str;
    let content = UNMutableNotificationContent::new();
    content.setTitle(&text(&notification.title));
    content.setSubtitle(&text(&notification.subtitle));
    content.setBody(&text(&notification.body));
    if let Some(badge) = notification.badge {
        content.setBadge(Some(&NSNumber::new_u32(badge)));
    }
    let critical = notification.level == Level::Critical;
    let sound = match &notification.sound {
        Sound::Silent => None,
        Sound::File(name) if critical => Some(UNNotificationSound::criticalSoundNamed(&text(name))),
        Sound::File(name) => Some(UNNotificationSound::soundNamed(&text(name))),
        _ if critical => Some(UNNotificationSound::defaultCriticalSound()),
        _ => Some(UNNotificationSound::defaultSound()),
    };
    content.setSound(sound.as_deref());
    content.setInterruptionLevel(match notification.level {
        Level::Passive => UNNotificationInterruptionLevel::Passive,
        Level::Active => UNNotificationInterruptionLevel::Active,
        Level::TimeSensitive => UNNotificationInterruptionLevel::TimeSensitive,
        Level::Critical => UNNotificationInterruptionLevel::Critical,
    });
    if let Some(category) = &notification.category {
        content.setCategoryIdentifier(&text(category));
    }
    if let Some(thread) = &notification.thread {
        content.setThreadIdentifier(&text(thread));
    }
    if let Some(image) = &notification.image {
        content.setAttachments(&NSArray::from_retained_slice(&[attachment(image)?]));
    }
    let payload = serde_json::Value::from(notification.payload()).to_string();
    let payload = NSData::with_bytes(payload.as_bytes());
    let payload = NSJSONSerialization::JSONObjectWithData_options_error(&payload, NSJSONReadingOptions(0));
    if let Ok(payload) = payload
        && let Some(payload) = payload.downcast_ref::<NSDictionary>()
    {
        // SAFETY: what JSON is made of is a property list, which `userInfo` has to be, but for `null`, and
        // `Notification::payload` leaves that out.
        unsafe { content.setUserInfo(payload) };
    }
    let trigger = trigger(notification.trigger)?;
    Ok(UNNotificationRequest::requestWithIdentifier_content_trigger(&text(&notification.id), &content, trigger.as_deref()))
}

/// iOS moves the file into its own store, so it gets a copy: the picture may be the app's own.
fn attachment(image: &std::path::Path) -> Result<Retained<UNNotificationAttachment>, Failure> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let wrong = |why: String| Failure::Failed(format!("the picture {} cannot be shown: {why}", image.display()));
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // The end of the name is what iOS tells the kind of picture by.
    let kind = image.extension().and_then(|kind| kind.to_str()).unwrap_or("png");
    let copy = std::env::temp_dir().join(format!("scion-notification-{}-{number}.{kind}", std::process::id()));
    std::fs::copy(image, &copy).map_err(|e| wrong(e.to_string()))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(&copy.to_string_lossy()));
    // SAFETY: no options, so there is nothing of a wrong type in them.
    unsafe { UNNotificationAttachment::attachmentWithIdentifier_URL_options_error(&NSString::from_str("image"), &url, None) }
        .map_err(|error| {
            let _ = std::fs::remove_file(&copy);
            wrong(error.localizedDescription().to_string())
        })
}

fn trigger(trigger: Trigger) -> Result<Option<Retained<UNNotificationTrigger>>, Failure> {
    let after = |secs: f64, repeats| {
        Ok(Some(Retained::into_super(UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(secs, repeats))))
    };
    let clock = |weekday: Option<u8>, hour: u8, minute: u8| {
        let parts = NSDateComponents::new();
        parts.setHour(isize::from(hour));
        parts.setMinute(isize::from(minute));
        if let Some(weekday) = weekday {
            // Apple's week begins with 1 on Sunday, and ours on Monday.
            parts.setWeekday(isize::from(weekday % 7) + 1);
        }
        Ok(Some(Retained::into_super(UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(&parts, true))))
    };
    match trigger {
        Trigger::Now | Trigger::After(0) => Ok(None),
        Trigger::After(secs) => after(f64::from(secs), false),
        Trigger::Every(secs) => after(f64::from(secs), true),
        Trigger::Daily { hour, minute } => clock(None, hour, minute),
        Trigger::Weekly { weekday, hour, minute } => clock(Some(weekday), hour, minute),
        Trigger::At(ms) => {
            #[allow(clippy::cast_precision_loss, reason = "a double counts milliseconds exactly for 285,000 years")]
            let date = NSDate::dateWithTimeIntervalSince1970(ms as f64 / 1000.0);
            if date.timeIntervalSinceNow() <= 0.0 {
                return Err(Failure::Failed("the moment it was to come at is over".to_owned()));
            }
            let calendar = NSCalendar::currentCalendar();
            let units = NSCalendarUnit::Year
                | NSCalendarUnit::Month
                | NSCalendarUnit::Day
                | NSCalendarUnit::Hour
                | NSCalendarUnit::Minute
                | NSCalendarUnit::Second;
            let parts = calendar.components_fromDate(units, &date);
            // A moment stays the same moment when the user travels.
            parts.setTimeZone(Some(&calendar.timeZone()));
            Ok(Some(Retained::into_super(UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(&parts, false))))
        }
        other => Err(Failure::Unsupported(format!("{other:?} is not known to this version of Scion on iOS"))),
    }
}

fn native_category(category: &Category) -> Retained<UNNotificationCategory> {
    let text = NSString::from_str;
    let actions: Vec<_> = category.buttons.iter().map(native_button).collect();
    let mut options = UNNotificationCategoryOptions::empty();
    if category.hears_dismissal {
        options |= UNNotificationCategoryOptions::CustomDismissAction;
    }
    UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_hiddenPreviewsBodyPlaceholder_options(
        &text(&category.id),
        &NSArray::from_retained_slice(&actions),
        &NSArray::new(),
        &text(&category.hidden_body),
        options,
    )
}

fn native_button(button: &Button) -> Retained<UNNotificationAction> {
    let text = NSString::from_str;
    let mut options = UNNotificationActionOptions::empty();
    for (wanted, option) in [
        (button.opens_app, UNNotificationActionOptions::Foreground),
        (button.destructive, UNNotificationActionOptions::Destructive),
        (button.needs_unlock, UNNotificationActionOptions::AuthenticationRequired),
    ] {
        if wanted {
            options |= option;
        }
    }
    match &button.reply {
        None => UNNotificationAction::actionWithIdentifier_title_options(&text(&button.id), &text(&button.title), options),
        Some(reply) => Retained::into_super(
            UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
                &text(&button.id),
                &text(&button.title),
                options,
                &text(&reply.send),
                &text(&reply.placeholder),
            ),
        ),
    }
}

thread_local! {
    /// Keeps the notification-center delegate alive for the process lifetime (main thread only).
    static DELEGATE: RefCell<Option<Retained<ScionPushDelegate>>> = const { RefCell::new(None) };
    /// Taps for `push::on_tap`, which is registered while the app is built.
    static TAPS: RefCell<Vec<PushMessage>> = const { RefCell::new(Vec::new()) };
    #[cfg(feature = "sdk-push")]
    /// Whether a host app has handed a token or a refusal over, which says that it does.
    static HOST_FORWARDS: Cell<bool> = const { Cell::new(false) };
}

/// Installs the push provider and the `UNUserNotificationCenter` delegate. The app delegate calls it
/// before the launch is over, because iOS may drop a tap that finds no delegate by then, and
/// `install_all` calls it for each runtime. An app has one delegate: where a host app that embeds a
/// Scion screen has set its own, that one stays.
pub fn install() {
    push::keep_in(crate::sdk::no_backup_folder("answers"));
    push::install(IosPush);
    notif::watch();
    if let Some(mtm) = MainThreadMarker::new() {
        let center = center();
        if center.delegate().is_some() {
            return;
        }
        let delegate = ScionPushDelegate::new(mtm);
        let proto = ProtocolObject::from_ref(&*delegate);
        center.setDelegate(Some(proto));
        DELEGATE.with(|cell| *cell.borrow_mut() = Some(delegate));
    }
}

define_class!(
    /// `UNUserNotificationCenterDelegate` bridging foreground presentations and what the user does to
    /// `scion_platform::sdk::push`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPushDelegate"]
    struct ScionPushDelegate;

    unsafe impl NSObjectProtocol for ScionPushDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for ScionPushDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            notification: &UNNotification,
            completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler.call((presentation(notification),));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive_response(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            respond(response, completion_handler);
        }
    }
);

impl ScionPushDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `ScionPushDelegate` is an `NSObject` subclass; `init` is its designated init.
        unsafe { msg_send![mtm.alloc::<Self>(), init] }
    }
}

#[cfg(feature = "sdk-push")]
define_class!(
    /// The app delegate of an app with push: [`ScionAppDelegate`] and the methods that Apple's service
    /// answers in.
    #[unsafe(super(BelowPush))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPushAppDelegate"]
    pub struct ScionPushAppDelegate;

    unsafe impl NSObjectProtocol for ScionPushAppDelegate {}

    unsafe impl UIApplicationDelegate for ScionPushAppDelegate {
        #[unsafe(method(application:didRegisterForRemoteNotificationsWithDeviceToken:))]
        fn did_register(&self, _application: &UIApplication, token: &NSData) {
            scion_core::crash::guard_mut("didRegisterForRemoteNotifications", || (), || registered(&token.to_vec()));
        }

        #[unsafe(method(application:didFailToRegisterForRemoteNotificationsWithError:))]
        fn did_fail_to_register(&self, _application: &UIApplication, error: &NSError) {
            scion_core::crash::guard_mut("didFailToRegisterForRemoteNotifications", || (), || not_registered(error));
        }

        /// A push that shows nothing. iOS may have started the process for it, with no scene.
        #[cfg(feature = "sdk-background-push")]
        #[unsafe(method(application:didReceiveRemoteNotification:fetchCompletionHandler:))]
        fn did_receive_remote(
            &self,
            _application: &UIApplication,
            payload: &NSDictionary,
            completion_handler: &DynBlock<dyn Fn(UIBackgroundFetchResult)>,
        ) {
            silent(payload, completion_handler);
        }
    }
);

/// Gives a push that shows nothing to the app, and tells iOS once what came of it.
#[cfg(feature = "sdk-background-push")]
fn silent(payload: &NSDictionary, completion: &DynBlock<dyn Fn(UIBackgroundFetchResult)>) {
    let done = OnMain(completion.copy());
    push::run_background(json_of(payload), move |fetched| {
        on_main(move |_| {
            done.get().call((match fetched {
                push::Fetched::New => UIBackgroundFetchResult::NewData,
                push::Fetched::Nothing => UIBackgroundFetchResult::NoData,
                push::Fetched::Failed => UIBackgroundFetchResult::Failed,
            },));
        });
    });
}

/// A block that is only called on the main thread, on its way there.
struct OnMain<F: ?Sized>(RcBlock<F>);
// SAFETY: a copied block may be retained and released on any thread, and `on_main` calls it on the
// main one.
unsafe impl<F: ?Sized> Send for OnMain<F> {}

impl<F: ?Sized> OnMain<F> {
    /// A method, so that a closure takes the whole wrapper along and not the field alone.
    fn get(&self) -> &RcBlock<F> {
        &self.0
    }
}

/// Apple's token for this phone.
#[cfg(feature = "sdk-push")]
pub(crate) fn registered(token: &[u8]) {
    push::dispatch_token(push::PushToken { platform: "ios", token: push::apns_token_hex(token) });
}

/// Apple gave none.
#[cfg(feature = "sdk-push")]
pub(crate) fn not_registered(error: &NSError) {
    let text = error.localizedDescription().to_string();
    push::dispatch_registration_failed(&push::registration_failure(&error.domain().to_string(), error.code() as i64, &text));
    crate::hook_bus::fire(crate::hook_bus::REMOTE_REGISTRATION_FAILED, &text);
}

/// Whether the delegate that Apple answers to is ours, or the host app's and passes the answer on.
#[cfg(feature = "sdk-push")]
fn token_would_arrive(mtm: MainThreadMarker) -> Result<(), Failure> {
    // SAFETY: the delegate is an object of the app's that lives as long as the app; it is only asked for its class.
    let delegate = unsafe { UIApplication::sharedApplication(mtm).delegate() };
    let ours = delegate.as_ref().is_some_and(|delegate| {
        let delegate: &AnyObject = delegate.as_ref();
        delegate.downcast_ref::<ScionAppDelegate>().is_some()
    });
    push::token_would_arrive(ours, HOST_FORWARDS.with(Cell::get))
}

/// How a notification is shown while the app is on the screen, after the app was told of it.
pub(crate) fn presentation(notification: &UNNotification) -> UNNotificationPresentationOptions {
    use UNNotificationPresentationOptions as Options;
    let message = message_from_notification(notification);
    let present = scion_core::crash::guard_mut("willPresentNotification", Present::default, || {
        let present = push::present(&message);
        push::dispatch_message(message);
        present
    });
    // One that is on top of the screen stays in the list, as it does while the app is closed.
    match present {
        Present::Silent => Options::empty(),
        Present::List => Options::List | Options::Badge,
        Present::Banner => Options::List | Options::Badge | Options::Banner,
        Present::BannerWithSound => Options::List | Options::Badge | Options::Banner | Options::Sound,
    }
}

/// Takes what the user did with a notification, and calls `completion` once that is dealt with.
pub(crate) fn respond(response: &UNNotificationResponse, completion: &DynBlock<dyn Fn()>) {
    let answered = answered(response);
    if push::opens_app(&answered.action) {
        // The app comes to the front now, and nothing waits for the rest.
        scion_core::crash::guard_mut("didReceiveNotificationResponse", || (), || arrive(response));
        completion.call(());
        return;
    }
    // There may be no screen, now or later: it is not an opening, and leads the router nowhere.
    let done = OnMain(completion.copy());
    push::run_response(answered, move || on_main(move |_| done.get().call(())));
}

fn answered(response: &UNNotificationResponse) -> Response {
    let action = response.actionIdentifier();
    // SAFETY: constant strings of UserNotifications.
    let (opened, dismissed) =
        unsafe { (UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier) };
    let notification = response.notification();
    Response {
        key: String::new(),
        id: notification.request().identifier().to_string(),
        action: if *action == *opened {
            Action::Open
        } else if *action == *dismissed {
            Action::Dismiss
        } else {
            Action::Button(action.to_string())
        },
        text: response.downcast_ref::<UNTextInputNotificationResponse>().map(|typed| typed.userText().to_string()),
        link: link_of(&notification),
        payload_json: json_of(&notification.request().content().userInfo()),
        given_before: false,
    }
}

/// An opening of the app by a notification, from the delegate or from the scene it opened. Both report a
/// cold tap, so it is claimed by the notification and the moment it was delivered.
pub(crate) fn arrive(response: &UNNotificationResponse) {
    let answered = answered(response);
    if !push::opens_app(&answered.action) {
        return;
    }
    let notification = response.notification();
    let claim = format!("{}@{}", answered.id, notification.date().timeIntervalSinceReferenceDate());
    let message = message_from_notification(&notification);
    if push::is_misdirected(&message.payload_json) {
        // The app is opened all the same, at its first screen. Both reports are one tap.
        if crate::launch::arrive(LaunchReason::User, Some(&claim)) {
            let _ = push::drop_misdirected(&message.payload_json);
        }
        return;
    }
    let reason = LaunchReason::Notification {
        id: answered.id.clone(),
        action: match &answered.action {
            Action::Button(id) => Some(id.clone()),
            _ => None,
        },
        link: answered.link.clone(),
        payload_json: message.payload_json.clone(),
    };
    TAPS.with(|taps| taps.borrow_mut().push(message.clone()));
    if crate::launch::arrive(reason, Some(&claim)) {
        push::run_response(answered, || {});
        crate::hook_bus::fire(crate::hook_bus::NOTIFICATION_RESPONSE, &message.payload_json);
    } else {
        TAPS.with(|taps| taps.borrow_mut().pop());
    }
}

/// Hands the taps that waited for the app to `push::on_tap`.
pub(crate) fn deliver_taps() {
    for message in TAPS.with(|taps| std::mem::take(&mut *taps.borrow_mut())) {
        push::dispatch_tap(message);
    }
}

/// The `link` of the payload: where the notification leads.
fn link_of(notification: &UNNotification) -> Option<String> {
    let user_info = notification.request().content().userInfo();
    let key = NSString::from_str(push::LINK_KEY);
    let key: &AnyObject = &key;
    // SAFETY: `userInfo` is a dictionary with property-list keys, which a string is.
    let link: Option<Retained<AnyObject>> = unsafe { msg_send![&*user_info, objectForKey: key] };
    link?.downcast_ref::<NSString>().map(ToString::to_string)
}

/// Builds a [`PushMessage`] from a notification's content (title/body and a JSON `userInfo`).
fn message_from_notification(notification: &UNNotification) -> PushMessage {
    let content = notification.request().content();
    let title = content.title().to_string();
    let body = content.body().to_string();
    PushMessage {
        title: (!title.is_empty()).then_some(title),
        body: (!body.is_empty()).then_some(body),
        payload_json: json_of(&content.userInfo()),
    }
}

/// `payload` as a JSON object, or its Objective-C description when it holds what JSON has no word for.
fn json_of(payload: &NSDictionary) -> String {
    let object: &AnyObject = payload;
    // SAFETY: both methods take any Objective-C object and keep none beyond the call.
    unsafe {
        if NSJSONSerialization::isValidJSONObject(object)
            && let Ok(data) = NSJSONSerialization::dataWithJSONObject_options_error(
                object,
                NSJSONWritingOptions(0),
            )
            && let Ok(text) = std::str::from_utf8(data.as_bytes_unchecked())
        {
            return text.to_string();
        }
    }
    payload.description().to_string()
}

/// What an app that embeds a Scion screen passes on. It keeps its own delegates, which iOS gives
/// everything to; without these calls `push::device_token` is *blocked* there and says so.
///
/// In Swift, with the same names in C:
///
/// ```swift
/// func application(_ app: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
///     token.withUnsafeBytes { scion_embed_device_token($0.baseAddress, token.count) }
/// }
/// ```
pub mod host {
    #[cfg(feature = "sdk-push")]
    use std::ffi::c_uchar;
    use std::ffi::c_void;

    #[cfg(feature = "sdk-background-push")]
    use super::{NSDictionary, UIBackgroundFetchResult, silent};
    use super::{DynBlock, UNNotification, UNNotificationPresentationOptions, UNNotificationResponse, presentation, respond};
    #[cfg(feature = "sdk-push")]
    use super::{HOST_FORWARDS, NSError, not_registered, registered};

    #[cfg(feature = "sdk-push")]
    /// Says that this app's delegate passes tokens on. Call it once, before a screen asks for one.
    pub fn forwards_tokens() {
        HOST_FORWARDS.with(|forwards| forwards.set(true));
    }

    #[cfg(feature = "sdk-push")]
    /// The token from `application(_:didRegisterForRemoteNotificationsWithDeviceToken:)`.
    pub fn device_token(token: &[u8]) {
        crate::launch::ready_in_a_host();
        registered(token);
    }

    #[cfg(feature = "sdk-push")]
    /// The error from `application(_:didFailToRegisterForRemoteNotificationsWithError:)`.
    pub fn registration_failed(error: &NSError) {
        crate::launch::ready_in_a_host();
        not_registered(error);
    }

    /// The response to a notification that belongs to a Scion screen. Calls `completion` when it is dealt
    /// with.
    pub fn notification_response(response: &UNNotificationResponse, completion: &DynBlock<dyn Fn()>) {
        crate::launch::ready_in_a_host();
        respond(response, completion);
    }

    /// How a notification of a Scion screen is to be shown while the app is on the screen.
    #[must_use]
    pub fn will_present(notification: &UNNotification) -> UNNotificationPresentationOptions {
        crate::launch::ready_in_a_host();
        presentation(notification)
    }

    /// C entry point for [`forwards_tokens`].
    #[cfg(feature = "sdk-push")]
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_embed_forwards_tokens() {
        forwards_tokens();
    }

    /// C entry point for [`device_token`].
    ///
    /// # Safety
    /// `bytes` is null or points to `length` bytes that are valid for the call; must run on the main thread.
    #[cfg(feature = "sdk-push")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn scion_embed_device_token(bytes: *const c_uchar, length: usize) {
        scion_core::crash::guard_mut("scion_embed_device_token", || (), || {
            if !bytes.is_null() {
                // SAFETY: the caller upholds it.
                device_token(unsafe { std::slice::from_raw_parts(bytes, length) });
            }
        });
    }

    /// C entry point for [`registration_failed`], with the `NSError *`.
    ///
    /// # Safety
    /// `error` is null or an `NSError` that is alive for the call; must run on the main thread.
    #[cfg(feature = "sdk-push")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn scion_embed_registration_failed(error: *const c_void) {
        scion_core::crash::guard_mut("scion_embed_registration_failed", || (), || {
            // SAFETY: the caller upholds it.
            if let Some(error) = unsafe { error.cast::<NSError>().as_ref() } {
                registration_failed(error);
            }
        });
    }

    /// C entry point for [`notification_response`], with the `UNNotificationResponse *` and the completion
    /// handler as they came.
    ///
    /// # Safety
    /// Both are null or the arguments of
    /// `userNotificationCenter(_:didReceive:withCompletionHandler:)`; must run on the main thread.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn scion_embed_notification_response(response: *const c_void, completion: *const c_void) {
        scion_core::crash::guard_mut("scion_embed_notification_response", || (), || {
            // SAFETY: the caller upholds it.
            let given = unsafe {
                (response.cast::<UNNotificationResponse>().as_ref(), completion.cast::<block2::Block<dyn Fn()>>().as_ref())
            };
            if let (Some(response), Some(completion)) = given {
                notification_response(response, completion);
            }
        });
    }

    /// A push that shows nothing, from `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)`. Calls
    /// `completion` once, on the main thread.
    #[cfg(feature = "sdk-background-push")]
    pub fn background_push(payload: &NSDictionary, completion: &DynBlock<dyn Fn(UIBackgroundFetchResult)>) {
        crate::launch::ready_in_a_host();
        silent(payload, completion);
    }

    /// C entry point for [`will_present`], with the `UNNotification *`. Answers `UNNotificationPresentationOptions`.
    ///
    /// # Safety
    /// `notification` is null or a `UNNotification` that is alive for the call; must run on the main thread.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn scion_embed_will_present(notification: *const c_void) -> usize {
        scion_core::crash::guard_mut("scion_embed_will_present", || 0, || {
            // SAFETY: the caller upholds it.
            unsafe { notification.cast::<UNNotification>().as_ref() }.map_or(0, |notification| will_present(notification).0)
        })
    }

    /// C entry point for [`background_push`], with the `NSDictionary *` and the completion handler as they came.
    ///
    /// # Safety
    /// Both are null or the arguments of `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)`; must run on
    /// the main thread.
    #[cfg(feature = "sdk-background-push")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn scion_embed_background_push(payload: *const c_void, completion: *const c_void) {
        scion_core::crash::guard_mut("scion_embed_background_push", || (), || {
            // SAFETY: the caller upholds it.
            let given = unsafe {
                (
                    payload.cast::<NSDictionary>().as_ref(),
                    completion.cast::<block2::Block<dyn Fn(UIBackgroundFetchResult)>>().as_ref(),
                )
            };
            if let (Some(payload), Some(completion)) = given {
                background_push(payload, completion);
            }
        });
    }
}
