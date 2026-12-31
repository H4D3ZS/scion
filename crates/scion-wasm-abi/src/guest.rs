//! Guest-side Scion Wasm runtime harness and quarantined `wasm32-unknown-unknown` linear-memory
//! `extern "C"` exports/imports (`feature = "guest-exports"`).

use scion_core::{LifecycleEvent, MutationOp, Runtime, Viewport};
use scion_layout::{LayoutEngine, TextMeasurer};

use crate::codec::{AbiError, decode_guest_event, decode_viewport, encode_mutation_ops};

mod tactile;

pub use tactile::{HostAction, encode_host_actions};

/// Self-contained guest runtime wrapping `scion-core`'s [`Runtime`] and `scion-layout`'s
/// [`LayoutEngine`] to drive frames over the binary Wasm ABI.
pub struct GuestRuntime {
    runtime: Runtime,
    layout: LayoutEngine,
    /// Shared motion bookkeeping and physics, stepped from the host's frame callback
    /// (`requestAnimationFrame` in a browser). Identical engine to iOS and Android.
    motion: scion_core::MotionHost,
    /// Reused encode buffer for [`Self::step_motion`], so a steady animation allocates nothing.
    motion_buffer: Vec<u8>,
    /// Presses, pops, charts and anchored surfaces, which a phone's mounter plays itself.
    tactile: tactile::Tactile,
    /// The app's root builder, re-run when `scion_layout::lifecycle::request_rebuild` fires.
    /// `None` for a guest constructed directly in a test, which then has no rebuild to honour.
    rebuild_builder: Option<fn(&mut Runtime)>,
    /// True after a callback ran during a motion frame (a play that ended, a drag), so the host
    /// flushes what it changed.
    pending_flush: bool,
}

impl GuestRuntime {
    fn around(runtime: Runtime, layout: LayoutEngine) -> Self {
        let mut motion = scion_core::MotionHost::new();
        // The host may have said so before there was a guest to tell.
        motion.set_reduce_motion(scion_layout::motion::reduced_motion());
        Self {
            runtime,
            layout,
            motion,
            motion_buffer: Vec::new(),
            tactile: tactile::Tactile::default(),
            rebuild_builder: None,
            pending_flush: false,
        }
    }

    /// Lets motion read a flush before the host applies it: an exiting node's destroy is withheld so
    /// its element survives the animation, and a moved rectangle becomes a FLIP play-back.
    fn start_motion(&mut self, ops: &mut Vec<MutationOp>) {
        self.motion.observe(ops);
        self.motion.drain_requests();
        self.tactile.collect(ops, &self.runtime);
    }

    /// Initializes a new [`GuestRuntime`] from a binary-encoded [`Viewport`] and user app builder.
    pub fn init(
        viewport_bytes: &[u8],
        builder: impl FnOnce(&mut Runtime),
        measurer: &mut impl TextMeasurer,
    ) -> Result<(Self, Vec<u8>), AbiError> {
        let viewport = decode_viewport(viewport_bytes)?;
        let mut runtime = Runtime::with_viewport(viewport);
        builder(&mut runtime);

        let mut layout = LayoutEngine::new();
        let mut ops = runtime.flush_mutations();
        ops.extend(layout.compute(&mut runtime, measurer));
        let mut guest = Self::around(runtime, layout);
        guest.start_motion(&mut ops);
        Ok((guest, encode_mutation_ops(&ops)))
    }

