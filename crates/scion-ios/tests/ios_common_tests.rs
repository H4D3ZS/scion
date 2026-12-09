use scion_core::{
    Dimension, EventKind, EventPayload, Frame, Insets, MutationOp, NodeId, Runtime, Viewport,
};
use scion_ios::{
    EventQueue, FrameResolver, content_size_category_to_font_scale, css_weight_to_uikit_weight,
    flush_frame_cycle, normalize_viewport, rgba_u32_to_components,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};

#[test]
fn rgba_color_conversion_is_exact() {
    let white = rgba_u32_to_components(0xFFFF_FFFF);
    assert_eq!(white.r, 1.0);
    assert_eq!(white.g, 1.0);
    assert_eq!(white.b, 1.0);
    assert_eq!(white.a, 1.0);

    let accent = rgba_u32_to_components(0x3366_CC80);
    assert!((accent.r - (0x33 as f64 / 255.0)).abs() < 1e-9);
    assert!((accent.g - (0x66 as f64 / 255.0)).abs() < 1e-9);
    assert!((accent.b - (0xCC as f64 / 255.0)).abs() < 1e-9);
    assert!((accent.a - (0x80 as f64 / 255.0)).abs() < 1e-9);
}

#[test]
fn font_weights_and_content_size_categories_map_monotonically() {
    let w100 = css_weight_to_uikit_weight(100);
    let w400 = css_weight_to_uikit_weight(400);
    let w600 = css_weight_to_uikit_weight(600);
    let w700 = css_weight_to_uikit_weight(700);
    let w900 = css_weight_to_uikit_weight(900);
    assert!(w100 < w400 && w400 == 0.0 && w400 < w600 && w600 < w700 && w700 < w900);

    assert_eq!(content_size_category_to_font_scale("UICTContentSizeCategoryL"), 1.0);
    assert!(content_size_category_to_font_scale("UICTContentSizeCategoryXS") < 1.0);
    assert_eq!(
        content_size_category_to_font_scale("UICTContentSizeCategoryAccessibilityM"),
        1.5
    );
    assert!(
        content_size_category_to_font_scale("UICTContentSizeCategoryAccessibilityXXXL") > 2.0
    );
}

#[test]
fn normalize_viewport_clamps_invalid_metrics() {
    let vp = normalize_viewport(
        f32::NAN,
        -100.0,
        0.0,
        -1.0,
        true,
        Insets {
            top: -5.0,
            bottom: 34.0,
            left: f32::INFINITY,
            right: 0.0,
        },
        -20.0,
    );
    assert_eq!(vp.width, 375.0);
    assert_eq!(vp.height, 812.0);
    assert_eq!(vp.scale_factor, 2.0);
    assert_eq!(vp.font_scale, 1.0);
    assert!(vp.dark_mode);
    assert_eq!(vp.safe_insets.top, 0.0);
    assert_eq!(vp.safe_insets.bottom, 34.0);
    assert_eq!(vp.safe_insets.left, 0.0);
    assert_eq!(vp.keyboard_height, 0.0);
}

#[test]
fn frame_resolver_converts_screen_space_to_parent_relative_uikit_frames() {
    let mut rt = Runtime::new();
    let mut parent = NodeId::default();
    let mut child = NodeId::default();
    rt.build(|cx| {
        parent = cx
            .vstack(|cx| {
                child = cx.text("Item").id();
            })
            .id();
    });

    let mut resolver = FrameResolver::new();
    assert!(resolver.attach(parent, child).is_none());

    let (parent_local, _) = resolver.set_abs_frame(
        parent,
        Frame {
            x: 16.0,
            y: 47.0,
            width: 343.0,
            height: 200.0,
        },
    );
    assert_eq!(parent_local.x, 16.0);
    assert_eq!(parent_local.y, 47.0);

    let (child_local, _) = resolver.set_abs_frame(
        child,
        Frame {
            x: 24.0,
            y: 67.0,
            width: 100.0,
            height: 20.0,
        },
    );
    assert_eq!(
        child_local,
        Frame {
            x: 8.0,
            y: 20.0,
            width: 100.0,
            height: 20.0,
        }
    );

    // Moving the parent emits a recalculated parent-relative child update.
    let (_, updates) = resolver.set_abs_frame(
        parent,
        Frame {
            x: 20.0,
            y: 50.0,
            width: 343.0,
            height: 200.0,
        },
    );
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].0, child);
    assert_eq!(updates[0].1.x, 4.0);
    assert_eq!(updates[0].1.y, 17.0);
}

#[test]
fn event_queue_and_frame_cycle_drive_reactive_tap_and_text_input() {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    });
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let mut queue = EventQueue::new();

    let count = rt.create_signal(0i32);
    let name = rt.create_signal(String::from("Lippie"));

    let mut label_id = NodeId::default();
    let mut button_id = NodeId::default();
    let mut input_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            label_id = cx
                .reactive_text(move || format!("{} tapped {}x", name.get(), count.get()))
                .id();
            button_id = cx
                .button("Tap")
                .height(Dimension::Px(48.0))
                .on_tap(move || count.update(|n| *n += 1))
                .id();
            input_id = cx.text_input(name).height(Dimension::Px(44.0)).id();
        });
    });

    let init_ops = flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut queue);
    let tap_handler = init_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::Tap,
                handler_id,
            } if *id == button_id => Some(*handler_id),
            _ => None,
        })
        .expect("Tap handler bound");
    let text_handler = init_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::TextChanged,
                handler_id,
            } if *id == input_id => Some(*handler_id),
            _ => None,
        })
        .expect("TextChanged handler bound");

    // Simulate a UIKit TouchUpInside (`EventPayload::Click`) + UITextField EditingChanged.
    queue.push(tap_handler, EventPayload::Click);
    queue.push(text_handler, EventPayload::Text("Scion".to_string()));
    assert_eq!(queue.len(), 2);

    let diff_ops = flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut queue);
    assert!(queue.is_empty());
    assert!(diff_ops.contains(&MutationOp::SetText {
        id: label_id,
        text: "Scion tapped 1x".to_string(),
    }));
}
