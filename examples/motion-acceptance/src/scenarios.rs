//! The 18 scenarios.

use scion_core::motion::{Channel, MAX_FRAME_DT_SECS, PanPhase, SpringConfig};
use scion_core::motion_probe::{self, Command};
use scion_ui::prelude::LifecycleEvent;
use serde_json::json;

use crate::report::{INJECTED, Outcome, READBACK, SETTER, round, round64};
use crate::run::{Cx, LATENCY, stop};
use crate::stage::{
    self, DEFAULT_ITEMS, ENTRANCES, FLIP_HEIGHTS, HEADER_END, PAN_BOUND, PAN_DETENTS, RISE, Role, SCROLL_END, SLIDE,
    XY_DETENTS, ZOOM,
};

/// Every scenario in the order it runs. 12 is last because it waits for someone outside the app.
pub const ORDER: [(u8, &str, &str); 18] = [
    (1, "startup", READBACK),
    (2, "entering", READBACK),
    (3, "exiting", READBACK),
    (4, "flip-layout", READBACK),
    (5, "pan", INJECTED),
    (6, "scroll-linked", INJECTED),
    (7, "flick-spring-release", INJECTED),
    (8, "snap", INJECTED),
    (9, "gesture-interruption", INJECTED),
    (10, "cancellation", INJECTED),
    (11, "rapid-mount-unmount", READBACK),
    (13, "reduced-motion", SETTER),
    (14, "responsive-viewport", READBACK),
    (15, "ghost-cleanup", READBACK),
    (16, "idle-shutdown", INJECTED),
    (17, "interaction-stress", INJECTED),
    (18, "long-running", INJECTED),
    (12, "background-foreground", INJECTED),
];

/// How close a view must be to where it was told to rest (points).
const REST: f32 = 0.5;
/// How long scenario 12 waits for a transition (seconds).
const BACKGROUND_WAIT_S: f64 = 60.0;
const X: Channel = Channel::TranslateX;
const Y: Channel = Channel::TranslateY;

pub async fn run(cx: &Cx, out: &mut Outcome) {
    match out.id {
        1 => startup(cx, out).await,
        2 => entering(cx, out).await,
        3 => exiting(cx, out).await,
        4 => flip(cx, out).await,
        5 => pan(cx, out).await,
        6 => scroll(cx, out).await,
        7 => flick(cx, out).await,
        8 => snap(cx, out).await,
        9 => interruption(cx, out).await,
        10 => cancellation(cx, out).await,
        11 => rapid_mount(cx, out).await,
        12 => background(cx, out).await,
        13 => reduced_motion(cx, out).await,
        14 => viewport(cx, out).await,
        15 => ghosts(cx, out).await,
        16 => idle(cx, out).await,
        17 => stress(cx, out).await,
        18 => long_running(cx, out).await,
        _ => {}
    }
}

/// Whether scenario `id` animates a view of the live tree, which the engine can be compared with. A
/// leaving row is no longer in the tree, so 3 judges its view alone.
pub fn drives_a_watched_view(id: u8) -> bool {
    id != 3
}

/// Asserts that every entrance card ended with no transform and full opacity.
/// The presets of [`ENTRANCES`].
const ENTRANCE_NAMES: [&str; 4] = ["FadeIn", "FadeInUp", "SlideInRight", "ZoomIn"];

fn entrances_at_rest(cx: &Cx, out: &mut Outcome) {
    let off = ENTRANCES.into_iter().find(|role| {
        !cx.view(*role).is_some_and(|v| {
            v.translate_x.abs() < REST
                && v.translate_y.abs() < REST
                && (v.scale_x - 1.0).abs() < 0.01
                && (v.scale_y - 1.0).abs() < 0.01
                && v.opacity > 0.98
        })
    });
    out.check("every entrance card ends at identity", off.is_none(), off.map(|role| format!("{role:?}")));
}

/// Where layout puts the top of the first card. It differs between a tree and its remount.
fn stage_top(cx: &Cx) -> f32 {
    cx.view(Role::Flip).map_or(f32::NAN, |v| v.y)
}

fn on_detent(v: f32, detents: &[f32]) -> bool {
    detents.iter().any(|d| (d - v).abs() <= REST)
}

async fn startup(cx: &Cx, out: &mut Outcome) {
    let env = motion_probe::environment();
    let mut first_opacity = cx.shown(Role::FadeIn, Channel::Opacity);
    let settled = {
        let mut idle = 0;
        cx.until(5.0, |cx| {
            let opacity = cx.shown(Role::FadeIn, Channel::Opacity);
            first_opacity = first_opacity.min(opacity);
            idle = if cx.snapshot(|s| s.engine_idle) && !opacity.is_nan() { idle + 1 } else { 0 };
            idle >= 3
        })
        .await
    };
    out.check("process start to first frame was measured", env.startup_ms.is_some_and(f64::is_finite), env.startup_ms.map(round64));
    out.measure("startup_ms", env.startup_ms.map(round64));
    out.measure("startup_method", env.startup_method);
    // Nothing inside the process can tell a cold launch from a warm one; whoever launched it can.
    out.measure("launch", std::env::var("SCION_ACCEPTANCE_LAUNCH").unwrap_or_else(|_| "unlabelled".to_string()));
    out.measure("lowest_opacity_seen", round(first_opacity));
    let (all, missing) = cx.snapshot(|s| {
        (
            s.nodes.len(),
            s.nodes
                .iter()
                .filter(|n| n.view.is_none_or(|v| v.width <= 0.0))
                .count(),
        )
    });
    out.check(
        "every stage view is mounted with a size",
        all > 0 && missing == 0,
        json!({ "views": all, "missing": missing }),
    );
    out.check(
        "the boot entrances ran without any input",
        settled && cx.engine(Role::FadeIn).is_some(),
        settled,
    );
    // The engine's first step takes no time and later ones at most 1/15 s, so a card is still well
    // below this several frames in.
    out.check(
        "a boot entrance was seen on its way",
        first_opacity < 0.9,
        round(first_opacity),
    );
    entrances_at_rest(cx, out);
}

