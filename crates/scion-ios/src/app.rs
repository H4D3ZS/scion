//! Pure-Rust UIKit application & `UIScene` bootstrap (`run_ios_app`), `ScionAppDelegate`,
//! `ScionSceneDelegate`, and `ScionRootViewController`.

use std::cell::RefCell;
#[cfg(debug_assertions)]
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::CGSize;
use objc2_foundation::{
    NSDictionary, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSSet, NSString,
    NSUserActivity,
};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::{
    UIAccessibilityIsReduceMotionEnabled, UIApplication, UIApplicationDelegate,
    UIApplicationLaunchOptionsKey, UIColor, UINavigationController, UIOpenURLContext, UIScene,
    UISceneConfiguration, UISceneConnectionOptions, UISceneDelegate, UISceneSession,
    UIStatusBarStyle, UITraitCollection, UIView, UIViewController, UIWindow, UIWindowScene,
    UIWindowSceneDelegate,
};
use scion_core::{EventPayload, HandlerId, LifecycleEvent, Runtime};
use scion_layout::{GlyphRunCache, LayoutEngine};

use crate::common::EventQueue;
use crate::measure::IosTextMeasurer;
use crate::mounter::IosMounter;
use crate::observers::{ScionNotificationObserver, read_viewport_from_window};
use scion_core::ingress::{HostCell, Ingress, IngressSink};

#[cfg(feature = "motion-acceptance")]
mod probe;
#[cfg(scion_capture)]
pub mod capture;

#[cfg(debug_assertions)]
fn log_to_ios_console(message: &str) {
    unsafe extern "C" {
        fn NSLog(format: &NSString, ...);
    }
    let fmt = NSString::from_str("%@");
    let body = NSString::from_str(message);
    // SAFETY: `NSLog` accepts valid `NSString` pointers matching `%@`.
    unsafe {
        NSLog(&fmt, &*body);
    }
}

