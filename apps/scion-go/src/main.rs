//! Native entrypoint for the Scion Go mobile preview app.

#![forbid(unsafe_code)]

fn main() {
    scion::run_app(|rt| {
        let _ = scion_go::build_scion_go(rt);
    });
}