/// The frames that showed something on its way, neither where it started nor where it ends.
#[derive(Clone, Copy, Default)]
struct Between {
    frames: u32,
    /// Animation time they cover.
    secs: f64,
}

impl Between {
    fn see(&mut self, cx: &Cx, between: bool) {
        if between {
            self.frames += 1;
            self.secs += cx.frame_secs().min(f64::from(MAX_FRAME_DT_SECS));
        }
    }

    /// Four frames' worth at 60 Hz. A slow screen shows fewer for the same animation, but one
    /// frame alone could be a glitch.
    fn animated(self) -> bool {
        self.frames >= 2 && self.secs >= 3.9 / 60.0
    }
}

async fn entering(cx: &Cx, out: &mut Outcome) {
    // For each card: how far it was from rest at most (0..1 of its preset), and what it showed between.
    let mut seen = [(0.0_f32, Between::default()); 4];
    let mut undriven = 0;
    stage::remount(DEFAULT_ITEMS);
    cx.flush();
    cx.frame().await;
    cx.until(3.0, |cx| {
        for (i, role) in ENTRANCES.into_iter().enumerate() {
            let away = match role {
                Role::FadeInUp => cx.shown(role, Y).abs() / RISE,
                Role::SlideIn => cx.shown(role, X).abs() / SLIDE,
                Role::ZoomIn => (1.0 - cx.shown(role, Channel::ScaleX)) / (1.0 - ZOOM),
                _ => 1.0 - cx.shown(role, Channel::Opacity),
            };
            seen[i].0 = seen[i].0.max(away);
            seen[i].1.see(cx, away > 0.02 && away < 0.98);
            undriven += u32::from(cx.view(role).is_some() && cx.engine(role).is_none());
        }
        cx.snapshot(|s| s.engine_idle)
    })
    .await;
    for (i, name) in ENTRANCE_NAMES.into_iter().enumerate() {
        let (away, between) = seen[i];
        out.check(format!("{name} starts away from rest and moves through"), away > 0.5 && between.animated(), json!({ "furthest": round(away), "frames_between": between.frames }));
    }
    out.check("no frame shows a card before its entrance starts", undriven == 0, undriven);
    out.check("the entrances finish", cx.settle(3.0).await, json!(null));
    entrances_at_rest(cx, out);
}

async fn exiting(cx: &Cx, out: &mut Outcome) {
    let before = cx.snapshot(|s| s.mounted_views);
    stage::set_items(DEFAULT_ITEMS - 1);
    cx.flush();
    let (mut peak, mut lowest, mut highest, mut sunk) = (0, 1.0_f32, 0.0_f32, 0.0_f32);
    cx.until(3.0, |cx| {
        cx.snapshot(|s| {
            peak = peak.max(s.ghosts.len());
            for ghost in &s.ghosts {
                lowest = lowest.min(ghost.opacity);
                highest = highest.max(ghost.opacity);
                sunk = sunk.max(ghost.translate_y);
            }
            peak > 0 && s.ghosts.is_empty() && s.engine_idle
        })
    })
    .await;
    out.measure("ghost_peak", peak);
    let (ghosts, after) = cx.snapshot(|s| (s.ghosts.len(), s.mounted_views));
    out.check("the row is gone afterwards", after < before && ghosts == 0, json!({ "before": before, "after": after, "ghosts": ghosts }));
    out.check("the removed row stays on screen to leave", peak > 0, peak);
    out.check(
        "the removed row fades out on screen",
        highest > 0.5 && lowest < 0.5,
        json!({ "from": round(highest), "to": round(lowest) }),
    );
    // Both follow one spring, so a frame that shows it half faded shows it half way down.
    out.check(
        "the removed row moves down as it fades",
        sunk > RISE * 0.4,
        round(sunk),
    );
}

/// Steps of the reference below in a second, as many as the engine takes. Finer ones are off by the
/// error of the engine's own, two points on a slow screen, which would have to be allowed for.
const REFERENCE_HZ: f32 = 240.0;

/// One step of the cards' spring, `left` away from its target and moving at `speed`. Worked out
/// here rather than asked of the engine, which is what is being tested.
fn spring_step((left, speed): (f32, f32), h: f32) -> (f32, f32) {
    let spring = SpringConfig::snappy();
    let speed = speed - (spring.stiffness * left + spring.damping * speed) / spring.mass * h;
    (left + speed * h, speed)
}

