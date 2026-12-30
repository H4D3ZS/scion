//! Runs the app where it is a program: on a phone, and on a Mac as a Catalyst app.

fn main() {
    notifications::on_launch();
    scion::run_app(notifications::build_app);
}
