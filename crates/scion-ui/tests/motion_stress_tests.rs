//! P4 — motion under abuse: gestures faster than frames, refresh rates that change mid-flight, a
//! keyboard that opens during a navigation, a screen torn down while it animates, and sessions
//! long enough to expose a leak.
//!
//! Everything here runs on the virtual clock, so a run takes milliseconds and never sleeps. The
//! soak is bounded and resumable: `SCION_SOAK_FRAMES` sets how many frames one run covers (default
//! [`SOAK_FRAMES`]) and `SCION_SOAK_OFFSET` how far in it starts, so a long soak can be split into
//! chunks that fit whatever time the machine has.

use std::cell::RefCell;
use std::rc::Rc;

use scion_core::motion::{Channel, Curve, MotionEngine, PanMotionAxis, PanMotionConfig, PanPhase, PanSample};
use scion_core::{MotionHost, NodeId, Runtime, Viewport, node_id_from_i32_pair};
use scion_layout::motion::{self, MotionKind};
use scion_router::{Route, Router};
use scion_ui::motion_compose::animate;
use scion_ui::router_host::{RouterHost, TransitionStyle};

/// Frames one soak run covers unless `SCION_SOAK_FRAMES` says otherwise: 30,000 frames is a little
/// over four minutes of 120Hz animation.
const SOAK_FRAMES: usize = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StressRoute {
    Home,
    Detail(u8),
}

impl Route for StressRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".to_string(),
            Self::Detail(n) => format!("detail-{n}"),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            other => other.strip_prefix("detail-").and_then(|n| n.parse().ok()).map(Self::Detail),
        }
    }
}

fn node(index: i32) -> NodeId {
    node_id_from_i32_pair(0, index)
}

/// Steps `engine` until nothing is animating, at `dt` per frame; returns the frames it took. Ended
/// plays are collected as a host does, because an unreported one keeps the engine busy.
fn settle(engine: &mut MotionEngine, dt: f32) -> usize {
    for frame in 1..=4_000 {
        let _ = engine.take_ended();
        if engine.is_idle() {
            return frame;
        }
        engine.step(dt);
    }
    panic!("the engine never settled: {} tracks still active", engine.active_tracks());
}

/// A host with the motions enqueued so far started on it.
fn host_with_requests() -> MotionHost {
    let mut host = MotionHost::new();
    host.drain_requests();
    host
}

#[test]
fn a_gesture_faster_than_the_frames_never_strands_the_card() {
    let mut engine = MotionEngine::new();
    let card = node(1);
    let config = PanMotionConfig::new(PanMotionAxis::X).bounds_x(0.0, 240.0).snap_x(vec![0.0, 240.0]);
    let sample = |phase, tx, vx| PanSample { node: card, phase, tx, ty: 0.0, vx, vy: 0.0 };

    // Forty grabs, reversals and releases with barely a frame between them: a recognizer reports
    // faster than the display, and a release can arrive before its own moves were ever stepped.
    for round in 0u32..40 {
        let reach = if round.is_multiple_of(2) { 300.0 } else { -300.0 };
        engine.apply_pan_sample(sample(PanPhase::Began, 0.0, 0.0), &config);
        engine.apply_pan_sample(sample(PanPhase::Changed, reach * 0.5, 0.0), &config);
        engine.apply_pan_sample(sample(PanPhase::Changed, reach, 0.0), &config);
        if round.is_multiple_of(3) {
            engine.apply_pan_sample(sample(PanPhase::Cancelled, reach, 0.0), &config);
        } else {
            engine.apply_pan_sample(sample(PanPhase::Ended, reach, reach * 4.0), &config);
        }
        engine.step(1.0 / 120.0);
        // Rubber-banding carries it past an edge, but never by a screen's worth.
        if let Some(pose) = engine.pose(card) {
            assert!(
                (-120.0..=360.0).contains(&pose.translate_x),
                "round {round}: the card left the screen at {}",
                pose.translate_x
            );
        }
    }
    settle(&mut engine, 1.0 / 120.0);
    let resting = engine.pose(card).map_or(f32::NAN, |p| p.translate_x);
    assert!(
        [0.0, 240.0].iter().any(|detent| (resting - detent).abs() < 0.5),
        "after the storm the card rests on a detent, not between them: {resting}"
    );
}

#[test]
fn a_refresh_rate_that_changes_mid_flight_lands_in_the_same_place() {
    // The same spring stepped at 120Hz, at 60Hz, and at a rate that drops halfway (an LTPO panel
    // backing off, or the app moving to another display).
    let landing = |rate: &dyn Fn(usize) -> f32| {
        let card = node(7);
        animate(card).translate_x(200.0).play();
        let mut host = host_with_requests();
        let mut out = Vec::new();
        let mut now = 0.0;
        for frame in 0..1_200 {
            now += f64::from(rate(frame));
            if !host.step(now, &mut out) {
                break;
            }
        }
        host.engine().pose(card).map_or(f32::NAN, |p| p.translate_x)
    };
    let fast = landing(&|_| 1.0 / 120.0);
    let slow = landing(&|_| 1.0 / 60.0);
    let dropping = landing(&|frame| if frame < 20 { 1.0 / 120.0 } else { 1.0 / 60.0 });
    for (name, value) in [("120Hz", fast), ("60Hz", slow), ("rate change", dropping)] {
        assert!((value - 200.0).abs() < 0.5, "{name} landed at {value}, not on the target");
    }
}