/// The height a card shows one frame of `secs` after it was sent back to `full` while collapsing
/// from `full` to `small`, caught at `before`.
///
/// Reversing does not stop the card: [`SpringSpec`](scion_core::SpringSpec) promises that a spring
/// retargeted in flight keeps its velocity "instead of snapping to zero", and
/// [`MotionEngine::start_flip`](scion_core::MotionEngine::start_flip) carries it over. So for a
/// moment the card goes on shrinking, and only then turns round. How fast it was going follows
/// from how far it had come, for it left `full` at rest.
fn reversed_height(full: f32, small: f32, before: f32, secs: f64) -> f32 {
    let (come, h) = (before - small, 1.0 / REFERENCE_HZ);
    let (mut last, mut card) = ((full - small, 0.0), (full - small, 0.0));
    while card.0 > come {
        (last, card) = (card, spring_step(card, h));
    }
    // Between two steps when a frame is no whole number of them.
    let t = if last.0 > card.0 { (last.0 - come) / (last.0 - card.0) } else { 1.0 };
    let speed = last.1 + (card.1 - last.1) * t;
    let secs = (secs as f32).min(MAX_FRAME_DT_SECS);
    let steps = (secs * REFERENCE_HZ).round().max(1.0) as u16;
    let mut card = (before - full, speed);
    for _ in 0..steps {
        card = spring_step(card, secs / f32::from(steps));
    }
    full + card.0
}

async fn flip(cx: &Cx, out: &mut Outcome) {
    let grow = FLIP_HEIGHTS.1 - FLIP_HEIGHTS.0;
    let shown = |cx: &Cx, role| cx.view(role).map(|v| v.shown);
    let (Some(card), Some(mover)) = (shown(cx, Role::Flip), shown(cx, Role::Mover)) else {
        out.check("the cards are mounted", false, json!(null));
        return;
    };

    stage::set_expanded(true);
    cx.flush();
    let mut first: Option<(f32, f32)> = None;
    let (mut top_drift, mut between, mut done) = (0.0_f32, Between::default(), 0);
    cx.until(3.0, |cx| {
        let (Some(c), Some(m)) = (shown(cx, Role::Flip), shown(cx, Role::Mover)) else { return false };
        if cx.view(Role::Flip).is_some_and(|v| v.height > card.height + 1.0) && first.is_none() {
            first = Some((c.height, m.y));
        }
        top_drift = top_drift.max((c.y - card.y).abs());
        between.see(cx, c.height > card.height + 2.0 && c.height < card.height + grow - 2.0);
        done = if first.is_some() && cx.snapshot(|s| s.engine_idle) { done + 1 } else { 0 };
        done >= 3
    })
    .await;
    let (first_height, first_y) = first.unwrap_or((f32::NAN, f32::NAN));
    // One spring step may already have been taken when the first frame is shown.
    out.near("a resized card first shows at its old height", first_height, card.height, grow * 0.2);
    out.near("a moved card first shows at its old place", first_y, mover.y, grow * 0.2);
    out.check("the resized card's top edge, which layout did not move, never moves", top_drift <= 1.0, round(top_drift));
    out.check("the change is animated", between.animated(), between.frames);
    let end = shown(cx, Role::Flip).map_or(f32::NAN, |r| r.height);
    out.near("the resized card ends at its new height", end, card.height + grow, REST);
    out.near("the moved card ends at its new place", shown(cx, Role::Mover).map_or(f32::NAN, |r| r.y), mover.y + grow, REST);

    // Reverse a transition while it is under way.
    stage::set_expanded(false);
    cx.flush();
    let height = |cx: &Cx| shown(cx, Role::Flip).map_or(f32::NAN, |r| r.height);
    let caught = cx.until(2.0, |cx| height(cx) < card.height + grow * 0.7 && height(cx) > card.height + grow * 0.2).await;
    let before = height(cx);
    stage::set_expanded(true);
    cx.flush();
    cx.frame().await;
    let after = height(cx);
    // This used to ask for at most a point of further shrinking, which only a card that stops dead
    // on the spot can meet. It was written when the engine did stop it, and failed ever since the
    // engine keeps the card's speed. Where the card belongs is known, so ask for exactly that: a
    // card that jumps misses it on one side or the other, and so does one that stops first.
    let want = if caught {
        reversed_height(card.height + grow, card.height, before, cx.engine_secs())
    } else {
        f32::NAN
    };
    out.check(
        "a reversed transition continues from where the card is, as fast as it was going",
        (after - want).abs() <= REST,
        json!({
            "before": round(before),
            "after": round(after),
            "want": round(want),
            "engine_ms": round(cx.engine_secs() as f32 * 1000.0),
            "display_ms": round(cx.frame_secs() as f32 * 1000.0),
        }),
    );
    let settled = cx.settle(3.0).await;
    out.check("the reversed transition ends in place", settled && (height(cx) - card.height - grow).abs() <= REST, round(height(cx)));

    // A card resting at a drag offset is moved by layout and must keep its size and its offset.
    cx.throw(Role::Pan, (110.0, 0.0), (0.0, 0.0), 6).await;
    cx.settle(3.0).await;
    out.near(
        "a card is dragged away before layout moves it",
        cx.shown(Role::Pan, X),
        120.0,
        REST,
    );
    let resting = cx.view(Role::Pan);
    stage::set_expanded(false);
    cx.flush();
    cx.settle(3.0).await;
    let kept = resting.zip(cx.view(Role::Pan)).is_some_and(|(was, is)| {
        (is.shown.x - was.shown.x).abs() <= REST
            && (is.shown.y - (was.shown.y - grow)).abs() <= REST
            && (is.shown.width - was.shown.width).abs() <= REST
            && (is.shown.height - was.shown.height).abs() <= REST
    });
    out.check(
        "a dragged card moved by layout keeps its size and offset",
        kept,
        json!({ "x": round(cx.shown(Role::Pan, X)), "y": cx.view(Role::Pan).map(|v| round(v.shown.y)), "y_before": resting.map(|v| round(v.shown.y)) }),
    );
}