/// Says once per process, in debug builds, that iOS does nothing for `what`.
pub(crate) fn log_unsupported_once(what: &str) {
    #[cfg(debug_assertions)]
    {
        thread_local! {
            static LOGGED: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
        }
        if LOGGED.with(|logged| logged.borrow_mut().insert(what.to_owned())) {
            log_to_ios_console(&format!("[scion] not supported on iOS, ignored: {what}"));
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = what;
}

pub(crate) type AppBuilder = std::rc::Rc<dyn Fn(&mut Runtime)>;

struct IosAppState {
    #[cfg(feature = "ota")]
    guest: Option<scion_ota::OtaSession>,
    runtime: Runtime,
    layout: LayoutEngine,
    measurer: IosTextMeasurer,
    glyphs: GlyphRunCache,
    mounter: IosMounter,
    events: EventQueue,
    window: Retained<UIWindow>,
    /// The view the mounter fills: the root controller's view, or an embedding controller's.
    root_view: Retained<UIView>,
    _observer: Retained<ScionNotificationObserver>,
    keyboard_height: f32,
    /// Presentation-timestamp clock: drift-free whole-ms steps at any refresh rate.
    frame_clock: scion_core::display::FrameClock,
    /// Rust-driven physics engine stepped once per vsync; emits a per-frame layer-mutation batch.
    motion_engine: scion_core::MotionEngine,
    /// Adaptive clock feeding clamped `dt` to [`Self::motion_engine`]; reset across idle pauses.
    motion_clock: scion_core::MotionClock,
    /// Exits that outlive a rebuild of the tree they were declared in.
    exits: scion_core::ExitPool,
    /// Whether the tree was replaced since the last flush, so its motion must be posed on mount.
    replaced: bool,
    /// Whether a flush left the bars, the sheet and the appearance of UIKit's own views for later, because input
    /// was still waiting ([`Self::settle_native`]).
    unsettled: bool,
    /// Retained ProMotion-paced vsync run loop; kept alive for the app's lifetime.
    _display_link: Option<Retained<CADisplayLink>>,
    _display_target: Option<Retained<ScionDisplayLinkTarget>>,
    /// Root builder, kept so `scion_layout::lifecycle::request_rebuild` can re-run it.
    builder: Option<AppBuilder>,
    /// Time of the latest native input (`CACurrentMediaTime`), for pacing.
    last_input_s: f64,
    /// Frame telemetry, perf HUD and tap-to-inspect (debug / `devtools` builds).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    devtools: crate::devtools::IosDevtools,
}

impl Drop for IosAppState {
    fn drop(&mut self) {
        // The run loop retains the link until it is invalidated.
        if let Some(link) = &self._display_link {
            link.invalidate();
        }
    }
}

impl IosAppState {
    /// Tears down every mounted view and re-runs the root builder on the successor of the runtime,
    /// which keeps the state of the app when it is only the appearance that switched.
    fn rebuild(&mut self) {
        self.rebuild_with(false);
    }

    /// [`Self::rebuild`]; with `preserve` (a `scion dev` token patch) the keyed state of the old
    /// runtime is restored into the fresh one before its first flush.
    #[cfg_attr(not(scion_hot), allow(unused_variables))]
    fn rebuild_with(&mut self, preserve: bool) {
        let Some(builder) = self.builder.clone() else {
            return;
        };
        // Collect what the mounted tree registered before the build below queues the next tree's
        // requests under the same node ids.
        self.drain_motion_requests();
        let mut fresh = self.runtime.successor();
        run_tasks_in_background(&fresh);
        crate::hook_bus::begin_runtime();
        builder(&mut fresh);
        #[cfg(scion_hot)]
        if preserve {
            let snapshot = self.runtime.hot_snapshot();
            let _ = fresh.hot_restore(&snapshot);
            self.runtime.hot_teardown();
        }
        // Same tree (a theme switch): keep every native view, the layout engine and the mounter's
        // tracking, and let the next flush patch only what changed.
        if fresh.adopt_mounted_from(&self.runtime) {
            scion_layout::motion::retain_restyles();
            self.runtime = fresh;
            self.events = EventQueue::new();
            // The mounted views keep only what the new build registered on them.
            self.mounter.clear_motion_registrations();
            self.drain_motion_requests();
            self.mounter.drop_unregistered_pans();
            return;
        }
        // The tree is replaced: exiting views are handed over under ids the new tree cannot
        // reissue, the rest are destroyed, and what was registered for the old ids is dropped.
        let (exits, transitions) = self.mounter.motion_registrations();
        let teardown = self.exits.begin(&self.runtime, &fresh, exits, transitions, &mut self.motion_engine);
        self.mounter.clear_motion_state();
        drop(crate::mounter::motion::drain_pan_samples());
        drop(crate::mounter::motion::drain_zoom_inputs());
        drop(crate::mounter::motion::drain_scroll_samples());
        self.mounter.apply_ops(&teardown, &self.runtime);
        // Events the old views raised name handlers whose ids the new tree reissues.
        APP_STATE.with(|cell| cell.ingress(Ingress::forget_tree_input));
        self.replaced = true;
        // The new tree's motions (entrances, shaders) were queued by the build above.
        let queued = scion_layout::motion::drain();
        self.mounter.forget_tracking();
        queued.into_iter().for_each(scion_layout::motion::enqueue);
        self.runtime = fresh;
        self.layout = LayoutEngine::new();
        self.events = EventQueue::new();
    }

    fn flush_all(&mut self, log_tap_timing: bool) {
        // What a callback that comes back in is reported against; ops and motions name themselves.
        scion_core::ingress::set_applying("Flush");
        self.flush_all_inner(log_tap_timing);
        scion_core::ingress::set_applying("");
    }

    fn flush_all_inner(&mut self, log_tap_timing: bool) {
        #[cfg(debug_assertions)]
        let t_start = Instant::now();
        // `scion dev` messages are applied here, between frames.
        #[cfg(scion_hot)]
        if scion_core::devtools::hot_pending() {
            self.pump_hot();
        }

        #[cfg(feature = "ota")]
        if let Some(guest) = self.guest.as_mut() {
            #[cfg(any(debug_assertions, feature = "devtools"))]
            scion_core::devtools::record_wasm(guest.memory_bytes() as u64, guest.peak_fuel_used());
            let vp = self.runtime.viewport();
            if let Ok(ops) = guest.on_viewport(&vp) {
                self.mounter.apply_guest_frame(&ops, vp);
            }
            for event in self.events.drain_all() {
                if let Ok(ops) = guest.dispatch_event(event.handler_id, event.payload) {
                    self.mounter.apply_guest_frame(&ops, vp);
                }
            }
            // Network results for the guest's `scion::net` requests.
            if let Ok(ops) = guest.pump_net()
                && !ops.is_empty()
            {
                self.mounter.apply_guest_frame(&ops, vp);
            }
            return;
        }
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let state_timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::RustState);
        // First of all: what an earlier sign-out owes is cleared before anybody can have typed.
        scion_platform::storage::owed::finish();
        // Events go to the tree they came from, before a rebuild replaces it. One of them may be what
        // asks for the rebuild, and then the new tree shows in this flush.
        self.events.flush_into(&mut self.runtime);
        if scion_layout::lifecycle::take_rebuild_request() {
            self.rebuild();
        }
        follow_appearance(self.runtime.viewport().dark_mode);
        // Deliver any background-task completions (async catalog/order loads) queued in the
        // thread-safe inbox before computing the frame, so their results land in this same flush
        // — parity with the Android bridge, which drains before every batch.
        let _ = self.runtime.drain_inbox();
        let mut ops = self.runtime.flush_mutations();

        #[cfg(debug_assertions)]
        let t_after_dispatch = Instant::now();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let _ = state_timer.stop();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let layout_timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::TaffyLayout);

        if self.runtime.is_layout_dirty() || !ops.is_empty() {
            scion_layout::register_fonts(&ops, &mut self.glyphs.wrap(&mut self.measurer));
            self.glyphs
                .set_font_scale(self.runtime.viewport().font_scale);
            let layout_ops = self
                .layout
                .compute(&mut self.runtime, &mut self.glyphs.wrap(&mut self.measurer));
            ops.extend(layout_ops);
        }

        #[cfg(debug_assertions)]
        let t_after_layout = Instant::now();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let _ = layout_timer.stop();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let mount_timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::NativeMount);

        if !ops.is_empty() {
            self.motion_engine.reconcile(&mut ops);
            self.mounter.apply_ops(&ops, &self.runtime);
            // Nothing may go on moving a view that is gone: an endless motion would keep the display
            // link running for good. One that plays its exit finishes what it is doing.
            for op in &ops {
                if let scion_core::MutationOp::DestroyView { id } = op
                    && !self.mounter.plays_exit(*id)
                {
                    self.motion_engine.stop_node(*id);
                }
            }
        }
        if std::mem::take(&mut self.replaced) {
            self.place_motion();
        }
        // Kinetic motion (pops, rolls, entrances, swipe / parallax attachments) plays after the
        // frame's ops, outside the animation-disabled mount transaction.
        self.mounter.apply_motions(&self.runtime, &mut self.motion_engine);
        self.unsettled = true;
        self.settle_native();
        // Pose what this flush started in the same commit: waiting for the next vsync would show an
        // entrance at its end pose, or a moved view at its new place, for one frame.
        self.drain_motion_requests();
        if !self.motion_engine.is_idle() {
            self.step_motion(0.0);
        }
        #[cfg(any(debug_assertions, feature = "devtools"))]
        {
            let _ = mount_timer.stop();
            scion_core::devtools::record_ops(&ops, self.mounter.mounted_view_count());
            scion_core::devtools::stream_ops(scion_core::devtools::FRAMES.latest_frame() + 1, &ops);
        }

        self.pace();
        crate::brownfield::forward_host_events();

        #[cfg(debug_assertions)]
        if log_tap_timing {
            let t_end = Instant::now();
            let dispatch_us = t_after_dispatch.duration_since(t_start).as_micros();
            let layout_us = t_after_layout.duration_since(t_after_dispatch).as_micros();
            let mount_us = t_end.duration_since(t_after_layout).as_micros();
            let total_us = t_end.duration_since(t_start).as_micros();
            let msg = format!(
                "[scion-ios] tap->paint: dispatch={dispatch_us}µs layout={layout_us}µs mount={mount_us}µs total={total_us}µs"
            );
            eprintln!("{msg}");
            log_to_ios_console(&msg);
        }
        #[cfg(not(debug_assertions))]
        let _ = log_tap_timing;
    }

    /// Brings what UIKit draws in line with the arena: bars, the sheet, and light or dark. With input still waiting (a
    /// swipe that closed a sheet, a tab) the arena does not have the app's answer to it yet, so this waits too. That
    /// input need not lead to another flush: a viewport that UIKit reported and that did not change does not. So it is
    /// tried again after every delivery, and on every frame.
    fn settle_native(&mut self) {
        if self.unsettled && !APP_STATE.with(HostCell::pending) {
            self.unsettled = false;
            self.mounter.settle_native(&self.runtime);
        }
    }

    /// Drives [`VirtualClock`](scion_core::VirtualClock)-based timers, debouncers, and spring
    /// transition clocks from the ProMotion `CADisplayLink`. Advances deterministic virtual time
    /// by the real inter-frame delta only when timers are pending, so an idle UI stays at zero
    /// per-frame Rust cost (no wasted flush when nothing is scheduled).
    fn on_vsync(&mut self, timestamp_s: f64, target_s: f64) {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        self.devtools.on_vsync(timestamp_s, target_s);
        // Only the telemetry recorder reads the frame's own timestamp; the clocks run off
        // `target_s`, so without DevTools it is unused.
        #[cfg(not(any(debug_assertions, feature = "devtools")))]
        let _ = timestamp_s;
        // Clocks advance on the presentation timestamp of the frame being prepared.
        self.advance_vsync(target_s);
        self.settle_native();
        // Drain builder-enqueued motion requests (`.entering`/`.exiting`/`.layout_transition`) into
        // the engine, then step the engine on the same vsync and mutate layers directly. An idle
        // engine makes the step a no-op (zero per-frame cost); the clock re-bases `dt` on resume.
        self.drain_motion_requests();
        self.drain_gesture_motion();
        if self.motion_engine.is_idle() {
            self.motion_clock.reset();
        } else {
            let dt = self.motion_clock.tick(target_s);
            self.step_motion(dt);
        }
        #[cfg(feature = "motion-acceptance")]
        scion_core::motion_probe::count(|c| c.loop_frames += 1);
        #[cfg(any(debug_assertions, feature = "devtools"))]
        self.devtools.after_vsync(&self.runtime, &self.mounter, timestamp_s);
        self.pace();
    }

    /// Steps the engine by `dt` seconds, writes the result to the views and frees every ghost whose
    /// exit finished.
    fn step_motion(&mut self, dt: f32) {
        #[cfg(feature = "motion-acceptance")]
        let started = std::time::Instant::now();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::MotionStep);
        let batch = self.motion_engine.step(dt);
        self.mounter.apply_motion_batch(batch);
        #[cfg(any(debug_assertions, feature = "devtools"))]
        timer.stop();
        #[cfg(feature = "motion-acceptance")]
        probe::record_batch(batch, started.elapsed());
        let settled = self.motion_engine.take_completed_exits();
        for ghost in self.exits.release(settled, &mut self.motion_engine) {
            self.mounter.remove_ghost(ghost);
        }
        if self.runtime.end_plays(self.motion_engine.take_ended()) {
            self.flush_all(false);
        }
    }

    /// What the display link must do now: tick at the panel maximum while timers, async work,
    /// deferred events or recent input are live; idle otherwise (LTPO panels drop to their floor).
    fn demand(&self) -> scion_core::display::Demand {
        use scion_core::display::Demand;
        let input_recent = objc2_quartz_core::CACurrentMediaTime() - self.last_input_s < INPUT_GRACE_S;
        let deferred = APP_STATE.with(HostCell::pending);
        #[cfg(feature = "ota")]
        if self.guest.as_ref().is_some_and(scion_ota::OtaSession::clock_pending) {
            return Demand::Interactive;
        }
        if self.runtime.clock().pending_count() > 0
            || self.runtime.pending_tasks() > 0
            || self.runtime.pending_restyles() > 0
            || scion_layout::lifecycle::rebuild_requested()
            || deferred
            || self.unsettled
            || input_recent
            || !self.motion_engine.is_idle()
            || scion_core::pending_requests() > 0
            || crate::mounter::motion::has_gesture_samples()
        {
            return Demand::Interactive;
        }
        #[cfg(any(debug_assertions, feature = "devtools"))]
        if scion_core::devtools::overlay_visible() || scion_core::devtools::has_clients() {
            return Demand::Ambient;
        }
        Demand::Idle
    }

    /// Applies [`Self::demand`] to the display link.
    fn pace(&mut self) {
        let demand = self.demand();
        if let Some(link) = &self._display_link {
            let running = crate::pacing::apply(link, demand);
            if !running {
                // Resume measures intervals from the next tick, not across the pause. The frame
                // that settles the last motion pauses the link, so no idle tick resets its clock.
                if self.runtime.lifecycle_state() == Some(LifecycleEvent::Background) {
                    self.frame_clock.reset();
                } else {
                    self.frame_clock.rest(std::time::Instant::now());
                }
                self.motion_clock.reset();
            }
        }
    }

    /// The time that passed while the display link was paused, before anything looks at the clock or sets a timer. No timer is
    /// waiting then, or the link would run.
    fn catch_up(&mut self) {
        let rested = self.frame_clock.wake(std::time::Instant::now());
        if rested > 0 {
            self.runtime.advance_clock(rested);
        }
    }

    /// Re-reads the panel ceiling and Low Power Mode, then re-paces.
    fn refresh_display(&mut self, mtm: MainThreadMarker) {
        crate::pacing::refresh_caps(&self.window, mtm);
        crate::mounter::shader::repace();
        if let Some(link) = &self._display_link {
            // Force the new range on the next apply.
            link.setPreferredFrameRateRange(CAFrameRateRange { minimum: 0.0, maximum: 0.0, preferred: 0.0 });
        }
        self.pace();
    }

    /// Puts the motion a replaced tree carried over onto the views just mounted: ghosts into their
    /// new parents, then every live track at its current value, so nothing shows at rest for a
    /// frame before the display link steps it.
    fn place_motion(&mut self) {
        let placed = self.exits.finish(&self.runtime, &mut self.motion_engine, true);
        self.mounter.apply_ops(&placed, &self.runtime);
        self.drain_motion_requests();
        self.mounter.apply_motion_batch(&self.motion_engine.snapshot());
    }

    /// Drains the thread-local [`scion_core::MotionRequest`] queue produced by the
    /// `.entering`/`.exiting`/`.layout_transition` builder modifiers and starts engine tracks.
    ///
    /// Entrances play exactly once per (re-)mount: only nodes whose view was created this flush
    /// (reported by [`IosMounter::take_newly_created`]) start. Exits and layout transitions are
    /// registered with the mounter until the tree is replaced or the node moves, and those it
    /// recorded while applying the flush start here too.
    fn drain_motion_requests(&mut self) {
        let newly = self.mounter.take_newly_created();
        let mut write_now = false;
        for req in scion_core::drain_requests() {
            match req {
                scion_core::MotionRequest::Enter { node, preset } => {
                    // Entrances play exactly once per (re-)mount.
                    if !newly.contains(&node) {
                        continue;
                    }
                    let size = self.mounter.node_size(node).unwrap_or((0.0, 0.0));
                    self.motion_engine.enter(node, &preset, size);
                }
                // Register the exit / FLIP policy; the mounter consults it at destroy / SetFrame.
                scion_core::MotionRequest::Exit { node, preset } => self.mounter.register_exit(node, preset),
                scion_core::MotionRequest::LayoutTransition { node, spring } => {
                    self.mounter.register_layout_transition(node, spring);
                }
                scion_core::MotionRequest::NoLayoutTransition { node } => {
                    self.mounter.drop_layout_transition(node);
                    // The view stands where it was already, for a glide that does not come now.
                    self.motion_engine.land_flip(node);
                    write_now = true;
                }
                scion_core::MotionRequest::Nudge { node, dx, dy } => self.motion_engine.nudge(node, dx, dy),
                scion_core::MotionRequest::LetGo { node } => self.motion_engine.let_go(node),
                // Attach the native pan recognizer / arm the scroll delegate.
                scion_core::MotionRequest::PanMotion { node, config } => self.mounter.attach_pan_motion(node, config),
                scion_core::MotionRequest::ZoomMotion { node, config } => self.mounter.attach_zoom_motion(node, config),
                scion_core::MotionRequest::ScrollMotion { node, binding } => self.mounter.register_scroll_motion(node, binding),
                scion_core::MotionRequest::Play(play) => {
                    for node in play.nodes() {
                        let mounter = &self.mounter;
                        self.motion_engine.take_back(node, |id| mounter.halt_platform_motion(id));
                    }
                    self.motion_engine.play(play);
                }
                scion_core::MotionRequest::Cancel(id) => self.motion_engine.cancel(id),
                scion_core::MotionRequest::Finish(id) => self.motion_engine.finish(id),
            }
        }
        // Start exit tracks for ghosts the mounter rescued from this flush's teardown.
        for (ghost, preset, (w, h), opacity) in self.mounter.take_pending_ghost_exits() {
            let plan = preset.resolve(w, h).with_opacity(opacity);
            // As when its whole tree is replaced: it fades where it is, so that something says that it went.
            let plan = if self.motion_engine.reduce_motion_active() { plan.in_place(opacity) } else { plan };
            for track in &plan.tracks {
                self.motion_engine.start_exit(
                    ghost,
                    track.channel,
                    track.from,
                    0.0,
                    track.to,
                    plan.driver.clone(),
                    plan.priority,
                );
            }
        }
        // Launch FLIP play-backs: spring every inverted channel back to identity.
        for (node, inv, spring) in self.mounter.take_pending_flips() {
            self.motion_engine.start_flip(node, inv, spring);
            let Some(after) = self.runtime.get_node(node).and_then(|node| node.frame) else { continue };
            let before = self.runtime.frame_before(node).unwrap_or(after);
            if (before.width, before.height) != (after.width, after.height) {
                let items = scion_core::shape_items(&self.runtime, node, |id| self.mounter.has_layout_transition(id));
                self.motion_engine.keep_shapes(node, before, after, &items);
                write_now = true;
            }
        }
        if write_now {
            // What the mounter wrote to a view for a transition is not what the engine says, or not for all of it: a box shows
            // its old size, and what is in it has to go with that. So it is written before anything is drawn.
            let placed = self.motion_engine.step(0.0).clone();
            self.mounter.apply_motion_batch(&placed);
        }
    }

    /// Drains the deferred pan / scroll gesture samples (pushed by the native recognizer and
    /// scroll delegate on the UI thread) and drives the engine: a drag sets the live offset as an
    /// immediate, touch-down interrupts in-flight springs, release hands off to spring/decay, and
    /// a scroll offset drives its binding's derived channels. Called on the display-link tick.
    fn drain_gesture_motion(&mut self) {
        // Whether an `.on_pan(..)` heard of a drag, which may have changed anything.
        let mut told = false;
        for s in crate::mounter::motion::drain_pan_samples() {
            let node = scion_core::node_id_from_u64(s.node);
            let Some(cfg) = self.mounter.pan_config(node) else {
                continue;
            };
            let phase = match s.phase {
                crate::mounter::motion::PanPhase::Began => scion_core::PanPhase::Began,
                crate::mounter::motion::PanPhase::Changed => scion_core::PanPhase::Changed,
                crate::mounter::motion::PanPhase::Ended => scion_core::PanPhase::Ended,
                crate::mounter::motion::PanPhase::Cancelled => scion_core::PanPhase::Cancelled,
            };
            let sample = scion_core::PanSample { node, phase, tx: s.tx, ty: s.ty, vx: s.vx, vy: s.vy };
            // An effect the platform is still playing would go on over the finger.
            let mounter = &self.mounter;
            self.motion_engine.take_back(node, |id| mounter.halt_platform_motion(id));
            self.motion_engine.apply_pan_sample(sample, &cfg);
            told |= self.runtime.dispatch_pan(&sample);
        }

        for input in crate::mounter::motion::drain_zoom_inputs() {
            let node = input.node();
            let (Some(config), Some(size)) = (self.mounter.zoom_config(node), self.mounter.node_size(node)) else {
                continue;
            };
            let mounter = &self.mounter;
            self.motion_engine.take_back(node, |id| mounter.halt_platform_motion(id));
            self.motion_engine.apply_zoom_input(input, config, size);
        }

        for s in crate::mounter::motion::drain_scroll_samples() {
            let node = scion_core::node_id_from_u64(s.node);
            let Some(binding) = self.mounter.scroll_binding(node) else {
                continue;
            };
            for one in binding.each() {
                let mounter = &self.mounter;
                self.motion_engine.take_back(one.target, |id| mounter.halt_platform_motion(id));
            }
            self.motion_engine.apply_scroll_offset(&binding, s.x, s.y);
        }
        if told {
            self.flush_all(false);
        }
    }

    fn advance_vsync(&mut self, presented_s: f64) {
        let dt_ms = self.frame_clock.advance((presented_s * 1e9) as u64);
        #[cfg(feature = "ota")]
        if let Some(guest) = self.guest.as_mut() {
            if dt_ms > 0
                && guest.clock_pending()
                && let Ok(ops) = guest.advance_clock(dt_ms)
                && !ops.is_empty()
            {
                let viewport = self.runtime.viewport();
                self.mounter.apply_guest_frame(&ops, viewport);
            }
            return;
        }
        // Async completions (product/order loads) render within one frame of arriving, instead of
        // sitting on "Loading…" until an unrelated tap happens to trigger a flush.
        if self.runtime.pending_tasks() > 0 {
            self.flush_all(false);
        }
        if self.runtime.pending_restyles() > 0 || scion_layout::lifecycle::rebuild_requested() {
            self.flush_all(false);
        }
        if dt_ms == 0 {
            return;
        }
        // The time goes on without a timer, too: somebody may ask how long something has been.
        let waits = self.runtime.clock().pending_count() > 0;
        let fired = self.runtime.advance_clock(dt_ms);
        if waits && (!fired.is_empty() || self.runtime.is_layout_dirty()) {
            self.flush_all(false);
        }
    }

    /// The keyboard's height, kept for every later viewport read.
    fn apply_keyboard_height(&mut self, keyboard_height: f32) {
        self.keyboard_height = keyboard_height;
        let mut vp = self.runtime.host_viewport();
        vp.keyboard_height = keyboard_height;
        self.runtime.set_viewport(vp);
    }

    /// The system font scale (Dynamic Type).
    fn apply_font_scale(&mut self, font_scale: f32) {
        let mut vp = self.runtime.host_viewport();
        vp.font_scale = font_scale;
        self.runtime.set_viewport(vp);
        self.rebuild_if_restyled();
    }

    /// Asks for a new tree when the colors and sizes this one was built with are not the right ones any more.
    fn rebuild_if_restyled(&self) {
        if self.runtime.needs_restyle() {
            scion_layout::lifecycle::request_rebuild();
        }
    }

    /// An application lifecycle event; `true` when the runtime wants a flush.
    fn apply_lifecycle(&mut self, event: LifecycleEvent) -> bool {
        if event == LifecycleEvent::LowMemory {
            self.glyphs.clear();
        }
        // The system ends the largest app in the background first.
        if matches!(event, LifecycleEvent::LowMemory | LifecycleEvent::Background) {
            crate::images::let_go();
            self.layout.give_back();
        }
        // No frames run in the background: measure from the first one back.
        if event == LifecycleEvent::Background {
            self.frame_clock.reset();
            self.motion_clock.reset();
            crate::mounter::motion::keep_drag_edges();
        }
        #[cfg(feature = "ota")]
        if let Some(guest) = self.guest.as_mut() {
            if let Ok(ops) = guest.on_lifecycle(event) {
                let viewport = self.runtime.viewport();
                self.mounter.apply_guest_frame(&ops, viewport);
            }
            return false;
        }
        // The app first, then the plugins, and neither for a repeat.
        let told = self.runtime.dispatch_lifecycle(event);
        if told {
            scion_platform::plugin_bridge::lifecycle(event);
        }
        // The appearance may have changed while the app was away.
        if event == LifecycleEvent::Foreground
            && let Some(mtm) = MainThreadMarker::new()
        {
            self.sync_viewport_and_flush(mtm, None);
        }
        told
    }

    fn sync_viewport_and_flush(
        &mut self,
        mtm: MainThreadMarker,
        override_size: Option<(f32, f32)>,
    ) {
        let root_view = self.root_view.clone();
        let mut next =
            read_viewport_from_window(&self.window, &root_view, self.keyboard_height, mtm);
        if let Some((w, h)) = override_size
            && w > 0.0
            && h > 0.0
        {
            next.width = w;
            next.height = h;
        }
        #[cfg(feature = "motion-acceptance")]
        if let Some((w, h)) = probe::viewport_override() {
            next.width = w;
            next.height = h;
        }
        // iOS shows every app that leaves the screen in the other appearance and back, for its pictures. Built again for
        // each, the app would come back without its keyboard. When it does come back it looks again.
        if self.runtime.lifecycle_state() == Some(LifecycleEvent::Background) {
            next.dark_mode = self.runtime.host_viewport().dark_mode;
        }
        if next != self.runtime.host_viewport() {
            self.runtime.set_viewport(next);
            if scion_core::native::tab_bar_height_changed() {
                self.runtime.restyle();
            }
            self.rebuild_if_restyled();
            self.flush_all(false);
        }
    }
}

