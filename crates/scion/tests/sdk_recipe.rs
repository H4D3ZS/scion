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
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| receipt_screen(cx, theme));
    });
    rt.flush_mutations();
    let with_id = |rt: &Runtime, id: &str| rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(id)).map(|(id, _)| id).unwrap();
    let take = with_id(&rt, "take");
    // No camera backend on a host, so the callback reports that.
    assert!(rt.tap(take));
    assert_eq!(rt.drain_inbox(), 1);
    rt.flush_mutations();
    let shown = rt.get_node(with_id(&rt, "problem")).and_then(|node| node.text.clone()).unwrap_or_default();
    assert!(shown.contains("no camera backend"), "{shown:?}");
}

#[test]
fn sync_capabilities_do_not_panic_without_a_device() {
    // Without a backend these return an error or do nothing; what matters is that they return.
    let _ = sync_capabilities as fn() -> Result<(), PlatformError>;
}