async fn pan(cx: &Cx, out: &mut Outcome) {
    cx.pan(Role::Pan, PanPhase::Began, (0.0, 0.0), (0.0, 0.0));
    cx.drag(Role::Pan, (0.0, 0.0), (30.0, 12.0), 8).await;
    cx.frames(LATENCY).await;
    out.near("the card is under the finger at 30", cx.shown(Role::Pan, X), 30.0, REST);
    cx.drag(Role::Pan, (30.0, 12.0), (60.0, 25.0), 8).await;
    cx.frames(LATENCY).await;
    out.near("the card is under the finger at 60", cx.shown(Role::Pan, X), 60.0, REST);
    out.near("a horizontal card ignores vertical movement", cx.shown(Role::Pan, Y), 0.0, REST);
    cx.drag(Role::Pan, (60.0, 25.0), (250.0, 25.0), 12).await;
    cx.frames(LATENCY).await;
    let past = cx.shown(Role::Pan, X);
    out.check("past its bound the card resists", past > PAN_BOUND + 5.0 && past < 250.0 - 5.0, round(past));
    cx.pan(Role::Pan, PanPhase::Ended, (250.0, 25.0), (0.0, 0.0));

    cx.pan(Role::PanXy, PanPhase::Began, (0.0, 0.0), (0.0, 0.0));
    cx.drag(Role::PanXy, (0.0, 0.0), (40.0, -20.0), 8).await;
    cx.frames(LATENCY).await;
    out.near("a two-axis card follows x", cx.shown(Role::PanXy, X), 40.0, REST);
    out.near("a two-axis card follows y", cx.shown(Role::PanXy, Y), -20.0, REST);
    cx.pan(Role::PanXy, PanPhase::Ended, (40.0, -20.0), (0.0, 0.0));
    out.check("both cards come to rest", cx.settle(4.0).await, json!(null));
    out.near("an overdragged card returns inside its bounds", cx.shown(Role::Pan, X), 120.0, REST);
}

async fn scroll(cx: &Cx, out: &mut Outcome) {
    let Some(node) = stage::node(Role::Scroller) else {
        out.check("the scroller is mounted", false, json!(null));
        return;
    };
    for offset in [0.0_f32, 40.0, 80.0, SCROLL_END, SCROLL_END + 80.0, 0.0] {
        cx.send(Command::Scroll { node, x: 0.0, y: offset });
        cx.frames(LATENCY).await;
        let t = (offset / SCROLL_END).min(1.0);
        let want = (1.0 + (HEADER_END.0 - 1.0) * t, 1.0 + (HEADER_END.1 - 1.0) * t, HEADER_END.2 * t);
        let saw = (cx.shown(Role::Header, Channel::ScaleY), cx.shown(Role::Header, Channel::Opacity), cx.shown(Role::Header, Y));
        out.check(
            format!("the header follows offset {offset}"),
            (saw.0 - want.0).abs() <= 0.01 && (saw.1 - want.1).abs() <= 0.02 && (saw.2 - want.2).abs() <= REST,
            json!([round(saw.0), round(saw.1), round(saw.2)]),
        );
    }
    out.measure("container_scrolled", false);
}

async fn flick(cx: &Cx, out: &mut Outcome) {
    cx.throw(Role::Pan, (70.0, 0.0), (900.0, 0.0), 6).await;
    cx.frames(LATENCY + 1).await;
    out.check("a flick keeps going the way it was thrown", cx.shown(Role::Pan, X) > 75.0, round(cx.shown(Role::Pan, X)));
    out.check("the flick comes to rest", cx.settle(4.0).await, json!(null));
    out.near("it rests on the detent nearest the release", cx.shown(Role::Pan, X), 120.0, REST);

    cx.throw(Role::Pan, (30.0, 0.0), (0.0, 0.0), 6).await;
    out.check("a gentle release comes to rest", cx.settle(4.0).await, json!(null));
    out.near("a gentle release springs back", cx.shown(Role::Pan, X), 0.0, REST);

    // The engine picks the detent from where the finger let go, not from where the throw would
    // carry the card, so a hard throw from 40 overshoots and comes back. The clock never steps more
    // than 1/15 s, and this throw is still past 80 then, so a slow screen sees the overshoot too.
    // At 60% of the velocity it would peak at 66.
    cx.throw(Role::Pan, (40.0, 0.0), (3000.0, 0.0), 6).await;
    let mut peak = 0.0_f32;
    cx.until(0.5, |cx| {
        peak = peak.max(cx.shown(Role::Pan, X));
        false
    })
    .await;
    cx.settle(4.0).await;
    out.check("release velocity is carried into the spring", peak > 75.0, round(peak));
    out.measure("hard_throw_from_40_rests_at", round(cx.shown(Role::Pan, X)));
    out.check("a hard throw rests on a detent", on_detent(cx.shown(Role::Pan, X), &PAN_DETENTS), round(cx.shown(Role::Pan, X)));
}

