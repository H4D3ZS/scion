use scion_android::{
    AndroidFramePacker, EventQueue, FrameResolver, PackError, PackedBatch, android_argb_to_rgba,
    flush_frame_batch, handler_id_from_i32_pair, handler_id_to_i32_pair, normalize_viewport,
    pack_raw, rgba_to_android_argb, unpack_batch,
};
use scion_core::{
    A11yRole, ContentMode, Dimension, EventKind, EventPayload, Frame, ImageSource, Insets, MutationOp,
    NodeId, Runtime, TransitionSpec, Viewport, WidgetKind,
    node_id_from_u64,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};

#[test]
fn pack_and_unpack_roundtrips_every_mutation_op_variant() {
    let mut rt = Runtime::new();
    let mut parent = NodeId::default();
    let mut child = NodeId::default();
    rt.build(|cx| {
        parent = cx
            .screen(|cx| {
                child = cx.text("Hello Android").id();
            })
            .id();
    });

    let all_ops = vec![
        MutationOp::CreateView {
            id: parent,
            kind: WidgetKind::Screen,
        },
        MutationOp::CreateView {
            id: child,
            kind: WidgetKind::Text,
        },
        MutationOp::AttachChild {
            parent,
            child,
            index: 0,
        },
        MutationOp::SetFrame {
            id: parent,
            x: 0.0,
            y: 0.0,
            width: 412.0,
            height: 915.0,
            transition: None,
        },
        MutationOp::SetFrame {
            id: child,
            x: 16.0,
            y: 24.0,
            width: 200.0,
            height: 48.0,
            transition: Some(TransitionSpec::spring(300, 0.8, 0.35)),
        },
        MutationOp::SetContentSize {
            id: parent,
            width: 412.0,
            height: 1600.0,
        },
        MutationOp::SetText {
            id: child,
            text: "Hello Android".to_string(),
        },
        // Duplicate string to verify string-table deduplication!
        MutationOp::SetText {
            id: child,
            text: "Hello Android".to_string(),
        },
        MutationOp::SetTextStyle {
            id: child,
            font_size: 18.5,
            weight: 700,
            color_rgba: 0x1122_33FF,
            font_family: Some("Inter".to_string()),
        },
        MutationOp::SetBackground {
            id: child,
            color_rgba: 0x2563_EBFF,
            corner_radius: 12.0,
            border_width: 1.5,
            border_rgba: 0xE5E7_EB80,
        },
        MutationOp::SetVisibility {
            id: child,
            hidden: true,
            opacity: 0.5,
            transition: Some(TransitionSpec::ease(180)),
        },
        MutationOp::SetImage {
            id: child,
            source: ImageSource::Bytes(vec![0x89, 0x50, 0x4E, 0x47]),
            content_mode: ContentMode::Cover,
        },
        MutationOp::SetImage {
            id: child,
            source: ImageSource::Asset("logo.png".to_string()),
            content_mode: ContentMode::Contain,
        },
        MutationOp::SetImage {
            id: child,
            source: ImageSource::Url("https://example.com/a.jpg".to_string()),
            content_mode: ContentMode::Fill,
        },
        MutationOp::SetAccessibility {
            id: child,
            label: Some("Profile picture".to_string()),
            role: A11yRole::Image,
            hint: None,
            disabled: false,
            test_id: Some("checkout.pay".to_string()),
        },
        MutationOp::BindListTemplate {
            id: parent,
            template_id: 7,
            item_count: 250,
        },
        MutationOp::UpdateListItem {
            id: parent,
            template_id: 7,
            slot_index: 3,
            item_index: 42,
        },
        MutationOp::PushRoute {
            route_id: "/details/42".to_string(),
            title: Some("Item 42".to_string()),
            animated: true,
        },
        MutationOp::PresentSheet {
            sheet_id: "filters".to_string(),
            detents: vec![0.5, 0.9],
            animated: true,
        },
        MutationOp::DismissSheet { animated: true },
        MutationOp::PopRoute { animated: true },
        MutationOp::BindEvent {
            id: child,
            event: EventKind::Tap,
            handler_id: 0x1234_5678_9ABC_DEF0,
        },
        MutationOp::BindEvent {
            id: child,
            event: EventKind::TextChanged,
            handler_id: 42,
        },
        MutationOp::BindEvent {
            id: child,
            event: EventKind::LongPress,
            handler_id: 43,
        },
        MutationOp::BindEvent {
            id: child,
            event: EventKind::Swipe,
            handler_id: 44,
        },
        MutationOp::BindEvent {
            id: parent,
            event: EventKind::Refresh,
            handler_id: 45,
        },
        MutationOp::RegisterFont {
            family: "Inter".to_string(),
            weight: scion_core::FontWeight::Bold,
            bytes: vec![0x00, 0x01, 0x00, 0x00, 0x4F, 0x54, 0x54, 0x4F, 0xDE, 0xAD],
        },
        MutationOp::SetImagePlaceholder {
            id: child,
            color_rgba: 0xE5E7_EBFF,
        },
        MutationOp::SetFocus { id: Some(child) },
        MutationOp::SetFocus { id: None },
        MutationOp::SetReturnKeyType {
            id: child,
            kind: scion_core::ReturnKeyType::Next,
        },
        MutationOp::SetRefreshing {
            id: parent,
            refreshing: true,
        },
        MutationOp::PresentOverlay {
            id: parent,
            dismiss_on_backdrop: true,
        },
        MutationOp::DismissOverlay { id: parent },
        MutationOp::SetTransform {
            id: child,
            translate_x: 6.0,
            translate_y: -2.5,
            scale_x: 1.5,
            scale_y: 0.5,
            rotation_rad: 1.57,
            opacity: 0.8,
        },
        MutationOp::SetProgress {
            id: child,
            value: scion_core::ProgressValue::Determinate(0.9),
        },
        MutationOp::SetProgress {
            id: child,
            value: scion_core::ProgressValue::Indeterminate,
        },
        MutationOp::SetScrollAxis {
            id: child,
            axis: scion_core::ScrollAxis::Horizontal,
        },
        MutationOp::LoadWebView {
            id: child,
            config: scion_core::WebViewConfig::new(
                "https://accounts.example.com/login",
                scion_core::WebViewPolicy::new(["accounts.example.com", "*.stripe.com"])
                    .unwrap()
                    .with_callback("myapp://oauth")
                    .unwrap(),
            )
            .unwrap(),
        },
        MutationOp::BindPlatformView {
            id: child,
            slot: "map".into(),
            params: r#"{"lat":48.85}"#.to_string(),
            gestures: scion_core::GestureOwnership::HostFirst,
        },
        MutationOp::UpdatePlatformView {
            id: child,
            params: r#"{"lat":51.5}"#.to_string(),
        },
        MutationOp::RetainGhost { id: child, ghost: parent },
        MutationOp::SetPlaceholder { id: child, text: "Your name".to_string() },
        MutationOp::SetTextInsets { id: child, insets: scion_core::Insets { top: 1.0, bottom: 2.5, left: 3.0, right: 4.5 } },
        MutationOp::SetSurface {
            id: child,
            surface: Box::new(scion_core::SurfaceStyle {
                shadow: Some(scion_core::Shadow { x: 1.5, ..scion_core::Shadow::new(0x0000_0040, 8.0, 24.0).spread(-2.0) }),
                corners: scion_core::Corners::TOP,
                gradient: Some(scion_core::Gradient::linear(45.0, [0xFF00_00FF, 0x00FF_0080, 0x0000_FFFF])),
            }),
        },
        MutationOp::SetSurface {
            id: child,
            surface: Box::new(scion_core::SurfaceStyle {
                gradient: Some(scion_core::Gradient::radial(0.25, 0.75, 1.5, [0xFFFF_FFFF, 0x0000_00FF])),
                ..Default::default()
            }),
        },
        MutationOp::SetSurface { id: child, surface: Box::default() },
        MutationOp::CreateView { id: child, kind: WidgetKind::Slider },
        MutationOp::CreateView { id: child, kind: WidgetKind::Switch },
        MutationOp::CreateView { id: child, kind: WidgetKind::Spinner },
        MutationOp::SetControl {
            id: child,
            control: scion_core::ControlStyle {
                value: 4.5,
                step: 1.5,
                enabled: false,
                active_rgba: 0xFF00_00FF,
                track_rgba: 0x00FF_0080,
                thumb_rgba: 0xFFFF_FFFF,
                ..scion_core::ControlStyle::slider(-3.0..=9.0)
            },
        },
        MutationOp::BindEvent { id: child, event: EventKind::ValueChanged, handler_id: 46 },
        MutationOp::SetAccessibility {
            id: child,
            label: None,
            role: A11yRole::Checkbox,
            hint: None,
            disabled: true,
            test_id: None,
        },
        MutationOp::SetA11yState {
            id: child,
            state: scion_core::A11yState { checked: Some(true), selected: Some(false), expanded: None, value: Some("3 of 5".into()) },
        },
        MutationOp::SetA11yState { id: child, state: scion_core::A11yState::default() },
        MutationOp::SetA11yTree { id: child, tree: scion_core::A11yTree::Group },
        MutationOp::SetA11yTree { id: child, tree: scion_core::A11yTree::Modal },
        MutationOp::SetA11yTree { id: child, tree: scion_core::A11yTree::Hidden },
        MutationOp::CreateView {
            id: child,
            kind: WidgetKind::WebView,
        },
        MutationOp::CreateView {
            id: child,
            kind: WidgetKind::RichTextInput,
        },
        MutationOp::CreateView {
            id: child,
            kind: WidgetKind::PlatformView,
        },
        MutationOp::BindEvent {
            id: child,
            event: EventKind::Navigation,
            handler_id: 77,
        },
        MutationOp::PerformHaptic {
            style: scion_core::HapticStyle::Selection,
        },
        MutationOp::CreateView {
            id: child,
            kind: WidgetKind::ProgressBar,
        },
        MutationOp::CreateView {
            id: child,
            kind: WidgetKind::Shimmer,
        },
        MutationOp::BindEvent {
            id: child,
            event: EventKind::Pan,
            handler_id: 99,
        },
        MutationOp::DetachChild { parent, child },
        MutationOp::DestroyView { id: child },
    ];

    let batch = pack_raw(&all_ops);
    // Font bytes must round-trip through the blob channel.
    assert_eq!(batch.blobs.len(), 1);
    assert_eq!(batch.blobs[0].len(), 10);
    // Identical "Hello Android" string must be interned only once.
    assert_eq!(
        batch
            .strings
            .iter()
            .filter(|s| s.as_str() == "Hello Android")
            .count(),
        1
    );

    let decoded = unpack_batch(&batch).expect("valid batch decode");
    assert_eq!(decoded, all_ops);
}

