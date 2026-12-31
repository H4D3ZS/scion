//! What a browser does with the commands of `scion_layout::motion`: presses, pops, charts, anchored
//! surfaces and scrolling. The phones' mounters play them; a guest translates them here.

use std::rc::Rc;

use scion_core::motion_wire::{WireMotionFrame as Shown, decode_motion};
use scion_core::{
    Dimension, EventKind, EventPayload, Frame, Insets, MutationOp, NodeId, PanEvent, PanPhase, PanSample, Runtime, ScrollAxis,
    Viewport,
};
use scion_layout::MockTextMeasurer;
use scion_layout::motion::{self, FeedbackStyle, MotionCommand, MotionKind, MotionTransform, PRESS_SCALE, ShaderPreset, Spring};
use scion_wasm_abi::{
    GuestEvent, GuestRuntime, HostAction, decode_mutation_ops, encode_guest_event, encode_host_actions, encode_viewport,
};

fn play(node: NodeId, kind: MotionKind) {
    motion::enqueue(MotionCommand { node, kind, haptic: None });
}

fn guest(build: impl FnOnce(&mut Runtime)) -> GuestRuntime {
    let viewport = encode_viewport(&Viewport { width: 390.0, height: 800.0, safe_insets: Insets::ZERO, ..Viewport::default() });
    GuestRuntime::init(&viewport, build, &mut MockTextMeasurer::new()).unwrap().0
}

fn tagged(guest: &GuestRuntime, tag: &str) -> NodeId {
    guest.runtime().nodes().find(|(_, n)| n.tag.as_deref() == Some(tag)).unwrap_or_else(|| panic!("no {tag}")).0
}

fn tap(guest: &mut GuestRuntime, tag: &str) {
    let handler_id = guest.runtime().get_node(tagged(guest, tag)).unwrap().event_handlers[&EventKind::Tap];
    let event = encode_guest_event(&GuestEvent { handler_id, payload: EventPayload::Click });
    guest.dispatch_event(&event, &mut MockTextMeasurer::new()).unwrap();
}

/// A session is as long as the tab is open, and most of what an app plays, it plays again and again.
#[test]
fn a_command_does_not_outlive_the_flush_after_it_on_any_host() {
    let mut guest = guest(|rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                let heart = cx.button("Like").tag("heart");
                let id = heart.id();
                heart.on_tap(move || play(id, MotionKind::Pop { peak: 1.3 }));
            });
        });
    });
    for _ in 0..50 {
        tap(&mut guest, "heart");
        assert_eq!(motion::pending(), 0, "the queue grows for as long as the page is open");
    }
}

/// A screen with a `stage` of 100 by 50 points at the top, an `other` view under it, and a button
/// `go` that plays `kind` on the stage. `kind` is given the ids of the two.
fn stage(kind: impl Fn(NodeId) -> MotionKind + 'static) -> GuestRuntime {
    let kind = Rc::new(kind);
    let mut guest = guest(move |rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                let stage = cx.view(|_| {}).width(Dimension::Px(100.0)).height(50.0).tag("stage").id();
                let other = cx.view(|_| {}).width(Dimension::Px(40.0)).height(20.0).tag("other").id();
                cx.button("Go").tag("go").on_tap(move || play(stage, kind(other)));
            });
        });
    });
    assert_eq!(guest.take_host_actions(), []);
    guest
}

/// What the page shows of `node` in each frame until nothing moves, or for two seconds.
fn frames(guest: &mut GuestRuntime, node: NodeId, start_secs: f64) -> Vec<Shown> {
    let mut shown = Vec::new();
    for i in 0..120 {
        let bytes = guest.step_motion(start_secs + f64::from(i) / 60.0);
        if bytes.is_empty() {
            break;
        }
        shown.extend(decode_motion(bytes).unwrap().frames.into_iter().filter(|f| f.node == node));
    }
    shown
}

/// Plays `kind` on the stage and returns the host's part and the frames.
fn show(kind: MotionKind) -> (Vec<HostAction>, Vec<Shown>) {
    let mut guest = stage(move |_| kind.clone());
    tap(&mut guest, "go");
    let actions = guest.take_host_actions();
    let node = tagged(&guest, "stage");
    (actions, frames(&mut guest, node, 0.0))
}

