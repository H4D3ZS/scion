//! Sandboxed `wasmi` pure-interpreter host session executing `wasm32-unknown-unknown` Scion
//! guest modules with zero JIT and strictly quarantined host imports.

use std::collections::BTreeSet;

use scion_core::{EventPayload, HandlerId, LifecycleEvent, MutationOp, Viewport};
use scion_layout::TextMeasurer;
use scion_wasm_abi::{
    ABI_VERSION, CHANNEL_AI, EXPORT_ABI_VERSION, EXPORT_ADVANCE_CLOCK, EXPORT_ALLOC, EXPORT_DISPATCH_EVENT,
    EXPORT_FREE, EXPORT_INIT, EXPORT_NET_DELIVER, EXPORT_ON_LIFECYCLE, EXPORT_ON_VIEWPORT, GuestEvent, HOST_MODULE,
    HostEffectRequest, IMPORT_EMIT_EFFECT, IMPORT_LOG, IMPORT_MEASURE_TEXT, IMPORT_NET, IMPORT_STORAGE, decode_host_effect, decode_mutation_ops_capped,
    encode_guest_event, encode_viewport, pack_size_f32, unpack_ptr_len,
};
use scion_net::bridge::HostBridge;
use wasmi::{Caller, Engine, Linker, Memory, Module, Store, TrapCode, TypedFunc};

use crate::{OtaError, OtaLimits};

/// Largest text or effect a guest may pass to a host import.
const MAX_HOST_BYTES: u32 = 1 << 20;

/// Longest message a guest may log, and how many it may keep.
const MAX_LOG_BYTES: u32 = 4096;
const MAX_GUEST_LOGS: usize = 256;

/// Fuel for calling a host import, on top of one unit per byte passed to it.
const HOST_CALL_FUEL: u64 = 100;

const LOG_ERROR: u32 = 3;

/// Most network deliveries handed to a guest per [`OtaSession::pump_net`] call.
const MAX_NET_BATCH_BYTES: usize = 4 << 20;

struct HostState {
    limits: wasmi::StoreLimits,
    measurer: Box<dyn TextMeasurer>,
    effects: Vec<HostEffectRequest>,
    effect_bytes: usize,
    max_effect_bytes: usize,
    allowed_plugins: BTreeSet<String>,
    logs: Vec<(u32, String)>,
    /// `scion::net` for the guest; `None` when networking is disabled.
    net: Option<HostBridge>,
}

impl HostState {
    /// Whether the guest may send `req`. A channel names a plugin, and is compared byte for byte:
    /// folding case or normalizing it would let a lookalike through.
    fn permits(&self, req: &HostEffectRequest) -> bool {
        let is_method = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
        (req.channel == CHANNEL_AI || self.allowed_plugins.contains(&req.channel))
            && !req.action.is_empty()
            && req.action.bytes().all(is_method)
    }

    fn log_refusal(&mut self, req: &HostEffectRequest) {
        // Guests stop at `MAX_GUEST_LOGS`, so one cannot hide its refusals by filling the log.
        if self.logs.len() < 2 * MAX_GUEST_LOGS {
            let short = |s: &str| s.chars().take(64).collect::<String>();
            let (channel, action) = (short(&req.channel), short(&req.action));
            self.logs.push((
                LOG_ERROR,
                format!("refused {action:?} on {channel:?}: not in [ota.allowed_plugins]"),
            ));
        }
    }
}

/// Charges the guest for work a host import does on its behalf, which `wasmi` cannot meter.
fn charge_fuel(caller: &mut Caller<'_, HostState>, bytes: u32) -> Result<(), wasmi::Error> {
    let cost = HOST_CALL_FUEL + u64::from(bytes);
    match caller.get_fuel()?.checked_sub(cost) {
        Some(left) => caller.set_fuel(left),
        None => {
            caller.set_fuel(0)?;
            Err(TrapCode::OutOfFuel.into())
        }
    }
}

