//! Native 100% AOT entrypoint for Scion Remote (zero `wasmi`, App Store 2.5.2 clean).

#![forbid(unsafe_code)]

fn main() {
    scion::run_app(scion_remote::build_app);
}