fn range(frames: &[Shown], of: impl Fn(&Shown) -> f32) -> (f32, f32) {
    frames.iter().map(of).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

#[test]
fn a_host_that_never_asks_gets_no_backlog() {
    let mut guest = stage(|_| MotionKind::ScrollTo { y: 10.0, animated: false });
    for _ in 0..50 {
        tap(&mut guest, "go");
    }
    assert_eq!(guest.take_host_actions().len(), 1, "only what the last flush queued");
}

#[test]
fn a_pop_and_a_shake_move_the_view_and_leave_it_where_it_was() {
    let (_, pop) = show(MotionKind::Pop { peak: 1.32 });
    let (low, high) = range(&pop, |f| f.scale_x);
    assert!(high > 1.25 && low < 0.98, "popped between {low} and {high}");
    assert!((pop.last().unwrap().scale_y - 1.0).abs() < 1e-3);

    let (_, shake) = show(MotionKind::Shake);
    let (left, right) = range(&shake, |f| f.translate_x);
    assert!(left < -7.0 && right > 6.0, "shook between {left} and {right}");
    assert!(shake.last().unwrap().translate_x.abs() < 1e-3);
}

#[test]
fn a_transform_is_put_in_place_at_once_or_sprung_to() {
    let to = MotionTransform { translate_x: 40.0, scale: 0.5, opacity: 0.25, ..MotionTransform::IDENTITY };
    let (_, instant) = show(MotionKind::Animate { to, spring: Spring::INSTANT });
    let first = instant.first().expect("it is shown");
    assert_eq!((first.translate_x, first.scale_x, first.opacity), (40.0, 0.5, 0.25));

    let (_, sprung) = show(MotionKind::Animate { to, spring: Spring::brisk() });
    assert!(sprung[1].translate_x < 20.0, "it travels");
    let last = sprung.last().unwrap();
    assert!((last.translate_x - 40.0).abs() < 0.2 && (last.opacity - 0.25).abs() < 0.01);
}

#[test]
fn a_pulse_goes_on_until_it_is_stopped() {
    let pulse = MotionKind::Pulse { period_ms: 400, delay_ms: 0, min_opacity: 0.3 };
    let kinds = std::cell::Cell::new(false);
    let mut guest = stage(move |_| if kinds.replace(true) { MotionKind::StopPulse } else { pulse.clone() });
    let node = tagged(&guest, "stage");
    tap(&mut guest, "go");
    let _ = guest.take_host_actions();
    let shown = frames(&mut guest, node, 0.0);
    assert_eq!(shown.len(), 120, "it never settles");
    let (low, high) = range(&shown[60..], |f| f.opacity);
    assert!(low < 0.35 && high > 0.95, "between {low} and {high}");

    tap(&mut guest, "go");
    let _ = guest.take_host_actions();
    let stopped = frames(&mut guest, node, 2.0);
    assert!(stopped.len() < 30, "and then it rests");
    assert!((stopped.last().unwrap().opacity - 1.0).abs() < 1e-3);
}

#[test]
fn a_press_compresses_only_what_asked_for_it_and_always_lets_go() {
    let mut guest = stage(|_| MotionKind::TouchFeedback { style: FeedbackStyle::Compress, color: 0 });
    let node = tagged(&guest, "stage");
    guest.press(node, true);
    assert!(frames(&mut guest, node, 0.0).is_empty(), "nobody asked for feedback yet");

    tap(&mut guest, "go");
    assert_eq!(guest.take_host_actions(), [HostAction::WatchPress { node }]);
    tap(&mut guest, "go");
    assert_eq!(guest.take_host_actions(), [], "it is watched already");

    guest.press(node, true);
    let down = frames(&mut guest, node, 0.0).last().unwrap().scale_x;
    assert!((down - PRESS_SCALE).abs() < 2e-3, "held at {down}");
    guest.press(node, false);
    let up = frames(&mut guest, node, 3.0).last().unwrap().scale_x;
    assert!((up - 1.0).abs() < 2e-3, "back at {up}");
}

#[test]
fn a_view_out_of_use_does_not_answer_a_press() {
    let mut guest = guest(|rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.vstack(|cx| {
                    let id = cx.view(|_| {}).tag("stage").id();
                    play(id, MotionKind::TouchFeedback { style: FeedbackStyle::Compress, color: 0 });
                })
                .inert(true);
            });
        });
    });
    let node = tagged(&guest, "stage");
    let _ = guest.take_host_actions();
    guest.press(node, true);
    assert!(frames(&mut guest, node, 0.0).is_empty());
}

