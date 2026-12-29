### 17. Native OS capabilities (`scion::sdk::*`)

Twenty modules have native iOS and Android backends; none has a web backend. Opt in with `scion add` (never hand-edit Info.plist / AndroidManifest / PrivacyInfo — they are generated from `scion.toml` `[sdk]`):

```bash
scion add camera photos location haptics push    # idempotent; --list shows all 20
```

```toml
# scion.toml (written by `scion add`)
[sdk]
enabled = ["camera", "photos", "location", "haptics", "push"]
[sdk.usage]
NSCameraUsageDescription = "Scan receipts."
NSLocationWhenInUseUsageDescription = "Show nearby stores."
```

Then call the portable API (100% Safe Rust); a module links its OS framework only when enabled, so a default app links none:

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Receipt {
    pub path: Option<String>,
    pub error: Option<String>,
}

pub struct ReceiptBloc;

impl Bloc for ReceiptBloc {
    type State = Receipt;
    type Event = Result<String, String>;

    fn reduce(state: &mut Receipt, event: Self::Event) -> Effect<Self::Event> {
        *state = match event {
            Ok(path) => Receipt { path: Some(path), error: None },
            Err(error) => Receipt { path: None, error: Some(error) },
        };
        Effect::none()
    }
}

/// Async capabilities (`biometrics::authenticate`, `location::current_position`, `push::on_token`,
/// photos, documents, camera) call back on an OS thread. Never set a `Signal` there: dispatch
/// through a `TaskHandle`, which is `Send` and reduces the event on the UI thread.
pub fn build_app(rt: &mut Runtime) {
    let receipt = rt.create_store::<ReceiptBloc>(Receipt::default());
    let done = rt.async_task_handle(receipt);
    rt.build(move |cx| {
        let theme = Preset::Shadcn.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            // Camera and video previews are PlatformViews.
            cx.platform_view(sdk::camera::CAMERA_PREVIEW_SLOT)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(220.0));
            button(cx, "Take photo", ButtonVariant::Primary, theme).on_tap(move || {
                let done = done.clone();
                sdk::camera::capture_photo(Box::new(move |result| {
                    done.dispatch(match result {
                        Ok(photo) => Ok(photo.path.display().to_string()),
                        Err(error) => Err(error.to_string()),
                    });
                }));
            });
            let shown = receipt.select(|r| r.error.clone().or_else(|| r.path.clone()).unwrap_or_default());
            cx.reactive_text(move || shown.get()).test_id("receipt");
        });
    });
}
```

Frameworks, permissions and a snippet per module: `website/.../guides/sdk-reference.mdx`. The 21 modules: `permissions`, `push`, `haptics`, `secure_store`, `filesystem`, `sqlite`, `clipboard`, `device`, `network`, `biometrics`, `location`, `share`, `browser`, `system_ui`, `document_picker`, `camera`, `photos`, `media_library`, `audio`, `video`, `background_tasks`.

Platform gaps:
- Android returns an error: `camera::start_recording`, `share::share_file`, `push::register` without a transport.
- Does nothing: Android `push::set_badge`, `push::on_*` callbacks and `video::set_muted`; iOS `set_brightness(None)`; Android `browser::dismiss`.
- Android `browser::open` opens the default browser, passcode fallback needs API 30, and a delayed local notification is lost if the process ends.
- `background_tasks`: name the function that registers handlers in `android_entry!(build_app, launch = on_launch)`, and list the identifiers for iOS under `[sdk.usage]` as `BGTaskSchedulerPermittedIdentifiers = ["..."]`. A handler has storage and the network, no signals and no other `sdk::*` call. Android forgets requests when the phone restarts. The iOS Simulator runs no tasks.
- iOS remote push needs a signed `.mobileprovision` with `aps-environment`, never the Simulator.
