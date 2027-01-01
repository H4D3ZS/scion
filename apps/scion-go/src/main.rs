//! Native entrypoint for the Scion Go mobile preview app.

#![forbid(unsafe_code)]

fn main() {
    scion::run_app(scion_go::build_app);
}