/// `scion dev` hot reload, hot restart and asset patching.
#[cfg(scion_hot)]
impl IosAppState {
    /// Applies every queued `scion dev` message and posts a result for each.
    fn pump_hot(&mut self) {
        use scion_core::hot::protocol::{HotMessage, HotResult};
        let Some(mtm) = MainThreadMarker::new() else { return };
        for message in scion_core::devtools::take_hot() {
            let started = Instant::now();
            let mut result = HotResult { build_id: message.build_id(), kind: message.label().into(), ..HotResult::default() };
            let outcome = match message {
                HotMessage::ReloadWasm { wasm, .. } => self.hot_swap(&wasm, true, &mut result, mtm),
                HotMessage::RestartWasm { wasm, .. } => self.hot_swap(&wasm, false, &mut result, mtm),
                HotMessage::PatchAssets { tokens, shaders, .. } => self.hot_assets(&tokens, &shaders, &mut result),
                HotMessage::BuildError { diagnostic, .. } => Err(diagnostic),
            };
            match outcome {
                Ok(()) => {
                    result.ok = true;
                    self.devtools.hide_hot_error();
                }
                Err(diag) => {
                    log_to_ios_console(&format!("[scion dev] {diag}"));
                    self.devtools.show_hot_error(&diag);
                    result.error = Some(diag);
                }
            }
            result.apply_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            scion_core::devtools::post_hot_result(&result);
        }
    }

