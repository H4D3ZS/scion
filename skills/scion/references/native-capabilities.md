### 17. Native OS capabilities (`scion::sdk::*`)

Twenty modules have native iOS and Android backends; none has a web backend. Opt in with `scion add` (never hand-edit Info.plist / AndroidManifest / PrivacyInfo — they are generated from `scion.toml` `[sdk]`):

```bash
scion add camera photos location haptics notifications    # idempotent; --list shows all of them
```

```toml
# scion.toml (written by `scion add`)
[sdk]
enabled = ["camera", "photos", "location", "haptics", "notifications"]
[sdk.usage]
NSCameraUsageDescription = "Scan receipts."
NSLocationWhenInUseUsageDescription = "Show nearby stores."
```

`scion add` also turns the module on for every crate of the app. Then call it, in Safe Rust; an app links only what it added:

```rust,ignore
use scion::prelude::*;
use scion::sdk;

/// Sync capabilities return immediately.
pub fn sync_capabilities() -> Result<(), PlatformError> {
    let camera = sdk::permissions::request(sdk::permissions::Permission::Camera);
    sdk::haptics::impact(sdk::haptics::ImpactStyle::Medium);
    sdk::clipboard::set_string("copied");
    println!("{camera:?} {:?} {:?}", sdk::device::info(), sdk::network::status());
    sdk::secure_store::set("token", "s3cr3t")?;
    let db = sdk::sqlite::Database::open("app.db")?;
    db.execute("CREATE TABLE IF NOT EXISTS note (body TEXT)", &[])?;
    Ok(())
}

/// Photos, documents, camera, location and biometrics answer on another thread, where neither `cx` nor an
/// `Rc` may go. `post` brings the answer to the UI thread, where a signal may be set.
pub fn receipt_screen(cx: &mut UiContext<'_>, theme: Theme) {
    let photo = cx.use_state(None::<Vec<u8>>);
    let problem = cx.use_state(String::new());
    let post = cx.ui_poster();
    // The live camera is a view of the platform.
    cx.platform_view(sdk::camera::CAMERA_PREVIEW_SLOT)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(220.0));
    button(cx, "Take photo", ButtonVariant::Primary, theme).test_id("take").on_tap(move || {
        let post = post.clone();
        sdk::camera::capture_photo(Box::new(move |answer| {
            let read = answer.map(|taken| std::fs::read(taken.path));
            post(Box::new(move || match read {
                Ok(Ok(bytes)) => photo.set(Some(bytes)),
                Err(sdk::SdkError::Cancelled) => {}
                Err(sdk::SdkError::Denied(_)) => problem.set("Allow the camera in Settings.".into()),
                Ok(Err(why)) => problem.set(why.to_string()),
                Err(why) => problem.set(why.to_string()),
            }));
        }));
    });
    // Hidden until there is one. `ImageSource::Asset` is a file in `assets/`; a system symbol is `Icon::system(..)`.
    cx.image(ImageSource::Bytes(Vec::new()))
        .a11y_label("The receipt")
        .width(120.0)
        .height(120.0)
        .corner_radius(theme.radius_card)
        .reactive(move |patch| {
            let bytes = photo.get();
            patch.set_hidden(bytes.is_none());
            patch.set_image(ImageSource::Bytes(bytes.unwrap_or_default()), ContentMode::Cover);
        });
    cx.reactive_text(move || problem.get()).test_id("problem").text_style(TextStyle::caption(theme));
}
```

`scion add --list` says what each is for. The 25 modules: `permissions`, `notifications` (what the phone shows by itself; no entitlement), `push` (from a server; brings `notifications`), `background_push`, `haptics`, `secure_store`, `filesystem`, `sqlite`, `clipboard`, `device`, `network`, `biometrics`, `location`, `share`, `browser`, `system_ui`, `document_picker`, `camera`, `photos`, `media_library`, `audio`, `video`, `background_tasks`, `transfers`, `app_group`.

Files from `camera`, `photos` and `document_picker` (with `copy_to_cache`) lie in the cache. Copy what you keep, delete the rest; a sign-out deletes them.

Platform gaps:
- Android returns an error: `camera::start_recording`, and `push::device_token` without the `fcm` plugin.
- Does nothing: Android `push::set_badge` and `video::set_muted`; iOS `set_brightness(None)`; Android `browser::dismiss`.
- Android `browser::open` opens the default browser, and passcode fallback needs API 30.
- `background_tasks`: name the function that registers handlers in `android_entry!(build_app, launch = on_launch)`, and list the identifiers for iOS under `[sdk.usage]` as `BGTaskSchedulerPermittedIdentifiers = ["..."]`. A handler has storage and the network, `push`, `app_group` and `filesystem`, and no signals. The iOS Simulator runs no tasks.
- Register categories, channels and `push::on_response` in `on_launch`; await `push::authorize`, `push::schedule` and `push::device_token` in `cx.spawn`; a tap opens the `link` in the router by itself, so never navigate in `on_tap`.
- iOS gives a token only to a build signed with a profile that has Push Notifications. Nobody writes `aps-environment` down: it comes from that profile.
