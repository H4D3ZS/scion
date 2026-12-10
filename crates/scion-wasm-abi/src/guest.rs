//! Guest-side Scion Wasm runtime harness and quarantined `wasm32-unknown-unknown` linear-memory
//! `extern "C"` exports/imports (`feature = "guest-exports"`).

use scion_core::{LifecycleEvent, MutationOp, Runtime, Viewport};
use scion_layout::{LayoutEngine, TextMeasurer};

use crate::codec::{AbiError, decode_guest_event, decode_viewport, encode_mutation_ops};

/// Self-contained guest runtime wrapping `scion-core`'s [`Runtime`] and `scion-layout`'s
/// [`LayoutEngine`] to drive frames over the binary Wasm ABI.
pub struct GuestRuntime {
    runtime: Runtime,
    layout: LayoutEngine,
}

impl GuestRuntime {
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

        let encoded = encode_mutation_ops(&ops);
        Ok((Self { runtime, layout }, encoded))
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
        Ok((Self { runtime, layout }, encode_mutation_ops(&ops), report))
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
        let mut fresh = Runtime::with_viewport(self.runtime.viewport());
        builder(&mut fresh);
        let _ = fresh.hot_restore(&snapshot);
        let mut ops: Vec<MutationOp> = Vec::new();
        if !fresh.adopt_mounted_from(&self.runtime) {
            ops.extend(self.runtime.nodes().map(|(id, _)| MutationOp::DestroyView { id }));
            self.layout = LayoutEngine::new();
        }
        self.runtime.hot_teardown();
        self.runtime = fresh;
        ops.extend(self.runtime.flush_mutations());
        ops.extend(self.layout.compute(&mut self.runtime, measurer));
        encode_mutation_ops(&ops)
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
        let _ = self.runtime.advance_clock(ms);
        self.flush_encoded(measurer)
    }

    /// Applies an updated binary-encoded [`Viewport`] and returns encoded layout/style diffs.
    pub fn on_viewport(
        &mut self,
        viewport_bytes: &[u8],
        measurer: &mut impl TextMeasurer,
    ) -> Result<Vec<u8>, AbiError> {
        let viewport = decode_viewport(viewport_bytes)?;
        self.runtime.set_viewport(viewport);
        Ok(self.flush_encoded(measurer))
    }

    /// Delivers an application lifecycle event and returns encoded diffs.
    pub fn on_lifecycle(
        &mut self,
        event: LifecycleEvent,
        measurer: &mut impl TextMeasurer,
    ) -> Vec<u8> {
        self.runtime.dispatch_lifecycle(event);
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

    fn flush_encoded(&mut self, measurer: &mut impl TextMeasurer) -> Vec<u8> {
        let mut ops: Vec<MutationOp> = self.runtime.flush_mutations();
        if self.runtime.is_layout_dirty() {
            ops.extend(self.layout.compute(&mut self.runtime, measurer));
        }
        encode_mutation_ops(&ops)
    }
}

/// Quarantined `wasm32-unknown-unknown` raw linear-memory FFI exports and sandboxed `scion_host`
/// imports (enabled only with `feature = "guest-exports"`).
#[cfg(all(target_arch = "wasm32", feature = "guest-exports"))]
pub mod wasm_exports {
    use std::cell::RefCell;

    use scion_core::{LifecycleEvent, Runtime};
    use scion_layout::TextMeasurer;

    use super::GuestRuntime;
    use crate::codec::{HostEffectRequest, encode_host_effect};
    use crate::{ABI_VERSION, pack_ptr_len, unpack_size_f32};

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
            let max_w = max_width.unwrap_or(-1.0);
            // SAFETY: Passes valid UTF-8 slice pointer/length in Wasm linear memory to host import.
            let packed = unsafe {
                host_measure_text(
                    text.as_ptr() as u32,
                    text.len() as u32,
                    font_size,
                    weight as u32,
                    max_w,
                )
            };
            unpack_size_f32(packed)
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
        scion_init_inner(vp_ptr, vp_len)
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
            let value=serde_json::json!({"ok":true,"store_count":rt.store_count(),"stores":[],"history":[]});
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
            log_to_host(3, &format!("scion_net_deliver: {err}"));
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
