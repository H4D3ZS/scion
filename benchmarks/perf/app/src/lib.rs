//! The app of `benchmarks/perf`: it mounts one workload, drives it, and prints every frame it saw.
//!
//! See `../README.md` for the method, and for what a number from a host, an emulator or a phone may be
//! used to say.

#![deny(unsafe_code)]

pub mod evidence;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod host;
pub mod png;
pub mod record;
pub mod spec;
pub mod workloads;

use scion_core::Runtime;

/// The commit this binary was built from, with `+` and the changed files after it if there were any.
/// `perf.py source` prints it and the build passes it in: the checkout may have moved on by the time a
/// report is written, and only the binary knows what is in it.
pub const SOURCE: &str = match option_env!("SCION_PERF_SOURCE") {
    Some(source) => source,
    None => "unknown",
};

/// Mounts the run the launcher named, or a screen that says it named none.
pub fn build(rt: &mut Runtime) {
    let Some(spec) = spec::Spec::from_env() else {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("No run was named. See benchmarks/perf/README.md.");
            });
        });
        return;
    };
    spec.workload.mount(rt, spec.arm);
    rt.schedule_frame(|_| record::ui_frame());
    record::start(spec);
}

scion_ui::android_entry!(build);
