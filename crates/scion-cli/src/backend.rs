//! Pluggable fast dev-build backend selection for `scion dev` / `scion check`.
//!
//! `auto` detects a sub-second host codegen driver (`flint`, the Ataraxy-Labs LLVM-free C-backend,
//! or `rustc_codegen_cranelift`) on `PATH`, falling back cleanly to `cargo` (LLVM). `scion ship`
//! and `scion ota build` always stay on LLVM so release sizes and store compliance are untouched.

/// Backend requested on the CLI via `--backend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevBackend {
    /// Detect the fastest available host backend, falling back to cargo/LLVM.
    Auto,
    /// Force the `flint` LLVM-free C-backend driver.
    Flint,
    /// Force `rustc_codegen_cranelift`.
    Cranelift,
    /// Force cargo's default LLVM backend.
    Llvm,
}

/// The concrete driver resolved from a [`DevBackend`] request and host tool availability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedBackend {
    /// `flint` fast C-backend driver.
    Flint,
    /// `rustc_codegen_cranelift` fast backend.
    Cranelift,
    /// Plain `cargo` with the default LLVM backend.
    Cargo,
}

impl ResolvedBackend {
    /// Human-readable driver name for CLI output.
    pub fn label(self) -> &'static str {
        match self {
            ResolvedBackend::Flint => "flint (LLVM-free C backend)",
            ResolvedBackend::Cranelift => "rustc_codegen_cranelift",
            ResolvedBackend::Cargo => "cargo (LLVM)",
        }
    }
}

/// Parses a `--backend` value, returning `None` for unknown inputs.
pub fn parse_backend(value: &str) -> Option<DevBackend> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(DevBackend::Auto),
        "flint" => Some(DevBackend::Flint),
        "cranelift" => Some(DevBackend::Cranelift),
        "llvm" => Some(DevBackend::Llvm),
        _ => None,
    }
}

/// Resolves the concrete driver for `requested`, using `is_available` to probe host tools
/// (`flint`, `rustc_codegen_cranelift`). A forced backend that is unavailable falls back to cargo.
pub fn resolve_backend(
    requested: DevBackend,
    is_available: impl Fn(&str) -> bool,
) -> ResolvedBackend {
    let flint = is_available("flint");
    let cranelift =
        is_available("rustc_codegen_cranelift") || is_available("cranelift-driver");
    match requested {
        DevBackend::Llvm => ResolvedBackend::Cargo,
        DevBackend::Flint if flint => ResolvedBackend::Flint,
        DevBackend::Flint => ResolvedBackend::Cargo,
        DevBackend::Cranelift if cranelift => ResolvedBackend::Cranelift,
        DevBackend::Cranelift => ResolvedBackend::Cargo,
        DevBackend::Auto if flint => ResolvedBackend::Flint,
        DevBackend::Auto if cranelift => ResolvedBackend::Cranelift,
        DevBackend::Auto => ResolvedBackend::Cargo,
    }
}

/// Resolves the backend against the real host `PATH` (via `crate::paths::find_tool_in_path`).
pub fn resolve_backend_on_path(requested: DevBackend) -> ResolvedBackend {
    resolve_backend(requested, |tool| {
        crate::paths::find_tool_in_path(tool).is_some()
    })
}
