//! `PlatformView`: typed slot + parameters, gesture ownership, parameter updates and lifecycle.

use scion_core::{GestureOwnership, MutationOp, NodeId, Runtime, WidgetKind};

#[test]
fn bind_carries_params_and_gesture_ownership_and_updates_do_not_recreate() {
    let mut rt = Runtime::new();
    let region = rt.create_signal(String::from(r#"{"lat":48.85,"lng":2.35}"#));
    let mut map = NodeId::default();
    let mut ad = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            map = cx
                .platform_view_with("map", region.get_untracked())
                .gesture_ownership(GestureOwnership::HostFirst)
                .height(240.0)
                .reactive(move |patch| patch.set_platform_params(region.get()))
                .id();
            ad = cx.platform_view("ad").height(100.0).id();
        });
    });
    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::CreateView { id: map, kind: WidgetKind::PlatformView }));
    assert!(ops.contains(&MutationOp::BindPlatformView {
        id: map,
        slot: "map".into(),
        params: r#"{"lat":48.85,"lng":2.35}"#.to_string(),
        gestures: GestureOwnership::HostFirst,
    }));
    // The default: Scion's scroll containers win, no parameters.
    assert!(ops.contains(&MutationOp::BindPlatformView {
        id: ad,
        slot: "ad".into(),
        params: String::new(),
        gestures: GestureOwnership::ScionFirst,
    }));
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::UpdatePlatformView { .. })), "nothing to update at mount");

    // New parameters reach the host as an update, without a new view.
    region.set(r#"{"lat":51.5,"lng":-0.12}"#.to_string());
    let ops = rt.flush_mutations();
    assert_eq!(
        ops.iter().filter(|op| matches!(op, MutationOp::UpdatePlatformView { id, params } if *id == map && params.contains("51.5"))).count(),
        1
    );
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::BindPlatformView { .. } | MutationOp::CreateView { .. })));

    // Writing the same parameters again is not an update.
    region.set(r#"{"lat":51.5,"lng":-0.12}"#.to_string());
    assert!(rt.flush_mutations().iter().all(|op| !matches!(op, MutationOp::UpdatePlatformView { .. })));

    // Removing the node destroys the container; hosts run their unmount handler there.
    rt.remove_node(map);
    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::DestroyView { id: map }));
    assert_eq!(rt.platform_view_state(map), None);
}

#[test]
fn gesture_ownership_wire_codes_roundtrip() {
    for ownership in [GestureOwnership::ScionFirst, GestureOwnership::HostFirst] {
        assert_eq!(GestureOwnership::from_code(ownership.code()), ownership);
    }
    assert_eq!(GestureOwnership::from_code(7), GestureOwnership::ScionFirst, "unknown codes are the safe default");
    assert_eq!(GestureOwnership::default(), GestureOwnership::ScionFirst);
}
