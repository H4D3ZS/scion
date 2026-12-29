use scion_core::{
    A11yRole, A11yState, A11yTree, ContentMode, ControlStyle, EventKind, EventPayload, ImageSource, Insets, MutationOp, Runtime,
    TransitionSpec, Viewport, WidgetKind,
};
use scion_layout::MockTextMeasurer;
use scion_wasm_abi::{
    ABI_VERSION, AbiError, GuestEvent, GuestRuntime, HostEffectRequest, decode_event_payload,
    decode_guest_event, decode_host_effect, decode_mutation_ops, decode_viewport,
    encode_event_payload, encode_guest_event, encode_host_effect, encode_mutation_ops,
    encode_viewport, native_abi_fingerprint, pack_ptr_len, pack_size_f32, unpack_ptr_len,
    unpack_size_f32,
};

#[test]
fn roundtrip_viewport_and_packing_helpers() {
    let vp = Viewport {
        width: 393.0,
        height: 852.0,
        scale_factor: 3.0,
        font_scale: 1.5,
        dark_mode: true,
        safe_insets: Insets {
            top: 59.0,
            bottom: 34.0,
            left: 12.0,
            right: 12.0,
        },
        keyboard_height: 336.0,
        direction: scion_core::LayoutDirection::Rtl,
    };
    let encoded = encode_viewport(&vp);
    let decoded = decode_viewport(&encoded).expect("decode viewport");
    assert_eq!(decoded, vp);

    assert_eq!(unpack_ptr_len(pack_ptr_len(0x1234_5678, 99)), (0x1234_5678, 99));
    assert_eq!(unpack_size_f32(pack_size_f32(142.5, 48.25)), (142.5, 48.25));
    assert_eq!(ABI_VERSION, 2);

    // Deterministic 64-char SHA-256 fingerprint.
    let fp1 = native_abi_fingerprint();
    let fp2 = native_abi_fingerprint();
    assert_eq!(fp1.len(), 64);
    assert_eq!(fp1, fp2);
}

#[test]
fn roundtrip_event_payloads_guest_events_and_host_effects() {
    for payload in [
        EventPayload::Empty,
        EventPayload::Click,
        EventPayload::Text("hello scion 🌍".to_string()),
        EventPayload::Focus(true),
        EventPayload::Focus(false),
        EventPayload::Scroll { x: 12.5, y: 420.0 },
        EventPayload::Swipe(scion_core::SwipeDirection::Left),
        EventPayload::Swipe(scion_core::SwipeDirection::Right),
        EventPayload::Swipe(scion_core::SwipeDirection::Up),
        EventPayload::Swipe(scion_core::SwipeDirection::Down),
        EventPayload::Value(-12.5),
        EventPayload::Navigation(scion_core::NavigationEvent {
            phase: scion_core::NavigationPhase::Callback,
            url: "myapp://oauth?code=1".to_string(),
        }),
        EventPayload::Pan(scion_core::PanEvent::Began),
        EventPayload::Pan(scion_core::PanEvent::Changed {
            dx: 12.0,
            dy: -3.5,
            vx: 420.0,
            vy: -90.0,
        }),
        EventPayload::Pan(scion_core::PanEvent::Ended {
            vx: 1200.0,
            vy: 0.0,
        }),
    ] {
        let raw = encode_event_payload(&payload);
        assert_eq!(decode_event_payload(&raw).unwrap(), payload);

        let ev = GuestEvent {
            handler_id: 987_654_321,
            payload: payload.clone(),
        };
        let raw_ev = encode_guest_event(&ev);
        assert_eq!(decode_guest_event(&raw_ev).unwrap(), ev);
    }

    let effect = HostEffectRequest {
        channel: "haptics".to_string(),
        action: "impact".to_string(),
        payload: br#"{"style":"medium"}"#.to_vec(),
    };
    let raw_fx = encode_host_effect(&effect);
    assert_eq!(decode_host_effect(&raw_fx).unwrap(), effect);
}

