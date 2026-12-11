//! iOS biometrics via `LocalAuthentication` (`LAContext`). The framework is linked only here
//! (module compiled solely under `sdk-biometrics`), so a default build never links it.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, class, msg_send};
use objc2_foundation::{NSError, NSString};
use scion_platform::sdk::biometrics::{
    AuthCallback, BiometricAvailability, BiometricKind, BiometricOutcome, BiometricPromptOptions,
    BiometricProvider, SdkError,
};

// Force-link LocalAuthentication only when this module is compiled (sdk-biometrics).
#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {}

// LAPolicy
const POLICY_BIOMETRICS: i64 = 1; // deviceOwnerAuthenticationWithBiometrics
const POLICY_AUTHENTICATION: i64 = 2; // deviceOwnerAuthentication (biometrics or passcode)
// LABiometryType: none = 0, touchID = 1, faceID = 2, opticID = 4.
const BIOMETRY_TOUCH_ID: i64 = 1;
const BIOMETRY_FACE_ID: i64 = 2;

/// The iOS biometric backend.
pub struct IosBiometrics;

fn new_context() -> Retained<AnyObject> {
    // SAFETY: `LAContext` is a plain NSObject; `new` returns a +1 retained instance.
    unsafe {
        let ctx: *mut AnyObject = msg_send![class!(LAContext), new];
        Retained::from_raw(ctx).expect("LAContext new returned nil")
    }
}

impl BiometricProvider for IosBiometrics {
    fn availability(&self) -> BiometricAvailability {
        let context = new_context();
        // SAFETY: `canEvaluatePolicy:error:` and `biometryType` are standard LAContext accessors.
        unsafe {
            let mut error: *mut NSError = std::ptr::null_mut();
            let can: bool = msg_send![&*context, canEvaluatePolicy: POLICY_BIOMETRICS, error: &mut error];
            let biometry: i64 = msg_send![&*context, biometryType];
            let kind = match biometry {
                BIOMETRY_FACE_ID => BiometricKind::FaceId,
                BIOMETRY_TOUCH_ID => BiometricKind::TouchId,
                _ => BiometricKind::None,
            };
            BiometricAvailability { kind, can_authenticate: can }
        }
    }

    fn authenticate(&self, options: &BiometricPromptOptions, callback: AuthCallback) {
        if MainThreadMarker::new().is_none() {
            callback(Err(SdkError::Failed("biometrics must be invoked on the main thread".into())));
            return;
        }
        let context = new_context();
        let policy = if options.fallback_to_passcode { POLICY_AUTHENTICATION } else { POLICY_BIOMETRICS };
        let reason = NSString::from_str(if options.reason.is_empty() { "Authenticate" } else { &options.reason });
        let outcome_fallback = options.fallback_to_passcode;

        // The reply block is `Fn` (block2 requirement) but must run the FnOnce callback exactly
        // once: hold it behind a Mutex and take it on first invocation.
        let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(callback)));
        let reply = RcBlock::new(move |success: objc2::runtime::Bool, error: *mut NSError| {
            let Some(cb) = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() else { return };
            if success.as_bool() {
                cb(Ok(if outcome_fallback {
                    BiometricOutcome::AuthenticatedWithFallback
                } else {
                    BiometricOutcome::Authenticated
                }));
            } else {
                // SAFETY: on failure LocalAuthentication passes a valid NSError (code -2 = cancel).
                let (code, message) = unsafe {
                    if error.is_null() {
                        (0i64, String::new())
                    } else {
                        let code: i64 = msg_send![error, code];
                        let desc: Retained<NSString> = msg_send![error, localizedDescription];
                        (code, desc.to_string())
                    }
                };
                // LAError.userCancel = -2, appCancel = -4, systemCancel = -9.
                cb(Err(if matches!(code, -2 | -4 | -9) {
                    SdkError::Cancelled
                } else {
                    SdkError::Failed(message)
                }));
            }
        });

        // SAFETY: `evaluatePolicy:localizedReason:reply:` runs the reply block once.
        unsafe {
            let _: () = msg_send![&*context, evaluatePolicy: policy, localizedReason: &*reason, reply: &*reply];
        }
        // The context and reply block must outlive the async evaluation; leak them (one per auth).
        std::mem::forget(context);
        std::mem::forget(reply);
    }
}
