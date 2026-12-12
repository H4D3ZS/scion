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
    NSData, NSDictionary, NSError, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSSet, NSString,
};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::{
    UIAccessibilityIsReduceMotionEnabled, UIApplication, UIApplicationDelegate, UIApplicationLaunchOptionsKey, UIColor,
    UINavigationController, UIScene, UISceneConfiguration, UISceneConnectionOptions,
    UISceneDelegate, UISceneSession, UITraitCollection, UIView, UIViewController, UIWindow,
    UIOpenURLContext, UIWindowScene, UIWindowSceneDelegate,
};
use scion_core::{EventPayload, HandlerId, LifecycleEvent, Runtime};
use scion_layout::{GlyphRunCache, LayoutEngine};

use crate::common::EventQueue;
use crate::measure::IosTextMeasurer;
use crate::mounter::IosMounter;
use crate::observers::{ScionNotificationObserver, read_viewport_from_window};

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

impl IosAppState {
    /// Tears down every mounted view and re-runs the root builder on a fresh runtime (same
    /// viewport). Used for live theme switches; app state that must survive lives outside the
    /// runtime.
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
        let viewport = self.runtime.viewport();
        let mut fresh = Runtime::with_viewport(viewport);
        fresh.set_waker(std::sync::Arc::new(IosWaker));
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
            return;
        }
        // A full teardown replaces the whole tree: clear motion state first so the destroy batch
        // below does not spawn spurious exit ghosts, and reset the engine to idle.
        self.mounter.clear_motion_state();
        self.motion_engine.clear();
        self.motion_clock.reset();
        let destroy: Vec<scion_core::MutationOp> = self
            .runtime
            .nodes()
            .map(|(id, _)| scion_core::MutationOp::DestroyView { id })
            .collect();
        self.mounter.apply_ops(&destroy, &self.runtime);
        // The new tree's motions (entrances, shaders) were queued by the build above.
        let queued = scion_layout::motion::drain();
        self.mounter.forget_tracking();
        queued.into_iter().for_each(scion_layout::motion::enqueue);
        self.runtime = fresh;
        self.layout = LayoutEngine::new();
        self.events = EventQueue::new();
    }

    fn flush_all(&mut self, log_tap_timing: bool) {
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
        if scion_layout::lifecycle::take_rebuild_request() {
            self.rebuild();
        }
        self.events.flush_into(&mut self.runtime);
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
            self.mounter.apply_ops(&ops, &self.runtime);
        }
        // Kinetic motion (pops, rolls, entrances, swipe / parallax attachments) plays after the
        // frame's ops, outside the animation-disabled mount transaction.
        self.mounter.apply_motions(&self.runtime);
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
        // Drain builder-enqueued motion requests (`.entering`/`.exiting`/`.layout_transition`) into
        // the engine, then step the engine on the same vsync and mutate layers directly. An idle
        // engine makes the step a no-op (zero per-frame cost); the clock re-bases `dt` on resume.
        self.drain_motion_requests();
        self.drain_gesture_motion();
        if self.motion_engine.is_idle() {
            self.motion_clock.reset();
        } else {
            let dt = self.motion_clock.tick(target_s);
            let batch = self.motion_engine.step(dt);
            self.mounter.apply_motion_batch(batch);
            // Free any ghost whose exit animation finished this tick.
            for ghost in self.motion_engine.take_completed_exits() {
                self.mounter.remove_ghost(ghost);
            }
        }
        #[cfg(any(debug_assertions, feature = "devtools"))]
        self.devtools.after_vsync(&self.runtime, &self.mounter, timestamp_s);
        self.pace();
    }

    /// What the display link must do now: tick at the panel maximum while timers, async work,
    /// deferred events or recent input are live; idle otherwise (LTPO panels drop to their floor).
    fn demand(&self) -> scion_core::display::Demand {
        use scion_core::display::Demand;
        let input_recent = objc2_quartz_core::CACurrentMediaTime() - self.last_input_s < INPUT_GRACE_S;
        let deferred = DEFERRED_EVENTS.with(|d| !d.borrow().is_empty());
        if self.runtime.clock().pending_count() > 0
            || self.runtime.pending_tasks() > 0
            || self.runtime.pending_restyles() > 0
            || deferred
            || input_recent
            || !self.motion_engine.is_idle()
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
                // Resume measures intervals from the next tick, not across the pause.
                self.frame_clock.reset();
            }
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

    /// Drains the thread-local [`scion_core::MotionRequest`] queue produced by the
    /// `.entering`/`.exiting`/`.layout_transition` builder modifiers and starts engine tracks.
    ///
    /// Entrances play exactly once per (re-)mount: only nodes whose view was created this flush
    /// (reported by [`IosMounter::take_newly_created`]) start. Exit ghost-pool and FLIP layout
    /// transitions are not yet wired on iOS (tracked for Turn-2 continuation) and are dropped here.
    fn drain_motion_requests(&mut self) {
        let newly = self.mounter.take_newly_created();
        for req in scion_core::drain_requests() {
            match req {
                scion_core::MotionRequest::Enter { node, preset } => {
                    // Entrances play exactly once per (re-)mount.
                    if !newly.contains(&node) {
                        continue;
                    }
                    let (w, h) = self.mounter.node_size(node).unwrap_or((0.0, 0.0));
                    let plan = preset.resolve(w, h);
                    for track in &plan.tracks {
                        self.motion_engine.start_scalar(
                            node,
                            track.channel,
                            track.from,
                            0.0,
                            track.to,
                            plan.driver.clone(),
                            plan.priority,
                        );
                    }
                }
                // Register the exit / FLIP policy; the mounter consults it at destroy / SetFrame.
                scion_core::MotionRequest::Exit { node, preset } => self.mounter.register_exit(node, preset),
                scion_core::MotionRequest::LayoutTransition { node, spring } => {
                    self.mounter.register_layout_transition(node, spring);
                }
                // Attach the native pan recognizer / arm the scroll delegate.
                scion_core::MotionRequest::PanMotion { node, config } => self.mounter.attach_pan_motion(node, config),
                scion_core::MotionRequest::ScrollMotion { node, binding } => self.mounter.register_scroll_motion(node, binding),
            }
        }
        // Start exit tracks for ghosts the mounter rescued from this flush's teardown.
        for (ghost, preset, (w, h)) in self.mounter.take_pending_ghost_exits() {
            let plan = preset.resolve(w, h);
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
            let driver = scion_core::Driver::Spring(spring);
            self.motion_engine.start_scalar(node, scion_core::Channel::TranslateX, inv.translate_x, 0.0, 0.0, driver.clone(), scion_core::MotionPriority::HighImpact);
            self.motion_engine.start_scalar(node, scion_core::Channel::TranslateY, inv.translate_y, 0.0, 0.0, driver.clone(), scion_core::MotionPriority::HighImpact);
            self.motion_engine.start_scalar(node, scion_core::Channel::ScaleX, inv.scale_x, 0.0, 1.0, driver.clone(), scion_core::MotionPriority::HighImpact);
            self.motion_engine.start_scalar(node, scion_core::Channel::ScaleY, inv.scale_y, 0.0, 1.0, driver, scion_core::MotionPriority::HighImpact);
        }
    }

    /// Drains the deferred pan / scroll gesture samples (pushed by the native recognizer and
    /// scroll delegate on the UI thread) and drives the engine: a drag sets the live offset as an
    /// immediate, touch-down interrupts in-flight springs, release hands off to spring/decay, and
    /// a scroll offset drives its binding's derived channels. Called on the display-link tick.
    fn drain_gesture_motion(&mut self) {
        use scion_core::{Channel, Driver, MotionPriority};

        // Rubber-band resistance past a configured bound (points).
        fn rubber(offset: f32, bounds: Option<(f32, f32)>) -> f32 {
            match bounds {
                Some((min, max)) => {
                    if offset < min {
                        min + (offset - min) * 0.55
                    } else if offset > max {
                        max + (offset - max) * 0.55
                    } else {
                        offset
                    }
                }
                None => offset,
            }
        }
        // Nearest snap detent to `from`, if any.
        fn nearest(from: f32, snaps: &[f32]) -> Option<f32> {
            snaps
                .iter()
                .copied()
                .min_by(|a, b| (a - from).abs().total_cmp(&(b - from).abs()))
        }

        for s in crate::mounter::motion::drain_pan_samples() {
            let node = scion_core::node_id_from_u64(s.node);
            let Some(cfg) = self.mounter.pan_config(node) else {
                continue;
            };
            let mut axis = Vec::new();
            if cfg.axis.has_x() {
                axis.push((Channel::TranslateX, s.tx, s.vx, cfg.bounds_x, cfg.snap_x.clone()));
            }
            if cfg.axis.has_y() {
                axis.push((Channel::TranslateY, s.ty, s.vy, cfg.bounds_y, cfg.snap_y.clone()));
            }
            for (channel, translation, velocity, bounds, snaps) in axis {
                match s.phase {
                    crate::mounter::motion::PanPhase::Began => {
                        // Catch a moving card mid-flight: cancel any in-flight spring/decay.
                        self.motion_engine.stop_channel(node, channel);
                    }
                    crate::mounter::motion::PanPhase::Changed => {
                        self.motion_engine.set_channel_immediate(node, channel, rubber(translation, bounds));
                    }
                    crate::mounter::motion::PanPhase::Ended => {
                        let from = rubber(translation, bounds);
                        let driver = match cfg.release {
                            scion_core::ReleasePhysics::Decay(decel) => {
                                let mut d = scion_core::Decay::new(velocity);
                                d.deceleration = decel;
                                if let Some((min, max)) = bounds {
                                    d = d.clamped(min, max);
                                }
                                Driver::Decay(d)
                            }
                            scion_core::ReleasePhysics::Spring(spring) => Driver::Spring(spring.with_velocity(velocity)),
                        };
                        let to = match cfg.release {
                            scion_core::ReleasePhysics::Spring(_) => nearest(from, &snaps).unwrap_or(0.0),
                            scion_core::ReleasePhysics::Decay(_) => from,
                        };
                        self.motion_engine.start_scalar(node, channel, from, velocity, to, driver, MotionPriority::HighImpact);
                    }
                }
            }
        }

        for s in crate::mounter::motion::drain_scroll_samples() {
            let node = scion_core::node_id_from_u64(s.node);
            let Some(binding) = self.mounter.scroll_binding(node) else {
                continue;
            };
            let offset = match binding.axis {
                scion_core::ScrollAxis::Horizontal => s.x,
                scion_core::ScrollAxis::Vertical | scion_core::ScrollAxis::Both => s.y,
            };
            for map in &binding.maps {
                self.motion_engine.set_channel_immediate(binding.target, map.channel, map.resolve(offset));
            }
        }
    }

    fn advance_vsync(&mut self, presented_s: f64) {
        let deferred = DEFERRED_EVENTS.with(|d| std::mem::take(&mut *d.borrow_mut()));
        if !deferred.is_empty() {
            for (handler, payload) in deferred {
                self.events.push(handler, payload);
            }
            self.flush_all(false);
        }
        let dt_ms = self.frame_clock.advance((presented_s * 1e9) as u64);
        #[cfg(feature = "ota")]
        if self.guest.is_some() {
            return;
        }
        // Async completions (product/order loads) render within one frame of arriving, instead of
        // sitting on "Loading…" until an unrelated tap happens to trigger a flush.
        if self.runtime.pending_tasks() > 0 {
            self.flush_all(false);
        }
        if self.runtime.pending_restyles() > 0 {
            self.flush_all(false);
        }
        if self.runtime.clock().pending_count() == 0 || dt_ms == 0 {
            return;
        }
        let fired = self.runtime.advance_clock(dt_ms);
        if !fired.is_empty() || self.runtime.is_layout_dirty() {
            self.flush_all(false);
        }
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
        if next != self.runtime.viewport() {
            self.runtime.set_viewport(next);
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

thread_local! {
    static PENDING_BUILDER: RefCell<Option<AppBuilder>> = const { RefCell::new(None) };
    static SCENE_WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
    static APP_STATE: RefCell<Option<IosAppState>> = const { RefCell::new(None) };
    /// Native events raised while a flush holds [`APP_STATE`] (a programmatic `setContentOffset`
    /// calling `scrollViewDidScroll:` synchronously, for one); replayed on the next vsync.
    static DEFERRED_EVENTS: RefCell<Vec<(HandlerId, EventPayload)>> = const { RefCell::new(Vec::new()) };
}

/// Queues a native UIKit control event and triggers an immediate synchronous 0-tick
/// reactive + layout + UIKit flush on the main thread.
pub(crate) fn enqueue_event_and_flush(handler_id: HandlerId, payload: EventPayload) {
    scion_core::crash::guard_mut("enqueue_event_and_flush", || (), || {

        APP_STATE.with(|cell| match cell.try_borrow_mut() {
            Ok(mut guard) => {
                if let Some(state) = guard.as_mut() {
                    state.last_input_s = objc2_quartz_core::CACurrentMediaTime();
                    state.events.push(handler_id, payload);
                    state.flush_all(true);
                }
            }
            // Raised from inside a flush: keep it for the next vsync instead of dropping it.
            Err(_) => DEFERRED_EVENTS.with(|d| d.borrow_mut().push((handler_id, payload))),
        });
    });
}

/// Pumps the reactive virtual clock once per `CADisplayLink` vsync (ProMotion-paced).
pub(crate) fn pump_display_link(timestamp_s: f64, target_s: f64) {
    scion_core::crash::guard_mut("pump_display_link", || (), || {

        APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                state.on_vsync(timestamp_s, target_s);
            }
        });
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
                APP_STATE.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(state) = guard.as_mut()
                    {
                        state.flush_all(false);
                    }
                });
            });
        });
    }
}