    /// Replaces the running code with `wasm` and patches the mounted views in place.
    fn hot_swap(
        &mut self,
        wasm: &[u8],
        preserve: bool,
        result: &mut scion_core::hot::protocol::HotResult,
        mtm: MainThreadMarker,
    ) -> Result<(), scion_core::hot::protocol::HotDiagnostic> {
        use scion_ota::hot::Previous;
        let viewport = self.runtime.viewport();
        let previous = match self.guest.as_mut() {
            Some(guest) => Previous::Guest(guest),
            None => Previous::Native(&mut self.runtime),
        };
        let swapped = self.mounter.hot.swap(previous, wasm, &viewport, Box::new(IosTextMeasurer::new(mtm)), preserve)?;
        let offsets: Vec<_> = swapped
            .stats
            .scroll_moves
            .iter()
            .filter_map(|(old, new)| self.mounter.scroll_offset(*old).map(|p| (*new, p)))
            .collect();
        self.mounter.apply_guest_frame(&swapped.ops, viewport);
        for (id, offset) in offsets {
            self.mounter.set_scroll_offset(id, offset);
        }
        let mut session = swapped.session;
        session.set_net_waker(|| scion_core::MainThreadWaker::wake(&IosWaker));
        // Dropping the old guest cancels its open requests and sockets.
        self.guest = Some(session);
        self.events = EventQueue::new();
        let (report, stats) = (swapped.report, swapped.stats);
        result.preserved = report.preserved;
        result.defaulted = report.defaulted;
        result.warnings = report.warnings;
        result.reused = stats.reused;
        result.created = stats.created;
        result.destroyed = stats.destroyed;
        result.patched = stats.patched;
        Ok(())
    }

    /// Swaps Metal shader sources and design tokens with no Rust compile.
    fn hot_assets(
        &mut self,
        tokens: &[(String, String)],
        shaders: &[scion_core::hot::protocol::ShaderSource],
        result: &mut scion_core::hot::protocol::HotResult,
    ) -> Result<(), scion_core::hot::protocol::HotDiagnostic> {
        use scion_core::hot::protocol::{DiagnosticKind, HotDiagnostic, ShaderLang};
        for shader in shaders {
            match shader.lang {
                ShaderLang::Metal => crate::mounter::shader::hot_swap_library(&shader.source).map_err(|message| HotDiagnostic {
                    kind: DiagnosticKind::Shader,
                    file: format!("{}.metal", shader.name),
                    line: 0,
                    column: 0,
                    message,
                })?,
                ShaderLang::Agsl => result.warnings.push(format!("{}.agsl applies on Android only", shader.name)),
            }
        }
        if tokens.is_empty() {
            return Ok(());
        }
        let viewport = self.runtime.viewport();
        if let Some(guest) = self.guest.as_mut() {
            let ops = self.mounter.hot.patch_tokens(guest, tokens)?;
            result.patched = u32::try_from(ops.len()).unwrap_or(u32::MAX);
            self.mounter.apply_guest_frame(&ops, viewport);
        } else {
            scion_core::hot::set_token_overrides(tokens.iter().cloned());
            // The flush this runs in renders the rebuilt tree, adopting the mounted views.
            self.rebuild_with(true);
        }
        Ok(())
    }
}

/// Who shows the runtime that is running.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// The app's own window.
    Window,
    /// The embedding controller with this number.
    Controller(u64),
}