async fn snap(cx: &Cx, out: &mut Outcome) {
    for (release, want) in [(-100.0, -120.0), (20.0, 0.0), (90.0, 120.0)] {
        cx.throw(Role::Pan, (release, 0.0), (0.0, 0.0), 6).await;
        cx.settle(4.0).await;
        out.near(format!("released at {release} it snaps"), cx.shown(Role::Pan, X), want, REST);
    }
    // One axis finishes first; the other must not pull it back.
    cx.throw(Role::PanXy, (60.0, 20.0), (0.0, 0.0), 6).await;
    cx.settle(4.0).await;
    out.near("x snaps to its own detents", cx.shown(Role::PanXy, X), 90.0, REST);
    out.near("y snaps to its own detents", cx.shown(Role::PanXy, Y), 30.0, REST);
    cx.until(0.3, |_| false).await;
    out.near("the snapped card stays put", cx.shown(Role::PanXy, X), 90.0, REST);
}

/// Releases the drag card at 70, which sends it to 120, and waits until it is on its way.
async fn in_flight(cx: &Cx) -> bool {
    cx.throw(Role::Pan, (70.0, 0.0), (0.0, 0.0), 6).await;
    cx.until(2.0, |cx| {
        let x = cx.shown(Role::Pan, X);
        x > 78.0 && x < 112.0
    })
    .await
}

async fn interruption(cx: &Cx, out: &mut Outcome) {
    let flying = in_flight(cx).await;
    let caught = cx.shown(Role::Pan, X);
    cx.pan(Role::Pan, PanPhase::Began, (0.0, 0.0), (0.0, 0.0));
    cx.frames(LATENCY).await;
    let held = cx.shown(Role::Pan, X);
    out.check("a card caught in flight stops under the finger", flying && (held - caught).abs() <= 1.0, json!({ "caught": round(caught), "held": round(held) }));
    cx.pan(Role::Pan, PanPhase::Changed, (0.0, 0.0), (0.0, 0.0));
    cx.frames(LATENCY).await;
    out.near("the first movement does not make it jump", cx.shown(Role::Pan, X), held, REST);
    cx.drag(Role::Pan, (0.0, 0.0), (10.0, 0.0), 4).await;
    cx.frames(LATENCY).await;
    out.near("it then moves with the finger", cx.shown(Role::Pan, X), held + 10.0, REST);
    cx.pan(Role::Pan, PanPhase::Ended, (10.0, 0.0), (0.0, 0.0));
    cx.settle(4.0).await;
    out.near("it rests after the second release", cx.shown(Role::Pan, X), 120.0, REST);

    cx.pan(Role::Pan, PanPhase::Began, (0.0, 0.0), (0.0, 0.0));
    cx.drag(Role::Pan, (0.0, 0.0), (-10.0, 0.0), 4).await;
    cx.frames(LATENCY).await;
    out.near("a second drag starts from where the card rests", cx.shown(Role::Pan, X), 110.0, REST);
    cx.pan(Role::Pan, PanPhase::Ended, (-10.0, 0.0), (0.0, 0.0));
    cx.settle(4.0).await;
}

/// Stops a channel through the engine. The OS taking a gesture away is another path, which nothing
/// inside the process can trigger.
async fn cancellation(cx: &Cx, out: &mut Outcome) {
    out.measure("not_exercised", "a gesture cancelled by the OS");
    let flying = in_flight(cx).await;
    if let Some(node) = stage::node(Role::Pan) {
        cx.send(stop(node, X));
    }
    cx.frames(LATENCY).await;
    let stopped = cx.shown(Role::Pan, X);
    out.check(
        "stopping its channel stops the card part way",
        flying && stopped > 71.0 && stopped < 119.0,
        round(stopped),
    );
    cx.until(0.4, |_| false).await;
    out.near("it stays where it stopped", cx.shown(Role::Pan, X), stopped, 0.1);
    let (idle, tracks) = cx.snapshot(|s| (s.engine_idle, s.active_tracks));
    out.check("nothing keeps running", idle && tracks == 0, json!({ "idle": idle, "tracks": tracks }));
}

async fn rapid_mount(cx: &Cx, out: &mut Outcome) {
    const REMOUNTS: usize = 12;
    let before = cx.snapshot(|s| s.mounted_views);
    let mut peak = before;
    let (builds, top, mut moved) = (stage::builds(), stage_top(cx), 0.0_f32);
    // An even count, so the tree that is left has the same shape as the one measured before.
    for i in 0..REMOUNTS {
        stage::remount(DEFAULT_ITEMS);
        cx.flush();
        cx.frames(1 + i % 3).await;
        peak = peak.max(cx.snapshot(|s| s.mounted_views));
        moved = moved.max((stage_top(cx) - top).abs());
    }
    let settled = cx.settle(5.0).await;
    let built = stage::builds() - builds;
    out.check(
        "every round rebuilt the tree, and the new one was shown",
        built >= REMOUNTS && moved > 4.0,
        json!({ "rebuilds": built, "moved": round(moved) }),
    );
    let (after, ghosts, tracks) =
        cx.snapshot(|s| (s.mounted_views, s.ghosts.len(), s.active_tracks));
    out.measure("views_peak", peak);
    out.check("no views are left behind", after == before && ghosts == 0, json!({ "before": before, "after": after, "ghosts": ghosts }));
    out.check("no animation is left behind", settled && tracks == 0, tracks);
    let missing = cx.snapshot(|s| s.nodes.iter().filter(|n| n.view.is_none()).count());
    out.check("every view of the last tree is there", missing == 0, missing);
    entrances_at_rest(cx, out);
}

