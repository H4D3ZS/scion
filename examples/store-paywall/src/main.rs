//! Desktop and iOS executable entry point for `store-paywall`.

#![forbid(unsafe_code)]

fn main() {
    store_paywall::on_launch();
    scion::run_app(store_paywall::build_app);
}
