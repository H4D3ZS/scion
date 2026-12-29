//! On iOS this is the app. On a desktop it runs one workload headless and prints its report:
//!
//!     scion-perf list
//!     scion-perf <workload> [custom|native] [android|ios] [seconds]

#![forbid(unsafe_code)]

#[cfg(any(target_os = "ios", target_os = "android"))]
fn main() {
    scion_ui::run_app(scion_perf::build);
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn main() -> std::process::ExitCode {
    use scion_perf::host::{Profile, run};
    use scion_perf::spec::Spec;
    use scion_perf::workloads::Workload;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, or: &'static str| args.get(i).cloned().unwrap_or_else(|| or.to_owned());
    if arg(0, "list") == "list" {
        for w in Workload::ALL {
            println!("{} arms={} input={}", w.name(), u8::from(w.has_arms()), u8::from(w.needs_input()));
        }
        return std::process::ExitCode::SUCCESS;
    }
    let profile = match arg(2, "android").as_str() {
        "android" => Profile::Android,
        "ios" => Profile::Ios,
        other => {
            eprintln!("no profile {other:?}: android or ios");
            return std::process::ExitCode::FAILURE;
        }
    };
    let seconds: f64 = arg(3, "8").parse().unwrap_or(0.0);
    let Some(spec) = Spec::parse(&format!("perf:{}:{}", arg(0, ""), arg(1, "custom")), seconds) else {
        eprintln!("no such run: {args:?}");
        return std::process::ExitCode::FAILURE;
    };
    // 60 steps to a second, so that each does the work of one 60 Hz frame.
    println!("{}", run(spec, profile, (seconds * 60.0) as usize, 60.0));
    std::process::ExitCode::SUCCESS
}