#[test]
fn roundtrip_every_mutation_op_variant_losslessly() {
    let mut rt = Runtime::new();
    let mut screen_id = scion_core::NodeId::default();
    let mut btn_id = scion_core::NodeId::default();
    let mut img_id = scion_core::NodeId::default();
    rt.build(|cx| {
        screen_id = cx
            .screen(|cx| {
                btn_id = cx.button("Go").id();
                img_id = cx.image(ImageSource::Asset("logo.png".into())).id();
            })
            .id();
    });

    let spring = TransitionSpec::spring(300, 0.8, 0.35);
    let ease = TransitionSpec::ease(200);

    let ops = vec![
        MutationOp::CreateView {
            id: screen_id,
            kind: WidgetKind::Screen,
        },
        MutationOp::CreateView {
            id: btn_id,
            kind: WidgetKind::Button,
        },
        MutationOp::CreateView {
            id: img_id,
            kind: WidgetKind::Image,
        },
        MutationOp::AttachChild {
            parent: screen_id,
            child: btn_id,
            index: 0,
        },
        MutationOp::DetachChild {
            parent: screen_id,
            child: btn_id,
        },
        MutationOp::SetFrame {
            id: btn_id,
            x: 16.0,
            y: 64.5,
            width: 343.0,
            height: 48.0,
            transition: Some(spring),
        },
        MutationOp::SetContentSize {
            id: screen_id,
            width: 375.0,
            height: 1200.0,
        },
        MutationOp::SetText {
            id: btn_id,
            text: "Increment (+1)".to_string(),
        },
        MutationOp::SetTextStyle {
            id: btn_id,
            font_size: 17.5,
            weight: 600,
            color_rgba: 0xFFFF_FFFF,
            font_family: Some("Inter".to_string()),
        },
        MutationOp::SetTextStyle {
            id: btn_id,
            font_size: 14.0,
            weight: 400,
            color_rgba: 0x1111_11FF,
            font_family: None,
        },
        MutationOp::SetBackground {
            id: btn_id,
            color_rgba: 0x2563_EBFF,
            corner_radius: 12.0,
            border_width: 1.5,
            border_rgba: 0x1D4E_D8FF,
        },
        MutationOp::SetVisibility {
            id: btn_id,
            hidden: false,
            opacity: 0.9,
            transition: Some(ease),
        },
        MutationOp::BindEvent {
            id: btn_id,
            event: EventKind::Tap,
            handler_id: 42,
        },
        MutationOp::SetImage {
            id: img_id,
            source: ImageSource::Bytes(vec![0x89, 0x50, 0x4E, 0x47]),
            content_mode: ContentMode::Cover,
        },
        MutationOp::SetImage {
            id: img_id,
            source: ImageSource::Asset("hero.png".to_string()),
            content_mode: ContentMode::Contain,
        },
        MutationOp::SetImage {
            id: img_id,
            source: ImageSource::Url("https://cdn.scion.dev/hero.webp".to_string()),
            content_mode: ContentMode::Fill,
        },
        MutationOp::SetAccessibility {
            id: btn_id,
            label: Some("Increment counter".to_string()),
            role: A11yRole::Button,
            hint: Some("Adds one".to_string()),
            disabled: true,
            test_id: Some("checkout.pay".to_string()),
        },
        MutationOp::BindListTemplate {
            id: screen_id,
            template_id: 7,
            item_count: 500,
        },
        MutationOp::UpdateListItem {
            id: screen_id,
            template_id: 7,
            slot_index: 3,
            item_index: 120,
        },
        MutationOp::PushRoute {
            route_id: "settings".to_string(),
            title: Some("Settings".to_string()),
            animated: true,
        },
        MutationOp::PresentSheet {
            sheet_id: "filters".to_string(),
            detents: vec![0.5, 1.0],
            animated: true,
        },
        MutationOp::DismissSheet { animated: true },
        MutationOp::PopRoute { animated: true },
        MutationOp::RegisterFont {
            family: "Inter".to_string(),
            weight: scion_core::FontWeight::SemiBold,
            bytes: vec![0x00, 0x01, 0x00, 0x00, 0x4F, 0x54, 0x54, 0x4F],
        },
        MutationOp::SetImagePlaceholder {
            id: img_id,
            color_rgba: 0xE5E7_EBFF,
        },
        MutationOp::SetFocus { id: Some(btn_id) },
        MutationOp::SetFocus { id: None },
        MutationOp::SetReturnKeyType {
            id: btn_id,
            kind: scion_core::ReturnKeyType::Search,
        },
        MutationOp::SetRefreshing {
            id: screen_id,
            refreshing: true,
        },
        MutationOp::PresentOverlay {
            id: screen_id,
            dismiss_on_backdrop: true,
        },
        MutationOp::BindEvent {
            id: btn_id,
            event: EventKind::LongPress,
            handler_id: 7,
        },
        MutationOp::BindEvent {
            id: btn_id,
            event: EventKind::Swipe,
            handler_id: 8,
        },
        MutationOp::BindEvent {
            id: screen_id,
            event: EventKind::Refresh,
            handler_id: 9,
        },
        MutationOp::DismissOverlay { id: screen_id },
        MutationOp::SetTransform {
            id: btn_id,
            translate_x: 12.0,
            translate_y: -8.5,
            scale_x: 1.25,
            scale_y: 0.75,
            rotation_rad: 0.33,
            opacity: 0.6,
        },
        MutationOp::SetProgress {
            id: img_id,
            value: scion_core::ProgressValue::Determinate(0.42),
        },
        MutationOp::SetProgress {
            id: img_id,
            value: scion_core::ProgressValue::Indeterminate,
        },
        MutationOp::SetScrollAxis {
            id: img_id,
            axis: scion_core::ScrollAxis::Horizontal,
        },
        MutationOp::LoadWebView {
            id: img_id,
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
            id: img_id,
            slot: "map".into(),
            params: r#"{"lat":48.85}"#.to_string(),
            gestures: scion_core::GestureOwnership::HostFirst,
        },
        MutationOp::UpdatePlatformView {
            id: img_id,
            params: r#"{"lat":51.5}"#.to_string(),
        },
        MutationOp::CreateView {
            id: img_id,
            kind: WidgetKind::WebView,
        },
        MutationOp::CreateView {
            id: img_id,
            kind: WidgetKind::RichTextInput,
        },
        MutationOp::CreateView {
            id: img_id,
            kind: WidgetKind::PlatformView,
        },
        MutationOp::BindEvent {
            id: img_id,
            event: EventKind::Navigation,
            handler_id: 77,
        },
        MutationOp::PerformHaptic {
            style: scion_core::HapticStyle::Success,
        },
        MutationOp::CreateView {
            id: img_id,
            kind: WidgetKind::ProgressBar,
        },
        MutationOp::CreateView {
            id: img_id,
            kind: WidgetKind::Shimmer,
        },
        MutationOp::BindEvent {
            id: btn_id,
            event: EventKind::Pan,
            handler_id: 11,
        },
        MutationOp::DestroyView { id: img_id },
        MutationOp::RetainGhost { id: btn_id, ghost: scion_core::node_id_from_u64((1 << 32) | 0x8000_0000) },
        MutationOp::SetPlaceholder { id: btn_id, text: "Your name".to_string() },
        MutationOp::SetTextInsets { id: btn_id, insets: scion_core::Insets { top: 1.0, bottom: 2.5, left: 3.0, right: 4.5 } },
        MutationOp::SetSurface {
            id: btn_id,
            surface: Box::new(scion_core::SurfaceStyle {
                shadow: Some(scion_core::Shadow { x: 1.5, ..scion_core::Shadow::new(0x0000_0040, 8.0, 24.0).spread(-2.0) }),
                corners: scion_core::Corners::TOP,
                gradient: Some(scion_core::Gradient::linear(45.0, [0xFF00_00FF, 0x00FF_0080, 0x0000_FFFF])),
            }),
        },
        MutationOp::SetSurface {
            id: btn_id,
            surface: Box::new(scion_core::SurfaceStyle {
                gradient: Some(scion_core::Gradient::radial(0.25, 0.75, 1.5, [0xFFFF_FFFF, 0x0000_00FF])),
                ..Default::default()
            }),
        },
        MutationOp::SetSurface { id: btn_id, surface: Box::default() },
        MutationOp::CreateView { id: img_id, kind: WidgetKind::Slider },
        MutationOp::CreateView { id: img_id, kind: WidgetKind::Switch },
        MutationOp::CreateView { id: img_id, kind: WidgetKind::Spinner },
        MutationOp::BindEvent { id: img_id, event: EventKind::ValueChanged, handler_id: 12 },
        MutationOp::SetControl {
            id: img_id,
            control: ControlStyle {
                value: 30.0,
                step: 5.0,
                enabled: false,
                active_rgba: 0x0A84_FFFF,
                track_rgba: 0xE5E5_EAFF,
                thumb_rgba: 0xFFFF_FFFF,
                ..ControlStyle::slider(-20.0..=80.0)
            },
        },
        MutationOp::SetA11yState {
            id: btn_id,
            state: A11yState { value: Some("3 of 5".to_string()), ..A11yState::selected(true) },
        },
        MutationOp::SetA11yState { id: btn_id, state: A11yState::expanded(false) },
        MutationOp::SetA11yTree { id: btn_id, tree: A11yTree::Group },
        MutationOp::SetA11yTree { id: btn_id, tree: A11yTree::Modal },
        MutationOp::SetA11yTree { id: btn_id, tree: A11yTree::Hidden },
    ]
    .into_iter()
    .chain([
        A11yRole::Switch,
        A11yRole::Checkbox,
        A11yRole::Radio,
        A11yRole::Slider,
    ].map(|role| MutationOp::SetAccessibility {
        id: btn_id,
        label: None,
        role,
        hint: None,
        disabled: false,
        test_id: None,
    }))
    .collect::<Vec<_>>();

    let encoded = encode_mutation_ops(&ops);
    let decoded = decode_mutation_ops(&encoded).expect("decode all mutation ops");
    assert_eq!(decoded, ops);

    // Reject corrupted magic and truncated payloads.
    assert_eq!(decode_mutation_ops(b"BAD!"), Err(AbiError::InvalidMagic));
    assert_eq!(
        decode_mutation_ops(&encoded[..encoded.len() - 2]),
        Err(AbiError::UnexpectedEof)
    );
}