#[test]
fn rgba_argb_and_handler_id_conversions_are_lossless() {
    let rgba = 0x2563_EB80u32;
    let argb = rgba_to_android_argb(rgba);
    assert_eq!(argb as u32, 0x8025_63EB);
    assert_eq!(android_argb_to_rgba(argb), rgba);

    let full_handler = 0xDEAD_BEEF_CAFE_BABEu64;
    let (hi, lo) = handler_id_to_i32_pair(full_handler);
    assert_eq!(handler_id_from_i32_pair(hi, lo), full_handler);
}

#[test]
fn android_frame_packer_converts_screen_space_frames_to_parent_relative() {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 412.0,
        height: 915.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 24.0,
            bottom: 48.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    });
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let mut events = EventQueue::new();
    let mut packer = AndroidFramePacker::new();

    let count = rt.create_signal(0i32);
    let mut container_id = NodeId::default();
    let mut label_id = NodeId::default();
    let mut button_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            container_id = cx
                .vstack(|cx| {
                    label_id = cx
                        .reactive_text(move || format!("Taps: {}", count.get()))
                        .id();
                    button_id = cx
                        .button("Tap")
                        .height(Dimension::Px(48.0))
                        .on_tap(move || count.update(|c| *c += 1))
                        .id();
                })
                .padding_all(16.0)
                .gap(8.0)
                .id();
        });
    });

    let batch = flush_frame_batch(&mut rt, &mut layout, &mut measurer, &mut events, &mut packer);
    assert!(!batch.is_empty());
    let decoded = unpack_batch(&batch).expect("valid batch");

    // Screen has safe_insets.top = 24, so container is at y = 24.
    // Container has padding = 16, so label's absolute y = 40 -> parent-relative y = 16!
    let container_frame = decoded.iter().find_map(|op| match *op {
        MutationOp::SetFrame { id, x, y, .. } if id == container_id => Some((x, y)),
        _ => None,
    });
    let label_frame = decoded.iter().find_map(|op| match *op {
        MutationOp::SetFrame { id, x, y, .. } if id == label_id => Some((x, y)),
        _ => None,
    });
    assert_eq!(container_frame, Some((0.0, 24.0)));
    assert_eq!(label_frame, Some((16.0, 16.0)));

    // Simulate click event and verify minimal diff batch.
    let tap_handler = decoded
        .iter()
        .find_map(|op| match *op {
            MutationOp::BindEvent {
                id,
                event: EventKind::Tap,
                handler_id,
            } if id == button_id => Some(handler_id),
            _ => None,
        })
        .expect("tap handler bound");

    events.push(tap_handler, EventPayload::Click);
    let diff_batch =
        flush_frame_batch(&mut rt, &mut layout, &mut measurer, &mut events, &mut packer);
    let diff_ops = unpack_batch(&diff_batch).expect("valid diff batch");
    assert!(diff_ops.contains(&MutationOp::SetText {
        id: label_id,
        text: "Taps: 1".to_string(),
    }));
}

