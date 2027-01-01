//! Native iOS backends for the Wave 1 SDK, each behind its `sdk-*` Cargo feature. Installed into
//! the `scion_platform::sdk` registries at boot by [`install_all`], so app code calls only the
//! portable `scion::sdk::*` surface.

#[cfg(any(feature = "sdk-permissions", feature = "sdk-notifications"))]
pub mod notif;

#[cfg(feature = "sdk-haptics")]
pub mod haptics;
#[cfg(feature = "sdk-permissions")]
pub mod permissions;
#[cfg(feature = "sdk-notifications")]
pub mod push;
#[cfg(feature = "sdk-filesystem")]
pub mod filesystem;
#[cfg(feature = "sdk-clipboard")]
pub mod clipboard;
#[cfg(feature = "sdk-device")]
pub mod device;
#[cfg(feature = "sdk-network")]
pub mod network;
#[cfg(feature = "sdk-biometrics")]
pub mod biometrics;
#[cfg(feature = "sdk-share")]
pub mod share;
#[cfg(feature = "sdk-system-ui")]
pub mod system_ui;
#[cfg(feature = "sdk-location")]
pub mod location;
#[cfg(feature = "sdk-document-picker")]
pub mod document_picker;
#[cfg(feature = "sdk-camera")]
pub mod camera;
#[cfg(feature = "sdk-photos")]
pub mod photos;
#[cfg(feature = "sdk-media-library")]
pub mod media_library;
#[cfg(feature = "sdk-audio")]
pub mod audio;
#[cfg(feature = "sdk-video")]
pub mod video;
#[cfg(feature = "sdk-app-group")]
mod app_group;
#[cfg(feature = "sdk-transfers")]
pub(crate) mod transfers;

/// Installs every enabled native SDK backend into the `scion_platform::sdk` registries. Called
/// once from `boot_state`. Each arm is compiled only when its feature is on.
pub fn install_all() {
    #[cfg(feature = "sdk-haptics")]
    scion_platform::sdk::haptics::install(haptics::IosHaptics);
    #[cfg(feature = "sdk-permissions")]
    scion_platform::sdk::permissions::install(permissions::IosPermissions);
    #[cfg(feature = "sdk-filesystem")]
    scion_platform::sdk::filesystem::install(filesystem::IosDirs);
    #[cfg(feature = "sdk-clipboard")]
    scion_platform::sdk::clipboard::install(clipboard::IosClipboard);
    #[cfg(feature = "sdk-device")]
    scion_platform::sdk::device::install(device::IosDevice);
    #[cfg(feature = "sdk-network")]
    network::install();
    #[cfg(feature = "sdk-biometrics")]
    scion_platform::sdk::biometrics::install(biometrics::IosBiometrics);
    #[cfg(feature = "sdk-share")]
    scion_platform::sdk::share::install(share::IosShare);
    #[cfg(feature = "sdk-system-ui")]
    scion_platform::sdk::system_ui::install(system_ui::IosSystemUi);
    #[cfg(feature = "sdk-location")]
    location::install();
    #[cfg(feature = "sdk-document-picker")]
    scion_platform::sdk::document_picker::install(document_picker::IosDocumentPicker);
    #[cfg(feature = "sdk-camera")]
    camera::install();
    #[cfg(feature = "sdk-photos")]
    scion_platform::sdk::photos::install(photos::IosPhotoPicker);
    #[cfg(feature = "sdk-media-library")]
    scion_platform::sdk::media_library::install(media_library::IosMediaLibrary);
    #[cfg(feature = "sdk-audio")]
    scion_platform::sdk::audio::install(audio::IosAudio);
    #[cfg(feature = "sdk-video")]
    video::install();

    #[cfg(feature = "sdk-app-group")]
    install_app_group();

    // Browser (`SFSafariViewController`) and voice (`SFSpeechRecognizer`) bridges register only
    // when their features are enabled; the module compiles under the same gate.
    #[cfg(any(feature = "sdk-browser", feature = "voice"))]
    crate::platform_bridges::install_ios_bridges();

    // The last, because it starts handlers of the app.
    #[cfg(feature = "sdk-notifications")]
    push::install();
}

/// A folder of the app's own that no backup has: what is in it is of no use to another phone, or must not happen twice.
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers"))]
pub(crate) fn no_backup_folder(name: &str) -> std::path::PathBuf {
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};
    let folder = scion_platform::storage::app_data_path(name);
    let _ = std::fs::create_dir_all(&folder);
    let url = NSURL::fileURLWithPath(&NSString::from_str(&folder.to_string_lossy()));
    // SAFETY: the key takes a boolean number.
    let marked = unsafe { url.setResourceValue_forKey_error(Some(&NSNumber::new_bool(true)), NSURLIsExcludedFromBackupKey) };
    if let Err(error) = marked {
        crate::app::log_unsupported_once(&format!("`{name}` may be in a backup: {}", error.localizedDescription()));
    }
    folder
}

#[cfg(feature = "sdk-app-group")]
pub(crate) fn install_app_group() {
    scion_platform::sdk::app_group::install(app_group::folder);
    // The share extension cannot open the app, so this is when it hears of it.
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        crate::hook_bus::register(crate::hook_bus::DID_BECOME_ACTIVE, |_| scion_platform::sdk::app_group::came());
    });
}

/// The topmost presented view controller of the key window (for presenting sheets/pickers).
#[cfg(any(feature = "sdk-share", feature = "sdk-document-picker", feature = "sdk-photos"))]
pub(crate) fn top_view_controller(
    mtm: objc2::MainThreadMarker,
) -> Option<objc2::rc::Retained<objc2_ui_kit::UIViewController>> {
    use objc2::runtime::AnyObject;
    use objc2::msg_send;
    let app = objc2_ui_kit::UIApplication::sharedApplication(mtm);
    // SAFETY: walk keyWindow -> rootViewController -> presentedViewController chain.
    unsafe {
        let key_window: *mut AnyObject = msg_send![&*app, keyWindow];
        if key_window.is_null() {
            return None;
        }
        let mut vc: *mut AnyObject = msg_send![key_window, rootViewController];
        if vc.is_null() {
            return None;
        }
        loop {
            let presented: *mut AnyObject = msg_send![vc, presentedViewController];
            if presented.is_null() {
                break;
            }
            vc = presented;
        }
        let retained: *mut objc2_ui_kit::UIViewController = vc.cast();
        objc2::rc::Retained::retain(retained)
    }
}
