//! `scion devtools` client / dashboard and `scion bench` parsing, budgets and host runs.

use std::time::Duration;

use scion_cli::bench::{BenchPlatform, ScenarioReport, parse_args, run_host, table};
use scion_cli::devtools::{Client, collect_frames, dashboard_html, http_get, parse_frames, serve_dashboard};
use scion_core::devtools::{self, FrameSample, FrameStats, json};
use scion_ui::bench::Scenario;

#[test]
fn frames_round_trip_through_the_wire_format() {
    let a = FrameSample { frame: 7, budget_us: 8_333, actual_dt_us: 9_000, rust_state_us: 120, taffy_layout_us: 80, native_mount_us: 300, mutation_ops: 12, native_views: 40, rss_bytes: 50 << 20, ..FrameSample::default() };
    let b = FrameSample { frame: 8, budget_us: 8_333, actual_dt_us: 25_000, hw_total_us: 20_000, hw_sync_us: 900, active_hz: 120, max_hz: 120, ..FrameSample::default() };
    let message = format!("{{\"type\":\"frames\",\"frames\":[{},{}]}}", json::sample(&a), json::sample(&b));
    let parsed = parse_frames(&message);
    assert_eq!(parsed, vec![a, b]);
    assert!(parsed[1].dropped());
}

#[test]
fn client_streams_live_frames_from_an_app_server() {
    let port = devtools::serve_on(0).expect("bind");
    let client = Client::connect(port).expect("connect");
    assert_eq!(json::get_u64(&client.hello, "pid"), Some(u64::from(std::process::id())));
    let writer = std::thread::spawn(|| {
        for _ in 0..30 {
            devtools::commit_vsync(0, 16_667, 16_667, 1 << 20);
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let frames = collect_frames(&client, Duration::from_millis(900));
    writer.join().unwrap();
    assert!(frames.len() >= 20, "{} frames", frames.len());
    assert!(frames.windows(2).all(|w| w[1].frame > w[0].frame), "deduplicated, in order");
}

#[test]
fn dashboard_is_served_with_the_device_port() {
    let page = dashboard_html(9555);
    assert!(page.contains("const PORT = \"9555\""));
    assert!(!page.contains("__SCION_DEVTOOLS_PORT__"));
    // Untrusted app strings only ever reach the DOM as text.
    assert!(!page.contains("innerHTML"));
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    std::thread::spawn(move || serve_dashboard(port, 9555));
    std::thread::sleep(Duration::from_millis(150));
    let ok = http_get(port, "/").unwrap();
    assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("Scion DevTools"));
    assert!(ok.contains("X-Content-Type-Options: nosniff"));
    assert!(http_get(port, "/etc/passwd").unwrap().starts_with("HTTP/1.1 404"));
}

#[test]
fn bench_arguments_budgets_and_report() {
    let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
    let opts = parse_args(&args("hero_morph --platform host --seconds 2 --max-p99-ms 8.33"), ".".into()).unwrap();
    assert_eq!(opts.scenarios, vec![Scenario::HeroMorph]);
    assert_eq!(opts.platform, BenchPlatform::Host);
    assert_eq!((opts.seconds, opts.max_p99_ms), (2.0, Some(8.33)));
    let all = parse_args(&args("--platform host"), ".".into()).unwrap();
    assert_eq!(all.scenarios, Scenario::ALL.to_vec());
    assert!(parse_args(&args("warp_speed"), ".".into()).unwrap_err().contains("virtual_list_1000"));
    assert!(parse_args(&args("--platform tv"), ".".into()).is_err());

    let slow = FrameStats { frames: 100, p99_ms: 12.0, dropped: 3, ..FrameStats::default() };
    let mut strict = opts.clone();
    strict.max_dropped = Some(0);
    let report = ScenarioReport::judge(Scenario::HeroMorph, slow, &strict);
    assert_eq!(report.failures.len(), 2, "{:?}", report.failures);
    assert!(report.json().contains("\"passed\":false"));
    assert!(table(&[report]).contains("FAIL (p99 12.00ms > 8.33ms; 3 dropped > 0)"));
    let ok = ScenarioReport::judge(Scenario::HeroMorph, FrameStats { frames: 10, p99_ms: 4.0, ..FrameStats::default() }, &opts);
    assert!(ok.failures.is_empty());
    // Budget multiples follow the measured refresh rate: 7ms passes at 120Hz, fails at 165Hz.
    let by_budget = parse_args(&args("--platform host --budget-multiplier 1.0"), ".".into()).unwrap();
    assert_eq!(by_budget.budget_multiplier, Some(1.0));
    let at = |hz: u16| FrameStats { frames: 10, p99_ms: 7.0, active_hz: hz, max_hz: hz, ..FrameStats::default() };
    assert!(ScenarioReport::judge(Scenario::HeroMorph, at(120), &by_budget).failures.is_empty());
    let miss = ScenarioReport::judge(Scenario::HeroMorph, at(165), &by_budget);
    assert_eq!(miss.failures, vec!["p99 7.00ms > 1 x 165Hz budget (6.06ms)".to_string()]);
    assert_eq!(parse_args(&args("--hz 240 --platform host"), ".".into()).unwrap().host_hz, 240.0);
}

#[test]
fn host_runs_exercise_each_scenario() {
    // 2,000pt/s at 60Hz is ~33pt a frame over a 65pt row pitch: a row crossing (and rebind) about
    // every other frame. At 240Hz the same speed is ~8pt a frame: a rebind every ~8 frames.
    let list = run_host(Scenario::VirtualList1000, 120, 60.0);
    assert_eq!(list.len(), 120);
    assert!(list.iter().all(|f| f.budget_us == 16_667 && f.active_hz == 60));
    let busy = list.iter().filter(|f| f.mutation_ops > 0).count();
    assert!((50..=70).contains(&busy), "{busy} of 120 frames rebound rows at 60Hz");
    let fast = run_host(Scenario::VirtualList1000, 240, 240.0);
    assert!(fast.iter().all(|f| f.budget_us == 4_167 && f.active_hz == 240));
    let busy_240 = fast.iter().filter(|f| f.mutation_ops > 0).count();
    assert!((20..=40).contains(&busy_240), "{busy_240} of 240 frames rebound rows at 240Hz");
    assert!(list.iter().all(|f| f.native_views < 400), "the pool stays bounded");
    let rebuild = run_host(Scenario::ThemeRebuild, 60, 120.0);
    // A preset switch reconciles onto the mounted page: it restyles (and re-lays out) in place
    // instead of tearing down and recreating ~200 views.
    let busiest = rebuild.iter().map(|f| f.mutation_ops).max().unwrap_or(0);
    assert!((20..200).contains(&busiest), "a rebuild patches in place ({busiest} ops at most)");
    assert_eq!(run_host(Scenario::HeroMorph, 50, 165.0).len(), 50);
}

#[test]
fn scion_toml_turns_on_the_perf_overlay() {
    let dir = std::env::temp_dir().join(format!("scion-perf-toml-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!scion_cli::dev::perf_overlay_requested(&dir));
    std::fs::write(dir.join("scion.toml"), "[dev]\nperf_overlay = true\n").unwrap();
    assert!(scion_cli::dev::perf_overlay_requested(&dir));
    let _ = std::fs::remove_dir_all(dir);
}