#[test]
fn a_keyboard_opening_during_a_transition_leaves_one_screen_and_no_stale_gesture() {
    let _ = motion::drain();
    motion::set_played(true);
    motion::set_reduced_motion(false);
    let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
    let router = rt.build(|cx| {
        let router = Router::create(cx, StressRoute::Home);
        RouterHost::new(router).transition_style(TransitionStyle::Ios).mount(cx, |cx, route| {
            cx.text(route.route_id());
        });
        router
    });
    rt.flush_mutations();
    let _ = motion::drain();

    // Push, then let the keyboard come up before the transition could settle; push again while it
    // goes away.
    rt.enter(|| router.push(StressRoute::Detail(1)));
    rt.flush_mutations();
    rt.set_viewport(Viewport { keyboard_height: 336.0, ..rt.viewport() });
    rt.flush_mutations();
    rt.enter(|| router.push(StressRoute::Detail(2)));
    rt.flush_mutations();
    rt.set_viewport(Viewport { keyboard_height: 0.0, ..rt.viewport() });
    rt.flush_mutations();
    let commands = motion::drain();

    // Each push arms its own gesture and ends the one before it, so at most one is live at a time.
    let armed = commands
        .iter()
        .filter(|c| matches!(c.kind, MotionKind::BackGesture { .. } | MotionKind::DismissGesture { .. }))
        .count();
    let ended = commands.iter().filter(|c| matches!(c.kind, MotionKind::EndBackGesture)).count();
    assert!(
        armed.saturating_sub(ended) <= 1,
        "{armed} gestures armed and {ended} ended, so more than one is live: {commands:?}"
    );
    assert_eq!(rt.viewport().keyboard_height, 0.0, "the keyboard change reached the tree");
}

#[test]
fn a_screen_torn_down_mid_animation_reports_back_exactly_once() {
    let card = node(3);
    let ended: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&ended);

    animate(card)
        .translate_y(-120.0)
        .ease(Curve::ease_in_out(), 600)
        .on_complete(move |finished| seen.borrow_mut().push(finished))
        .play();
    let mut host = host_with_requests();
    let mut out = Vec::new();
    for frame in 1..=5 {
        host.step(f64::from(frame) / 120.0, &mut out);
    }
    assert!(ended.borrow().is_empty(), "nothing has ended yet");

    // The screen goes away while the card is still in the air.
    let stopped = host.engine_mut().stop_node(card);
    assert!(stopped > 0, "the node had tracks to drop");
    let mut reports: Vec<bool> = host.take_ended().into_iter().map(|(_, finished)| finished).collect();
    for frame in 6..=200 {
        if !host.step(f64::from(frame) / 120.0, &mut out) {
            break;
        }
        reports.extend(host.take_ended().into_iter().map(|(_, finished)| finished));
    }
    reports.extend(ended.borrow().iter().copied());
    assert_eq!(reports.len(), 1, "one report, not none and not two: {reports:?}");
    assert!(!reports[0], "it did not reach the end");
    assert!(host.engine().pose(card).is_none(), "nothing is left pointing at a node that is gone");
}

#[test]
fn a_long_session_keeps_the_engine_flat() {
    let frames: usize = std::env::var("SCION_SOAK_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(SOAK_FRAMES);
    let offset: usize = std::env::var("SCION_SOAK_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let cards: Vec<NodeId> = (0..8).map(|i| node(100 + i)).collect();
    let mut host = MotionHost::new();
    let mut out = Vec::new();
    let dt = 1.0 / 120.0;

    // Eight cards that start, settle and start again for the whole run: a screen of looping
    // micro-interactions left open for an afternoon.
    let mut restarts = 0usize;
    let mut peak_tracks = 0usize;
    for frame in offset..offset + frames {
        if frame.is_multiple_of(90) {
            for (index, card) in cards.iter().enumerate() {
                animate(*card)
                    .translate_y(if restarts.is_multiple_of(2) { -16.0 } else { 0.0 })
                    .opacity(if restarts.is_multiple_of(2) { 0.6 } else { 1.0 })
                    .duration_bounce(0.4, 0.2)
                    .delay_ms(index as u32 * 5)
                    .play();
            }
            host.drain_requests();
            restarts += 1;
        }
        host.step(f64::from(frame as u32) * f64::from(dt), &mut out);
        let _ = host.take_ended();
        peak_tracks = peak_tracks.max(host.engine().active_tracks());
    }
    assert!(restarts > 0, "the soak started something");
    // Two channels per card, plus the delayed ones waiting their turn: a working set, not a pile.
    assert!(peak_tracks <= 4 * cards.len(), "tracks accumulated across {frames} frames: {peak_tracks}");
    assert!(settle(host.engine_mut(), dt) < 4_000, "it still settles after {frames} frames");
    for card in &cards {
        let pose = host.engine().pose(*card).expect("each card still has exactly one pose");
        assert!(pose.value(Channel::Opacity).is_finite(), "no value drifted to NaN over {frames} frames");
        assert!(pose.translate_y.abs() <= 16.5, "no value drifted past its target: {}", pose.translate_y);
    }
    assert!(host.is_idle());
}
