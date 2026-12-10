//! Sets `cfg(scion_hot)` when `scion dev` hot reload is compiled in: the `hot-reload` feature in
//! a debug build (or with the `devtools` feature). Release builds never get it.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(scion_hot)");
    println!("cargo::rerun-if-changed=build.rs");
    let on = |name: &str| std::env::var_os(name).is_some();
    // `scion-ota` is a dependency on android only.
    let target = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android");
    if target && on("CARGO_FEATURE_HOT_RELOAD") && (on("CARGO_CFG_DEBUG_ASSERTIONS") || on("CARGO_FEATURE_DEVTOOLS")) {
        println!("cargo::rustc-cfg=scion_hot");
    }
}