#[test]
fn unpack_rejects_truncated_and_invalid_batches() {
    let bad_opcode = PackedBatch {
        opcodes: vec![999],
        floats: vec![],
        strings: vec![],
        blobs: vec![],
        pictures: Vec::new(),
    };
    assert_eq!(unpack_batch(&bad_opcode), Err(PackError::UnknownOpcode(999)));

    let truncated = PackedBatch {
        opcodes: vec![1, 0], // CreateView expects 3 more i32s
        floats: vec![],
        strings: vec![],
        blobs: vec![],
        pictures: Vec::new(),
    };
    assert_eq!(
        unpack_batch(&truncated),
        Err(PackError::UnexpectedEndOfOpcodes)
    );

    let vp = normalize_viewport(
        f32::NAN,
        0.0,
        -1.0,
        0.0,
        true,
        Insets {
            top: -2.0,
            bottom: 48.0,
            left: 0.0,
            right: 0.0,
        },
        -10.0,
    );
    assert_eq!(vp.width, 412.0);
    assert_eq!(vp.height, 915.0);
    assert_eq!(vp.scale_factor, 2.625);
    assert_eq!(vp.font_scale, 1.0);
    assert!(vp.dark_mode);
    assert_eq!(vp.safe_insets.top, 0.0);
    assert_eq!(vp.safe_insets.bottom, 48.0);
    assert_eq!(vp.keyboard_height, 0.0);
}

