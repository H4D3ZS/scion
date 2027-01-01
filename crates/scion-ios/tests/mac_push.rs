//! What Apple's push service tells an app, handed to the methods of the app's delegate that it calls: a token, a refusal,
//! and a push that shows nothing. The Simulator gives a silent push only to an app that has a token, and that takes
//! Apple. So this is the way from the system's entry to the app's handler and back, and not that the system comes in.
//!
//! It needs UIKit on the main thread, so it has no test harness and runs only when it is asked for, on a Mac:
//! `cargo test -p scion-ios --target aarch64-apple-ios-macabi --features sdk-background-push,sdk-transfers --test mac_push`.

#[cfg(target_env = "macabi")]
fn main() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{ClassType, MainThreadMarker, msg_send};
    use objc2_foundation::{NSData, NSDate, NSDictionary, NSError, NSRunLoop, NSString};
    use objc2_ui_kit::UIBackgroundFetchResult;
    use scion_ios::sdk::push::ScionPushAppDelegate;
    use scion_platform::sdk::push::{self, Fetched};

    let _mtm = MainThreadMarker::new().expect("the main thread");
    // UIKit makes the application itself and throws at anybody else. The methods never look at the one they are given.
    let app = NSObject::new();
    // SAFETY: plain `+new`, on the main thread.
    let delegate: Retained<ScionPushAppDelegate> = unsafe { msg_send![ScionPushAppDelegate::class(), new] };
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let hear = |heard: &Arc<Mutex<Vec<String>>>| {
        let heard = Arc::clone(heard);
        move |line: String| heard.lock().unwrap().push(line)
    };
    let (token, refusal, silent) = (hear(&heard), hear(&heard), hear(&heard));

    push::on_token(move |it| token(format!("token {}", it.token)));
    let bytes = NSData::with_bytes(&[0x0f, 0xa1, 0xff]);
    // SAFETY: the method's own signature.
    unsafe {
        let _: () = msg_send![&*delegate, application: &*app, didRegisterForRemoteNotificationsWithDeviceToken: &*bytes];
    }

    push::on_registration_failed(move |why| refusal(format!("{why:?}").split(':').next().unwrap().to_owned()));
    let error = NSError::new(3000, &NSString::from_str("NSCocoaErrorDomain"));
    // SAFETY: as above.
    unsafe {
        let _: () = msg_send![&*delegate, application: &*app, didFailToRegisterForRemoteNotificationsWithError: &*error];
    }
    assert_eq!(*heard.lock().unwrap(), ["token 0fa1ff", "Blocked(\"the app is not signed for push"]);

    let was_main = Arc::new(Mutex::new(None));
    let thread = Arc::clone(&was_main);
    push::on_background_push(move |push| {
        *thread.lock().unwrap() = Some(MainThreadMarker::new().is_some());
        silent(push.payload_json.clone());
        if push.payload_json.contains("bug") { panic!("a bug of the app") } else { Fetched::New }
    });
    for (value, expected) in [("n-1", UIBackgroundFetchResult::NewData), ("bug", UIBackgroundFetchResult::Failed)] {
        let (times, answer) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(None)));
        let (count, keep) = (Arc::clone(&times), Arc::clone(&answer));
        let completion = RcBlock::new(move |result: UIBackgroundFetchResult| {
            assert!(MainThreadMarker::new().is_some(), "UIKit wants its answer on the main thread");
            count.fetch_add(1, Ordering::SeqCst);
            *keep.lock().unwrap() = Some(result);
        });
        let (key, value) = (NSString::from_str("nid"), NSString::from_str(value));
        let payload = NSDictionary::from_slices(&[&*key], &[&*value]);
        let payload: &AnyObject = &payload;
        // SAFETY: as above; the payload is a dictionary of strings.
        unsafe {
            let _: () = msg_send![
                &*delegate,
                application: &*app,
                didReceiveRemoteNotification: payload,
                fetchCompletionHandler: &*completion,
            ];
        }
        for _ in 0..100 {
            NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
        }
        assert_eq!((times.load(Ordering::SeqCst), *answer.lock().unwrap()), (1, Some(expected)), "answered once");
    }
    assert_eq!(*was_main.lock().unwrap(), Some(false), "the handler may wait, so it is not on the main thread");
    assert_eq!(heard.lock().unwrap()[2..], ["{\"nid\":\"n-1\"}", "{\"nid\":\"bug\"}"]);
    // The background session of another library. iOS waits for its answer, and our session never ends with it.
    #[cfg(feature = "sdk-transfers")]
    {
        let times = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&times);
        let completion = RcBlock::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let name = NSString::from_str("com.other.library.session");
        // SAFETY: the method's own signature.
        unsafe {
            let _: () = msg_send![&*delegate, application: &*app, handleEventsForBackgroundURLSession: &*name, completionHandler: &*completion];
        }
        assert_eq!(times.load(Ordering::SeqCst), 1, "iOS waits for the events of somebody else's session");
    }
    println!("what Apple's service says reaches the app, and is answered once");
}

#[cfg(not(target_env = "macabi"))]
fn main() {}
