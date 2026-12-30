//! Runs the probe where an app is a program: on a phone, and on a Mac as a Catalyst app.

fn main() {
    plugin_probe::on_launch();
    scion::run_app(plugin_probe::build_app);
}
