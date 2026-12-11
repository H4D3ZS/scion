//! Hardened `wasmi` preview host for Scion Go:
//! - 16 MiB `.wasm` payload limit (`MAX_WASM_BYTES`)
//! - 64 MiB linear memory cap (`MAX_MEMORY_BYTES`) via `wasmi::StoreLimits`
//! - Strict SHA-256 verification before compiling untrusted bytes
//! - Per-frame deterministic fuel metering (`DEFAULT_FRAME_FUEL`) so infinite loops trap cleanly
//! - Structured [`RedBoxTrap`] surfaced in the host-owned RedBox overlay without crashing the host.

use scion::scion_core::{MutationOp, Viewport};
use scion_wasm_abi::{
    ABI_VERSION, EXPORT_ABI_VERSION, EXPORT_ALLOC, EXPORT_FREE, EXPORT_INIT, HOST_MODULE,
    IMPORT_EMIT_EFFECT, IMPORT_LOG, IMPORT_MEASURE_TEXT, IMPORT_NET, decode_mutation_ops_capped,
    encode_viewport, pack_size_f32, unpack_ptr_len,
};
use sha2::{Digest, Sha256};
use wasmi::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

/// Maximum accepted `.wasm` module size (16 MiB).
pub const MAX_WASM_BYTES: usize = 16 * 1024 * 1024;

/// Maximum guest linear memory cap (64 MiB).
pub const MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Default per-frame WebAssembly fuel budget preventing infinite loops from freezing the UI thread.
pub const DEFAULT_FRAME_FUEL: u64 = 5_000_000;

/// Maximum mutation ops accepted from a single untrusted guest frame.
pub const MAX_OPS_PER_FRAME: usize = 32_768;

/// Structured guest failure displayed in Scion Go's host-owned RedBox overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedBoxTrap {
    /// Short failure category (e.g. `"Fuel Exhausted"`, `"SHA-256 Mismatch"`, `"Memory Limit"`).
    pub title: String,
    /// Actionable diagnostic detail.
    pub message: String,
    /// First 12 hex characters of the attempted `.wasm` SHA-256 digest.
    pub sha256_prefix: String,
    /// True when the guest trapped by exceeding its per-frame fuel budget.
    pub fuel_exhausted: bool,
}

/// Computes lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Parses a `scion://preview?url=<manifest_url>` deep link or raw HTTP(S) manifest URL.
#[must_use]
pub fn parse_preview_link(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("scion://preview") {
        let query = rest.strip_prefix('?')?;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && k == "url"
                && !v.is_empty()
            {
                return Some(v.replace("%3A", ":").replace("%2F", "/").replace("%3F", "?"));
            }
        }
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    None
}

struct GuestStoreState {
    limits: StoreLimits,
    logs: Vec<String>,
}

/// Verified, sandboxed `.wasm` preview execution outcome.
#[derive(Clone, Debug)]
pub struct PreviewBootResult {
    /// Verified SHA-256 hex digest of the loaded `.wasm`.
    pub sha256: String,
    /// Decoded initial frame [`MutationOp`]s emitted by the guest.
    pub ops: Vec<MutationOp>,
    /// Remaining fuel after `scion_init`.
    pub fuel_remaining: u64,
    /// Captured `host_log` diagnostic lines.
    pub logs: Vec<String>,
}

