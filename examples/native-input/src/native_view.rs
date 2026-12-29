//! The native view the host page embeds: a plain platform scroll view that Scion did not make.
//!
//! It handles its own touches, which is what a map or a canvas does.

/// The slot the view is registered for.
pub const SLOT: &str = "native-input:scroll";

/// Height of what the native view scrolls, in points.
#[cfg(any(target_os = "ios", target_os = "android"))]
const CONTENT_HEIGHT: f64 = 2000.0;

/// Registers the view. On the web and on the desktop the slot stays empty.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn register() {}

/// Registers the view.
#[cfg(target_os = "ios")]
pub fn register() {
    use objc2_core_foundation::CGSize;
    use objc2_ui_kit::{UIColor, UIScrollView};
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let create = |_: &str, mtm| {
        let scroll = UIScrollView::new(mtm);
        // As wide as nothing, so it scrolls down only.
        scroll.setContentSize(CGSize::new(0.0, CONTENT_HEIGHT));
        scroll.setBackgroundColor(Some(&UIColor::systemTealColor()));
        scroll.into_super()
    };
    let handlers = scion_ios::PlatformViewHandlers { create: Box::new(create), update: None, unmount: None };
    scion_ios::register_platform_view_with(SLOT, mtm, handlers);
}

/// Registers the view.
#[cfg(target_os = "android")]
pub fn register() {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};
    let handlers = scion_android::PlatformViewHandlers {
        create: Box::new(|env, activity, _params| {
            let context = [JValue::Object(activity)];
            let scroll = env.new_object(jni_str!("android/widget/ScrollView"), jni_sig!("(Landroid/content/Context;)V"), &context)?;
            let content = env.new_object(jni_str!("android/widget/TextView"), jni_sig!("(Landroid/content/Context;)V"), &context)?;
            // Pixels: any height well past the view will do.
            let height = [JValue::Int(CONTENT_HEIGHT as i32 * 3)];
            env.call_method(&content, jni_str!("setHeight"), jni_sig!("(I)V"), &height)?;
            env.call_method(&scroll, jni_str!("setBackgroundColor"), jni_sig!("(I)V"), &[JValue::Int(0xFF30_B0C7_u32.cast_signed())])?;
            env.call_method(&scroll, jni_str!("addView"), jni_sig!("(Landroid/view/View;)V"), &[JValue::Object(&content)])?;
            Ok(scroll)
        }),
        update: None,
        unmount: None,
    };
    scion_android::register_platform_view_with(SLOT, handlers);
}
