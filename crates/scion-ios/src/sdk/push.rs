//! Native iOS push via `UserNotifications`: authorization, remote registration
//! (`registerForRemoteNotifications`, token delivered through the app-delegate hook bus), local
//! notification scheduling, badge control, and a `UNUserNotificationCenterDelegate` that forwards
//! foreground presentations and taps into `scion_platform::sdk::push`.

use std::cell::RefCell;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSDictionary, NSJSONSerialization, NSJSONWritingOptions, NSNumber, NSObjectProtocol, NSString,
};
use objc2_ui_kit::UIApplication;
use objc2_user_notifications::{
    UNMutableNotificationContent, UNNotification, UNNotificationContent,
    UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationTrigger, UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use scion_core::LaunchReason;
use scion_platform::PlatformError;
use scion_platform::sdk::push::{
    LocalNotification, PermissionStatus, PushMessage, PushProvider,
};

/// The iOS push backend.
pub struct IosPush;

impl PushProvider for IosPush {
    fn request_permission(&self) -> PermissionStatus {
        crate::sdk::notif::request()
    }

    fn permission_status(&self) -> PermissionStatus {
        crate::sdk::notif::status()
    }

    fn register(&self) -> Result<(), PlatformError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            PlatformError::Unavailable("push::register must be called on the main thread".to_string())
        })?;
        UIApplication::sharedApplication(mtm).registerForRemoteNotifications();
        Ok(())
    }

    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError> {
        self.schedule_local_to(notification, None)
    }

    fn schedule_local_to(&self, notification: &LocalNotification, link: Option<&str>) -> Result<(), PlatformError> {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notification.title));
        content.setBody(&NSString::from_str(&notification.body));
        if let Some(badge) = notification.badge {
            content.setBadge(Some(&NSNumber::new_u32(badge)));
        }
        if let Some(link) = link {
            let key = NSString::from_str(scion_platform::sdk::push::LINK_KEY);
            let payload = NSDictionary::from_slices(&[&*key], &[&*NSString::from_str(link)]);
            // SAFETY: a dictionary of strings is a property list, which `userInfo` has to be.
            unsafe {
                let _: () = msg_send![&*content, setUserInfo: &*payload];
            }
        }
        // A zero delay fires immediately (nil trigger); a positive delay uses a time-interval
        // trigger (`UNTimeIntervalNotificationTrigger` requires an interval > 0).
        let trigger = (notification.delay_secs > 0).then(|| {
            UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(
                f64::from(notification.delay_secs),
                false,
            )
        });
        let trigger_ref: Option<&UNNotificationTrigger> = trigger.as_deref().map(|t| {
            let upcast: &UNNotificationTrigger = t;
            upcast
        });
        let content_ref: &UNNotificationContent = &content;
        let identifier = NSString::from_str(&notification.id.to_string());
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &identifier,
            content_ref,
            trigger_ref,
        );
        center.addNotificationRequest_withCompletionHandler(&request, None);
        Ok(())
    }

    fn cancel_local(&self, id: u32) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let ids = NSArray::from_retained_slice(&[NSString::from_str(&id.to_string())]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }

    fn cancel_all(&self) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.removeAllPendingNotificationRequests();
        center.removeAllDeliveredNotifications();
    }

    fn set_badge(&self, count: u32) {
        // `setBadgeCount:withCompletionHandler:` is iOS 16, and the deployment floor is 15.0, so on
        // iOS 15 this selector does not exist and sending it ends the process. Every launch that
        // sets a badge would have taken the app down.
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let responds: bool =
            unsafe { msg_send![&*center, respondsToSelector: objc2::sel!(setBadgeCount:withCompletionHandler:)] };
        if responds {
            center.setBadgeCount_withCompletionHandler(count as isize, None);
            return;
        }
        // iOS 15's way: deprecated in 16, which is why it is only the fallback. It is main-thread
        // only, and this provider is installed and called on the main thread.
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        #[allow(deprecated, reason = "iOS 15, the lowest Scion supports, has no other way to set the badge")]
        UIApplication::sharedApplication(mtm).setApplicationIconBadgeNumber(count as isize);
    }
}