/// Low Power Mode, screen or trait change: re-read the display and re-pace.
pub(crate) fn handle_display_change() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    scion_core::crash::guard_mut("handle_display_change", || (), || {
        APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                state.refresh_display(mtm);
            }
        });
    });
}

/// Shake gesture: toggles the perf HUD (debug / `devtools` builds).
#[cfg(any(debug_assertions, feature = "devtools"))]
fn handle_shake() {
    APP_STATE.with(|cell| {
        if let Ok(guard) = cell.try_borrow()
            && let Some(state) = guard.as_ref()
        {
            state.devtools.shake();
        }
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

/// Updates live `Viewport.keyboard_height` from `UIKeyboardWillChangeFrameNotification` and flushes.
pub(crate) fn handle_keyboard_height_change(keyboard_height: f32) {
    scion_core::crash::guard_mut("handle_keyboard_height_change", || (), || {

        APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                state.keyboard_height = keyboard_height;
                let mut vp = state.runtime.viewport();
                vp.keyboard_height = keyboard_height;
                state.runtime.set_viewport(vp);
                state.flush_all(false);
            }
        });
    });
}

/// Updates live `Viewport.font_scale` from `UIContentSizeCategoryDidChangeNotification` and flushes.
pub(crate) fn handle_content_size_change(font_scale: f32) {
    scion_core::crash::guard_mut("handle_content_size_change", || (), || {

        APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                let mut vp = state.runtime.viewport();
                vp.font_scale = font_scale;
                state.runtime.set_viewport(vp);
                state.flush_all(false);
            }
        });
    });
}