/// Live interpreted `wasmi` session running a verified Scion `.wasm` OTA patch.
pub struct OtaSession {
    store: Store<HostState>,
    memory: Memory,
    limits: OtaLimits,
    peak_fuel_used: u64,
    alloc_fn: TypedFunc<u32, u32>,
    free_fn: TypedFunc<(u32, u32), ()>,
    init_fn: TypedFunc<(u32, u32), u64>,
    dispatch_fn: TypedFunc<(u32, u32), u64>,
    advance_clock_fn: TypedFunc<u64, u64>,
    clock_pending_fn: Option<TypedFunc<(), u32>>,
    /// Whether the guest had timers waiting when its last call returned.
    clock_pending: bool,
    on_viewport_fn: TypedFunc<(u32, u32), u64>,
    on_lifecycle_fn: Option<TypedFunc<u32, u64>>,
    net_deliver_fn: Option<TypedFunc<(u32, u32), u64>>,
    /// Debug-only `scion dev` exports, when the guest has them.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    hot: HotExports,
}

/// The optional `scion dev` guest exports.
#[cfg(any(debug_assertions, feature = "devtools"))]
#[derive(Clone, Copy, Default)]
struct HotExports {
    snapshot: Option<TypedFunc<(), u64>>,
    prepare: Option<TypedFunc<(u32, u32), u32>>,
    report: Option<TypedFunc<(), u64>>,
    tokens: Option<TypedFunc<(u32, u32), u64>>,
}

impl OtaSession {
    /// Instantiates `wasm_bytes` inside `wasmi` with the default [`OtaLimits`].
    pub fn instantiate(
        wasm_bytes: &[u8],
        measurer: Box<dyn TextMeasurer>,
    ) -> Result<Self, OtaError> {
        Self::instantiate_with_limits(wasm_bytes, measurer, OtaLimits::default())
    }

    /// Instantiates `wasm_bytes` inside `wasmi` (pure bytecode interpreter, zero JIT) with
    /// strictly sandboxed `scion_host` imports (`host_measure_text`, `host_emit_effect`, `host_log`,
    /// `host_net`, `host_storage`)
    /// and the given [`OtaLimits`] (fuel metering + linear-memory cap).
    pub fn instantiate_with_limits(
        wasm_bytes: &[u8],
        measurer: Box<dyn TextMeasurer>,
        limits: OtaLimits,
    ) -> Result<Self, OtaError> {
        // wasmi's default: a function is translated when it is first called.
        Self::instantiate_inner(wasm_bytes, measurer, limits, wasmi::CompilationMode::default())
    }

