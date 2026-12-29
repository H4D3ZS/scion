//! Tiny JSON writers and readers for the `DevTools` protocol (no serde in `scion-core`).

#[cfg(any(debug_assertions, feature = "devtools"))]
use super::frame::JankDetail;
use super::sample::FrameSample;
use super::stats::{FrameHealth, FrameStats};

/// Escapes `s` as a JSON string literal (with quotes).
#[must_use]
pub fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One frame sample.
#[must_use]
pub fn sample(s: &FrameSample) -> String {
    format!(
        concat!(
            "{{\"frame\":{},\"t\":{},\"budget_us\":{},\"dt_us\":{},\"rust_us\":{},\"taffy_us\":{},",
            "\"encode_us\":{},\"mount_us\":{},\"ops\":{},\"views\":{},\"route\":{},\"rss\":{},",
            "\"hw_total_us\":{},\"hw_layout_us\":{},\"hw_draw_us\":{},\"hw_sync_us\":{},\"active_hz\":{},\"max_hz\":{},",
            "\"motion_us\":{},\"input_us\":{},\"cpu_permille\":{},\"dropped\":{},\"health\":\"{}\"}}"
        ),
        s.frame, s.timestamp_us, s.budget_us, s.actual_dt_us, s.rust_state_us, s.taffy_layout_us,
        s.wire_encode_us, s.native_mount_us, s.mutation_ops, s.native_views, s.route, s.rss_bytes,
        s.hw_total_us, s.hw_layout_us, s.hw_draw_us, s.hw_sync_us, s.active_hz, s.max_hz,
        s.motion_step_us, s.input_latency_us, s.cpu_permille, s.dropped(),
        match FrameHealth::of(s) { FrameHealth::Good => "good", FrameHealth::Warn => "warn", FrameHealth::Jank => "jank" },
    )
}

/// Summary statistics.
#[must_use]
pub fn stats(s: &FrameStats) -> String {
    format!(
        concat!(
            "{{\"frames\":{},\"fps\":{:.1},\"dropped\":{},\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},",
            "\"p999_ms\":{:.3},\"max_ms\":{:.3},\"busy_frames\":{},\"rust_taffy_us\":{:.1},\"native_mount_ms\":{:.3},",
            "\"peak_rss\":{},\"rss\":{},\"active_hz\":{},\"max_hz\":{},\"budget_ms\":{:.3},\"motion_step_us\":{:.1},",
            "\"input_p95_ms\":{:.3},\"input_max_ms\":{:.3},\"cpu_permille\":{:.0},\"peak_cpu_permille\":{},",
            "\"startup_ms\":{:.1},\"state_us\":{:.1},\"layout_us\":{:.1},\"rss_growth\":{}}}"
        ),
        s.frames, s.fps, s.dropped, s.p50_ms, s.p95_ms, s.p99_ms, s.p999_ms, s.max_ms, s.busy_frames, s.rust_taffy_us,
        s.native_mount_ms, s.peak_rss_bytes, s.rss_bytes, s.active_hz, s.max_hz,
        f64::from(crate::display::budget_us(f32::from(s.active_hz))) / 1000.0,
        s.motion_step_us, s.input_p95_ms, s.input_max_ms, s.cpu_permille, s.peak_cpu_permille, s.startup_ms,
        s.state_us, s.layout_us, s.rss_growth_bytes
    )
}

/// A slow-frame drilldown.
#[cfg(any(debug_assertions, feature = "devtools"))]
#[must_use]
pub fn jank(j: &JankDetail) -> String {
    let list = |items: &[String]| items.iter().map(|s| string(s)).collect::<Vec<_>>().join(",");
    let pairs = |items: &[(String, u32)]| {
        items.iter().map(|(k, v)| format!("[{},{v}]", string(k))).collect::<Vec<_>>().join(",")
    };
    format!(
        "{{\"type\":\"jank\",\"sample\":{},\"route\":{},\"ops_total\":{},\"ops\":[{}],\"histogram\":[{}],\"spans\":[{}],\"dirty_roots\":[{}]}}",
        sample(&j.sample), string(&j.route), j.ops_total, list(&j.ops), pairs(&j.op_histogram), pairs(&j.spans), list(&j.dirty_roots)
    )
}

/// The string value of `"key"` in a flat JSON object.
#[must_use]
pub fn get_str(json: &str, key: &str) -> Option<String> {
    let rest = value_start(json, key)?;
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.push(match chars.next()? { 'n' => '\n', 't' => '\t', c => c }),
            c => out.push(c),
        }
    }
    None
}

/// The unsigned integer value of `"key"`.
#[must_use]
pub fn get_u64(json: &str, key: &str) -> Option<u64> {
    let rest = value_start(json, key)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The boolean value of `"key"`.
#[must_use]
pub fn get_bool(json: &str, key: &str) -> Option<bool> {
    let rest = value_start(json, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn value_start<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix(':')?;
    Some(rest.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_reads_flat_objects() {
        assert_eq!(string("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
        let cmd = r#"{"cmd": "inspect", "node": 4294967297, "on": true}"#;
        assert_eq!(get_str(cmd, "cmd").as_deref(), Some("inspect"));
        assert_eq!(get_u64(cmd, "node"), Some(4_294_967_297));
        assert_eq!(get_bool(cmd, "on"), Some(true));
        assert_eq!(get_str(cmd, "missing"), None);
        let s = sample(&FrameSample { frame: 3, budget_us: 8_333, actual_dt_us: 20_000, ..FrameSample::default() });
        assert!(s.contains("\"dropped\":true") && s.contains("\"health\":\"jank\""));
    }
}