#[test]
fn a_hero_flies_in_from_where_the_page_says_its_source_is() {
    let mut guest = stage(|other| MotionKind::Hero { from: other, spring: Spring::brisk() });
    let (node, of) = (tagged(&guest, "stage"), tagged(&guest, "other"));
    tap(&mut guest, "go");
    assert_eq!(guest.take_host_actions(), [HostAction::Measure { node, of }]);
    // Scrolled 200 points further down than layout has it.
    guest.measured(node, Frame { x: 0.0, y: 250.0, width: 40.0, height: 20.0 });
    let shown = frames(&mut guest, node, 0.0);
    let first = shown.first().expect("it flies");
    // The stage is 100 by 50 at the origin: a view 40 wide whose centre is at (20, 260).
    assert!((first.scale_x - 0.4).abs() < 0.02, "{}", first.scale_x);
    assert!((first.translate_x + 30.0).abs() < 1.0 && (first.translate_y - 235.0).abs() < 5.0, "{first:?}");
    let last = shown.last().unwrap();
    assert!((last.scale_x - 1.0).abs() < 0.01 && last.translate_y.abs() < 0.2);
}

#[test]
fn an_anchored_surface_hangs_from_its_anchor_and_is_placed_again_after_every_layout() {
    let mut guest = stage(|other| MotionKind::Anchor { anchor: other, gap: 4.0 });
    let (node, of) = (tagged(&guest, "stage"), tagged(&guest, "other"));
    tap(&mut guest, "go");
    assert_eq!(guest.take_host_actions(), [HostAction::Measure { node, of }]);
    let place = |guest: &mut GuestRuntime, y| guest.measured(node, Frame { x: 60.0, y, width: 40.0, height: 20.0 });
    let at = |value: &str| Some(HostAction::Style { node, property: "translate", value: value.to_owned() });
    assert_eq!(place(&mut guest, 300.0), at("60px 324px"), "under the anchor, with the gap");
    assert_eq!(place(&mut guest, 770.0), at("60px 716px"), "above it where there is no room below");
    assert_eq!(guest.take_host_actions(), [], "nothing moved");
    let _ = guest.flush(&mut MockTextMeasurer::new());
    assert_eq!(guest.take_host_actions(), [HostAction::Measure { node, of }]);
}

#[test]
fn charts_are_drawn_as_pictures_behind_their_view() {
    let line = MotionKind::VectorPath { points: vec![(0.0, 1.0), (1.0, 0.0)], stroke: 0xff00_00ff, width: 2.0, fill: Some(0x00ff_0080) };
    let ring = MotionKind::Arc { progress: 0.25, track: 0x1111_11ff, color: 0x2222_22ff, width: 6.0 };
    for (kind, parts) in [
        (line, &["0 0 100 50", "M2 48C50 48 50 2 98 2", "stroke=%22%23ff0000ff%22", "fill=%22%2300ff0080%22"][..]),
        (ring, &["r=%2222%22", "stroke-dasharray=%220.25 1%22", "%23222222ff"][..]),
    ] {
        let (actions, _) = show(kind);
        let Some(HostAction::Style { property: "backgroundImage", value, .. }) = actions.first() else {
            panic!("no picture in {actions:?}");
        };
        assert!(value.starts_with("url('data:image/svg+xml,"), "{value}");
        for part in parts {
            assert!(value.contains(part), "{part} is not in {value}");
        }
        assert!(!value.contains('"') && !value.contains('\\'), "it goes into JSON as it is");
    }
}