    /// Like [`Self::init`], then restores `snapshot` (a hot reload's pre-reload state) before the
    /// first flush, so the first frame already shows the preserved state.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn init_hot(
        viewport_bytes: &[u8],
        builder: impl FnOnce(&mut Runtime),
        measurer: &mut impl TextMeasurer,
        snapshot: Option<&scion_core::hot::HotSnapshot>,
    ) -> Result<(Self, Vec<u8>, scion_core::hot::RehydrateReport), AbiError> {
        let viewport = decode_viewport(viewport_bytes)?;
        let mut runtime = Runtime::with_viewport(viewport);
        builder(&mut runtime);
        let report = snapshot.map(|s| runtime.hot_restore(s)).unwrap_or_default();
        let mut layout = LayoutEngine::new();
        let mut ops = runtime.flush_mutations();
        ops.extend(layout.compute(&mut runtime, measurer));
        let mut guest = Self::around(runtime, layout);
        guest.start_motion(&mut ops);
        Ok((guest, encode_mutation_ops(&ops), report))
    }

    /// The hot-reload snapshot of this guest's state.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[must_use]
    pub fn hot_snapshot(&self) -> scion_core::hot::HotSnapshot {
        self.runtime.hot_snapshot()
    }

    /// Re-runs `builder` on a fresh runtime with this guest's state restored (a design-token
    /// patch), adopting the mounted views when the tree is unchanged, and returns the encoded
    /// diff.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn rebuild_hot(&mut self, builder: impl FnOnce(&mut Runtime), measurer: &mut impl TextMeasurer) -> Vec<u8> {
        let snapshot = self.runtime.hot_snapshot();
        let mut fresh = Runtime::with_viewport(self.runtime.host_viewport());
        builder(&mut fresh);
        let _ = fresh.hot_restore(&snapshot);
        let teardown = self.replace_tree(&mut fresh);
        self.runtime.hot_teardown();
        self.runtime = fresh;
        encode_mutation_ops(&self.flush_replaced(teardown, measurer))
    }

    /// Dispatches a binary-encoded [`crate::GuestEvent`], flushes minimal diffs + layout, and
    /// returns the encoded `Vec<MutationOp>` batch.
    pub fn dispatch_event(
        &mut self,
        event_bytes: &[u8],
        measurer: &mut impl TextMeasurer,
    ) -> Result<Vec<u8>, AbiError> {
        let event = decode_guest_event(event_bytes)?;
        let _ = self.runtime.dispatch_event(event.handler_id, event.payload);
        Ok(self.flush_encoded(measurer))
    }

    /// Advances the deterministic `VirtualClock` by `ms` milliseconds and returns encoded diffs.
    pub fn advance_clock(&mut self, ms: u64, measurer: &mut impl TextMeasurer) -> Vec<u8> {
        self.pending_flush = false;
        if ms > 0 {
            let _ = self.runtime.advance_clock(ms);
        }
        self.flush_encoded(measurer)
    }

    /// Whether timers, or what a callback of a motion frame changed, are waiting to be flushed.
    #[must_use]
    pub fn clock_pending(&self) -> bool {
        self.pending_flush || self.runtime.clock().pending_count() > 0
    }

    /// Applies an updated binary-encoded [`Viewport`] and returns encoded layout/style diffs.
    pub fn on_viewport(
        &mut self,
        viewport_bytes: &[u8],
        measurer: &mut impl TextMeasurer,
    ) -> Result<Vec<u8>, AbiError> {
        let viewport = decode_viewport(viewport_bytes)?;
        self.runtime.set_viewport(viewport);
        if self.runtime.needs_restyle() {
            scion_layout::lifecycle::request_rebuild();
        }
        Ok(self.flush_encoded(measurer))
    }

    /// Delivers an application lifecycle event and returns encoded diffs.
    pub fn on_lifecycle(
        &mut self,
        event: LifecycleEvent,
        measurer: &mut impl TextMeasurer,
    ) -> Vec<u8> {
        self.runtime.dispatch_lifecycle(event);
        if event != LifecycleEvent::Foreground {
            // A hidden tab stops getting frames; re-base so the next one measures from itself.
            self.motion.suspend();
        }
        self.flush_encoded(measurer)
    }

    /// Returns a reference to the inner [`Runtime`].
    #[inline]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Returns the active [`Viewport`].
    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.runtime.viewport()
    }

    /// Flushes whatever changed since the last call (e.g. network results woke tasks) and
    /// returns the encoded diff.
    pub fn flush(&mut self, measurer: &mut impl TextMeasurer) -> Vec<u8> {
        self.flush_encoded(measurer)
    }

    /// Steps one displayed frame of motion and returns the encoded
    /// [`scion_core::motion_wire`] batch, or an empty slice when nothing is animating.
    ///
    /// `now_secs` is the host frame callback's own timestamp (`requestAnimationFrame`'s
    /// `DOMHighResTimeStamp`, in seconds), never a wall clock. An empty result is the host's signal
    /// that it can stop scheduling frames until something wakes it again.
    pub fn step_motion(&mut self, now_secs: f64) -> &[u8] {
        if !self.motion.step(now_secs, &mut self.motion_buffer) {
            self.motion_buffer.clear();
        }
        if self.runtime.end_plays(self.motion.take_ended()) {
            self.pending_flush = true;
        }
        &self.motion_buffer
    }

    /// Whether any motion is still live, so the host knows whether to keep requesting frames.
    #[must_use]
    pub fn motion_is_idle(&self) -> bool {
        self.motion.is_idle()
    }

    /// Reports one pan recognizer sample from the host's pointer handlers: to the engine, which moves
    /// the view, and to the view's own `.on_pan(..)`, which may want to do something about it.
    pub fn push_pan_sample(&mut self, sample: scion_core::PanSample) {
        self.motion.push_pan_sample(sample);
        self.pending_flush |= self.runtime.dispatch_pan(&sample);
    }

    /// Reports a scroll container's offset (points) from the host's scroll handler.
    pub fn push_scroll_offset(&mut self, node: scion_core::NodeId, x: f32, y: f32) {
        self.motion.push_scroll_offset(node, x, y);
    }

    /// Mirrors the platform's reduced-motion preference (`prefers-reduced-motion: reduce` in a
    /// browser) into the engine, and into what this thread builds and queues from here on.
    pub fn set_reduce_motion(&mut self, reduced: bool) {
        scion_layout::motion::set_reduced_motion(reduced);
        self.motion.set_reduce_motion(reduced);
    }

    /// Plays the [`scion_layout::motion`] commands of the last flush and returns what the host has
    /// to do itself. Ask after applying every batch of ops; a host that never asks gets no backlog.
    pub fn take_host_actions(&mut self) -> Vec<HostAction> {
        self.tactile.play(&mut self.motion, &self.runtime)
    }

    /// Reports that `node`, which the host was told to [watch](HostAction::WatchPress), was pressed
    /// or let go.
    pub fn press(&mut self, node: scion_core::NodeId, down: bool) {
        self.tactile.press(node, down, &mut self.motion, &self.runtime);
    }

    /// Answers a [`HostAction::Measure`] made for `node`, with a rectangle in points from the root's
    /// origin.
    pub fn measured(&mut self, node: scion_core::NodeId, rect: scion_core::Frame) -> Option<HostAction> {
        self.tactile.measured(node, rect, &mut self.motion, &self.runtime)
    }

    /// The motion bookkeeping, for the acceptance probe to read poses from and to stop channels in.
    #[cfg(feature = "motion-acceptance")]
    pub fn motion_host_mut(&mut self) -> &mut scion_core::MotionHost {
        &mut self.motion
    }

    /// Takes the gesture recognizers the browser still has to attach. One that starts with a long press is not among them: the
    /// page has none, and a drag that began at once would take every attempt to scroll for one.
    pub fn take_motion_binds(&mut self) -> Vec<scion_core::GestureBind> {
        let mut binds = self.motion.take_pending_binds();
        binds.retain(|bind| match bind {
            scion_core::GestureBind::Pan(node) => {
                let start = self.motion.pan_config(*node).map(|config| config.start);
                start != Some(scion_core::PanStart::LongPress)
            }
            _ => true,
        });
        binds
    }

    /// Registers the root builder to re-run when the app calls
    /// [`scion_layout::lifecycle::request_rebuild`].
    ///
    /// Without this a rebuild request is silently dropped, which is what used to make a live theme
    /// switch or a structural "reset" work on iOS and Android but do nothing in a browser.
    pub fn set_rebuild_builder(&mut self, builder: fn(&mut Runtime)) {
        self.rebuild_builder = Some(builder);
    }

    /// Tears down the tree and re-runs the root builder on the [successor](Runtime::successor) of the
    /// runtime, adopting the mounted views when the rebuilt tree is identical.
    ///
    /// A switch of the appearance keeps the state of the app. After a rebuild the app asked for, state
    /// that has to survive lives outside the runtime, exactly as [`scion_layout::lifecycle`] documents.
    fn rebuild(&mut self, builder: fn(&mut Runtime), measurer: &mut impl TextMeasurer) -> Vec<MutationOp> {
        let mut fresh = self.runtime.successor();
        builder(&mut fresh);
        let teardown = self.replace_tree(&mut fresh);
        self.runtime = fresh;
        self.flush_replaced(teardown, measurer)
    }

    /// Adopts the mounted views into `fresh` when nothing structural changed, in which case motion
    /// carries on untouched; otherwise returns the ops that take the old tree down.
    fn replace_tree(&mut self, fresh: &mut Runtime) -> Vec<MutationOp> {
        if fresh.adopt_mounted_from(&self.runtime) {
            // The views are the ones already there: only what restyles them has to be said again.
            scion_layout::motion::retain_restyles();
            return Vec::new();
        }
        self.layout = LayoutEngine::new();
        self.tactile.reset();
        self.motion.begin_rebuild(&self.runtime, fresh)
    }

    /// Flushes the tree that replaced the old one: `teardown`, then the new tree, then the views
    /// still playing their exit.
    fn flush_replaced(&mut self, teardown: Vec<MutationOp>, measurer: &mut impl TextMeasurer) -> Vec<MutationOp> {
        let mut fresh = self.runtime.flush_mutations();
        fresh.extend(self.layout.compute(&mut self.runtime, measurer));
        // Motion reads the new tree alone. The teardown names old ids, which the new tree reuses.
        self.motion.observe(&mut fresh);
        self.tactile.collect(&mut fresh, &self.runtime);
        let mut ops = teardown;
        ops.append(&mut fresh);
        ops.extend(self.motion.finish_rebuild(&self.runtime));
        self.motion.drain_requests();
        ops
    }

    fn flush_encoded(&mut self, measurer: &mut impl TextMeasurer) -> Vec<u8> {
        // Honour a rebuild the app asked for, the same way the iOS and Android shells do at the
        // top of their frame.
        if scion_layout::lifecycle::take_rebuild_request()
            && let Some(builder) = self.rebuild_builder
        {
            return encode_mutation_ops(&self.rebuild(builder, measurer));
        }
        let mut ops: Vec<MutationOp> = self.runtime.flush_mutations();
        if self.runtime.is_layout_dirty() {
            ops.extend(self.layout.compute(&mut self.runtime, measurer));
        }
        self.start_motion(&mut ops);
        encode_mutation_ops(&ops)
    }
}

