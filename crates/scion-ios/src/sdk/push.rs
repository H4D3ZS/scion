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
    NSArray, NSJSONSerialization, NSJSONWritingOptions, NSNumber, NSObjectProtocol, NSString,
};
use objc2_ui_kit::UIApplication;
use objc2_user_notifications::{
    UNMutableNotificationContent, UNNotification, UNNotificationContent,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationTrigger, UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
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
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notification.title));
        content.setBody(&NSString::from_str(&notification.body));
        if let Some(badge) = notification.badge {
            content.setBadge(Some(&NSNumber::new_u32(badge)));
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
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.setBadgeCount_withCompletionHandler(count as isize, None);
    }
}

thread_local! {
    /// Keeps the notification-center delegate alive for the process lifetime (main thread only).
    static DELEGATE: RefCell<Option<Retained<ScionPushDelegate>>> = const { RefCell::new(None) };
}

/// Installs the push provider and the `UNUserNotificationCenter` delegate. Called from
/// `install_all` on the main thread at boot.
pub fn install() {
    scion_platform::sdk::push::install(IosPush);
    if let Some(mtm) = MainThreadMarker::new() {
        let delegate = ScionPushDelegate::new(mtm);
        let center = UNUserNotificationCenter::currentNotificationCenter();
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
            let notification = response.notification();
            let message = message_from_notification(&notification);
            crate::hook_bus::fire(crate::hook_bus::NOTIFICATION_RESPONSE, &message.payload_json);
            scion_platform::sdk::push::dispatch_tap(message);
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