#[test]
fn guest_runtime_drives_full_frame_event_and_clock_cycle() {
    let vp = Viewport::default();
    let vp_bytes = encode_viewport(&vp);
    let mut measurer = MockTextMeasurer::new();

    let (mut guest, init_bytes) = GuestRuntime::init(
        &vp_bytes,
        |rt| {
            let count = rt.create_signal(0i32);
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.reactive_text(move || format!("Taps: {}", count.get()));
                    cx.button("Tap").on_tap(move || count.update(|n| *n += 1));
                });
            });
        },
        &mut measurer,
    )
    .expect("guest init");

    let init_ops = decode_mutation_ops(&init_bytes).expect("decode init ops");
    let tap_handler = init_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                event: EventKind::Tap,
                handler_id,
                ..
            } => Some(*handler_id),
            _ => None,
        })
        .expect("tap handler bound");

    let tap_bytes = encode_guest_event(&GuestEvent {
        handler_id: tap_handler,
        payload: EventPayload::Click,
    });
    let diff_bytes = guest
        .dispatch_event(&tap_bytes, &mut measurer)
        .expect("dispatch tap");
    let diff_ops = decode_mutation_ops(&diff_bytes).expect("decode tap diff");
    assert!(diff_ops.iter().any(|op| matches!(
        op,
        MutationOp::SetText { text, .. } if text == "Taps: 1"
    )));
}