/// Delivers an application lifecycle event to the runtime and flushes.
pub(crate) fn handle_lifecycle(event: LifecycleEvent) {
    scion_core::crash::guard_mut("handle_lifecycle", || (), || {

        APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                if event == LifecycleEvent::LowMemory {
                    state.glyphs.clear();
                }
                #[cfg(feature = "ota")]
                if let Some(guest) = state.guest.as_mut() {
                    if let Ok(ops) = guest.on_lifecycle(event) {
                        let viewport = state.runtime.viewport();
                        state.mounter.apply_guest_frame(&ops, viewport);
                    }
                    return;
                }
                if state.runtime.dispatch_lifecycle(event) {
                    state.flush_all(false);
                }
            }
        });
    });
}

pub(crate) fn handle_view_controller_viewport_change(
    mtm: MainThreadMarker,
    override_size: Option<(f32, f32)>,
) {
    scion_core::crash::guard_mut("handle_view_controller_viewport_change", || (), || {
        APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                state.sync_viewport_and_flush(mtm, override_size);
            }
        });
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
            handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, previous: Option<&UITraitCollection>) {
            // SAFETY: Calling superclass `traitCollectionDidChange:` on the main thread.
            unsafe {
                let _: () = msg_send![super(self), traitCollectionDidChange: previous];
            }
            handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
            // A new screen or trait environment can change the panel's refresh ceiling.
            handle_display_change();
        }

        /// Debug builds take first responder so shake reaches this controller (text fields
        /// still take it while editing; their motion events bubble up here).
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            cfg!(any(debug_assertions, feature = "devtools"))
        }

        #[unsafe(method(viewDidAppear:))]
        fn view_did_appear(&self, animated: bool) {
            // SAFETY: Calling superclass `viewDidAppear:` on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewDidAppear: animated];
            }
            #[cfg(any(debug_assertions, feature = "devtools"))]
            {
                // SAFETY: plain UIResponder message on the main thread.
                let _: bool = unsafe { msg_send![self, becomeFirstResponder] };
            }
        }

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

