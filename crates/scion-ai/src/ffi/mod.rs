//! Quarantined raw C FFI for native AI backends.
//!
//! These submodules are the ONLY place in `scion-ai` permitted to use `unsafe`, and they are
//! compiled only when their backend feature is enabled. They declare `extern "C"` bindings against
//! prebuilt archives resolved by `scion-cli` (`scion ai init`): a tiny Apple Intelligence shim
//! `.xcframework` and `libllama`. No `bindgen`, no `cc`/`cmake` build script runs in user crates.

#[cfg(all(feature = "apple-foundation-models", target_os = "ios"))]
pub mod apple_fm;

#[cfg(feature = "local-llama")]
pub mod llama;