#[test]
fn a_gradient_and_a_shader_arrive_as_part_of_the_views_surface() {
    let shader = MotionKind::Shader { preset: ShaderPreset::AuroraMesh, colors: [1, 2, 3], speed: 1.0, intensity: 1.0 };
    for (kind, angle) in [(MotionKind::GradientFill { start: 1, end: 2, angle_deg: 90.0 }, 90.0), (shader, 35.0)] {
        let mut guest = stage(move |_| kind.clone());
        let handler_id = guest.runtime().get_node(tagged(&guest, "go")).unwrap().event_handlers[&EventKind::Tap];
        let event = encode_guest_event(&GuestEvent { handler_id, payload: EventPayload::Click });
        let ops = decode_mutation_ops(&guest.dispatch_event(&event, &mut MockTextMeasurer::new()).unwrap()).unwrap();
        let gradient = ops.iter().find_map(|op| if let MutationOp::SetSurface { surface, .. } = op { surface.gradient.clone() } else { None });
        assert_eq!(gradient, Some(scion_core::Gradient::linear(angle, [1, 2])));
    }
}

#[test]
fn a_container_is_scrolled_by_the_browser() {
    let (actions, _) = show(MotionKind::ScrollTo { y: 120.0, animated: true });
    assert!(matches!(actions[..], [HostAction::Scroll { x: None, y: Some(120.0), animated: true, .. }]));
    let (actions, _) = show(MotionKind::ScrollToX { x: 30.0, animated: false });
    assert!(matches!(actions[..], [HostAction::Scroll { x: Some(30.0), y: None, animated: false, .. }]));
}

fn drag(guest: &mut GuestRuntime, node: NodeId, tx: f32, ty: f32) -> Shown {
    for (phase, tx, ty) in [(PanPhase::Began, 0.0, 0.0), (PanPhase::Changed, tx, ty)] {
        guest.push_pan_sample(PanSample { node, phase, tx, ty, vx: 0.0, vy: 0.0 });
    }
    *frames(guest, node, 0.0).first().expect("it follows the finger")
}

#[test]
fn a_swipe_row_and_a_rubber_band_follow_the_finger() {
    let mut row = stage(|other| MotionKind::AttachSwipeRow { content: other, actions_width: 80.0 });
    let content = tagged(&row, "other");
    tap(&mut row, "go");
    let _ = row.take_host_actions();
    assert_eq!(row.take_motion_binds(), [scion_core::GestureBind::Pan(content)]);
    assert!((drag(&mut row, content, -60.0, 0.0).translate_x + 60.0).abs() < 1.0);

    let mut band = stage(|_| MotionKind::RubberBand { horizontal: false, limit: 20.0, spring: Spring::brisk() });
    let node = tagged(&band, "stage");
    tap(&mut band, "go");
    let _ = band.take_host_actions();
    assert_eq!(band.take_motion_binds(), [scion_core::GestureBind::Pan(node)]);
    let pulled = drag(&mut band, node, 0.0, 60.0).translate_y;
    assert!(pulled > 20.0 && pulled < 60.0, "it resists: {pulled}");
}

/// A `scroller` whose `header` of 200 points lags behind while its `title` bar, which starts at no
/// opacity at all, fades in. `also` is what the app itself binds to the scroller.
fn parallax(also: impl Fn(NodeId, NodeId) + 'static) -> GuestRuntime {
    guest(move |rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                let header = cx.view(|_| {}).tag("header").id();
                let title = cx.text("Title").opacity(0.0).tag("title").id();
                let badge = cx.view(|_| {}).tag("badge").id();
                let node = cx.scroll_view(ScrollAxis::Vertical, |_| {}).tag("scroller").id();
                also(node, badge);
                play(node, MotionKind::AttachParallax { header, title: Some(title), header_height: 200.0 });
            });
        });
    })
}

/// Scrolls to `offset` and returns what the page shows of `tag` then.
fn scrolled(guest: &mut GuestRuntime, tag: &str, offset: f32) -> Option<Shown> {
    guest.push_scroll_offset(tagged(guest, "scroller"), 0.0, offset);
    let node = tagged(guest, tag);
    frames(guest, node, 0.0).first().copied()
}