#[test]
fn roundtrip_ai_host_effects() {
    use scion_wasm_abi::{HostEffectKind, HostEffectRequest, decode_host_effect, encode_host_effect};
    for kind in [HostEffectKind::AiChatStream, HostEffectKind::AiEmbed] {
        let payload = br#"{"messages":[{"role":"user","content":"hi"}],"thinking_budget":4096}"#.to_vec();
        let req = HostEffectRequest::ai(kind, payload.clone());
        assert_eq!(req.channel, "ai");
        let decoded = decode_host_effect(&encode_host_effect(&req)).expect("decode ai effect");
        assert_eq!(decoded, req);
        assert_eq!(HostEffectKind::from_request(&decoded), Some(kind));
        assert_eq!(decoded.payload, payload);
    }
    // A non-AI effect is not an AI kind.
    let other = HostEffectRequest { channel: "haptics".into(), action: "impact".into(), payload: vec![] };
    assert_eq!(HostEffectKind::from_request(&other), None);
}

#[test]
fn guests_cannot_load_what_the_host_would_refuse() {
    let load = |url: &str| {
        let config = scion_core::WebViewConfig::new(
            "https://ok.example.com/",
            scion_core::WebViewPolicy::new(["ok.example.com"]).unwrap(),
        )
        .unwrap();
        let bytes = encode_mutation_ops(&[MutationOp::LoadWebView {
            id: scion_core::NodeId::default(),
            config,
        }]);
        // Forge the URL in place, keeping its length.
        let at = bytes
            .windows(23)
            .position(|w| w == b"https://ok.example.com/")
            .unwrap();
        let mut forged = bytes;
        forged[at..at + 23].copy_from_slice(url.as_bytes());
        decode_mutation_ops(&forged)
    };
    assert!(load("https://ok.example.com/").is_ok());
    for url in ["http:///ok.example.com/", "https://no.example.com/", "javascript:alert(1)////"] {
        assert_eq!(load(url), Err(AbiError::InvalidWebView), "{url}");
    }
}