/// Java turns dp into pixels as it applies a frame, so at a new density the same dp must cross again.
#[test]
fn a_new_density_sends_every_frame_again() {
    let mut rt = Runtime::new();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::default();
    let mut events = EventQueue::new();
    let mut packer = AndroidFramePacker::new();
    let mut ids = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            let mut inner = NodeId::default();
            let outer = cx
                .zstack(|cx| inner = cx.view(|_| {}).width(Dimension::Px(72.0)).height(Dimension::Px(72.0)).id())
                .width(Dimension::Px(72.0))
                .height(Dimension::Px(72.0))
                .id();
            ids = vec![outer, inner];
        });
    });
    let mut framed = |rt: &mut Runtime| {
        let batch = flush_frame_batch(rt, &mut layout, &mut measurer, &mut events, &mut packer);
        let ops = unpack_batch(&batch).expect("decodes");
        ids.iter().filter(|id| ops.iter().any(|op| matches!(op, MutationOp::SetFrame { id: framed, .. } if framed == *id))).count()
    };
    assert_eq!(framed(&mut rt), 2);
    assert_eq!(framed(&mut rt), 0);

    let viewport = rt.viewport();
    rt.set_viewport(Viewport { scale_factor: viewport.scale_factor + 1.0, ..viewport });
    assert_eq!(framed(&mut rt), 2);
    assert_eq!(framed(&mut rt), 0);
}