impl ScionRootViewController {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `UIViewController::init` is valid with `()` ivars on the main thread.
        unsafe { msg_send![mtm.alloc::<Self>(), init] }
    }
}

/// Fires [`crate::hook_bus::OPEN_URL`] for every URL in a scene's open-URL context set (runtime
/// opens and cold-launch deep links alike).
fn fire_open_url_contexts(contexts: &NSSet<UIOpenURLContext>) {
    for context in contexts.to_vec() {
        if let Some(url) = context.URL().absoluteString() {
            crate::hook_bus::fire(crate::hook_bus::OPEN_URL, &url.to_string());
        }
    }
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
            _session: &UISceneSession,
            connection_options: &UISceneConnectionOptions,
        ) {
            let mtm = MainThreadMarker::from(self);
            if let Some(window_scene) = scene.downcast_ref::<UIWindowScene>() {
                let window = bootstrap_window_for_scene(window_scene, mtm);
                SCENE_WINDOW.with(|cell| {
                    *cell.borrow_mut() = Some(window);
                });
            }
            // Cold-launch deep links arrive through the connection options, not `scene:openURLContexts:`.
            //
            // `-[UISceneConnectionOptions URLContexts]` returns `nil` on a normal (non-URL) home-screen
            // launch, but the objc2-ui-kit 0.3.2 generated accessor models it as non-null and panics on
            // that `nil` (→ `std::terminate` → SIGABRT before the first frame). Read it nullably via a
            // raw `msg_send!` so a normal launch skips it and only an actual URL launch fires.
            // SAFETY: `URLContexts` is a valid nullary selector on `UISceneConnectionOptions`; the
            // nullable `Option<Retained<_>>` return correctly models its documented `nil`.
            let url_contexts: Option<Retained<NSSet<UIOpenURLContext>>> =
                unsafe { msg_send![connection_options, URLContexts] };
            if let Some(url_contexts) = url_contexts {
                fire_open_url_contexts(&url_contexts);
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn scene_did_become_active(&self, _scene: &UIScene) {
            handle_lifecycle(LifecycleEvent::Foreground);
            crate::hook_bus::fire(crate::hook_bus::DID_BECOME_ACTIVE, "");
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn scene_will_resign_active(&self, _scene: &UIScene) {
            handle_lifecycle(LifecycleEvent::Inactive);
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn scene_did_enter_background(&self, _scene: &UIScene) {
            handle_lifecycle(LifecycleEvent::Background);
            crate::hook_bus::fire(crate::hook_bus::DID_ENTER_BACKGROUND, "");
        }

        #[unsafe(method(scene:openURLContexts:))]
        fn scene_open_url_contexts(&self, _scene: &UIScene, url_contexts: &NSSet<UIOpenURLContext>) {
            fire_open_url_contexts(url_contexts);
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

        #[unsafe(method(application:didRegisterForRemoteNotificationsWithDeviceToken:))]
        fn application_did_register_for_remote_notifications(
            &self,
            _application: &UIApplication,
            device_token: &NSData,
        ) {
            // The raw APNs token arrives here; forward it as lowercase hex to `sdk::push`.
            #[cfg(feature = "sdk-push")]
            {
                let hex = scion_platform::sdk::push::apns_token_hex(&device_token.to_vec());
                scion_platform::sdk::push::dispatch_token(scion_platform::sdk::push::PushToken {
                    platform: "ios",
                    token: hex,
                });
            }
            #[cfg(not(feature = "sdk-push"))]
            let _ = device_token;
        }

        #[unsafe(method(application:didFailToRegisterForRemoteNotificationsWithError:))]
        fn application_did_fail_to_register_for_remote_notifications(
            &self,
            _application: &UIApplication,
            error: &NSError,
        ) {
            crate::hook_bus::fire(
                crate::hook_bus::REMOTE_REGISTRATION_FAILED,
                &error.localizedDescription().to_string(),
            );
        }

    }
);

fn bootstrap_window_for_scene(
    window_scene: &UIWindowScene,
    mtm: MainThreadMarker,
) -> Retained<UIWindow> {
    let window = UIWindow::initWithWindowScene(mtm.alloc(), window_scene);
    let root_vc = ScionRootViewController::new(mtm);
    let nav_vc = UINavigationController::initWithRootViewController(mtm.alloc(), root_vc.as_ref());
    nav_vc.setNavigationBarHidden(true);

    let root_view: Retained<UIView> = root_vc
        .view()
        .unwrap_or_else(|| UIView::initWithFrame(mtm.alloc(), window.bounds()));
    root_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    window.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    window.setRootViewController(Some(nav_vc.as_ref()));
    window.makeKeyAndVisible();

    let builder = PENDING_BUILDER.with(|cell| cell.borrow_mut().take());
    let state = boot_state(window.clone(), root_view, Some(nav_vc), builder, mtm);
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    window
}

/// Whether a Scion runtime already runs in this process (one per process: the app's, or the
/// first embedded `ScionViewController`'s).
pub(crate) fn runtime_booted() -> bool {
    APP_STATE.with(|cell| cell.borrow().is_some())
}

/// Boots the runtime for `builder` into `root_view` (inside `window`), with `nav` for pushes and
/// sheets, and installs it as the process's runtime. Used by the app bootstrap and by an
/// embedding [`crate::brownfield::ScionViewController`].
pub(crate) fn boot_embedded(
    window: Retained<UIWindow>,
    root_view: Retained<UIView>,
    nav: Option<Retained<UINavigationController>>,
    builder: AppBuilder,
    mtm: MainThreadMarker,
) {
    let state = boot_state(window, root_view, nav, Some(builder), mtm);
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });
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
    crate::net::install();
    crate::secure_storage::KeychainStorage::install();
    scion_core::crash::install_panic_hook();
    #[cfg(any(feature = "sdk-permissions", feature = "sdk-push", feature = "sdk-haptics", feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network", feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-share", feature = "sdk-system-ui", feature = "sdk-document-picker"))]
    crate::sdk::install_all();
    let viewport = read_viewport_from_window(&window, &root_view, 0.0, mtm);
    let mut runtime = Runtime::with_viewport(viewport);

    let layout = LayoutEngine::new();
    let measurer = IosTextMeasurer::new(mtm);
    let mut mounter = IosMounter::new(root_view.clone(), mtm);
    if let Some(nav_vc) = nav_vc {
        mounter.set_navigation_controller(nav_vc);
    }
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
        _display_link: Some(display_link),
        _display_target: Some(display_target),
        builder,
        last_input_s: 0.0,
        #[cfg(any(debug_assertions, feature = "devtools"))]
        devtools: crate::devtools::IosDevtools::install(window.clone(), mtm),
    };
    state.runtime.set_waker(std::sync::Arc::new(IosWaker));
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
    let mtm = MainThreadMarker::new().expect("run_ios_app must be called on the iOS main thread");
    // Ensure both delegate classes are registered with the Objective-C runtime before launch.
    let _ = ScionSceneDelegate::class();
    PENDING_BUILDER.with(|cell| {
        *cell.borrow_mut() = Some(std::rc::Rc::new(builder));
    });

    let delegate_name = NSString::from_class(ScionAppDelegate::class());
    UIApplication::main(None, Some(&delegate_name), mtm);
}
