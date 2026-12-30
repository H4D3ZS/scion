//! Runs the tour where an app is a program: on a phone, and on a Mac as a Catalyst app.

fn main() {
    plugin_tour::on_launch();
    scion::run_app(plugin_tour::build_app);
}