/// The gallery's root is a `ZStack`: Java shows a `Screen` by itself, and nothing else.
#[test]
fn a_root_that_is_not_a_screen_is_attached_to_the_activity() {
    let mut rt = Runtime::new();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::default();
    let mut events = EventQueue::new();
    let mut packer = AndroidFramePacker::new();
    rt.build(|cx| {
        cx.zstack(|cx| {
            cx.screen(|cx| {
                cx.text("Hello");
            });
        });
    });
    let root = rt.root().expect("a root");
    let attach = MutationOp::AttachChild { parent: NodeId::default(), child: root, index: 0 };

    let first = flush_frame_batch(&mut rt, &mut layout, &mut measurer, &mut events, &mut packer);
    assert!(unpack_batch(&first).expect("decodes").contains(&attach));
    let second = flush_frame_batch(&mut rt, &mut layout, &mut measurer, &mut events, &mut packer);
    assert!(!unpack_batch(&second).expect("decodes").contains(&attach), "only when it is new");
}

/// A view that is attached, moved and attached again is once among the children of its parent, whatever came before.
#[test]
fn a_child_is_once_among_the_children_of_its_parent() {
    let [one, two, child, other] = [1, 2, 3, 4].map(|index| node_id_from_u64(1 << 32 | index));
    let mut resolver = FrameResolver::new();
    let at = |x: f32| Frame { x, y: 0.0, width: 10.0, height: 10.0 };
    for view in [child, other] {
        resolver.set_abs_frame(view, at(5.0));
    }
    let moves = |resolver: &mut FrameResolver, parent| -> Vec<NodeId> {
        resolver.set_abs_frame(parent, at(1.0)).1.into_iter().map(|(view, _)| view).collect()
    };
    resolver.attach(one, child);
    resolver.attach(one, other);
    resolver.attach(one, child);
    assert_eq!(moves(&mut resolver, one), [other, child], "attached twice");
    resolver.attach(two, child);
    assert_eq!((moves(&mut resolver, one), moves(&mut resolver, two)), (vec![other], vec![child]), "moved");
    // The one it was in says late that it is gone.
    resolver.detach(one, child);
    resolver.attach(two, child);
    assert_eq!(moves(&mut resolver, two), [child]);
    // A parent goes, and its child is put elsewhere, and back into one of the same name.
    resolver.remove(two);
    resolver.attach(one, child);
    resolver.attach(two, child);
    assert_eq!((moves(&mut resolver, one), moves(&mut resolver, two)), (vec![other], vec![child]));
    resolver.remove(child);
    resolver.attach(two, child);
    resolver.set_abs_frame(child, at(5.0));
    assert_eq!(moves(&mut resolver, two), [child], "destroyed and made again");
}