#[test]
fn a_parallax_header_lags_stretches_and_fades_its_title_bar_in() {
    let mut guest = parallax(|_, _| {});
    let _ = guest.take_host_actions();
    let scroller = tagged(&guest, "scroller");
    assert_eq!(guest.take_motion_binds(), [scion_core::GestureBind::Scroll(scroller)]);
    assert!((scrolled(&mut guest, "title", 180.0).unwrap().opacity - 1.0).abs() < 1e-3);
    let header = scrolled(&mut guest, "header", 100.0).unwrap();
    assert!((header.translate_y - 45.0).abs() < 0.01 && header.scale_y == 1.0, "{header:?}");
    // Pulled down by 50 it covers 250 points from the edge of the screen down: half of the stretch
    // is above its middle, and the page has moved it by the other 50.
    let header = scrolled(&mut guest, "header", -50.0).unwrap();
    assert!((header.scale_y - 1.25).abs() < 1e-3 && (header.translate_y + 25.0).abs() < 0.01, "{header:?}");
}

/// A container used to keep one binding, so the header took the place of whatever the app bound.
#[test]
fn a_parallax_header_leaves_the_apps_own_scroll_motion_alone() {
    use scion_core::motion::{Channel, MotionRequest, ScrollMotionBinding, ScrollStop, request};
    let mut guest = parallax(|node, badge| {
        let turns = ScrollStop::new(Channel::RotateDeg, vec![0.0, 100.0], vec![0.0, 90.0]);
        request(MotionRequest::ScrollMotion { node, binding: ScrollMotionBinding::new(badge, ScrollAxis::Vertical, vec![turns]) });
    });
    let _ = guest.take_host_actions();
    assert!((scrolled(&mut guest, "badge", 50.0).unwrap().rotate_deg - 45.0).abs() < 1e-3);
    assert!((scrolled(&mut guest, "header", 100.0).unwrap().translate_y - 45.0).abs() < 0.01);
}

#[test]
fn a_parallax_header_stands_still_under_reduced_motion_and_the_title_still_appears() {
    let mut guest = parallax(|_, _| {});
    let _ = guest.take_host_actions();
    // It was on when the page was built, or it is turned on while the page is open.
    guest.set_reduce_motion(true);
    let header = scrolled(&mut guest, "header", 100.0).unwrap();
    let title = scrolled(&mut guest, "title", 180.0).unwrap();
    guest.set_reduce_motion(false);
    assert_eq!((header.translate_y, header.scale_x), (0.0, 1.0));
    assert!((title.opacity - 1.0).abs() < 1e-3);
}

/// `.entrance_stagger(..)` is a field on the node. The phones read it when the view appears.
#[test]
fn a_staggered_entrance_plays_when_the_view_appears_and_when_it_returns() {
    let mut guest = guest(|rt| {
        let shown = rt.create_signal(true);
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.view(|_| {}).height(50.0).tag("tile").entrance_stagger(2, 50).reactive(move |p| p.set_hidden(!shown.get()));
                cx.button("Toggle").tag("go").on_tap(move || shown.update(|on| *on = !*on));
            });
        });
    });
    let node = tagged(&guest, "tile");
    let entered = |guest: &mut GuestRuntime, at| {
        let _ = guest.take_host_actions();
        let shown = frames(guest, node, at);
        if shown.is_empty() {
            return false;
        }
        let first = &shown[0];
        assert!(first.opacity < 0.05 && first.translate_y > 11.0 && first.scale_x < 0.98, "{first:?}");
        let last = shown.last().unwrap();
        assert!((last.opacity - 1.0).abs() < 0.01 && last.translate_y.abs() < 0.2, "{last:?}");
        true
    };
    assert!(entered(&mut guest, 0.0));
    tap(&mut guest, "go");
    assert!(!entered(&mut guest, 5.0), "leaving is not an entrance");
    tap(&mut guest, "go");
    assert!(entered(&mut guest, 10.0));
}

/// `reduce` made it land at once, and an entrance that is read off the node was not reduced at all.
#[test]
fn a_staggered_entrance_only_fades_under_reduced_motion() {
    motion::set_reduced_motion(true);
    let mut guest = guest(|rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.view(|_| {}).height(50.0).tag("tile").entrance_stagger(6, 50);
            });
        });
    });
    let _ = guest.take_host_actions();
    let node = tagged(&guest, "tile");
    let shown = frames(&mut guest, node, 0.0);
    guest.set_reduce_motion(false);
    assert!(shown.iter().all(|f| (f.translate_y, f.scale_x, f.scale_y) == (0.0, 1.0, 1.0)), "it travels: {shown:?}");
    assert!(shown[0].opacity < 0.5 && shown.last().unwrap().opacity == 1.0, "{shown:?}");
    assert!((8..=12).contains(&shown.len()), "a fade of 150 ms, at once and without its turn: {} frames", shown.len());
}