/// Loads, SHA-256 verifies, instantiates, and runs `scion_init` on untrusted `.wasm` bytes inside
/// a fuel-metered, memory-capped `wasmi` sandbox.
pub fn boot_sandboxed_preview(
    wasm_bytes: &[u8],
    expected_sha256: &str,
    viewport: Viewport,
    frame_fuel: u64,
) -> Result<PreviewBootResult, RedBoxTrap> {
    let actual_sha = sha256_hex(wasm_bytes);
    let prefix = actual_sha.chars().take(12).collect::<String>();

    if wasm_bytes.len() > MAX_WASM_BYTES {
        return Err(RedBoxTrap {
            title: "Payload Too Large".into(),
            message: format!(
                "Guest .wasm is {} bytes, exceeding the 16 MiB preview limit.",
                wasm_bytes.len()
            ),
            sha256_prefix: prefix,
            fuel_exhausted: false,
        });
    }

    if !expected_sha256.eq_ignore_ascii_case(&actual_sha) {
        return Err(RedBoxTrap {
            title: "SHA-256 Verification Failed".into(),
            message: format!(
                "Expected digest {expected_sha256}, but received {actual_sha}. Refusing to execute unverified .wasm."
            ),
            sha256_prefix: prefix,
            fuel_exhausted: false,
        });
    }

    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);

    let module = Module::new(&engine, wasm_bytes).map_err(|err| RedBoxTrap {
        title: "Invalid WebAssembly Module".into(),
        message: err.to_string(),
        sha256_prefix: prefix.clone(),
        fuel_exhausted: false,
    })?;

    let limits = StoreLimitsBuilder::new()
        .memory_size(MAX_MEMORY_BYTES)
        .instances(1)
        .memories(1)
        .build();
    let mut store = Store::new(
        &engine,
        GuestStoreState {
            limits,
            logs: Vec::new(),
        },
    );
    store.limiter(|state| &mut state.limits);
    store.set_fuel(frame_fuel).map_err(|err| RedBoxTrap {
        title: "Fuel Configuration Failed".into(),
        message: err.to_string(),
        sha256_prefix: prefix.clone(),
        fuel_exhausted: false,
    })?;

    let mut linker = Linker::<GuestStoreState>::new(&engine);
    linker
        .func_wrap(
            HOST_MODULE,
            IMPORT_MEASURE_TEXT,
            |_caller: Caller<'_, GuestStoreState>,
             _ptr: u32,
             len: u32,
             font_size: f32,
             _weight: u32,
             max_width: f32|
             -> u64 {
                let est_w = (len as f32 * font_size * 0.55).max(8.0);
                let w = if max_width > 0.0 { est_w.min(max_width) } else { est_w };
                let h = (font_size * 1.3).max(16.0);
                pack_size_f32(w, h)
            },
        )
        .map_err(|e| RedBoxTrap {
            title: "Linker Error".into(),
            message: e.to_string(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;
    linker
        .func_wrap(
            HOST_MODULE,
            IMPORT_EMIT_EFFECT,
            |_caller: Caller<'_, GuestStoreState>, _ptr: u32, _len: u32| -> i32 { 0 },
        )
        .map_err(|e| RedBoxTrap {
            title: "Linker Error".into(),
            message: e.to_string(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;
    linker
        .func_wrap(
            HOST_MODULE,
            IMPORT_NET,
            |_caller: Caller<'_, GuestStoreState>, _ptr: u32, _len: u32| -> i32 { -4 },
        )
        .map_err(|e| RedBoxTrap {
            title: "Linker Error".into(),
            message: e.to_string(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;
    linker
        .func_wrap(
            HOST_MODULE,
            IMPORT_LOG,
            |mut caller: Caller<'_, GuestStoreState>, _level: u32, ptr: u32, len: u32| {
                if let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) {
                    let data = mem.data(&caller);
                    let start = ptr as usize;
                    let end = start.saturating_add(len as usize).min(data.len());
                    if start < end {
                        let text = String::from_utf8_lossy(&data[start..end]).into_owned();
                        caller.data_mut().logs.push(text);
                    }
                }
            },
        )
        .map_err(|e| RedBoxTrap {
            title: "Linker Error".into(),
            message: e.to_string(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;

    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|err| map_wasmi_trap(err, &prefix))?;

    let abi_fn = instance
        .get_typed_func::<(), u32>(&store, EXPORT_ABI_VERSION)
        .map_err(|err| RedBoxTrap {
            title: "Missing Scion ABI Export".into(),
            message: err.to_string(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;
    let abi = abi_fn
        .call(&mut store, ())
        .map_err(|err| map_wasmi_trap(err, &prefix))?;
    if abi != ABI_VERSION {
        return Err(RedBoxTrap {
            title: "ABI Version Mismatch".into(),
            message: format!("Guest exports ABI v{abi}, host expects v{ABI_VERSION}."),
            sha256_prefix: prefix,
            fuel_exhausted: false,
        });
    }

    let alloc_fn = instance
        .get_typed_func::<u32, u32>(&store, EXPORT_ALLOC)
        .map_err(|e| map_wasmi_trap(e, &prefix))?;
    let free_fn = instance
        .get_typed_func::<(u32, u32), ()>(&store, EXPORT_FREE)
        .map_err(|e| map_wasmi_trap(e, &prefix))?;
    let init_fn = instance
        .get_typed_func::<(u32, u32), u64>(&store, EXPORT_INIT)
        .map_err(|e| map_wasmi_trap(e, &prefix))?;
    let memory = instance
        .get_memory(&store, "memory")
        .ok_or_else(|| RedBoxTrap {
            title: "Missing Guest Memory".into(),
            message: "Guest module does not export linear memory.".into(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;

    let vp_bytes = encode_viewport(&viewport);
    let vp_ptr = alloc_fn
        .call(&mut store, vp_bytes.len() as u32)
        .map_err(|e| map_wasmi_trap(e, &prefix))?;
    memory
        .write(&mut store, vp_ptr as usize, &vp_bytes)
        .map_err(|e| RedBoxTrap {
            title: "Memory Write Trap".into(),
            message: e.to_string(),
            sha256_prefix: prefix.clone(),
            fuel_exhausted: false,
        })?;

    let packed = init_fn
        .call(&mut store, (vp_ptr, vp_bytes.len() as u32))
        .map_err(|e| map_wasmi_trap(e, &prefix))?;
    let _ = free_fn.call(&mut store, (vp_ptr, vp_bytes.len() as u32));

    let (out_ptr, out_len) = unpack_ptr_len(packed);
    let mut out_bytes = vec![0u8; out_len as usize];
    if out_len > 0 {
        memory
            .read(&store, out_ptr as usize, &mut out_bytes)
            .map_err(|e| RedBoxTrap {
                title: "Memory Read Trap".into(),
                message: e.to_string(),
                sha256_prefix: prefix.clone(),
                fuel_exhausted: false,
            })?;
        let _ = free_fn.call(&mut store, (out_ptr, out_len));
    }

    let ops = decode_mutation_ops_capped(&out_bytes, MAX_OPS_PER_FRAME).map_err(|e| RedBoxTrap {
        title: "SCOP Decode Trap".into(),
        message: e.to_string(),
        sha256_prefix: prefix.clone(),
        fuel_exhausted: false,
    })?;

    let fuel_remaining = store.get_fuel().unwrap_or(0);
    let logs = store.data().logs.clone();
    Ok(PreviewBootResult {
        sha256: actual_sha,
        ops,
        fuel_remaining,
        logs,
    })
}

fn map_wasmi_trap(err: wasmi::Error, sha_prefix: &str) -> RedBoxTrap {
    let msg = err.to_string();
    let fuel_exhausted = msg.to_ascii_lowercase().contains("fuel");
    let title = if fuel_exhausted {
        "Per-Frame Fuel Exhausted"
    } else if msg.to_ascii_lowercase().contains("memory") {
        "Guest Memory Limit Exceeded"
    } else {
        "Guest Wasm Trap"
    };
    RedBoxTrap {
        title: title.into(),
        message: msg,
        sha256_prefix: sha_prefix.to_string(),
        fuel_exhausted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-assembled minimal WebAssembly module with `scion_abi_version() -> 2` whose
    /// `scion_init` enters an infinite loop `(loop (br 0))` to verify per-frame fuel metering.
    fn infinite_loop_guest_wasm() -> Vec<u8> {
        // Minimal valid Wasm binary:
        // - memory (1 page) exported as "memory"
        // - func 0: () -> i32 { i32.const 2 } exported as "scion_abi_version"
        // - func 1: (i32) -> i32 { i32.const 16 } exported as "scion_alloc"
        // - func 2: (i32, i32) -> () {} exported as "scion_free"
        // - func 3: (i32, i32) -> i64 { loop br 0 end i64.const 0 } exported as "scion_init"
        let mut w = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        let push_section = |out: &mut Vec<u8>, id: u8, body: &[u8]| {
            out.push(id);
            out.push(body.len() as u8);
            out.extend_from_slice(body);
        };
        // Type section (4 types)
        push_section(
            &mut w,
            1,
            &[
                4, // count
                0x60, 0, 1, 0x7f, // () -> i32
                0x60, 1, 0x7f, 1, 0x7f, // (i32) -> i32
                0x60, 2, 0x7f, 0x7f, 0, // (i32, i32) -> ()
                0x60, 2, 0x7f, 0x7f, 1, 0x7e, // (i32, i32) -> i64
            ],
        );
        // Function section
        push_section(&mut w, 3, &[4, 0, 1, 2, 3]);
        // Memory section: 1 page min
        push_section(&mut w, 5, &[1, 0x00, 1]);
        // Export section
        let mut exp = vec![5];
        for (name, kind, idx) in [
            ("memory", 2u8, 0u8),
            (EXPORT_ABI_VERSION, 0, 0),
            (EXPORT_ALLOC, 0, 1),
            (EXPORT_FREE, 0, 2),
            (EXPORT_INIT, 0, 3),
        ] {
            exp.push(name.len() as u8);
            exp.extend_from_slice(name.as_bytes());
            exp.push(kind);
            exp.push(idx);
        }
        push_section(&mut w, 7, &exp);
        // Code section
        let f0 = [0, 0x41, 2, 0x0b]; // i32.const 2; end
        let f1 = [0, 0x41, 16, 0x0b]; // i32.const 16; end
        let f2 = [0, 0x0b]; // end
        let f3 = [0, 0x03, 0x40, 0x0c, 0x00, 0x0b, 0x42, 0, 0x0b]; // loop; br 0; end; i64.const 0; end
        let mut code = vec![4];
        for f in [&f0[..], &f1[..], &f2[..], &f3[..]] {
            code.push(f.len() as u8);
            code.extend_from_slice(f);
        }
        push_section(&mut w, 10, &code);
        w
    }

    #[test]
    fn rejects_sha256_mismatch_and_oversized_wasm() {
        let err = boot_sandboxed_preview(b"\0asm", "0000", Viewport::default(), 10_000)
            .expect_err("sha mismatch must fail");
        assert_eq!(err.title, "SHA-256 Verification Failed");
        assert!(!err.fuel_exhausted);

        let huge = vec![0u8; MAX_WASM_BYTES + 1];
        let digest = sha256_hex(&huge);
        let err2 = boot_sandboxed_preview(&huge, &digest, Viewport::default(), 10_000)
            .expect_err("oversized wasm must fail");
        assert_eq!(err2.title, "Payload Too Large");
    }

    #[test]
    fn fuel_metering_traps_infinite_loop_into_redbox() {
        let wasm = infinite_loop_guest_wasm();
        let digest = sha256_hex(&wasm);
        let trap = boot_sandboxed_preview(&wasm, &digest, Viewport::default(), 5_000)
            .expect_err("infinite loop must trap on fuel exhaustion");
        assert!(trap.fuel_exhausted, "expected fuel_exhausted trap, got: {trap:?}");
        assert_eq!(trap.title, "Per-Frame Fuel Exhausted");
    }

    #[test]
    fn parses_scion_preview_deep_links() {
        assert_eq!(
            parse_preview_link("scion://preview?url=http://192.168.1.9:8787/manifest.json"),
            Some("http://192.168.1.9:8787/manifest.json".into())
        );
        assert_eq!(
            parse_preview_link("https://example.com/manifest.json"),
            Some("https://example.com/manifest.json".into())
        );
        assert_eq!(parse_preview_link("   "), None);
    }
}
