//! How large each component is where the app does not say, compared with its row in
//! `scion_core::component`. A kind the engine does not know measures 0 by 0, which looks exactly like a
//! view that was never mounted.

use scion_core::component::Extent;
use scion_core::*;
use scion_layout::{LayoutEngine, MockTextMeasurer, TextMeasurer};

/// The frame of a bare node of `kind` in a row that does not stretch it.
#[allow(deprecated)]
fn size(kind: WidgetKind) -> (f32, f32) {
    let mut rt = Runtime::with_viewport(Viewport { width: 400.0, height: 800.0, ..Viewport::default() });
    let (text, number, on) = (rt.create_signal("text".to_owned()), rt.create_signal(0.0), rt.create_signal(false));
    let mut id = NodeId::default();
    rt.build(|cx| {
        cx.view(|cx| {
            cx.hstack(|cx| {
                let node = match kind {
                    WidgetKind::Screen => cx.screen(|_| {}),
                    WidgetKind::View => cx.view(|_| {}),
                    WidgetKind::Text => cx.text("text"),
                    WidgetKind::Button => cx.button("text"),
                    WidgetKind::TextInput => cx.text_input(text),
                    WidgetKind::ScrollView => cx.scroll_view(ScrollAxis::Vertical, |_| {}),
                    WidgetKind::LazyList => cx.lazy_list(0, |cx, _| cx.text("row").id()),
                    WidgetKind::MetalSurface => cx.metal_surface(),
                    WidgetKind::Image => cx.image(ImageSource::Asset("a".into())),
                    WidgetKind::ProgressBar => cx.progress_bar(ProgressValue::Determinate(0.5)),
                    WidgetKind::Shimmer => cx.shimmer(),
                    WidgetKind::WebView => {
                        let policy = WebViewPolicy::new(["example.com"]).expect("policy");
                        cx.web_view(WebViewConfig::new("https://example.com", policy).expect("config"))
                    }
                    WidgetKind::RichTextInput => cx.rich_text_input(text),
                    WidgetKind::PlatformView => cx.platform_view("map"),
                    WidgetKind::Slider => cx.slider(number, 0.0..=1.0),
                    WidgetKind::Switch => cx.switch(on),
                    WidgetKind::Spinner => cx.spinner(),
                };
                id = node.id();
            })
            .width(400.0)
            .align_items(Align::Start);
        });
    });
    rt.flush_mutations();
    LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new());
    let frame = rt.get_node(id).and_then(|node| node.frame).expect("laid out");
    (frame.width, frame.height)
}

#[test]
fn a_component_takes_the_room_its_row_says() {
    for &kind in WidgetKind::ALL {
        let (width, height) = size(kind);
        match kind.component().extent {
            Extent::Fixed(points, _) => assert_eq!((width, height), points, "{kind:?}"),
            Extent::Wide((_, tall), _) => assert_eq!((width, height), (400.0, tall), "{kind:?} fills its place"),
            Extent::Text => assert!(width > 0.0 && height > 0.0, "{kind:?} is {width} by {height}"),
            Extent::Unsized => assert_eq!((width, height), (0.0, 0.0), "{kind:?} has a size, so its row is out of date"),
            Extent::Children | Extent::Picture => {}
        }
    }
}

/// What the hosts are asked, and the browser's stylesheet draws.
#[test]
fn the_measurer_knows_every_size_of_its_own() {
    for &kind in WidgetKind::ALL {
        let asked = MockTextMeasurer::new().control_size(kind);
        match kind.component().extent {
            Extent::Fixed(points, _) | Extent::Wide(points, _) => assert_eq!(asked, points, "{kind:?}"),
            _ => assert_eq!(asked, (0.0, 0.0), "{kind:?}"),
        }
    }
}