async fn background(cx: &Cx, out: &mut Outcome) {
    // Thrown this hard a card is on its way for longer than the pause between two throws.
    let throw = |side: f32| cx.throw(Role::Pan, (side, 0.0), (side * 6.0, 0.0), 4);
    // The first one flies before anyone is asked, so that no transition can come too early.
    throw(110.0).await;
    let flies = cx.until(2.0, |cx| cx.snapshot(|s| !s.engine_idle)).await;
    // Frames shown since the card was last seen in flight, those of a drag not counted.
    let mut still = if flies { 0 } else { usize::MAX };
    cx.line(&json!({ "event": "awaiting_background", "seconds": BACKGROUND_WAIT_S }));
    stage::set_status("12. send the app to the background, then bring it back".to_string());
    cx.flush();
    let _ = stage::take_lifecycle();
    let deadline = cx.now() + BACKGROUND_WAIT_S;
    let (mut left, mut side) = (None, -110.0);
    let mut returned = false;
    // Inactive comes first and already stops the app's animations, so that is when the app left.
    let mut paused = None;
    let mut last_frame = cx.now();
    while cx.now() < deadline && !returned {
        // Keep something in flight, so the transition interrupts an animation. Nobody drags an app
        // that is away, but this loop may still run there: its throws would all land on return.
        if paused.is_none() {
            throw(side).await;
            side = -side;
        }
        returned = cx
            .until(0.25, |cx| {
                // First, because a drag shows no frames here: the app may have left during it.
                still = if cx.snapshot(|s| s.engine_idle) {
                    still.saturating_add(1)
                } else {
                    0
                };
                let mut back = false;
                for event in stage::take_lifecycle() {
                    match event {
                        LifecycleEvent::Inactive => paused = Some((last_frame, still)),
                        LifecycleEvent::Background => left = paused.or(Some((last_frame, still))),
                        LifecycleEvent::Foreground => (back, paused) = (left.is_some(), None),
                        _ => {}
                    }
                }
                last_frame = cx.now();
                back
            })
            .await;
    }
    let Some((left, still)) = left.filter(|_| returned) else {
        cx.settle(4.0).await;
        out.not_run(if left.is_some() { "the app was not brought back in time" } else { "the app was not sent to the background in time" });
        return;
    };
    let scripted = cx.snapshot(|s| s.scripted_lifecycle);
    out.measure("transition", if scripted { "synthetic" } else { "os" });
    if scripted {
        out.measure("not_exercised", "a browser that stops showing frames");
    }
    out.measure("away_s", round64(cx.now() - left));
    out.check(
        "the card was being thrown when the app left",
        still <= LATENCY,
        json!({ "frames_since_seen_in_flight": still }),
    );
    let first = cx.shown(Role::Pan, X);
    out.check("the card is where a card can be on return", first.abs() <= PAN_BOUND + 30.0, round(first));
    let settled = cx.settle(4.0).await;
    let rest = cx.shown(Role::Pan, X);
    out.check(
        "the interrupted animation finishes on a detent",
        settled && on_detent(rest, &PAN_DETENTS),
        round(rest),
    );
    // To the other side, where the card cannot be unless the drag took it there.
    let want = if rest > 0.0 { -120.0 } else { 120.0_f32 };
    cx.throw(Role::Pan, (want - want.signum() * 20.0, 0.0), (0.0, 0.0), 4)
        .await;
    let settled = cx.settle(4.0).await;
    let dragged = cx.shown(Role::Pan, X);
    out.check(
        "a drag after returning works",
        settled && (dragged - want).abs() <= REST,
        json!({ "saw": round(dragged), "want": round(want) }),
    );
}

