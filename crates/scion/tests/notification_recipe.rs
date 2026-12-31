//! Compiles and runs the recipe `notifications` of the guide. It is `rust,ignore` there because a doctest cannot ask for
//! the feature it needs.
#![cfg(all(not(target_arch = "wasm32"), feature = "sdk-notifications"))]
#![allow(missing_docs, reason = "the recipe is shown to readers as written")]

// recipe
use scion::prelude::*;
use scion::sdk::push::{self, Ask, Authorization, Notification, Trigger};

/// Reminds of a delivery an hour before it. `at_ms` is its time in milliseconds since 1970.
pub async fn remind(order: u32, at_ms: i64) -> Result<Authorization, Failure> {
    // The system asks once. Asked again, it answers what the user said then, and a refusal is `Ok(Denied)`.
    let allowed = push::authorize(Ask::default()).await?;
    if allowed != Authorization::Denied {
        let note = Notification::new(format!("delivery-{order}"), "Your delivery is near", format!("Order {order} arrives in an hour."))
            .when(Trigger::At(at_ms - 3_600_000)) // or `After(seconds)`, `Now`, `Daily`, `Weekly`
            .link(format!("shop://order/{order}")); // a tap opens it in the router by itself
        push::schedule(&note).await?;
    }
    Ok(allowed)
}

/// A button that sets the reminder, and what came of it.
pub fn reminder(cx: &mut UiContext<'_>, order: u32, at_ms: i64, theme: Theme) {
    let asked = cx.use_query::<Authorization>();
    button(cx, "Remind me", ButtonVariant::Primary, theme).test_id("remind").on_tap(move || asked.reload(move || remind(order, at_ms)));
    cx.reactive_text(move || match asked.state() {
        QueryState::Idle | QueryState::Loading => String::new(),
        QueryState::Ready(Authorization::Denied) | QueryState::Stale(Authorization::Denied) => "Allow notifications in Settings.".into(),
        QueryState::Ready(_) | QueryState::Stale(_) => "We remind you an hour before.".into(),
        QueryState::Error(why) => format!("No reminder: {why}"),
    })
    .test_id("reminder")
    .text_style(TextStyle::body(theme));
}
// end of recipe

#[test]
fn the_guide_shows_this_recipe() {
    let source = include_str!("notification_recipe.rs");
    let recipe = source.split_once("// recipe\n").and_then(|(_, rest)| rest.split_once("// end of recipe")).map(|(recipe, _)| recipe).unwrap();
    let guide = include_str!("../bundled/SKILL.md");
    assert!(guide.contains(&format!("```rust,ignore\n{recipe}```")), "the guide and this file differ");
}

#[test]
fn the_screen_says_when_there_will_be_no_reminder() {
    let mut rt = Runtime::new();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| reminder(cx, 42, 1_800_000_000_000, theme));
    });
    rt.flush_mutations();
    let with_id = |rt: &Runtime, id: &str| rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(id)).map(|(id, _)| id).unwrap();
    let remind = with_id(&rt, "remind");
    assert!(rt.tap(remind));
    for _ in 0..4 {
        rt.flush_mutations();
    }
    // A host has no notifications, and that is what the user reads. Not silence, and not a promise.
    let shown = rt.get_node(with_id(&rt, "reminder")).and_then(|node| node.text.clone()).unwrap_or_default();
    assert!(shown.starts_with("No reminder: "), "{shown:?}");
}