thread_local! {
    static ROWS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn rows(rt: &mut Runtime) {
    rt.build(|cx| {
        cx.screen(|cx| {
            for name in ROWS.with_borrow(Clone::clone) {
                let node = cx.text(name).tag(name).id();
                scion_core::request_motion(scion_core::MotionRequest::Exit {
                    node,
                    preset: scion_core::motion::Preset::FadeOut,
                });
            }
        });
    });
}

/// The whole path an app takes: change what the builder reads, ask for a rebuild, watch it leave.
#[test]
fn a_requested_rebuild_keeps_the_departed_view_until_its_exit_ends() {
    let mut measurer = MockTextMeasurer::new();
    ROWS.set(vec!["a", "b"]);
    let (mut guest, _) =
        GuestRuntime::init(&encode_viewport(&Viewport::default()), rows, &mut measurer).expect("guest init");
    guest.set_rebuild_builder(rows);
    // A browser asks for frames from the start; that is what tells the guest exits can end.
    guest.step_motion(0.0);

    ROWS.set(vec!["b"]);
    scion_layout::lifecycle::request_rebuild();
    let ops = decode_mutation_ops(&guest.advance_clock(0, &mut measurer)).expect("decode rebuild");
    let ghost = ops
        .iter()
        .find_map(|op| match op {
            MutationOp::RetainGhost { ghost, .. } => Some(*ghost),
            _ => None,
        })
        .expect("the departed row is kept");
    assert!(guest.runtime().get_node(ghost).is_none(), "its id belongs to no live node");
    assert!(matches!(ops.last(), Some(MutationOp::SetFrame { id, .. }) if *id == ghost));

    let mut freed = Vec::new();
    for frame in 1..=120 {
        let bytes = guest.step_motion(f64::from(frame) / 60.0);
        if let Ok(motion) = scion_core::motion_wire::decode_motion(bytes) {
            freed.extend(motion.completed_ghosts);
        }
    }
    assert_eq!(freed, [scion_core::GhostId(ghost)], "freed once, when the exit ended");
    assert!(guest.motion_is_idle());
}

#[test]
fn a_guests_reversed_slider_range_reaches_the_host_as_one_it_can_clamp_to() {
    let mut rt = Runtime::new();
    let id = rt.build(|cx| cx.spinner().id());
    let backwards = ControlStyle { value: 9.0, min: 5.0, max: -5.0, step: -1.0, ..ControlStyle::default() };
    let bytes = encode_mutation_ops(&[MutationOp::SetControl { id, control: backwards }]);
    let decoded = decode_mutation_ops(&bytes).unwrap();
    let [MutationOp::SetControl { control, .. }] = decoded[..] else { panic!("{decoded:?}") };
    assert!(control.min < control.max && control.step >= 0.0, "{control:?}");
    assert_eq!(control.snap(f32::MAX), control.max);

    let endless = ControlStyle { max: f32::INFINITY, ..ControlStyle::default() };
    let bytes = encode_mutation_ops(&[MutationOp::SetControl { id, control: endless }]);
    assert_eq!(decode_mutation_ops(&bytes), Err(AbiError::NonFinite));
}

thread_local! {
    static DRAFT: std::cell::Cell<Option<scion_core::Signal<String>>> = const { std::cell::Cell::new(None) };
}

/// An app as they are written: it takes its colors once, while it is built.
fn themed(rt: &mut Runtime) {
    rt.build(|cx| {
        let ink = if cx.viewport().dark_mode { 0xFFFF_FFFF } else { 0x0000_00FF };
        let draft = cx.use_state(String::new());
        DRAFT.set(Some(draft));
        cx.screen(|cx| {
            cx.text_input(draft);
            cx.text("Title").text_color(ink);
        });
    });
}

/// The browser's theme toggle, and `prefers-color-scheme` while the page is open.
#[test]
fn a_page_turns_dark_when_the_browser_does_and_keeps_what_was_typed() {
    let mut measurer = MockTextMeasurer::new();
    let light = Viewport { dark_mode: false, ..Viewport::default() };
    let (mut guest, _) = GuestRuntime::init(&encode_viewport(&light), themed, &mut measurer).expect("guest init");
    guest.set_rebuild_builder(themed);
    let draft = DRAFT.get().unwrap();
    draft.set("half a sentence".into());
    guest.flush(&mut measurer);

    for (dark_mode, ink) in [(true, 0xFFFF_FFFF), (false, 0x0000_00FF)] {
        let bytes = guest.on_viewport(&encode_viewport(&Viewport { dark_mode, ..light }), &mut measurer).expect("viewport");
        let ops = decode_mutation_ops(&bytes).expect("ops");
        assert!(
            ops.iter().any(|op| matches!(op, MutationOp::SetTextStyle { color_rgba, .. } if *color_rgba == ink)),
            "nothing was painted in {ink:08X}: {ops:?}"
        );
        assert!(!ops.iter().any(|op| matches!(op, MutationOp::CreateView { .. })), "the views that are there change");
        assert_eq!(draft.get_untracked(), "half a sentence");
    }

    // A viewport that is not an appearance builds nothing again.
    DRAFT.set(None);
    guest.on_viewport(&encode_viewport(&Viewport { keyboard_height: 300.0, ..light }), &mut measurer).expect("viewport");
    assert!(DRAFT.get().is_none());
}
