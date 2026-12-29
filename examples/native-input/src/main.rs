//! Native entry point of the native input app.

#![forbid(unsafe_code)]

fn main() {
    scion_ui::run_app(native_input::build);
}
