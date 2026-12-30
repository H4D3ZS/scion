//! Sets `cfg(scion_hot)` when `scion dev` hot reload is compiled in: the `hot-reload` feature in
//! a debug build (or with the `devtools` feature). Sets `cfg(scion_mac)` in a debug build for Mac Catalyst.
//! Release builds never get either.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(scion_hot)");
    println!("cargo::rustc-check-cfg=cfg(scion_mac)");
    println!("cargo::rerun-if-changed=build.rs");
    let on = |name: &str| std::env::var_os(name).is_some();
    // `scion-ota` is a dependency on ios only.
    // The app in a window on a Mac, and what looks at it from inside. Never in a build for a phone or a release.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "macabi") && on("CARGO_CFG_DEBUG_ASSERTIONS") {
        println!("cargo::rustc-cfg=scion_mac");
    }
    let target = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "ios");
    if target && on("CARGO_FEATURE_HOT_RELOAD") && (on("CARGO_CFG_DEBUG_ASSERTIONS") || on("CARGO_FEATURE_DEVTOOLS")) {
        println!("cargo::rustc-cfg=scion_hot");
    }
}