/// Quarantined `wasm32-unknown-unknown` raw linear-memory FFI exports and sandboxed `scion_host`
/// imports (enabled only with `feature = "guest-exports"`).
#[cfg(all(target_arch = "wasm32", feature = "guest-exports"))]
pub mod wasm_exports {
    use std::cell::RefCell;

    use scion_core::{LifecycleEvent, Runtime, WidgetKind};
    use scion_layout::rich::{self, RichSpan};
    use scion_layout::{TextMeasurer, TextTraits};

    use super::GuestRuntime;
    use crate::codec::{HostEffectRequest, encode_host_effect};
    use crate::{ABI_VERSION, control_measure, encode_measure, pack_ptr_len, unpack_size_f32};

    #[cfg(feature = "motion-acceptance")]
    mod probe;

    #[link(wasm_import_module = "scion_host")]
    unsafe extern "C" {
        fn host_measure_text(
            text_ptr: u32,
            text_len: u32,
            font_size: f32,
            weight: u32,
            max_width: f32,
        ) -> u64;
        fn host_emit_effect(ptr: u32, len: u32) -> i32;
        fn host_log(level: u32, msg_ptr: u32, msg_len: u32);
        fn host_net(ptr: u32, len: u32) -> i32;
        fn host_storage(op: u32, name_ptr: u32, name_len: u32, ptr: u32, len: u32) -> i32;
    }

