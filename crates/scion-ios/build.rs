//! Sets `cfg(scion_hot)` when `scion dev` hot reload is compiled in: the `hot-reload` feature in
//! a debug build (or with the `devtools` feature). Sets `cfg(scion_mac)` in a debug build for Mac Catalyst,
//! and `cfg(scion_capture)` in one for that or a Simulator.
//! Release builds never get either.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(scion_hot)");
    println!("cargo::rustc-check-cfg=cfg(scion_mac)");
    println!("cargo::rustc-check-cfg=cfg(scion_capture)");
    println!("cargo::rerun-if-changed=build.rs");
    let on = |name: &str| std::env::var_os(name).is_some();
    // `scion-ota` is a dependency on ios only.
    // The app in a window on a Mac, and what looks at it from inside, which works on a Simulator too. Never in a build
    // for a phone or in a release.
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if on("CARGO_CFG_DEBUG_ASSERTIONS") && ["macabi", "sim"].contains(&env.as_str()) {
        println!("cargo::rustc-cfg=scion_capture");
        if env == "macabi" {
            println!("cargo::rustc-cfg=scion_mac");
        }
    }
    let target = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "ios");
    if target && on("CARGO_FEATURE_HOT_RELOAD") && (on("CARGO_CFG_DEBUG_ASSERTIONS") || on("CARGO_FEATURE_DEVTOOLS")) {
        println!("cargo::rustc-cfg=scion_hot");
    }
}
