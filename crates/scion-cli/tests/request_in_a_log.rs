//! A test or an app that panics with a `scion_net::Request` prints it, and the log goes on into receipts,
//! incidents and an agent's context. `mask_secrets` cannot know every header, so the request itself has to
//! keep quiet, and so has the response.

use scion_cli::diagnose::diagnose;
use scion_net::{Request, Response};

#[test]
fn a_request_in_a_failure_log_does_not_show_its_session() {
    let request = Request::post("https://api.example.com/orders?ticket=hunter2-in-the-query")
        .header("X-Session", "hunter2-in-a-header")
        .body("hunter2");
    let report = serde_json::to_string(&diagnose(&format!("error: not sent: {request:?}\n"))).unwrap();
    assert!(report.contains("https://api.example.com/orders"), "the line is quoted: {report}");
    let body = format!("{:?}", b"hunter2");
    assert!(!report.contains("hunter2") && !report.contains(body.trim_matches(['[', ']'])), "{report}");
}

#[test]
fn a_response_in_a_failure_log_does_not_show_its_session() {
    let response = Response {
        status: 200,
        headers: vec![("x-session".into(), "hunter2-in-a-header".into())],
        body: b"hunter2".to_vec(),
    };
    let report = serde_json::to_string(&diagnose(&format!("error: not understood: {response:?}\n"))).unwrap();
    assert!(report.contains("status: 200") && report.contains("x-session"), "the line is quoted: {report}");
    let body = format!("{:?}", b"hunter2");
    assert!(!report.contains("hunter2") && !report.contains(body.trim_matches(['[', ']'])), "{report}");
}
