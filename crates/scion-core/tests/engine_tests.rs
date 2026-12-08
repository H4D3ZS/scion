//! Tests for the v0.3.0 high-refresh engine + everyday primitives: the `DirtyKind::PaintOnly`
//! transform fast path, velocity-retaining springs, shared-element deltas, keyboard-docked and
//! pan-axis math, `Query<T>` caching, `on_appear`, progress serialization, and localization.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    DirtyKind, MutationOp, PanAxis, ProgressValue, Query, QueryState, Runtime, SpringSpec,
    Transform, WidgetKind, keyboard_avoidance_offset, keyboard_docked_offset, lock_pan_axis,
    register_translations, set_locale, shared_element_delta, tr_lookup,
};

#[test]
fn set_transform_is_paint_only_and_bypasses_layout() {
    let mut rt = Runtime::new();
    let card = {
        let mut id = scion_core::NodeId::default();
        rt.build(|cx| {
            cx.screen(|cx| {
                id = cx.view(|_| {}).id();
            });
        });
        id
    };
    let _ = rt.flush_mutations();

    let kind = rt.set_transform(
        card,
        Transform {
            translate_x: 10.0,
            translate_y: -4.0,
            scale_x: 1.1,
            scale_y: 1.1,
            rotation_rad: 0.2,
            opacity: 0.9,
        },
    );
    assert_eq!(kind, DirtyKind::PaintOnly, "transform is a paint-only change");

    let ops = rt.flush_mutations();
    // A SetTransform is emitted, and NO SetFrame (layout) op for this paint-only change.
    assert!(ops.iter().any(|op| matches!(
        op,
        MutationOp::SetTransform { id, translate_x, .. } if *id == card && (*translate_x - 10.0).abs() < f32::EPSILON
    )));
    assert!(
        !ops.iter().any(|op| matches!(op, MutationOp::SetFrame { id, .. } if *id == card)),
        "paint-only transform must not emit a layout SetFrame"
    );
}

#[test]
fn spring_retains_velocity_on_retarget() {
    let base = SpringSpec::snappy();
    assert_eq!(base.initial_velocity, 0.0);
    // A spring grabbed mid-flight carries its instantaneous velocity instead of resetting to 0.
    let grabbed = base.with_velocity(820.0);
    assert_eq!(grabbed.initial_velocity, 820.0);
    assert_eq!(grabbed.stiffness, base.stiffness);
    // Underdamped snappy default.
    assert!(base.damping_ratio() < 1.0);
    assert!(base.angular_frequency() > 0.0);
}

#[test]
fn shared_element_delta_computes_frame_and_radius_deltas() {
    use scion_core::Frame;
    let src = Frame {
        x: 20.0,
        y: 100.0,
        width: 100.0,
        height: 100.0,
    };
    let dst = Frame {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 300.0,
    };
    let delta = shared_element_delta(src, 8.0, dst, 0.0);
    assert_eq!(delta.translate_x, -20.0);
    assert_eq!(delta.translate_y, -100.0);
    assert!((delta.scale_x - 2.0).abs() < f32::EPSILON);
    assert!((delta.scale_y - 3.0).abs() < f32::EPSILON);
    assert_eq!(delta.corner_radius_delta, -8.0);
}

#[test]
fn keyboard_docked_and_pan_axis_math() {
    // Docked bar rises by (keyboard_height - safe_bottom); 0 when hidden.
    assert_eq!(keyboard_docked_offset(0.0, 34.0), 0.0);
    assert_eq!(keyboard_docked_offset(336.0, 34.0), 302.0);
    // Keyboard avoidance (from runtime-completeness) still available.
    assert_eq!(keyboard_avoidance_offset(100.0, 800.0, 0.0, 12.0), 0.0);

    // Pan axis locks only past slop, by dominant component.
    assert_eq!(lock_pan_axis(2.0, 1.0, 8.0), PanAxis::Undecided);
    assert_eq!(lock_pan_axis(20.0, 4.0, 8.0), PanAxis::Horizontal);
    assert_eq!(lock_pan_axis(3.0, 18.0, 8.0), PanAxis::Vertical);
}

#[test]
fn query_cache_stale_while_revalidate_and_invalidate() {
    let rt = Runtime::new();
    let q = Query::<String>::new(&rt);
    assert_eq!(q.state_untracked(), QueryState::Idle);

    q.begin_load();
    assert_eq!(q.state_untracked(), QueryState::Loading);
    assert!(q.state_untracked().is_fetching());

    q.resolve("v1".to_string());
    assert_eq!(q.state_untracked(), QueryState::Ready("v1".to_string()));

    // Revalidation keeps serving the cached value as Stale.
    q.invalidate();
    assert_eq!(q.state_untracked(), QueryState::Stale("v1".to_string()));
    assert_eq!(q.state_untracked().value().cloned(), Some("v1".to_string()));

    q.resolve("v2".to_string());
    assert_eq!(q.state_untracked(), QueryState::Ready("v2".to_string()));

    // A failure after data exists keeps the stale value rather than dropping to Error.
    q.invalidate();
    q.fail("network");
    assert_eq!(q.state_untracked(), QueryState::Stale("v2".to_string()));

    // A failure with no cached value surfaces the error.
    let fresh = Query::<String>::new(&rt);
    fresh.begin_load();
    fresh.fail("boom");
    assert_eq!(fresh.state_untracked(), QueryState::Error("boom".to_string()));
}

#[test]
fn on_appear_fires_once_on_first_mount() {
    let count = Rc::new(Cell::new(0));
    let mut rt = Runtime::new();
    {
        let c = Rc::clone(&count);
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("hello");
            })
            .on_appear(move || c.set(c.get() + 1));
        });
    }
    assert_eq!(count.get(), 0, "not fired before flush");
    let _ = rt.flush_mutations();
    assert_eq!(count.get(), 1, "fired once on first mount");
    let _ = rt.flush_mutations();
    assert_eq!(count.get(), 1, "does not re-fire on subsequent flushes");
}

#[test]
fn progress_bar_emits_set_progress() {
    let mut rt = Runtime::new();
    let bar = {
        let mut id = scion_core::NodeId::default();
        rt.build(|cx| {
            cx.screen(|cx| {
                id = cx.progress_bar(ProgressValue::Determinate(0.25)).id();
            });
        });
        id
    };
    let ops = rt.flush_mutations();
    assert!(ops.iter().any(|op| matches!(
        op,
        MutationOp::CreateView { id, kind: WidgetKind::ProgressBar } if *id == bar
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MutationOp::SetProgress { id, value: ProgressValue::Determinate(v) } if *id == bar && (*v - 0.25).abs() < f32::EPSILON
    )));

    rt.set_progress(bar, ProgressValue::Indeterminate);
    let ops = rt.flush_mutations();
    assert!(ops.iter().any(|op| matches!(
        op,
        MutationOp::SetProgress { id, value: ProgressValue::Indeterminate } if *id == bar
    )));
}

#[test]
fn locale_tr_switches_language() {
    register_translations(
        "en",
        [("greeting".to_string(), "Hello".to_string())],
    );
    register_translations(
        "fr",
        [("greeting".to_string(), "Bonjour".to_string())],
    );
    set_locale("en");
    assert_eq!(tr_lookup("greeting"), "Hello");
    set_locale("fr");
    assert_eq!(tr_lookup("greeting"), "Bonjour");
    // The `tr!` macro resolves against the active locale too.
    assert_eq!(scion_core::tr!("greeting"), "Bonjour");
    // Untranslated keys fall back to the key itself.
    assert_eq!(tr_lookup("missing.key"), "missing.key");
}
