//! Native entry point of the motion acceptance app.

#![forbid(unsafe_code)]

fn main() {
    scion_ui::run_app(motion_acceptance::build);
}