    /// Instantiates a `scion dev` guest: [`crate::hot::DEV_LIMITS`] (debug guests are large and
    /// slow) and lazy translation, so a big module starts quickly.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn instantiate_dev(wasm_bytes: &[u8], measurer: Box<dyn TextMeasurer>) -> Result<Self, OtaError> {
        Self::instantiate_inner(wasm_bytes, measurer, crate::hot::DEV_LIMITS, wasmi::CompilationMode::Lazy)
    }

    fn instantiate_inner(
        wasm_bytes: &[u8],
        measurer: Box<dyn TextMeasurer>,
        limits: OtaLimits,
        mode: wasmi::CompilationMode,
    ) -> Result<Self, OtaError> {
        let mut config = wasmi::Config::default();
        config.consume_fuel(true);
        config.compilation_mode(mode);
        // Fuel bounds what a call executes. Translating a function happens once and is bounded by the module's
        // size, so charging it to the call that happens to come first would shrink the budget of larger apps.
        config.fuel_cost(wasmi::CustomFuelCosts {
            bytes_copied_per_fuel: 64,
            fuel_per_bytes_translated: 0,
            fuel_per_bytes_validated: 0,
        });
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm_bytes)
            .map_err(|e| OtaError::WasmTrap(format!("module validation failed: {e}")))?;

        let mut linker = Linker::<HostState>::new(&engine);

        // 1. `host_measure_text(text_ptr, text_len, font_size, weight, max_width) -> u64`
        linker
            .func_wrap(
                HOST_MODULE,
                IMPORT_MEASURE_TEXT,
                |mut caller: Caller<'_, HostState>,
                 text_ptr: u32,
                 text_len: u32,
                 font_size: f32,
                 weight: u32,
                 max_width: f32|
                 -> Result<u64, wasmi::Error> {
                    charge_fuel(&mut caller, text_len.min(MAX_HOST_BYTES))?;
                    let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
                    else {
                        return Ok(pack_size_f32(0.0, 0.0));
                    };
                    if text_len > MAX_HOST_BYTES {
                        return Ok(pack_size_f32(0.0, 0.0));
                    }
                    let mut buf = vec![0u8; text_len as usize];
                    if mem.read(&caller, text_ptr as usize, &mut buf).is_err() {
                        return Ok(pack_size_f32(0.0, 0.0));
                    }
                    let text = String::from_utf8_lossy(&buf);
                    let max_w = if max_width < 0.0 {
                        None
                    } else {
                        Some(max_width)
                    };
                    let measurer = caller.data_mut().measurer.as_mut();
                    let (w, h) = scion_wasm_abi::measure_for_guest(measurer, &text, font_size, weight, max_w);
                    Ok(pack_size_f32(w, h))
                },
            )
            .map_err(|e| OtaError::WasmTrap(format!("failed binding host_measure_text: {e}")))?;

        // 2. `host_emit_effect(ptr, len) -> i32`: 0 when queued, -4 when not in the allowlist
        linker
            .func_wrap(
                HOST_MODULE,
                IMPORT_EMIT_EFFECT,
                |mut caller: Caller<'_, HostState>,
                 ptr: u32,
                 len: u32|
                 -> Result<i32, wasmi::Error> {
                    charge_fuel(&mut caller, len.min(MAX_HOST_BYTES))?;
                    let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
                    else {
                        return Ok(-1);
                    };
                    let state = caller.data();
                    if len > MAX_HOST_BYTES
                        || state.effects.len() >= 256
                        || state.effect_bytes + len as usize > state.max_effect_bytes
                    {
                        return Ok(-2);
                    }
                    let mut buf = vec![0u8; len as usize];
                    if mem.read(&caller, ptr as usize, &mut buf).is_err() {
                        return Ok(-2);
                    }
                    let state = caller.data_mut();
                    Ok(match decode_host_effect(&buf) {
                        Ok(req) if state.permits(&req) => {
                            state.effect_bytes += buf.len();
                            state.effects.push(req);
                            0
                        }
                        Ok(req) => {
                            state.log_refusal(&req);
                            -4
                        }
                        Err(_) => -3,
                    })
                },
            )
            .map_err(|e| OtaError::WasmTrap(format!("failed binding host_emit_effect: {e}")))?;

        // 3. `host_log(level, msg_ptr, msg_len)`
        linker
            .func_wrap(
                HOST_MODULE,
                IMPORT_LOG,
                |mut caller: Caller<'_, HostState>,
                 level: u32,
                 msg_ptr: u32,
                 msg_len: u32|
                 -> Result<(), wasmi::Error> {
                    charge_fuel(&mut caller, msg_len.min(MAX_LOG_BYTES))?;
                    if let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) {
                        if msg_len > MAX_LOG_BYTES || caller.data().logs.len() >= MAX_GUEST_LOGS {
                            return Ok(());
                        }
                        let mut buf = vec![0u8; msg_len as usize];
                        if mem.read(&caller, msg_ptr as usize, &mut buf).is_ok() {
                            let msg = String::from_utf8_lossy(&buf).into_owned();
                            caller.data_mut().logs.push((level, msg));
                        }
                    }
                    Ok(())
                },
            )
            .map_err(|e| OtaError::WasmTrap(format!("failed binding host_log: {e}")))?;

        // 4. `host_net(ptr, len) -> i32`: 0 accepted, -3 malformed, -4 networking disabled
        linker
            .func_wrap(
                HOST_MODULE,
                IMPORT_NET,
                |mut caller: Caller<'_, HostState>, ptr: u32, len: u32| -> Result<i32, wasmi::Error> {
                    charge_fuel(&mut caller, len.min(MAX_HOST_BYTES))?;
                    let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                        return Ok(-1);
                    };
                    if len > MAX_HOST_BYTES {
                        return Ok(-2);
                    }
                    let mut buf = vec![0u8; len as usize];
                    if mem.read(&caller, ptr as usize, &mut buf).is_err() {
                        return Ok(-2);
                    }
                    Ok(match caller.data_mut().net.as_mut() {
                        None => -4,
                        Some(bridge) => bridge.execute(&buf).map_or(-3, |()| 0),
                    })
                },
            )
            .map_err(|e| OtaError::WasmTrap(format!("failed binding host_net: {e}")))?;

        // 5. `host_storage(op, name_ptr, name_len, ptr, len) -> i32`: -4, this host keeps nothing. A development
        // guest gets its state from the hot-reload snapshot, and must not write into the installed app's files.
        linker
            .func_wrap(HOST_MODULE, IMPORT_STORAGE, |_: u32, _: u32, _: u32, _: u32, _: u32| -> i32 { -4 })
            .map_err(|e| OtaError::WasmTrap(format!("failed binding host_storage: {e}")))?;

        let mut store = Store::new(
            &engine,
            HostState {
                limits: wasmi::StoreLimitsBuilder::new()
                    .memories(1)
                    .memory_size(limits.memory_bytes())
                    .tables(1)
                    .table_elements(65536)
                    .build(),
                measurer,
                effects: Vec::new(),
                effect_bytes: 0,
                max_effect_bytes: limits.memory_bytes(),
                allowed_plugins: BTreeSet::new(),
                logs: Vec::new(),
                net: Some(HostBridge::new()),
            },
        );

        store.limiter(|state| &mut state.limits);
        refill_fuel(&mut store, limits.fuel_per_dispatch)?;
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| OtaError::WasmTrap(format!("instantiation failed: {e}")))?;

        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(|| OtaError::WasmTrap("guest module missing exported `memory`".into()))?;

        let abi_ver_fn: TypedFunc<(), u32> = instance
            .get_typed_func(&store, EXPORT_ABI_VERSION)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_ABI_VERSION}: {e}")))?;
        let guest_abi = abi_ver_fn
            .call(&mut store, ())
            .map_err(|e| OtaError::WasmTrap(format!("{EXPORT_ABI_VERSION} trapped: {e}")))?;
        if guest_abi != ABI_VERSION {
            return Err(OtaError::AbiVersionMismatch {
                expected: ABI_VERSION,
                actual: guest_abi,
            });
        }

        let alloc_fn = instance
            .get_typed_func(&store, EXPORT_ALLOC)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_ALLOC}: {e}")))?;
        let free_fn = instance
            .get_typed_func(&store, EXPORT_FREE)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_FREE}: {e}")))?;
        let init_fn = instance
            .get_typed_func(&store, EXPORT_INIT)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_INIT}: {e}")))?;
        let dispatch_fn = instance
            .get_typed_func(&store, EXPORT_DISPATCH_EVENT)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_DISPATCH_EVENT}: {e}")))?;
        let advance_clock_fn = instance
            .get_typed_func(&store, EXPORT_ADVANCE_CLOCK)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_ADVANCE_CLOCK}: {e}")))?;
        let clock_pending_fn = instance.get_typed_func(&store, scion_wasm_abi::EXPORT_CLOCK_PENDING).ok();
        let on_viewport_fn = instance
            .get_typed_func(&store, EXPORT_ON_VIEWPORT)
            .map_err(|e| OtaError::WasmTrap(format!("missing {EXPORT_ON_VIEWPORT}: {e}")))?;
        let on_lifecycle_fn = instance.get_typed_func(&store, EXPORT_ON_LIFECYCLE).ok();
        let net_deliver_fn = instance.get_typed_func(&store, EXPORT_NET_DELIVER).ok();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let hot = HotExports {
            snapshot: instance.get_typed_func(&store, scion_wasm_abi::EXPORT_HOT_SNAPSHOT).ok(),
            prepare: instance.get_typed_func(&store, scion_wasm_abi::EXPORT_HOT_PREPARE).ok(),
            report: instance.get_typed_func(&store, scion_wasm_abi::EXPORT_HOT_REPORT).ok(),
            tokens: instance.get_typed_func(&store, scion_wasm_abi::EXPORT_HOT_TOKENS).ok(),
        };

        Ok(Self {
            store,
            memory,
            limits,
            peak_fuel_used: 0,
            alloc_fn,
            free_fn,
            init_fn,
            dispatch_fn,
            advance_clock_fn,
            clock_pending_fn,
            clock_pending: false,
            on_viewport_fn,
            on_lifecycle_fn,
            net_deliver_fn,
            #[cfg(any(debug_assertions, feature = "devtools"))]
            hot,
        })
    }

    /// Lets the guest send effects to the plugins in `slugs`. Without this it may only use the
    /// built-in `ai` channel.
    pub fn with_allowed_plugins(mut self, slugs: BTreeSet<String>) -> Self {
        self.store.data_mut().allowed_plugins = slugs;
        self
    }

    /// Turns the guest's `scion::net` access on (the default) or off. Off, `host_net` refuses every
    /// command and open requests are cancelled.
    pub fn with_network(mut self, enabled: bool) -> Self {
        let net = &mut self.store.data_mut().net;
        match (enabled, net.is_some()) {
            (true, false) => *net = Some(HostBridge::new()),
            (false, true) => *net = None,
            _ => {}
        }
        self
    }

    /// Called, on any thread, when a network result for the guest arrives: wake the main loop
    /// there and call [`Self::pump_net`].
    pub fn set_net_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        if let Some(bridge) = self.store.data().net.as_ref() {
            bridge.set_waker(wake);
        }
    }

    /// Hands arrived network results to the guest (`scion_net_deliver`) and returns the diff of
    /// what the woken tasks changed. Cheap when nothing arrived.
    pub fn pump_net(&mut self) -> Result<Vec<MutationOp>, OtaError> {
        let mut ops = Vec::new();
        let budget = MAX_NET_BATCH_BYTES.min(self.limits.memory_bytes() / 4);
        // A few batches per call, so a flood of chunks cannot stall a frame.
        for _ in 0..8 {
            let Some(batch) = self.store.data_mut().net.as_mut().and_then(|b| b.take_deliveries(budget)) else {
                break;
            };
            let Some(deliver) = self.net_deliver_fn else {
                continue;
            };
            ops.extend(self.call_bytes_to_ops(deliver, &batch)?);
        }
        Ok(ops)
    }

    /// Requests and sockets the guest has open.
    pub fn open_net_requests(&self) -> usize {
        self.store.data().net.as_ref().map_or(0, HostBridge::open)
    }

    /// Calls `scion_init` with `viewport` and returns the initial `Vec<MutationOp>` frame batch.
    pub fn init(&mut self, viewport: &Viewport) -> Result<Vec<MutationOp>, OtaError> {
        let bytes = encode_viewport(viewport);
        self.call_bytes_to_ops(self.init_fn, &bytes)
    }

    /// Calls `scion_dispatch_event` and returns the minimal diff `Vec<MutationOp>` batch.
    pub fn dispatch_event(
        &mut self,
        handler_id: HandlerId,
        payload: EventPayload,
    ) -> Result<Vec<MutationOp>, OtaError> {
        let bytes = encode_guest_event(&GuestEvent {
            handler_id,
            payload,
        });
        self.call_bytes_to_ops(self.dispatch_fn, &bytes)
    }

    /// Calls `scion_advance_clock(ms)` and returns any resulting `Vec<MutationOp>` diff batch.
    pub fn advance_clock(&mut self, ms: u64) -> Result<Vec<MutationOp>, OtaError> {
        refill_fuel(&mut self.store, self.limits.fuel_per_dispatch)?;
        let packed = self
            .advance_clock_fn
            .call(&mut self.store, ms)
            .map_err(|e| OtaError::WasmTrap(format!("scion_advance_clock trapped: {e}")))?;
        self.record_fuel();
        self.read_and_free_ops(packed)
    }

    /// Whether the guest has timers waiting: the host then calls [`Self::advance_clock`] with each
    /// frame's elapsed time. Always `false` for a guest built before the signal existed.
    pub fn clock_pending(&self) -> bool {
        self.clock_pending
    }

    /// Calls `scion_on_viewport` with an updated `viewport` and returns layout/style diffs.
    pub fn on_viewport(&mut self, viewport: &Viewport) -> Result<Vec<MutationOp>, OtaError> {
        let bytes = encode_viewport(viewport);
        self.call_bytes_to_ops(self.on_viewport_fn, &bytes)
    }

    /// Delivers an application lifecycle event and returns any resulting diffs. Does nothing for a
    /// guest that does not handle them.
    pub fn on_lifecycle(&mut self, event: LifecycleEvent) -> Result<Vec<MutationOp>, OtaError> {
        let Some(on_lifecycle) = self.on_lifecycle_fn else {
            return Ok(Vec::new());
        };
        refill_fuel(&mut self.store, self.limits.fuel_per_dispatch)?;
        let packed = on_lifecycle
            .call(&mut self.store, event.code())
            .map_err(|e| OtaError::WasmTrap(format!("{EXPORT_ON_LIFECYCLE} trapped: {e}")))?;
        self.record_fuel();
        self.read_and_free_ops(packed)
    }

    /// Drains all sandboxed [`HostEffectRequest`]s emitted by the guest since the last call.
    pub fn take_effects(&mut self) -> Vec<HostEffectRequest> {
        let state = self.store.data_mut();
        state.effect_bytes = 0;
        std::mem::take(&mut state.effects)
    }

    /// Returns all `(level, message)` logs emitted by the guest via `host_log`.
    pub fn logs(&self) -> &[(u32, String)] {
        &self.store.data().logs
    }

    /// Current size of the guest's linear memory, which never shrinks.
    pub fn memory_bytes(&self) -> usize {
        self.memory.data_size(&self.store)
    }

    /// Most fuel any one call has used, out of [`OtaLimits::fuel_per_dispatch`].
    pub fn peak_fuel_used(&self) -> u64 {
        self.peak_fuel_used
    }

    /// Whether the guest was built with the `scion dev` hot-reload exports.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[must_use]
    pub fn supports_hot_reload(&self) -> bool {
        self.hot.snapshot.is_some() && self.hot.prepare.is_some()
    }

    /// The guest's encoded [`scion_core::hot::HotSnapshot`], or `None` without the export.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_snapshot(&mut self) -> Result<Option<Vec<u8>>, OtaError> {
        let Some(func) = self.hot.snapshot else { return Ok(None) };
        refill_fuel(&mut self.store, self.limits.fuel_per_dispatch)?;
        let packed = func.call(&mut self.store, ()).map_err(|e| OtaError::WasmTrap(format!("scion_hot_snapshot trapped: {e}")))?;
        self.read_and_free_bytes(packed).map(Some)
    }

    /// Hands `snapshot` to this not-yet-initialized guest; `scion_init` restores it. Returns
    /// whether the guest accepted it.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_prepare(&mut self, snapshot: &[u8]) -> Result<bool, OtaError> {
        let Some(func) = self.hot.prepare else { return Ok(false) };
        refill_fuel(&mut self.store, self.limits.fuel_per_dispatch)?;
        let (ptr, len) = self.write_input(snapshot)?;
        let status = func.call(&mut self.store, (ptr, len));
        let _ = self.free_fn.call(&mut self.store, (ptr, len));
        Ok(status.map_err(|e| OtaError::WasmTrap(format!("scion_hot_prepare trapped: {e}")))? == 0)
    }

    /// The guest's report of what its last `scion_init` restored.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_report(&mut self) -> Result<Option<scion_core::hot::RehydrateReport>, OtaError> {
        let Some(func) = self.hot.report else { return Ok(None) };
        refill_fuel(&mut self.store, self.limits.fuel_per_dispatch)?;
        let packed = func.call(&mut self.store, ()).map_err(|e| OtaError::WasmTrap(format!("scion_hot_report trapped: {e}")))?;
        let bytes = self.read_and_free_bytes(packed)?;
        scion_core::hot::RehydrateReport::from_bytes(&bytes).map(Some).map_err(|e| OtaError::CodecError(e.to_string()))
    }

    /// Replaces the guest's design-token overrides and returns the diff of its in-place rebuild.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_tokens(&mut self, tokens: &[(String, String)]) -> Result<Vec<MutationOp>, OtaError> {
        let Some(func) = self.hot.tokens else {
            return Err(OtaError::WasmTrap("guest was built without hot-reload exports".into()));
        };
        let mut map = scion_core::StateSnapshot::new();
        for (name, value) in tokens {
            map.insert(name.clone(), value.clone());
        }
        self.call_bytes_to_ops(func, &map.to_bytes())
    }

    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn write_input(&mut self, input: &[u8]) -> Result<(u32, u32), OtaError> {
        let len = u32::try_from(input.len()).map_err(|_| OtaError::CodecError("oversized input".into()))?;
        let ptr = self.alloc_fn.call(&mut self.store, len).map_err(|e| OtaError::WasmTrap(format!("scion_alloc trapped: {e}")))?;
        self.memory.write(&mut self.store, ptr as usize, input).map_err(|e| OtaError::WasmTrap(format!("linear memory write failed: {e}")))?;
        Ok((ptr, len))
    }

    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn read_and_free_bytes(&mut self, packed: u64) -> Result<Vec<u8>, OtaError> {
        let (ptr, len) = unpack_ptr_len(packed);
        if len == 0 {
            return Ok(Vec::new());
        }
        if len as usize > self.limits.memory_bytes() {
            return Err(OtaError::CodecError("oversized guest buffer".into()));
        }
        let mut out = vec![0u8; len as usize];
        self.memory.read(&self.store, ptr as usize, &mut out).map_err(|e| OtaError::WasmTrap(format!("linear memory read failed: {e}")))?;
        let _ = self.free_fn.call(&mut self.store, (ptr, len));
        Ok(out)
    }

    fn record_fuel(&mut self) {
        let left = self.store.get_fuel().unwrap_or(0);
        let used = self.limits.fuel_per_dispatch.saturating_sub(left);
        self.peak_fuel_used = self.peak_fuel_used.max(used);
    }

    fn call_bytes_to_ops(
        &mut self,
        func: TypedFunc<(u32, u32), u64>,
        input: &[u8],
    ) -> Result<Vec<MutationOp>, OtaError> {
        refill_fuel(&mut self.store, self.limits.fuel_per_dispatch)?;
        let len = u32::try_from(input.len())
            .map_err(|_| OtaError::CodecError("oversized input".into()))?;
        let ptr = self
            .alloc_fn
            .call(&mut self.store, len)
            .map_err(|e| OtaError::WasmTrap(format!("scion_alloc trapped: {e}")))?;
        self.memory
            .write(&mut self.store, ptr as usize, input)
            .map_err(|e| OtaError::WasmTrap(format!("linear memory write failed: {e}")))?;

        let packed_res = func.call(&mut self.store, (ptr, len));
        self.record_fuel();
        let _ = self.free_fn.call(&mut self.store, (ptr, len));
        let packed =
            packed_res.map_err(|e| OtaError::WasmTrap(format!("guest call trapped: {e}")))?;
        self.read_and_free_ops(packed)
    }

    fn read_and_free_ops(&mut self, packed: u64) -> Result<Vec<MutationOp>, OtaError> {
        // Every call that can start or finish a timer ends here.
        self.clock_pending = self
            .clock_pending_fn
            .is_some_and(|f| f.call(&mut self.store, ()).is_ok_and(|waiting| waiting != 0));
        let (out_ptr, out_len) = unpack_ptr_len(packed);
        if out_len == 0 {
            return Ok(Vec::new());
        }
        if out_len > 64 << 20 {
            return Err(OtaError::CodecError("oversized mutation batch".into()));
        }
        let mut out_bytes = vec![0u8; out_len as usize];
        self.memory
            .read(&self.store, out_ptr as usize, &mut out_bytes)
            .map_err(|e| OtaError::WasmTrap(format!("linear memory read failed: {e}")))?;
        let _ = self.free_fn.call(&mut self.store, (out_ptr, out_len));
        decode_mutation_ops_capped(&out_bytes, self.limits.max_ops_per_frame)
            .map_err(|e| OtaError::CodecError(e.to_string()))
    }
}

fn refill_fuel(store: &mut Store<HostState>, fuel: u64) -> Result<(), OtaError> {
    store
        .set_fuel(fuel)
        .map_err(|e| OtaError::WasmTrap(e.to_string()))
}
