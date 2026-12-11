//! Native 100% AOT entrypoint for Scion Remote (zero `wasmi`, App Store 2.5.2 clean).

#![forbid(unsafe_code)]

fn main() {
    scion::run_app(|rt| {
        let _ = scion_remote::build_scion_remote(rt);
    });
}