thread_local! {
    /// Keeps the notification-center delegate alive for the process lifetime (main thread only).
    static DELEGATE: RefCell<Option<Retained<ScionPushDelegate>>> = const { RefCell::new(None) };
    /// Taps for `push::on_tap`, which is registered while the app is built.
    static TAPS: RefCell<Vec<PushMessage>> = const { RefCell::new(Vec::new()) };
}

/// Installs the push provider and the `UNUserNotificationCenter` delegate. The app delegate calls it
/// before the launch is over, because iOS may drop a tap that finds no delegate by then, and
/// `install_all` calls it for each runtime. An app has one delegate: where a host app that embeds a
/// Scion screen has set its own, that one stays.
pub fn install() {
    scion_platform::sdk::push::install(IosPush);
    if let Some(mtm) = MainThreadMarker::new() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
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
    /// `UNUserNotificationCenterDelegate` bridging foreground presentations and taps to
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
            scion_platform::sdk::push::dispatch_message(message_from_notification(notification));
            // Show the banner, play the sound, and update the badge while in the foreground.
            let options = UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::Sound
                | UNNotificationPresentationOptions::Badge;
            completion_handler.call((options,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive_response(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            arrive(response);
            completion_handler.call(());
        }
    }
);

impl ScionPushDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `ScionPushDelegate` is an `NSObject` subclass; `init` is its designated init.
        unsafe { msg_send![mtm.alloc::<Self>(), init] }
    }
}

/// What the user did with a notification, from the delegate or from the scene it opened. Both report
/// a cold tap, so it is claimed by the notification and the moment it was delivered.
pub(crate) fn arrive(response: &UNNotificationResponse) {
    let action = response.actionIdentifier();
    // SAFETY: constant strings of UserNotifications.
    let (opened, dismissed) =
        unsafe { (UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier) };
    // Swiping it away opens nothing.
    if *action == *dismissed {
        return;
    }
    let notification = response.notification();
    let id = notification.request().identifier().to_string();
    let claim = format!("{id}@{}", notification.date().timeIntervalSinceReferenceDate());
    let message = message_from_notification(&notification);
    let reason = LaunchReason::Notification {
        id,
        action: (*action != *opened).then(|| action.to_string()),
        link: link_of(&notification),
        payload_json: message.payload_json.clone(),
    };
    TAPS.with(|taps| taps.borrow_mut().push(message.clone()));
    if crate::launch::arrive(reason, Some(&claim)) {
        crate::hook_bus::fire(crate::hook_bus::NOTIFICATION_RESPONSE, &message.payload_json);
    } else {
        TAPS.with(|taps| taps.borrow_mut().pop());
    }
}

/// Hands the taps that waited for the app to `push::on_tap`.
pub(crate) fn deliver_taps() {
    for message in TAPS.with(|taps| std::mem::take(&mut *taps.borrow_mut())) {
        scion_platform::sdk::push::dispatch_tap(message);
    }
}

/// The `link` of the payload: where the notification leads.
fn link_of(notification: &UNNotification) -> Option<String> {
    let user_info = notification.request().content().userInfo();
    let key = NSString::from_str(scion_platform::sdk::push::LINK_KEY);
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
        payload_json: user_info_json(notification),
    }
}

/// Serializes a notification's `userInfo` dictionary to a JSON string, falling back to its
/// Objective-C description when it contains values JSON cannot represent.
fn user_info_json(notification: &UNNotification) -> String {
    let user_info = notification.request().content().userInfo();
    let object: &AnyObject = &user_info;
    // SAFETY: `object` is the notification's `userInfo` dictionary; `isValidJSONObject` and
    // `dataWithJSONObject:` accept any Objective-C object and never retain it beyond the call.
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
    user_info.description().to_string()
}
