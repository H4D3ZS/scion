use scion_core::{
    A11yRole, ContentMode, EventKind, EventPayload, ImageSource, Insets, MutationOp, Runtime,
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
    ];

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