    /// Routes `scion::net` through the host app's transport (`scion_host::host_net`).
    fn install_net_bridge() {
        scion_net::set_transport(std::sync::Arc::new(scion_net::bridge::BridgeTransport::new(|bytes: &[u8]| {
            // SAFETY: Passes a valid buffer slice in Wasm linear memory to the sandboxed host import.
            let status = unsafe { host_net(bytes.as_ptr() as u32, bytes.len() as u32) };
            if status != 0 {
                log_to_host(3, &format!("host_net refused a request ({status})"));
            }
        })));
    }

    /// Keeps the files of `scion::storage` with the host (`scion_host::host_storage`).
    fn install_host_disk() {
        use scion_platform::storage::disk::{HostDisk, install_disk};
        install_disk(std::sync::Arc::new(HostDisk::new(|op, name: &str, buffer: &mut [u8]| {
            // SAFETY: Passes a valid name and a buffer of the guest's own, which the host fills no further
            // than its length.
            unsafe {
                host_storage(
                    op as u32,
                    name.as_ptr() as u32,
                    name.len() as u32,
                    buffer.as_mut_ptr() as u32,
                    buffer.len() as u32,
                )
            }
        })));
    }

    /// `TextMeasurer` delegating directly to the sandboxed `scion_host::host_measure_text` import.
    pub struct HostImportMeasurer;

    impl TextMeasurer for HostImportMeasurer {
        fn measure(
            &mut self,
            text: &str,
            font_size: f32,
            weight: u16,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            self.measure_with_traits(text, font_size, weight, TextTraits::default(), max_width)
        }