#[test]
fn what_a_page_has_no_equivalent_for_is_said() {
    for (kind, name) in [
        (MotionKind::PredictiveBack, "PredictiveBack"),
        (MotionKind::BackGesture { beneath: None }, "BackGesture"),
        (MotionKind::DismissGesture { beneath: None }, "DismissGesture"),
    ] {
        let (actions, shown) = show(kind);
        assert_eq!(actions, [HostAction::Unplayed { kind: name }]);
        assert!(shown.is_empty());
    }
}

#[test]
fn a_changed_number_rolls_in_from_the_side_it_comes_from() {
    for (up, side) in [(true, 1.0), (false, -1.0)] {
        let (actions, shown) = show(MotionKind::RollText { up });
        assert_eq!(actions, [], "nothing is left for the page to say it cannot do");
        let first = shown.first().unwrap();
        assert!(first.translate_y * side > 10.0 && first.opacity < 0.5, "{first:?}");
        let last = shown.last().unwrap();
        assert!(last.translate_y.abs() < 1e-3 && (last.opacity - 1.0).abs() < 1e-3, "{last:?}");
    }
}

/// Reduced motion was mirrored into the engine alone, so transitions the app builds from a spring
/// and the commands queued here still travelled.
#[test]
fn reduced_motion_reaches_transitions_and_commands() {
    let mut guest = stage(|_| MotionKind::Shake);
    guest.set_reduce_motion(true);
    let transition = Spring::gentle().transition();
    tap(&mut guest, "go");
    let _ = guest.take_host_actions();
    let node = tagged(&guest, "stage");
    let shown = frames(&mut guest, node, 0.0);
    guest.set_reduce_motion(false);
    assert_eq!(transition, motion::REDUCED_TRANSITION);
    assert!(shown.is_empty(), "a shake is only travel");
}

#[test]
fn host_actions_encode_as_the_json_the_loader_reads() {
    let node = scion_core::node_id_from_u64((1 << 32) | 7);
    let bytes = encode_host_actions(&[
        HostAction::Style { node, property: "translate", value: "1px 2px".into() },
        HostAction::WatchPress { node },
        HostAction::Measure { node, of: node },
        HostAction::Scroll { node, x: None, y: Some(1.5), animated: true },
        HostAction::Unplayed { kind: "RollText" },
    ]);
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        r#"[["4294967303","translate","1px 2px"],["4294967303","@press",null],["4294967303","@measure","4294967303"],["4294967303","@scroll",[null,1.5,true]],["0","@unplayed","RollText"]]"#
    );
}

/// A page has no long press, and the drag began after a few pixels: every attempt to scroll a list whose rows can be dragged moved a
/// row, and `touch-action: none` kept the page still.
#[test]
fn a_drag_that_waits_for_a_long_press_is_not_bound_in_a_browser() {
    use scion_core::motion::{MotionRequest, PanMotionAxis, PanMotionConfig, request};
    let mut guest = guest(|rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                for (tag, waits) in [("at once", false), ("waits", true)] {
                    let config = PanMotionConfig::new(PanMotionAxis::Y);
                    let node = cx.view(|_| {}).height(100.0).tag(tag).id();
                    request(MotionRequest::PanMotion { node, config: if waits { config.after_long_press() } else { config } });
                }
            });
        });
    });
    let _ = guest.take_host_actions();
    assert_eq!(guest.take_motion_binds(), [scion_core::GestureBind::Pan(tagged(&guest, "at once"))]);
}