thread_local! {
    static SHOWN: std::cell::Cell<Shown> = const { std::cell::Cell::new(Shown::Window) };
    static PENDING_BUILDER: RefCell<Option<AppBuilder>> = const { RefCell::new(None) };
    static SCENE_WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
    /// The app state, and the input that waits while a flush holds it (`scion_core::ingress`).
    static APP_STATE: HostCell<IosAppState> = const { HostCell::new() };
    /// Status bar style and whether it is hidden, once the app has set them.
    static STATUS_BAR: std::cell::Cell<Option<(UIStatusBarStyle, bool)>> = const { std::cell::Cell::new(None) };
    /// Whether the app that is shown is dark, once there is one. UIKit can ask while a flush holds the state.
    static APP_IS_DARK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` on the app state and then delivers what native callbacks left while it ran. `false`
/// when a flush holds the state: the caller leaves its input with [`leave`] instead.
fn with_state(f: impl FnOnce(&mut IosAppState)) -> bool {
    let caught_up = |state: &mut IosAppState, (): &mut ()| {
        state.catch_up();
        f(state);
    };
    APP_STATE.with(|cell| cell.with(&mut (), caught_up).is_ok_and(|ran| ran.is_some()))
}

/// Leaves input for the state; the flush that holds it delivers it before it returns. Debug builds
/// say what came in and during which native mutation, so a re-entry has a name in the console.
fn leave(what: &'static str, f: impl FnOnce(&mut Ingress)) {
    #[cfg(debug_assertions)]
    log_to_ios_console(&format!("[scion] {what} arrived during a flush (applying {}); delivered after it", scion_core::ingress::applying()));
    let _ = what;
    APP_STATE.with(|cell| cell.ingress(f));
}

impl IngressSink<()> for IosAppState {
    type Error = std::convert::Infallible;

    /// Delivers in this order: settings (keyboard, font scale, reduced motion), the viewport,
    /// lifecycle changes, handler events; then one flush. A trait or display change re-reads the
    /// panel afterwards.
    fn absorb(&mut self, (): &mut (), pending: &mut Ingress) -> Result<(), Self::Error> {
        let mtm = MainThreadMarker::new().expect("the ingress is delivered on the main thread");
        let mut flush = false;
        if let Some(height) = pending.take_keyboard_height() {
            self.apply_keyboard_height(height);
            flush = true;
        }
        if let Some(scale) = pending.take_font_scale() {
            self.apply_font_scale(scale);
            flush = true;
        }
        if let Some(reduced) = pending.take_reduce_motion() {
            self.motion_engine.set_system_reduce_motion(reduced);
        }
        let traits = pending.take_traits();
        if let Some(request) = pending.take_viewport() {
            self.sync_viewport_and_flush(mtm, request.override_size);
        } else if traits {
            self.sync_viewport_and_flush(mtm, None);
        }
        for event in pending.drain_lifecycle() {
            flush |= self.apply_lifecycle(event);
        }
        for (handler, payload) in pending.drain_events() {
            self.events.push(handler, payload);
            flush = true;
        }
        // Scroll-linked samples go through the mounter's own queues on iOS; none arrive here.
        drop(pending.drain_scroll_samples());
        if flush {
            self.flush_all(false);
        }
        self.settle_native();
        if traits || pending.take_display() {
            self.refresh_display(mtm);
        }
        let dropped = pending.take_dropped_events();
        #[cfg(debug_assertions)]
        if dropped > 0 {
            log_to_ios_console(&format!("[scion] {dropped} events arrived faster than a flush could take them and were dropped"));
        }
        #[cfg(not(debug_assertions))]
        let _ = dropped;
        Ok(())
    }
}

/// What Scion's view controllers answer UIKit about the status bar; `None` until the app sets it.
pub(crate) fn status_bar() -> Option<(UIStatusBarStyle, bool)> {
    STATUS_BAR.with(std::cell::Cell::get)
}

/// The style of the status bar: what the app set, and otherwise what is legible on it. An app can be dark on
/// a light phone ([`Runtime::set_appearance`]), and UIKit's own answer goes with the phone. `None` until an
/// app is shown.
pub(crate) fn status_bar_style() -> Option<UIStatusBarStyle> {
    let chosen = status_bar().map(|(style, _)| style).filter(|style| *style != UIStatusBarStyle::Default);
    let legible = |dark| if dark { UIStatusBarStyle::LightContent } else { UIStatusBarStyle::DarkContent };
    chosen.or_else(|| APP_IS_DARK.with(std::cell::Cell::get).map(legible))
}

/// Says whether the app that is shown is dark.
fn follow_appearance(dark: bool) {
    if APP_IS_DARK.with(|cell| cell.replace(Some(dark))) != Some(dark) {
        ask_for_status_bar();
    }
}

/// Sets what [`status_bar`] answers and has UIKit ask again.
#[cfg(feature = "sdk-system-ui")]
pub(crate) fn set_status_bar(style: UIStatusBarStyle, hidden: bool) {
    STATUS_BAR.with(|cell| cell.set(Some((style, hidden))));
    ask_for_status_bar();
}

/// Has UIKit ask the controllers about the status bar again. That waits for the next main queue turn:
/// hiding the bar changes the safe area, which a flush in progress would miss.
fn ask_for_status_bar() {
    dispatch2::DispatchQueue::main().exec_async(|| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // An embedded screen has no scene window of ours: it is in the host's.
        #[allow(deprecated)]
        let window = SCENE_WINDOW
            .with(|cell| cell.borrow().clone())
            .or_else(|| UIApplication::sharedApplication(mtm).keyWindow());
        if let Some(root) = window.and_then(|window| window.rootViewController()) {
            root.setNeedsStatusBarAppearanceUpdate();
        }
    });
}

/// Queues a native UIKit control event and triggers an immediate synchronous 0-tick
/// reactive + layout + UIKit flush on the main thread.
pub(crate) fn enqueue_event_and_flush(handler_id: HandlerId, payload: EventPayload) {
    scion_core::crash::guard_mut("enqueue_event_and_flush", || (), || {
        let mut payload = Some(payload);
        let ran = with_state(|state| {
            state.last_input_s = objc2_quartz_core::CACurrentMediaTime();
            state.events.push(handler_id, payload.take().expect("pushed once"));
            state.flush_all(true);
        });
        // Raised from inside a flush (`setContentOffset:` calling `scrollViewDidScroll:`): the flush
        // delivers it before it returns.
        if !ran && let Some(payload) = payload {
            leave("an event", |ingress| ingress.push_event(handler_id, payload));
        }
    });
}

/// Pumps the reactive virtual clock once per `CADisplayLink` vsync (ProMotion-paced).
pub(crate) fn pump_display_link(timestamp_s: f64, target_s: f64) {
    scion_core::crash::guard_mut("pump_display_link", || (), || {
        with_state(|state| state.on_vsync(timestamp_s, target_s));
    });
}

/// Input this recent keeps the display link at full rate (covers the gap between a gesture's
/// last event and the timers or flushes it schedules).
const INPUT_GRACE_S: f64 = 0.25;

/// Background completions (`Effect::task`, fetches) wake the main queue directly, so the
/// display link can stay paused while work runs elsewhere.
struct IosWaker;

impl scion_core::MainThreadWaker for IosWaker {
    fn wake(&self) {
        dispatch2::DispatchQueue::main().exec_async(|| {
            scion_core::crash::guard_mut("IosWaker::wake", || (), || {
                // Busy means a flush is running, which takes the completion itself.
                with_state(|state| state.flush_all(false));
            });
        });
    }
}

/// Gives each `Effect::task` a thread of its own, as on Android, and has what it sends back wake the main
/// queue. Without a spawner a task runs where it was started, which here is the main thread: the app stands
/// still until the task is done, and a plugin refuses to be waited for there.
fn run_tasks_in_background(runtime: &Runtime) {
    runtime.set_waker(std::sync::Arc::new(IosWaker));
    runtime.set_task_spawner(std::sync::Arc::new(|task: Box<dyn FnOnce() + Send>| {
        #[cfg(scion_capture)]
        let task = capture::counted(task);
        std::thread::spawn(task);
    }));
}

/// Flushes on the next turn of the main queue, for a callback that may come from inside a flush.
pub(crate) fn flush_soon() {
    scion_core::MainThreadWaker::wake(&IosWaker);
}

/// Flushes after `wait`, for what UIKit is still busy with and does not announce the end of.
pub(crate) fn flush_later(wait: std::time::Duration) {
    let when = dispatch2::DispatchTime::try_from(wait).unwrap_or(dispatch2::DispatchTime::NOW);
    #[cfg(scion_capture)]
    // Counted from now on: a picture waits for what is still to come.
    let flush = capture::counted(Box::new(flush_soon));
    #[cfg(not(scion_capture))]
    let flush = flush_soon;
    let _ = dispatch2::DispatchQueue::main().after(when, flush);
}

/// Low Power Mode, screen or trait change: re-read the display and re-pace.
pub(crate) fn handle_display_change() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    scion_core::crash::guard_mut("handle_display_change", || (), || {
        if !with_state(|state| state.refresh_display(mtm)) {
            leave("a display change", Ingress::note_display);
        }
    });
}

/// Shake gesture: toggles the perf HUD (debug / `devtools` builds).
#[cfg(any(debug_assertions, feature = "devtools"))]
fn handle_shake() {
    APP_STATE.with(|cell| {
        let _ = cell.read(|state| state.devtools.shake());
    });
}

define_class!(
    /// `CADisplayLink` target forwarding every ProMotion vsync into the reactive clock pump.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionDisplayLinkTarget"]
    pub struct ScionDisplayLinkTarget;

    unsafe impl NSObjectProtocol for ScionDisplayLinkTarget {}

    impl ScionDisplayLinkTarget {
        #[unsafe(method(step:))]
        fn step(&self, link: &CADisplayLink) {
            pump_display_link(link.timestamp(), link.targetTimestamp());
        }
    }
);

impl ScionDisplayLinkTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `NSObject::init` is valid with `()` ivars on the main thread.
        unsafe { msg_send![mtm.alloc::<Self>(), init] }
    }
}

/// Builds a ProMotion-paced `CADisplayLink` (preferred `120`Hz, `80..=120` range) attached to the
/// main run loop in common modes so the reactive clock keeps ticking during scroll tracking.
fn install_display_link(
    mtm: MainThreadMarker,
) -> (Retained<CADisplayLink>, Retained<ScionDisplayLinkTarget>) {
    let target = ScionDisplayLinkTarget::new(mtm);
    // SAFETY: every Objective-C object is a valid `AnyObject`; `target` implements `step:` and is
    // retained for the app's lifetime in `IosAppState`.
    let any_target: &AnyObject =
        unsafe { &*(target.as_ref() as *const ScionDisplayLinkTarget as *const AnyObject) };
    // SAFETY: `any_target` is a live object responding to `step:` on the main thread.
    let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(any_target, sel!(step:)) };
    if let Some(range) = scion_core::display::frame_rate_range(
        scion_core::display::caps(),
        scion_core::display::Demand::Interactive,
    ) {
        link.setPreferredFrameRateRange(crate::pacing::ca_range(range));
    }
    // SAFETY: attaching to the main run loop on the main thread with a static mode constant.
    unsafe {
        link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
    }
    (link, target)
}

/// Updates live `Viewport.keyboard_height` from `UIKeyboardWillChangeFrameNotification` and flushes. The page makes room
/// in the time and on the curve `moves` that the keyboard takes for its way.
pub(crate) fn handle_keyboard_height_change(keyboard_height: f32, moves: (f64, usize)) {
    scion_core::crash::guard_mut("handle_keyboard_height_change", || (), || {
        #[cfg(debug_assertions)]
        log_to_ios_console(&format!("[scion] keyboard height {keyboard_height} (busy: {})", APP_STATE.with(HostCell::is_busy)));
        let ran = with_state(|state| {
            state.apply_keyboard_height(keyboard_height);
            state.mounter.move_with_keyboard(moves);
            state.flush_all(false);
            state.mounter.move_with_keyboard((0.0, 0));
        });
        if !ran {
            leave("the keyboard height", |ingress| ingress.set_keyboard_height(keyboard_height));
        }
    });
}

/// Updates live `Viewport.font_scale` from `UIContentSizeCategoryDidChangeNotification` and flushes.
pub(crate) fn handle_content_size_change(font_scale: f32) {
    scion_core::crash::guard_mut("handle_content_size_change", || (), || {
        let ran = with_state(|state| {
            state.apply_font_scale(font_scale);
            state.flush_all(false);
        });
        if !ran {
            leave("the font scale", |ingress| ingress.set_font_scale(font_scale));
        }
    });
}

/// Restarts a paused display link after a recognizer queued a sample, which only a frame drains.
pub(crate) fn wake_motion() {
    // Busy means a flush is running, and it paces the link itself when it ends.
    with_state(IosAppState::pace);
}

/// The OS "Reduce Motion" setting changed while the app was running.
pub(crate) fn handle_reduce_motion_change(reduced: bool) {
    scion_core::crash::guard_mut("handle_reduce_motion_change", || (), || {
        scion_layout::motion::set_reduced_motion(reduced);
        if !with_state(|state| state.motion_engine.set_system_reduce_motion(reduced)) {
            leave("the reduced-motion switch", |ingress| ingress.set_reduce_motion(reduced));
        }
    });
}

/// Reduce Transparency was turned on or off. Only glass follows it, and the app is not told.
pub(crate) fn handle_reduce_transparency_change() {
    scion_core::crash::guard_mut("handle_reduce_transparency_change", || (), || {
        with_state(|state| state.mounter.refresh_glass());
    });
}

/// Delivers an application lifecycle event to the runtime and flushes.
pub(crate) fn handle_lifecycle(event: LifecycleEvent) {
    scion_core::crash::guard_mut("handle_lifecycle", || (), || {
        let ran = with_state(|state| {
            if state.apply_lifecycle(event) {
                state.flush_all(false);
            }
        });
        if !ran {
            leave("a lifecycle event", |ingress| ingress.push_lifecycle(event));
        }
    });
}

pub(crate) fn handle_view_controller_viewport_change(
    mtm: MainThreadMarker,
    override_size: Option<(f32, f32)>,
) {
    scion_core::crash::guard_mut("handle_view_controller_viewport_change", || (), || {
        // UIKit lays out from inside a flush (a sheet, a trait pass, `layoutIfNeeded`): the flush
        // reads the viewport again before it returns, with the size a rotation announced.
        if !with_state(|state| state.sync_viewport_and_flush(mtm, override_size)) {
            leave("a viewport change", |ingress| ingress.request_viewport(override_size));
        }
    });
}

/// The root controller has new traits: light or dark, a size class, another screen.
pub(crate) fn handle_trait_change(mtm: MainThreadMarker) {
    scion_core::crash::guard_mut("handle_trait_change", || (), || {
        let ran = with_state(|state| {
            state.sync_viewport_and_flush(mtm, None);
            // A new screen or trait environment can change the panel's refresh ceiling.
            state.refresh_display(mtm);
        });
        // UIKit propagates traits from inside a flush: the flush looks again before it returns, or
        // the app would keep the old appearance.
        if !ran {
            leave("a trait change", Ingress::note_traits);
        }
    });
}

define_class!(
    /// Root `UIViewController` hosting Project Scion's native view tree and forwarding
    /// rotation, Split View resize, safe-area inset, and appearance trait changes into
    /// [`scion_core::Viewport`].
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionRootViewController"]
    pub struct ScionRootViewController;

    impl ScionRootViewController {
        #[unsafe(method(viewWillTransitionToSize:withTransitionCoordinator:))]
        fn view_will_transition_to_size_with_transition_coordinator(
            &self,
            size: CGSize,
            coordinator: Option<&AnyObject>,
        ) {
            // SAFETY: Forwarding `viewWillTransitionToSize:withTransitionCoordinator:` to superclass on main thread.
            unsafe {
                let _: () = msg_send![
                    super(self),
                    viewWillTransitionToSize: size,
                    withTransitionCoordinator: coordinator
                ];
            }
            handle_view_controller_viewport_change(
                MainThreadMarker::from(self),
                Some((size.width as f32, size.height as f32)),
            );
        }

        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            // SAFETY: Calling superclass `viewDidLayoutSubviews` on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewDidLayoutSubviews];
            }
            handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
        }

        #[unsafe(method(viewSafeAreaInsetsDidChange))]
        fn view_safe_area_insets_did_change(&self) {
            // SAFETY: Calling superclass `viewSafeAreaInsetsDidChange` on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewSafeAreaInsetsDidChange];
            }
            #[cfg(scion_mac)]
            if let Some(window) = self.viewIfLoaded().and_then(|view| view.window()) {
                crate::mac::inset(self, &window);
            }
            handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, previous: Option<&UITraitCollection>) {
            // SAFETY: Calling superclass `traitCollectionDidChange:` on the main thread.
            unsafe {
                let _: () = msg_send![super(self), traitCollectionDidChange: previous];
            }
            handle_trait_change(MainThreadMarker::from(self));
        }

        /// The style last set with `scion::system_ui`, else the one that is legible on the app.
        #[unsafe(method(preferredStatusBarStyle))]
        fn preferred_status_bar_style(&self) -> UIStatusBarStyle {
            match status_bar_style() {
                Some(style) => style,
                // SAFETY: forwarding to the superclass on the main thread.
                None => unsafe { msg_send![super(self), preferredStatusBarStyle] },
            }
        }

        #[unsafe(method(prefersStatusBarHidden))]
        fn prefers_status_bar_hidden(&self) -> bool {
            match status_bar() {
                Some((_, hidden)) => hidden,
                // SAFETY: forwarding to the superclass on the main thread.
                None => unsafe { msg_send![super(self), prefersStatusBarHidden] },
            }
        }
    }
);

impl ScionRootViewController {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `UIViewController::init` is valid with `()` ivars on the main thread.
        unsafe { msg_send![mtm.alloc::<Self>(), init] }
    }
}

define_class!(
    /// The app's window. In a debug build it hears a shake, which UIKit passes to it when nobody else wants it. The
    /// root controller did that before, as the first responder, and UIKit then brought up a keyboard with every menu
    /// that a button opened.
    #[unsafe(super(UIWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionWindow"]
    struct ScionWindow;

    impl ScionWindow {
        #[unsafe(method(motionEnded:withEvent:))]
        fn motion_ended(&self, motion: isize, event: Option<&AnyObject>) {
            // SAFETY: forwarding to `UIResponder` on the main thread.
            unsafe {
                let _: () = msg_send![super(self), motionEnded: motion, withEvent: event];
            }
            // UIEventSubtypeMotionShake
            #[cfg(any(debug_assertions, feature = "devtools"))]
            if motion == 1 {
                handle_shake();
            }
        }
    }
);

define_class!(
    /// `UINavigationController` around [`ScionRootViewController`] that leaves the status bar to it.
    #[unsafe(super(UINavigationController))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionNavigationController"]
    struct ScionNavigationController;

    impl ScionNavigationController {
        #[unsafe(method_id(childViewControllerForStatusBarStyle))]
        fn child_for_status_bar_style(&self) -> Option<Retained<UIViewController>> {
            self.topViewController()
        }

        #[unsafe(method_id(childViewControllerForStatusBarHidden))]
        fn child_for_status_bar_hidden(&self) -> Option<Retained<UIViewController>> {
            self.topViewController()
        }
    }
);

impl ScionNavigationController {
    fn with_root(root: &UIViewController, mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: an initializer `UINavigationController` declares; this subclass has `()` ivars.
        unsafe { msg_send![mtm.alloc::<Self>(), initWithRootViewController: root] }
    }
}

/// Gives the openings that wait to the runtime, and their links to [`crate::hook_bus::OPEN_URL`], which
/// the router listens to: a link and a tapped notification take the same way in.
pub(crate) fn deliver_launches() {
    scion_core::crash::guard_mut("deliver_launches", || (), || {
        let mut links = Vec::new();
        let ran = with_state(|state| {
            let mut heard = false;
            for reason in crate::launch::take() {
                links.extend(reason.link().map(str::to_owned));
                scion_platform::plugin_bridge::launched(&reason);
                heard |= state.runtime.dispatch_launch(reason);
            }
            if heard {
                state.flush_all(false);
            }
        });
        if !ran {
            // From inside a flush. They wait until it is over.
            if runtime_booted() {
                dispatch2::DispatchQueue::main().exec_async(deliver_launches);
            }
            return;
        }
        #[cfg(feature = "sdk-notifications")]
        crate::sdk::push::deliver_taps();
        for link in links {
            crate::hook_bus::fire(crate::hook_bus::OPEN_URL, &link);
        }
    });
}

define_class!(
    /// Pure-Rust `UIWindowSceneDelegate` supporting modern iOS `UIScene` lifecycle adoption
    /// (required on iOS 26/27+ SDKs) with zero Swift or Objective-C source files.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionSceneDelegate"]
    pub struct ScionSceneDelegate;

    unsafe impl NSObjectProtocol for ScionSceneDelegate {}

    unsafe impl UISceneDelegate for ScionSceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn scene_will_connect_to_session_options(
            &self,
            scene: &UIScene,
            session: &UISceneSession,
            connection_options: &UISceneConnectionOptions,
        ) {
            let mtm = MainThreadMarker::from(self);
            // First, so that the app is built for what it was opened with.
            crate::launch::arrive_connection(connection_options);
            if let Some(window_scene) = scene.downcast_ref::<UIWindowScene>() {
                crate::restoration::take(session);
                let window = bootstrap_window_for_scene(window_scene, mtm);
                SCENE_WINDOW.with(|cell| {
                    *cell.borrow_mut() = Some(window);
                });
                deliver_launches();
            }
        }

        /// iOS took the scene away to free memory. It connects a new one when the user comes back,
        /// so what this one held is given back now. Its state was saved when it left the screen.
        #[unsafe(method(sceneDidDisconnect:))]
        fn scene_did_disconnect(&self, _scene: &UIScene) {
            // Kept until the borrow is over: UIKit may ask for the window while it goes.
            let window = SCENE_WINDOW.with(|cell| cell.borrow_mut().take());
            release_runtime(Shown::Window);
            drop(window);
            #[cfg(scion_mac)]
            crate::mac::window_closed();
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn scene_did_become_active(&self, _scene: &UIScene) {
            handle_lifecycle(LifecycleEvent::Foreground);
            crate::hook_bus::fire(crate::hook_bus::DID_BECOME_ACTIVE, "");
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn scene_will_resign_active(&self, _scene: &UIScene) {
            // First: a handler of the app could be what ends it.
            crate::restoration::left_the_front();
            handle_lifecycle(LifecycleEvent::Inactive);
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn scene_did_enter_background(&self, _scene: &UIScene) {
            handle_lifecycle(LifecycleEvent::Background);
            crate::hook_bus::fire(crate::hook_bus::DID_ENTER_BACKGROUND, "");
        }

        #[unsafe(method_id(stateRestorationActivityForScene:))]
        fn state_restoration_activity_for_scene(&self, _scene: &UIScene) -> Option<Retained<NSUserActivity>> {
            crate::restoration::activity()
        }

        #[unsafe(method(scene:openURLContexts:))]
        fn scene_open_url_contexts(&self, _scene: &UIScene, url_contexts: &NSSet<UIOpenURLContext>) {
            crate::launch::arrive_urls(url_contexts);
        }

        /// A universal link while the app runs.
        #[unsafe(method(scene:continueUserActivity:))]
        fn scene_continue_user_activity(&self, _scene: &UIScene, activity: &NSUserActivity) {
            crate::launch::arrive_activity(activity);
        }
    }

    unsafe impl UIWindowSceneDelegate for ScionSceneDelegate {
        #[unsafe(method_id(window))]
        fn window(&self) -> Option<Retained<UIWindow>> {
            SCENE_WINDOW.with(|cell| cell.borrow().clone())
        }

        #[unsafe(method(setWindow:))]
        fn set_window(&self, window: Option<&UIWindow>) {
            SCENE_WINDOW.with(|cell| {
                *cell.borrow_mut() = window.map(Message::retain);
            });
        }
    }
);

define_class!(
    /// Pure-Rust `UIApplicationDelegate` providing the default [`ScionSceneDelegate`]
    /// configuration for connecting `UIWindowScene` sessions.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionAppDelegate"]
    pub struct ScionAppDelegate;

    unsafe impl NSObjectProtocol for ScionAppDelegate {}

    unsafe impl UIApplicationDelegate for ScionAppDelegate {
        /// What has to be in place before the launch is over, once per process and before any scene:
        /// the notification delegate, or a tap that launches the app may be missed, and the handlers
        /// of background tasks, which iOS may be starting the process for.
        #[unsafe(method(application:willFinishLaunchingWithOptions:))]
        fn application_will_finish_launching_with_options(
            &self,
            _application: &UIApplication,
            _launch_options: Option<&NSDictionary<UIApplicationLaunchOptionsKey, AnyObject>>,
        ) -> bool {
            crate::launch::ready();
            true
        }

        #[unsafe(method(application:didFinishLaunchingWithOptions:))]
        fn application_did_finish_launching_with_options(
            &self,
            _application: &UIApplication,
            _launch_options: Option<&NSDictionary<UIApplicationLaunchOptionsKey, AnyObject>>,
        ) -> bool {
            // The comparison probe starts where the Flutter / React Native twins start theirs.
            #[cfg(any(debug_assertions, feature = "devtools"))]
            crate::frame_probe::start(MainThreadMarker::from(self));
            // Honor the OS "Reduce Motion" setting for every spring and queued effect.
            scion_layout::motion::set_reduced_motion(UIAccessibilityIsReduceMotionEnabled());
            true
        }

        #[unsafe(method_id(application:configurationForConnectingSceneSession:options:))]
        fn application_configuration_for_connecting_scene_session_options(
            &self,
            _application: &UIApplication,
            connecting_scene_session: &UISceneSession,
            _options: &UISceneConnectionOptions,
        ) -> Retained<UISceneConfiguration> {
            let mtm = MainThreadMarker::from(self);
            let name = NSString::from_str("Default Configuration");
            let role = connecting_scene_session.role();
            let config =
                UISceneConfiguration::configurationWithName_sessionRole(Some(&name), &role, mtm);
            // SAFETY: `ScionSceneDelegate` implements `UIWindowSceneDelegate`.
            unsafe {
                config.setDelegateClass(Some(ScionSceneDelegate::class()));
            }
            config
        }
    }
);

fn bootstrap_window_for_scene(
    window_scene: &UIWindowScene,
    mtm: MainThreadMarker,
) -> Retained<UIWindow> {
    #[cfg(scion_mac)]
    crate::mac::size_scene(window_scene);
    // SAFETY: the designated initializer of a window in a scene; the class has no ivars.
    let window: Retained<ScionWindow> = unsafe { msg_send![mtm.alloc::<ScionWindow>(), initWithWindowScene: window_scene] };
    let window: Retained<UIWindow> = window.into_super();
    let root_vc = ScionRootViewController::new(mtm);
    let nav_vc = ScionNavigationController::with_root(root_vc.as_ref(), mtm).into_super();
    nav_vc.setNavigationBarHidden(true);

    let root_view: Retained<UIView> = root_vc
        .view()
        .unwrap_or_else(|| UIView::initWithFrame(mtm.alloc(), window.bounds()));
    root_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    window.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    window.setRootViewController(Some(nav_vc.as_ref()));
    window.makeKeyAndVisible();
    #[cfg(scion_mac)]
    crate::mac::inset(&root_vc, &window);

    // Kept for the next connection: iOS may disconnect a backgrounded scene and connect a new one
    // in the same process.
    let builder = PENDING_BUILDER.with(|cell| cell.borrow().clone());
    // A new scene replaces the state; what waited was for the old one.
    let previous = APP_STATE.with(|cell| cell.uninstall().ok().flatten());
    drop(previous);
    SHOWN.with(|shown| shown.set(Shown::Window));
    #[cfg(scion_capture)]
    capture::begin(&window, &root_view, &nav_vc);
    let state = boot_state(window.clone(), root_view, Some(nav_vc), builder, mtm);
    APP_STATE.with(|cell| {
        drop(cell.install(state));
    });
    #[cfg(feature = "motion-acceptance")]
    probe::start(mtm);

    window
}

/// What brings the app back to where it is now. `None` without an app, and while a flush holds it.
pub(crate) fn saved_state() -> Option<scion_core::StateSnapshot> {
    let save = |state: &IosAppState| {
        state.runtime.snapshot_state(|id| state.mounter.scroll_offset(id).map(|at| (at.x as f32, at.y as f32)))
    };
    APP_STATE.with(|cell| cell.read(save)).ok().flatten()
}

/// Whether a Scion runtime already runs in this process (one per process: the app's, or that of the
/// embedded `ScionViewController` on screen).
pub(crate) fn runtime_booted() -> bool {
    APP_STATE.with(HostCell::is_installed)
}

/// Whether the embedding controller `number` may boot the runtime into its view now.
pub(crate) fn embed_slot(number: u64) -> crate::common::EmbedSlot {
    // `Err` while a flush holds the state: whoever has it is showing it.
    let visible = APP_STATE
        .with(|cell| cell.read(|state| state.root_view.window().is_some()))
        .unwrap_or(Some(true));
    let owner = match SHOWN.with(std::cell::Cell::get) {
        Shown::Window => None,
        Shown::Controller(owner) => Some(owner),
    };
    crate::common::embed_slot(number, visible.map(|visible| (owner, visible)))
}

/// Ends the runtime that `shown` shows, with everything it started, and empties its view. Another
/// one is left alone.
fn release_runtime(shown: Shown) {
    if SHOWN.with(std::cell::Cell::get) != shown {
        return;
    }
    match APP_STATE.with(HostCell::uninstall) {
        Ok(Some(state)) => {
            crate::hook_bus::begin_runtime();
            for view in state.root_view.subviews().to_vec() {
                view.removeFromSuperview();
            }
        }
        Ok(None) => {}
        // A flush holds it: after the flush.
        Err(_) => dispatch2::DispatchQueue::main().exec_async(move || release_runtime(shown)),
    }
}

/// The embedding controller `number` is gone.
pub(crate) fn release_embedded(number: u64) {
    release_runtime(Shown::Controller(number));
}

/// Boots the runtime for `builder` into `root_view` (inside `window`), with `nav` for
/// sheets, and installs it as the process's runtime, for the embedding
/// [`crate::brownfield::ScionViewController`] with this `number`. It takes the place of one that is no
/// longer on screen.
pub(crate) fn boot_embedded(
    number: u64,
    window: Retained<UIWindow>,
    root_view: Retained<UIView>,
    nav: Option<Retained<UINavigationController>>,
    builder: AppBuilder,
    mtm: MainThreadMarker,
) {
    release_runtime(SHOWN.with(std::cell::Cell::get));
    SHOWN.with(|shown| shown.set(Shown::Controller(number)));
    let state = boot_state(window, root_view, nav, Some(builder), mtm);
    // There is no app delegate of ours to hear that the host app left the screen.
    state._observer.watch_app_state();
    APP_STATE.with(|cell| {
        drop(cell.install(state));
    });
    deliver_launches();
    #[cfg(feature = "motion-acceptance")]
    probe::start(mtm);
}

/// The host app of an embedded screen came to the front or left it. The screen comes to the front
/// only when it is the one that is shown.
pub(crate) fn handle_host_app_state(event: LifecycleEvent) {
    let visible = APP_STATE.with(|cell| cell.read(|state| state.root_view.window().is_some()));
    if event != LifecycleEvent::Foreground || visible != Ok(Some(false)) {
        handle_lifecycle(event);
    }
}

/// Creates the runtime, layout engine, mounter and display link for `root_view` and runs the
/// first flush.
fn boot_state(
    window: Retained<UIWindow>,
    root_view: Retained<UIView>,
    nav_vc: Option<Retained<UINavigationController>>,
    builder: Option<AppBuilder>,
    mtm: MainThreadMarker,
) -> IosAppState {
    // Before any app or OTA guest code can start a request or read a secret.
    crate::launch::ready_in_a_host();
    #[cfg(any(
        feature = "sdk-permissions",
        feature = "sdk-notifications",
        feature = "sdk-app-group",
        feature = "sdk-haptics",
        feature = "sdk-filesystem",
        feature = "sdk-clipboard",
        feature = "sdk-device",
        feature = "sdk-network",
        feature = "sdk-biometrics",
        feature = "sdk-location",
        feature = "sdk-share",
        feature = "sdk-system-ui",
        feature = "sdk-document-picker",
        feature = "sdk-camera",
        feature = "sdk-photos",
        feature = "sdk-media-library",
        feature = "sdk-audio",
        feature = "sdk-video",
        feature = "sdk-browser",
        feature = "voice"
    ))]
    crate::sdk::install_all();
    crate::region::follow(mtm);
    let viewport = read_viewport_from_window(&window, &root_view, 0.0, mtm);
    let mut runtime = Runtime::with_viewport(viewport);
    let embedded = SHOWN.with(std::cell::Cell::get) != Shown::Window;
    runtime.set_launch_reason(crate::launch::begin(embedded));
    crate::restoration::give(&mut runtime);
    // Before the builder, which can start a task: one takes both along when it starts.
    run_tasks_in_background(&runtime);
    crate::hook_bus::begin_runtime();

    let layout = LayoutEngine::new();
    let measurer = IosTextMeasurer::new(mtm);
    let mut mounter = IosMounter::new(root_view.clone(), mtm);
    if let Some(nav_vc) = nav_vc {
        mounter.set_navigation_controller(nav_vc);
    }
    mounter.offer_tab_bar_height();
    let observer = ScionNotificationObserver::register(mtm);

    #[cfg(feature = "ota")]
    let guest = scion_ota::boot_configured(viewport, Box::new(IosTextMeasurer::new(mtm)), |ops| {
        mounter.apply_guest_frame(ops, viewport);
        Ok(())
    });
    #[cfg(not(feature = "ota"))]
    let use_native = true;
    #[cfg(feature = "ota")]
    let use_native = guest.is_none();
    if use_native && let Some(builder) = &builder {
        scion_platform::storage::owed::app_is_about_to_be_built();
        builder(&mut runtime);
    }
    crate::pacing::refresh_caps(&window, mtm);
    let (display_link, display_target) = install_display_link(mtm);
    let mut state = IosAppState {
        #[cfg(feature = "ota")]
        guest,
        runtime,
        layout,
        measurer,
        glyphs: GlyphRunCache::default(),
        mounter,
        events: EventQueue::new(),
        window: window.clone(),
        root_view,
        _observer: observer,
        keyboard_height: 0.0,
        frame_clock: scion_core::display::FrameClock::new(),
        motion_engine: scion_core::MotionEngine::new(),
        motion_clock: scion_core::MotionClock::new(),
        exits: scion_core::ExitPool::default(),
        replaced: false,
        unsettled: false,
        _display_link: Some(display_link),
        _display_target: Some(display_target),
        builder,
        last_input_s: 0.0,
        #[cfg(any(debug_assertions, feature = "devtools"))]
        devtools: crate::devtools::IosDevtools::install(window.clone(), mtm),
    };
    // Mirror the OS "Reduce Motion" setting into the physics engine (collapses to instant settles).
    state.motion_engine.set_system_reduce_motion(UIAccessibilityIsReduceMotionEnabled());
    #[cfg(scion_hot)]
    {
        scion_core::devtools::set_hot_reload_supported(true);
        scion_core::devtools::set_host_waker(|| scion_core::MainThreadWaker::wake(&IosWaker));
    }
    #[cfg(feature = "ota")]
    if let Some(guest) = state.guest.as_mut() {
        guest.set_net_waker(|| scion_core::MainThreadWaker::wake(&IosWaker));
    }
    state.flush_all(false);
    state
}

/// Starts a pure-Rust UIKit application via `UIApplication::main` (`UIApplicationMain`),
/// bootstrapping the key `UIWindow` through [`ScionSceneDelegate`], [`ScionRootViewController`],
/// live observers, and the reactive `scion-core` + `scion-layout` render loop.
///
/// This function never returns on iOS.
pub fn run_ios_app(builder: impl Fn(&mut Runtime) + 'static) -> ! {
    // The earliest moment the framework runs: `devtools::startup_ms` measures from here to the
    // first frame. What `dyld` and UIKit did before this is not ours to time.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    scion_core::devtools::mark_process_start();
    let mtm = MainThreadMarker::new().expect("run_ios_app must be called on the iOS main thread");
    #[cfg(scion_mac)]
    crate::mac::follow_parent();
    // Ensure both delegate classes are registered with the Objective-C runtime before launch.
    let _ = ScionSceneDelegate::class();
    PENDING_BUILDER.with(|cell| {
        *cell.borrow_mut() = Some(std::rc::Rc::new(builder));
    });

    let delegate_name = NSString::from_class(crate::launch::app_delegate());
    UIApplication::main(None, Some(&delegate_name), mtm);
}