        fn measure_rich(
            &mut self,
            spans: &[RichSpan],
            font_size: f32,
            weight: u16,
            traits: TextTraits,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            self.measure_with_traits(&rich::encode(spans), font_size, weight, traits, max_width)
        }

        fn measure_with_traits(
            &mut self,
            text: &str,
            font_size: f32,
            weight: u16,
            traits: TextTraits,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            let (text, weight) = encode_measure(text, weight, &traits);
            let max_w = max_width.unwrap_or(-1.0);
            // SAFETY: Passes valid UTF-8 slice pointer/length in Wasm linear memory to host import.
            let packed = unsafe {
                host_measure_text(
                    text.as_ptr() as u32,
                    text.len() as u32,
                    font_size,
                    weight,
                    max_w,
                )
            };
            unpack_size_f32(packed)
        }

        fn control_size(&mut self, kind: WidgetKind) -> (f32, f32) {
            // SAFETY: An empty text and numbers.
            unpack_size_f32(unsafe { host_measure_text(0, 0, 0.0, control_measure(kind), -1.0) })
        }
    }

    /// Emits a sandboxed [`HostEffectRequest`] to the host via `scion_host::host_emit_effect`.
    pub fn emit_host_effect(effect: &HostEffectRequest) -> i32 {
        let bytes = encode_host_effect(effect);
        // SAFETY: Passes valid buffer slice in Wasm linear memory to sandboxed host import.
        unsafe { host_emit_effect(bytes.as_ptr() as u32, bytes.len() as u32) }
    }

    /// Emits a diagnostic log message via `scion_host::host_log`.
    pub fn log_to_host(level: u32, msg: &str) {
        // SAFETY: Passes valid UTF-8 slice in Wasm linear memory to sandboxed host import.
        unsafe { host_log(level, msg.as_ptr() as u32, msg.len() as u32) }
    }

    thread_local! {
        /// Pre-reload state handed over by the host before `scion_init` (`scion dev`).
        #[cfg(any(debug_assertions, feature = "devtools"))]
        static PENDING_HOT: RefCell<Option<scion_core::hot::HotSnapshot>> = const { RefCell::new(None) };
        #[cfg(any(debug_assertions, feature = "devtools"))]
        static HOT_REPORT: RefCell<scion_core::hot::RehydrateReport> = RefCell::new(scion_core::hot::RehydrateReport::default());
        static BUFFERS: RefCell<std::collections::BTreeMap<u32, Box<[u8]>>> = const {RefCell::new(std::collections::BTreeMap::new())};
        static APP_BUILDER: RefCell<Option<fn(&mut Runtime)>> = const { RefCell::new(None) };
        static GUEST_STATE: RefCell<Option<GuestRuntime>> = const { RefCell::new(None) };
    }

    /// Registers the guest application builder invoked by `scion_init`.
    pub fn register_guest_app(builder: fn(&mut Runtime)) {
        APP_BUILDER.with(|slot| *slot.borrow_mut() = Some(builder));
    }

    fn alloc_and_write(bytes: &[u8]) -> u64 {
        let len = bytes.len() as u32;
        if len == 0 {
            return pack_ptr_len(0, 0);
        }
        pack_ptr_len(register_buffer(bytes.into()), len)
    }

    fn register_buffer(mut bytes: Box<[u8]>) -> u32 {
        let ptr = bytes.as_mut_ptr() as u32;
        BUFFERS.with(|buffers| buffers.borrow_mut().insert(ptr, bytes));
        ptr
    }

    fn read_linear_slice(ptr: u32, len: u32) -> Vec<u8> {
        BUFFERS.with(|buffers| {
            buffers
                .borrow()
                .get(&ptr)
                .and_then(|bytes| bytes.get(..len as usize))
                .unwrap_or_default()
                .to_vec()
        })
    }

    /// Entry point invoked by the `export_guest_app!` macro inside `scion_init`.
    pub fn run_init(vp_ptr: u32, vp_len: u32, builder: fn(&mut Runtime)) -> u64 {
        // A panic aborts the guest with a bare `unreachable` trap; log where it happened first so
        // `scion dev` can point the error banner at the Rust line.
        #[cfg(any(debug_assertions, feature = "devtools"))]
        std::panic::set_hook(Box::new(|info| {
            let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
            let message = info.payload().downcast_ref::<&str>().map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".to_string());
            log_to_host(3, &format!("panicked at {at}: {message}"));
        }));
        register_guest_app(builder);
        install_net_bridge();
        install_host_disk();
        let packed = scion_init_inner(vp_ptr, vp_len);
        // The guest keeps the builder so `request_rebuild` can re-run it, like the native shells.
        GUEST_STATE.with(|slot| {
            if let Some(guest) = slot.borrow_mut().as_mut() {
                guest.set_rebuild_builder(builder);
            }
        });
        packed
    }