async fn reduced_motion(cx: &Cx, out: &mut Outcome) {
    cx.send(Command::ReduceMotion(Some(true)));
    cx.frame().await;
    let top = stage_top(cx);
    stage::remount(DEFAULT_ITEMS);
    cx.flush();
    let mut travelled = 0;
    let mut fades = [Between::default(); 4];
    cx.until(1.0, |cx| {
        let away = |role, channel, rest: f32| (cx.shown(role, channel) - rest).abs() > 0.02;
        travelled += u32::from(
            away(Role::FadeInUp, Y, 0.0) || away(Role::SlideIn, X, 0.0) || away(Role::ZoomIn, Channel::ScaleX, 1.0),
        );
        for (fade, role) in fades.iter_mut().zip(ENTRANCES) {
            let opacity = cx.shown(role, Channel::Opacity);
            fade.see(cx, opacity > 0.02 && opacity < 0.998);
        }
        false
    })
    .await;
    cx.frames(LATENCY).await;
    let moved = (stage_top(cx) - top).abs();
    out.check(
        "the entrance cards were mounted again",
        moved > 4.0,
        round(moved),
    );
    out.check("entrances do not travel", travelled <= 1, travelled);
    for (name, fade) in ENTRANCE_NAMES.into_iter().zip(fades) {
        out.check(format!("{name} fades in"), fade.animated(), fade.frames);
    }
    entrances_at_rest(cx, out);

    stage::set_items(DEFAULT_ITEMS - 1);
    cx.flush();
    let (mut leaves, mut strayed) = (Between::default(), 0.0_f32);
    cx.until(1.0, |cx| {
        let (mut opacity, mut left) = (0.0_f32, false);
        cx.snapshot(|s| {
            for ghost in &s.ghosts {
                left = true;
                opacity = opacity.max(ghost.opacity);
                strayed = strayed.max(ghost.translate_x.abs().max(ghost.translate_y.abs()));
                strayed = strayed.max((ghost.scale_x - 1.0).abs() * 100.0);
            }
        });
        // The bounds of an entrance, seen from the other end.
        leaves.see(cx, left && opacity > 0.002 && opacity < 0.98);
        false
    })
    .await;
    out.check("a removed row fades out", leaves.animated(), leaves.frames);
    out.check("a removed row does not travel", strayed <= REST, round(strayed));
    out.check("the removed row is gone afterwards", cx.snapshot(|s| s.ghosts.is_empty()), json!(null));
    stage::set_items(DEFAULT_ITEMS);
    cx.flush();
    cx.settle(3.0).await;

    cx.throw(Role::Pan, (70.0, 0.0), (900.0, 0.0), 4).await;
    cx.frames(LATENCY + 1).await;
    out.near("a flick lands on its detent at once", cx.shown(Role::Pan, X), 120.0, REST);

    let height = |cx: &Cx| cx.view(Role::Flip).map_or(f32::NAN, |v| v.shown.height);
    let old = height(cx);
    let grown = old + FLIP_HEIGHTS.1 - FLIP_HEIGHTS.0;
    stage::set_expanded(true);
    cx.flush();
    cx.frames(LATENCY + 1).await;
    out.near("a layout change lands at once", height(cx), grown, REST);

    cx.send(Command::ReduceMotion(Some(false)));
    cx.frame().await;
    stage::set_expanded(false);
    cx.flush();
    let mut between = Between::default();
    cx.until(1.0, |cx| {
        between.see(cx, height(cx) > old + 2.0 && height(cx) < grown - 2.0);
        false
    })
    .await;
    out.check("motion returns when the preference is cleared", between.animated(), between.frames);
}

async fn viewport(cx: &Cx, out: &mut Outcome) {
    let columns = |cx: &Cx| {
        let cells: Vec<_> = (0..4).filter_map(|i| cx.view(Role::Cell(i))).collect();
        let grid = cx.view(Role::Grid).map_or(0.0, |v| v.width);
        let inside = cells.iter().all(|c| c.width > 0.0 && c.x >= -REST && c.x + c.width <= grid + REST);
        let first = cells.first().map_or(f32::NAN, |c| c.y);
        (cells.iter().filter(|c| (c.y - first).abs() <= REST).count(), cells.len() == 4 && inside, grid)
    };
    let (own, _, own_grid) = columns(cx);
    let mut sizes = [((375.0, 812.0), 2), ((834.0, 1194.0), 4)];
    // The last size must not look like the real window, or staying at it would pass for returning.
    if own == 4 {
        sizes.reverse();
    }
    for (size, want) in sizes {
        cx.send(Command::Viewport(Some(size)));
        cx.frames(LATENCY).await;
        let settled = cx.settle(4.0).await;
        let (count, inside, grid) = columns(cx);
        out.check(
            format!("{} pt wide: {want} columns that fit", size.0),
            settled && count == want && inside && grid <= size.0,
            json!({ "columns": count, "grid_width": round(grid), "inside": inside }),
        );
    }
    cx.send(Command::Viewport(None));
    cx.frames(LATENCY).await;
    cx.settle(4.0).await;
    let (back, inside, grid) = columns(cx);
    out.check(
        "the real window's layout returns",
        back == own && inside && (grid - own_grid).abs() <= REST,
        json!({ "columns": back, "grid_width": round(grid), "own_grid_width": round(own_grid) }),
    );
}

async fn ghosts(cx: &Cx, out: &mut Outcome) {
    let before = cx.snapshot(|s| s.mounted_views);
    let mut peak = 0;
    for round in 0..6 {
        stage::set_items(DEFAULT_ITEMS + 2);
        cx.flush();
        cx.until(0.15, |_| false).await;
        stage::set_items(DEFAULT_ITEMS - 1);
        cx.flush();
        // Some rounds add the rows back while the old ones are still leaving.
        cx.until(if round % 2 == 0 { 0.05 } else { 0.4 }, |cx| {
            peak = peak.max(cx.snapshot(|s| s.ghosts.len()));
            false
        })
        .await;
    }
    stage::set_items(DEFAULT_ITEMS);
    cx.flush();
    let settled = cx.settle(5.0).await;
    let (after, left, tracks) = cx.snapshot(|s| (s.mounted_views, s.ghosts.len(), s.active_tracks));
    out.measure("ghost_peak", peak);
    out.check("no leaving view is kept", settled && left == 0 && tracks == 0, json!({ "ghosts": left, "tracks": tracks }));
    out.check("the views are the ones the tree has", after == before, json!({ "before": before, "after": after }));
    out.check("removed rows stay on screen to leave", peak > 0, peak);
}

