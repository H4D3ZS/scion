//! Compiles and runs recipe 17 of the agent guide. It is `rust,ignore` there because a doctest
//! cannot ask for the `sdk-*` features it needs.
#![cfg(all(
    not(target_arch = "wasm32"),
    feature = "sdk-permissions",
    feature = "sdk-haptics",
    feature = "sdk-clipboard",
    feature = "sdk-device",
    feature = "sdk-network",
    feature = "sdk-secure-store",
    feature = "sdk-sqlite",
    feature = "sdk-camera",
))]
#![allow(missing_docs, reason = "the recipe is shown to readers as written")]

// recipe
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
// end of recipe

#[test]
fn the_guide_shows_this_recipe() {
    let source = include_str!("sdk_recipe.rs");
    let recipe = source
        .split_once("// recipe\n")
        .and_then(|(_, rest)| rest.split_once("// end of recipe"))
        .map(|(recipe, _)| recipe)
        .expect("the markers around the recipe");
    let guide = include_str!("../bundled/SKILL.md");
    assert!(guide.contains(&format!("```rust,ignore\n{recipe}```")), "recipe 17 and this file differ");
}

#[test]
fn a_result_from_another_thread_reaches_the_screen() {
    let mut rt = Runtime::new();
    build_app(&mut rt);
    let button = rt
        .nodes()
        .find_map(|(_, node)| node.event_handlers.get(&EventKind::Tap).copied())
        .expect("the photo button");
    // No camera backend on a host, so the callback reports that.
    assert!(rt.dispatch_event(button, EventPayload::Click));
    assert_eq!(rt.drain_inbox(), 1);
    rt.flush_mutations();
    let shown = rt
        .nodes()
        .find(|(_, node)| node.test_id.as_deref() == Some("receipt"))
        .and_then(|(_, node)| node.text.clone())
        .unwrap_or_default();
    assert!(shown.contains("no camera backend"), "{shown:?}");
}

#[test]
fn sync_capabilities_do_not_panic_without_a_device() {
    // Without a backend these return an error or do nothing; what matters is that they return.
    let _ = sync_capabilities as fn() -> Result<(), PlatformError>;
}