    /// Returns a JSON store summary for the browser agent bridge.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_store_summary() -> u64 {
        GUEST_STATE.with(|slot| {
            let state=slot.borrow();
            let Some(app)=state.as_ref() else {return 0};
            let rt=app.runtime();
            #[cfg(debug_assertions)]
            let value=serde_json::json!({"ok":true,"store_count":rt.store_count(),"stores":rt.store_snapshots(),"history":rt.store_history()});
            #[cfg(not(debug_assertions))]
            // An empty list would say that no store exists or that nothing has happened.
            let value=serde_json::json!({
                "ok":false,
                "status":"unsupported",
                "reason":"this guest is a release build, and those hold no snapshots or history of stores; a debug build does",
                "store_count":rt.store_count(),
                "stores":null,
                "history":null,
            });
            alloc_and_write(value.to_string().as_bytes())
        })
    }

    /// Exported ABI version probe.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_abi_version() -> u32 {
        ABI_VERSION
    }

    /// Exported guest linear-memory allocator.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_alloc(len: u32) -> u32 {
        if len == 0 {
            return 0;
        }
        register_buffer(vec![0; len as usize].into_boxed_slice())
    }

    /// Releases a buffer returned by this guest.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_free(ptr: u32, len: u32) {
        BUFFERS.with(|buffers| {
            let mut buffers = buffers.borrow_mut();
            if buffers.get(&ptr).is_some_and(|b| b.len() == len as usize) {
                buffers.remove(&ptr);
            }
        });
    }

    fn scion_init_inner(vp_ptr: u32, vp_len: u32) -> u64 {
        let vp_bytes = read_linear_slice(vp_ptr, vp_len);
        let builder = APP_BUILDER.with(|slot| *slot.borrow());
        let Some(builder) = builder else {
            log_to_host(3, "scion_init called before register_guest_app");
            return pack_ptr_len(0, 0);
        };
        let mut measurer = HostImportMeasurer;
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let started = {
            let pending = PENDING_HOT.with(|p| p.borrow_mut().take());
            GuestRuntime::init_hot(&vp_bytes, builder, &mut measurer, pending.as_ref()).map(|(guest, encoded, report)| {
                for warning in &report.warnings {
                    log_to_host(2, &format!("hot reload: {warning}"));
                }
                HOT_REPORT.with(|r| *r.borrow_mut() = report);
                (guest, encoded)
            })
        };
        #[cfg(not(any(debug_assertions, feature = "devtools")))]
        let started = GuestRuntime::init(&vp_bytes, builder, &mut measurer);
        match started {
            Ok((guest, encoded)) => {
                GUEST_STATE.with(|slot| *slot.borrow_mut() = Some(guest));
                alloc_and_write(&encoded)
            }
            Err(err) => {
                log_to_host(3, &format!("scion_init decode error: {err}"));
                pack_ptr_len(0, 0)
            }
        }
    }

    /// Exported guest event dispatcher returning packed `(ptr, len)` of encoded `Vec<MutationOp>`.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_dispatch_event(ptr: u32, len: u32) -> u64 {
        let ev_bytes = read_linear_slice(ptr, len);
        let mut measurer = HostImportMeasurer;
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(guest) = guard.as_mut() else {
                return pack_ptr_len(0, 0);
            };
            match guest.dispatch_event(&ev_bytes, &mut measurer) {
                Ok(encoded) => alloc_and_write(&encoded),
                Err(err) => {
                    log_to_host(3, &format!("scion_dispatch_event error: {err}"));
                    pack_ptr_len(0, 0)
                }
            }
        })
    }

    /// Steps one displayed frame of motion, returning packed `(ptr, len)` of an encoded
    /// [`scion_core::motion_wire`] batch — or `(0, 0)` when nothing is animating, which is the
    /// host's signal to stop scheduling frames.
    ///
    /// `now_micros` is the host frame callback's own timestamp (`requestAnimationFrame`'s
    /// `DOMHighResTimeStamp` in microseconds), so the step measures real displayed time rather
    /// than a wall clock the tab may have been away from.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_motion_frame(now_micros: u64) -> u64 {
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(guest) = guard.as_mut() else {
                return pack_ptr_len(0, 0);
            };
            let encoded = guest.step_motion(now_micros as f64 / 1_000_000.0);
            if encoded.is_empty() {
                return pack_ptr_len(0, 0);
            }
            let copy = encoded.to_vec();
            alloc_and_write(&copy)
        })
    }

    /// Consumes a [`scion_core::motion_wire`] gesture input batch: `1` accepted, `0` malformed.
    ///
    /// The samples are applied by the next [`scion_motion_frame`], so a pointer stream faster than
    /// the display costs one engine pass per displayed frame rather than one per event.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_motion_input(ptr: u32, len: u32) -> u32 {
        let bytes = read_linear_slice(ptr, len);
        let Ok(input) = scion_core::motion_wire::decode_motion_input(&bytes) else {
            log_to_host(3, "scion_motion_input: malformed gesture batch");
            return 0;
        };
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(guest) = guard.as_mut() else {
                return 0;
            };
            for sample in input.pans {
                guest.push_pan_sample(sample);
            }
            for (node, x, y) in input.scrolls {
                guest.push_scroll_offset(node, x, y);
            }
            1
        })
    }

    /// The recognizers the host must attach, as packed `(ptr, len)` of an encoded bind list.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_motion_binds() -> u64 {
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(guest) = guard.as_mut() else {
                return pack_ptr_len(0, 0);
            };
            let binds = guest.take_motion_binds();
            if binds.is_empty() {
                return pack_ptr_len(0, 0);
            }
            let mut encoded = Vec::new();
            scion_core::motion_wire::encode_gesture_binds(&binds, &mut encoded);
            alloc_and_write(&encoded)
        })
    }

    /// Plays the last flush's `scion_layout::motion` commands and returns what the host has to do
    /// itself, as packed `(ptr, len)` of [`super::encode_host_actions`]; `(0, 0)` for nothing.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_host_actions() -> u64 {
        GUEST_STATE.with(|slot| {
            let actions = slot.borrow_mut().as_mut().map(GuestRuntime::take_host_actions).unwrap_or_default();
            if actions.is_empty() {
                return pack_ptr_len(0, 0);
            }
            alloc_and_write(&super::encode_host_actions(&actions))
        })
    }

    /// Reports a press (`1`) or release (`0`) of a view the host was told to watch.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_press(node: u64, down: u32) {
        GUEST_STATE.with(|slot| {
            if let Some(guest) = slot.borrow_mut().as_mut() {
                guest.press(scion_core::node_id_from_u64(node), down != 0);
            }
        });
    }

    /// Answers a measurement asked for by [`scion_host_actions`], and returns what follows from it in
    /// the same form.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_measured(node: u64, x: f32, y: f32, width: f32, height: f32) -> u64 {
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let rect = scion_core::Frame { x, y, width, height };
            match guard.as_mut().and_then(|guest| guest.measured(scion_core::node_id_from_u64(node), rect)) {
                Some(action) => alloc_and_write(&super::encode_host_actions(&[action])),
                None => pack_ptr_len(0, 0),
            }
        })
    }

    /// Mirrors the platform's reduced-motion preference into the engine. Told before `scion_init`,
    /// it already holds for what the first build queues.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_set_reduce_motion(reduced: u32) {
        scion_layout::motion::set_reduced_motion(reduced != 0);
        GUEST_STATE.with(|slot| {
            if let Some(guest) = slot.borrow_mut().as_mut() {
                guest.set_reduce_motion(reduced != 0);
            }
        });
    }

    /// Exported guest deterministic clock advancement returning packed `(ptr, len)` of diffs.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_advance_clock(ms: u64) -> u64 {
        let mut measurer = HostImportMeasurer;
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(guest) = guard.as_mut() else {
                return pack_ptr_len(0, 0);
            };
            let encoded = guest.advance_clock(ms, &mut measurer);
            alloc_and_write(&encoded)
        })
    }

    /// `1` while the guest's clock has timers waiting, `2` when what a motion callback changed is ready
    /// to flush immediately (see [`crate::EXPORT_CLOCK_PENDING`]).
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_clock_pending() -> u32 {
        GUEST_STATE.with(|slot| {
            slot.borrow().as_ref().map_or(0, |g| {
                if g.pending_flush {
                    2
                } else if g.runtime().clock().pending_count() > 0 {
                    1
                } else {
                    0
                }
            })
        })
    }

    /// Exported guest lifecycle handler returning packed `(ptr, len)` of diffs.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_on_lifecycle(code: u32) -> u64 {
        let mut measurer = HostImportMeasurer;
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            match (guard.as_mut(), LifecycleEvent::from_code(code)) {
                (Some(guest), Some(event)) => {
                    alloc_and_write(&guest.on_lifecycle(event, &mut measurer))
                }
                _ => pack_ptr_len(0, 0),
            }
        })
    }

    /// Exported network delivery: routes host results to pending `scion::net` futures, then
    /// flushes so the tasks they woke render in the returned diff.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_net_deliver(ptr: u32, len: u32) -> u64 {
        let batch = read_linear_slice(ptr, len);
        if let Err(err) = scion_net::bridge::deliver(&batch) {
            log_to_host(3, &format!("scion_net_deliver: {}", err.text()));
        }
        let mut measurer = HostImportMeasurer;
        GUEST_STATE.with(|slot| match slot.borrow_mut().as_mut() {
            Some(guest) => alloc_and_write(&guest.flush(&mut measurer)),
            None => pack_ptr_len(0, 0),
        })
    }

    /// Exported hot-reload snapshot of the running guest's state (`scion dev`).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_hot_snapshot() -> u64 {
        GUEST_STATE.with(|slot| match slot.borrow().as_ref() {
            Some(guest) => alloc_and_write(&guest.hot_snapshot().to_bytes()),
            None => pack_ptr_len(0, 0),
        })
    }

    /// Hands the pre-reload snapshot to this fresh guest; the next `scion_init` restores it.
    /// Returns 0, or 1 when the snapshot is unreadable (the guest then starts fresh).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_hot_prepare(ptr: u32, len: u32) -> u32 {
        match scion_core::hot::HotSnapshot::from_bytes(&read_linear_slice(ptr, len)) {
            Ok(snapshot) => {
                PENDING_HOT.with(|p| *p.borrow_mut() = Some(snapshot));
                0
            }
            Err(err) => {
                log_to_host(2, &format!("hot reload: ignoring unreadable state snapshot ({err})"));
                1
            }
        }
    }

    /// The [`scion_core::hot::RehydrateReport`] of the last `scion_init`.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_hot_report() -> u64 {
        HOT_REPORT.with(|r| alloc_and_write(&r.borrow().to_bytes()))
    }

    /// Replaces the design-token overrides (a `StateSnapshot` of name -> value), rebuilds with
    /// state preserved and the mounted views adopted, and returns the encoded diff.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_hot_tokens(ptr: u32, len: u32) -> u64 {
        let Ok(tokens) = scion_core::StateSnapshot::from_bytes(&read_linear_slice(ptr, len)) else {
            log_to_host(3, "scion_hot_tokens: unreadable token map");
            return pack_ptr_len(0, 0);
        };
        scion_core::hot::set_token_overrides(tokens.entries().map(|(k, v)| (k.to_string(), v.to_string())));
        let Some(builder) = APP_BUILDER.with(|slot| *slot.borrow()) else {
            return pack_ptr_len(0, 0);
        };
        let mut measurer = HostImportMeasurer;
        GUEST_STATE.with(|slot| match slot.borrow_mut().as_mut() {
            Some(guest) => alloc_and_write(&guest.rebuild_hot(builder, &mut measurer)),
            None => pack_ptr_len(0, 0),
        })
    }

    /// Exported guest viewport update handler returning packed `(ptr, len)` of layout diffs.
    #[unsafe(no_mangle)]
    pub extern "C" fn scion_on_viewport(ptr: u32, len: u32) -> u64 {
        let vp_bytes = read_linear_slice(ptr, len);
        let mut measurer = HostImportMeasurer;
        GUEST_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(guest) = guard.as_mut() else {
                return pack_ptr_len(0, 0);
            };
            match guest.on_viewport(&vp_bytes, &mut measurer) {
                Ok(encoded) => alloc_and_write(&encoded),
                Err(err) => {
                    log_to_host(3, &format!("scion_on_viewport error: {err}"));
                    pack_ptr_len(0, 0)
                }
            }
        })
    }
}

/// Exports the standard `scion_init` Wasm entry point wired to `$builder` (with zero proc-macros).
///
/// Combine with `scion-wasm-abi = { ..., features = ["guest-exports"] }` on `wasm32-unknown-unknown`.
#[macro_export]
macro_rules! export_guest_app {
    ($builder:path) => {
        #[cfg(target_arch = "wasm32")]
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn scion_init(vp_ptr: u32, vp_len: u32) -> u64 {
            $crate::guest::wasm_exports::run_init(vp_ptr, vp_len, $builder)
        }
    };
}