async fn idle(cx: &Cx, out: &mut Outcome) {
    // Hosts keep the loop awake briefly after input.
    cx.until(1.0, |_| false).await;
    let start = motion_probe::counters().loop_frames;
    let (mut frames, mut awake) = (0_u32, 0_u32);
    cx.until(1.0, |cx| {
        frames += 1;
        awake += u32::from(cx.snapshot(|s| s.loop_running || !s.engine_idle));
        false
    })
    .await;
    let asked = motion_probe::counters().loop_frames - start;
    out.check("an idle app asks for no frames", asked == 0 && awake == 0, json!({ "loop_frames": asked, "awake_frames": awake, "of": frames }));

    let start = motion_probe::counters().loop_frames;
    cx.pan(Role::Pan, PanPhase::Began, (0.0, 0.0), (0.0, 0.0));
    cx.pan(Role::Pan, PanPhase::Changed, (20.0, 0.0), (0.0, 0.0));
    let mut waited = 0;
    let woke = cx
        .until(0.5, |cx| {
            waited += 1;
            (cx.shown(Role::Pan, X) - 20.0).abs() <= REST
        })
        .await;
    out.check("a gesture alone wakes it", woke && waited <= 4, json!({ "frames": waited }));
    cx.pan(Role::Pan, PanPhase::Ended, (20.0, 0.0), (0.0, 0.0));
    // What was zero above must be able to be something else.
    let seen = cx
        .until(2.0, |cx| cx.snapshot(|s| s.loop_running && !s.engine_idle))
        .await;
    let asked = motion_probe::counters().loop_frames - start;
    out.check("frames asked for are counted", asked > 0, asked);
    out.check("the loop is seen running while the card moves", seen, seen);
    cx.settle(4.0).await;
}

async fn stress(cx: &Cx, out: &mut Outcome) {
    const GESTURES: u32 = 40;
    // A fixed sequence, so a failure happens again.
    let mut seed = 0x2545_F491_u32;
    let mut next = |span: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % span
    };
    let mut furthest = 0.0_f32;
    let mut lost = false;
    let mut moved = 0_u32;
    for _ in 0..GESTURES {
        let role = if next(3) == 0 { Role::PanXy } else { Role::Pan };
        let to = (next(400) as f32 - 200.0, next(120) as f32 - 60.0);
        let speed = (next(3000) as f32 - 1500.0, next(1000) as f32 - 500.0);
        let from = cx.shown(role, X);
        cx.throw(role, to, speed, 2 + next(5) as usize).await;
        moved += u32::from((cx.shown(role, X) - from).abs() > 10.0);
        for _ in 0..next(12) {
            cx.frame().await;
            let x = cx.shown(role, X);
            furthest = furthest.max(x.abs());
            lost |= !x.is_finite();
        }
    }
    out.measure("gestures", GESTURES);
    out.measure("furthest", round(furthest));
    // Not all of them: some end near where they began, and a card caught in flight can travel back.
    out.check(
        "the drags move the cards",
        moved >= GESTURES / 2,
        json!({ "moved": moved, "of": GESTURES }),
    );
    out.check(
        "no card is lost or leaves the screen",
        !lost && furthest < 400.0,
        round(furthest),
    );
    let settled = cx.settle(5.0).await;
    let rest = (cx.shown(Role::Pan, X), cx.shown(Role::PanXy, X), cx.shown(Role::PanXy, Y));
    out.check(
        "every card rests on a detent",
        settled && on_detent(rest.0, &PAN_DETENTS) && on_detent(rest.1, &XY_DETENTS.0) && on_detent(rest.2, &XY_DETENTS.1),
        json!([round(rest.0), round(rest.1), round(rest.2)]),
    );
}

async fn long_running(cx: &Cx, out: &mut Outcome) {
    const SECONDS: f64 = 20.0;
    /// Growth allowed after the first quarter of the run.
    const GROWTH: u64 = 8 * 1024 * 1024;
    let start = cx.now();
    let (mut side, mut turns, mut reached, mut warm) = (110.0_f32, 0_u32, 0_u32, None);
    while cx.now() - start < SECONDS {
        cx.throw(Role::Pan, (side, 0.0), (side * 6.0, 0.0), 6).await;
        turns += 1;
        if turns % 4 == 0 {
            stage::set_expanded(turns % 8 == 0);
            cx.flush();
        }
        cx.until(0.25, |_| false).await;
        // From one side to the other and back: half way across is far from where a turn started.
        reached += u32::from(cx.shown(Role::Pan, X) * side.signum() > 60.0);
        side = -side;
        if warm.is_none() && cx.now() - start > SECONDS / 4.0 {
            warm = cx.snapshot(|s| s.memory_bytes);
        }
    }
    let settled = cx.settle(5.0).await;
    let (tracks, end) = cx.snapshot(|s| (s.active_tracks, s.memory_bytes));
    out.measure("turns", turns);
    out.check(
        "every throw takes the card to its side",
        turns > 0 && reached == turns,
        json!({ "reached": reached, "of": turns }),
    );
    out.check("everything comes to rest", settled && tracks == 0, tracks);
    let rest = cx.shown(Role::Pan, X);
    out.check("the card rests on a detent", on_detent(rest, &PAN_DETENTS), round(rest));
    if let Some((warm, end)) = warm.zip(end) {
        let grown = end.saturating_sub(warm);
        out.check("memory does not keep growing", grown < GROWTH, json!({ "after_5s": warm, "end": end }));
    } else {
        out.measure("memory", "not measured: this host does not report it");
    }
}