/// The guide offers `.on_pan(..)` on the strength of this. Both phones pass every sample on through
/// the same `Runtime::dispatch_pan`, which `scion-web`'s `the_phones_tell_on_pan_of_every_sample` checks.
#[test]
fn on_pan_hears_a_whole_drag_of_a_view_that_on_pan_motion_moves_and_of_no_other() {
    use scion_core::motion::{MotionRequest, PanMotionAxis, PanMotionConfig, request};
    let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = heard.clone();
    let mut guest = guest(move |rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                for tag in ["moved", "deaf"] {
                    let log = log.clone();
                    let view = cx.view(|_| {}).height(100.0).tag(tag).on_pan(move |event| log.borrow_mut().push((tag, event)));
                    if tag == "moved" {
                        let config = PanMotionConfig::new(PanMotionAxis::X);
                        request(MotionRequest::PanMotion { node: view.id(), config });
                    }
                }
            });
        });
    });
    let node = tagged(&guest, "moved");
    let _ = guest.take_host_actions();
    // A host watches these for a drag, and nothing else ever reports one.
    assert_eq!(guest.take_motion_binds(), [scion_core::GestureBind::Pan(node)]);
    let drag = [
        (PanPhase::Began, 0.0, 0.0),
        (PanPhase::Changed, 12.0, 300.0),
        (PanPhase::Changed, 40.0, 500.0),
        (PanPhase::Ended, 40.0, 450.0),
    ];
    for (phase, tx, vx) in drag {
        guest.push_pan_sample(PanSample { node, phase, tx, ty: 0.0, vx, vy: 0.0 });
    }
    let changed = |dx, vx| ("moved", PanEvent::Changed { dx, dy: 0.0, vx, vy: 0.0 });
    assert_eq!(
        *heard.borrow(),
        [("moved", PanEvent::Began), changed(12.0, 300.0), changed(40.0, 500.0), ("moved", PanEvent::Ended { vx: 450.0, vy: 0.0 })]
    );
    let shown = frames(&mut guest, node, 0.0);
    assert!(shown[0].translate_x > 0.0, "the view moves as well: {:?}", shown[0]);
}

/// A sheet decides whether to close when the finger lets go. The engine only knows where the view
/// goes, so without this a drag past the last detent sprang back on every host.
#[test]
fn a_drag_is_reported_to_the_views_own_handler() {
    use scion_core::motion::{MotionRequest, PanMotionAxis, PanMotionConfig, request};
    let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = heard.clone();
    let mut guest = guest(move |rt| {
        let open = rt.create_signal(true);
        rt.build(|cx| {
            cx.screen(|cx| {
                let sheet = cx.view(|_| {}).height(200.0).tag("sheet").reactive(move |p| p.set_hidden(!open.get()));
                let node = sheet.id();
                sheet.on_pan(move |event| {
                    log.borrow_mut().push(event);
                    if matches!(event, PanEvent::Ended { vy, .. } if vy > 500.0) {
                        open.set(false);
                    }
                });
                request(MotionRequest::PanMotion { node, config: PanMotionConfig::new(PanMotionAxis::Y) });
            });
        });
    });
    let node = tagged(&guest, "sheet");
    let mut sample = |phase, ty, vy| guest.push_pan_sample(PanSample { node, phase, tx: 0.0, ty, vx: 0.0, vy });
    sample(PanPhase::Began, 0.0, 0.0);
    sample(PanPhase::Changed, 90.0, 0.0);
    sample(PanPhase::Ended, 120.0, 900.0);
    assert_eq!(
        *heard.borrow(),
        [
            PanEvent::Began,
            PanEvent::Changed { dx: 0.0, dy: 90.0, vx: 0.0, vy: 0.0 },
            PanEvent::Ended { vx: 0.0, vy: 900.0 },
        ]
    );
    assert!(guest.clock_pending(), "the page has something to fetch");
    let ops = decode_mutation_ops(&guest.advance_clock(0, &mut MockTextMeasurer::new())).unwrap();
    assert!(ops.iter().any(|op| matches!(op, MutationOp::SetVisibility { id, hidden: true, .. } if *id == node)));

    // Nobody lets go of a drag the system took away, whatever its speed was.
    guest.push_pan_sample(PanSample { node, phase: PanPhase::Cancelled, tx: 0.0, ty: 0.0, vx: 0.0, vy: 900.0 });
    assert_eq!(heard.borrow().last(), Some(&PanEvent::Ended { vx: 0.0, vy: 0.0 }));
}
