//! Every name the umbrella prelude promises resolves from one glob import, with no ambiguity.

use scion::prelude::*;
#[allow(unused_imports)]
use scion::prelude::RichText as _;

#[test]
fn every_advertised_name_resolves() {
    let _presets = [
        Preset::Editorial,
        Preset::Social,
        Preset::Fintech,
        Preset::Warm,
        Preset::Midnight,
        Preset::Shadcn,
        Preset::Material3,
    ];
    let _ = (Spring::spatial(), Shader::noise_grain(0x0000_00FF), GlassBlur::Thick);
    let _ = (Span::new("rich"), TableColumn::text("Name"), FeedbackStyle::Ripple);
    let _ = (Row, Column, Stack, Spacer, Pressable, ScrollView);
    let _ = VirtualGrid::builder(|| 0, 2, 120.0);
    let _ = BottomSheet::new(Theme::shadcn());
    let _ = Modal::new(Theme::material3(0x0F76_6EFF));

    let mut rt = Runtime::new();
    let doubled = rt.build(|cx| {
        let theme = Preset::Warm.resolve(cx);
        let n = cx.use_state(2);
        let doubled = cx.use_derived(move || n.get() * 2);
        cx.use_effect(move || {
            let _ = doubled.get();
        });
        VirtualList::builder(|| 100, 44.0).build(cx, move |cx, i| {
            cx.reactive_text(move || i.get().to_string()).text_style(TextStyle::body(theme));
        });
        doubled
    });
    assert_eq!(doubled.get_untracked(), 4);
}

#[test]
fn module_namespaces_are_reexported() {
    let _ = scion::social::StoryItem::new("Ada", "AL");
    let _ = scion::commerce::Listing::new("Tee", "Scion", "$20", "tshirt");
    let _ = scion::dashboard::Trend::Up;
    let _ = scion::chat::Receipt::Read;
    let _ = scion::glass::GlassBlur::Regular.tag();
    let _ = scion::shaders::Shader::aurora(0, 0, 0);
    let _ = scion::presets::Preset::ALL;
    let _ = scion::physics::FeedbackStyle::Bloom;
    let _ = scion::motion::Spring::effects();
    let _ = scion::kit::popover::MenuItem::new("Edit");
    let _ = scion::components::ButtonVariant::Ghost;
}

/// `scion::net` and `cx.spawn` come with the default prelude.
#[cfg(feature = "net")]
#[test]
fn networking_is_in_the_prelude() {
    let request = Request::new(Method::Put, "https://api.example.com/x").header("Accept", "application/json");
    assert_eq!(request.method.as_str(), "PUT");
    let _: fn(Request) -> net::Fetch = fetch;
    let _: fn(Request) -> net::SseStream = sse;
    let _: fn(&str) -> Result<ws::WebSocket, NetError> = ws::connect;
    let _ = (Response::default().ok(), SseEvent::default());
    let mut rt = Runtime::new();
    let done = rt.build(|cx| {
        let done = cx.use_state(false);
        cx.screen(|cx| {
            cx.spawn(async move { done.set(true) });
        });
        done
    });
    rt.flush_mutations();
    assert!(done.get_untracked());
}
