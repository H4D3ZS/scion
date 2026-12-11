//! Log-line parsing, filtering, and CLI deploy argument validation.
//!
//! Kept synchronous so unit tests and CLI code can inspect `SCION_FRAMES` / `SCION_COMPARE`
//! output without touching any device socket.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::DeployError;

/// Parsed `SCION_FRAMES {json}` frame-probe summary emitted by Scion, Flutter, and React Native
/// benchmark runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScionFrameReport {
    /// Framework identifier (`"scion"`, `"flutter"`, `"react-native"`).
    pub framework: String,
    /// Benchmark scenario name (`"virtual_list_1000"`, `"theme_rebuild"`, etc.).
    pub scenario: String,
    /// Probe instrument name (`"CADisplayLink"` or `"Choreographer"`).
    pub probe: String,
    /// Display refresh rate in Hz.
    pub hz: u32,
    /// Total frames recorded in the measured window.
    pub frames: usize,
    /// Frame interval percentiles in milliseconds (`p50`, `p95`, `p99`, `p999`).
    pub interval_ms: IntervalPercentiles,
    /// Number of dropped frames (`interval > 1.15 * budget`).
    pub dropped: usize,
}

/// Nearest-rank frame interval percentiles in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntervalPercentiles {
    /// Median frame interval (ms).
    pub p50: f64,
    /// 95th-percentile frame interval (ms).
    pub p95: f64,
    /// 99th-percentile frame interval (ms).
    pub p99: f64,
    /// 99.9th-percentile frame interval (ms).
    pub p999: f64,
}

/// Extracts and parses a `SCION_FRAMES {json}` payload from an arbitrary console or syslog line.
#[must_use]
pub fn parse_scion_frames_line(line: &str) -> Option<ScionFrameReport> {
    let idx = line.find("SCION_FRAMES ")?;
    let json_str = line[idx + "SCION_FRAMES ".len()..].trim();
    serde_json::from_str(json_str).ok()
}

/// Extracts and parses a `SCION_COMPARE {json}` payload from an arbitrary console or syslog line.
#[must_use]
pub fn parse_scion_compare_line(line: &str) -> Option<serde_json::Value> {
    let idx = line.find("SCION_COMPARE ")?;
    let json_str = line[idx + "SCION_COMPARE ".len()..].trim();
    serde_json::from_str(json_str).ok()
}

/// Returns `true` if a device log entry matches the optional `filter` (bundle ID, process name,
/// or substring). When `filter` is `None` or empty, every entry passes.
#[must_use]
pub fn matches_log_filter(filter: Option<&str>, process_name: &str, message: &str) -> bool {
    let Some(raw) = filter.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let needle = raw.to_ascii_lowercase();
    let proc_lower = process_name.to_ascii_lowercase();
    let msg_lower = message.to_ascii_lowercase();

    if proc_lower.contains(&needle) || msg_lower.contains(&needle) {
        return true;
    }
    // If the user passed a bundle ID like `com.example.scion-gallery`, also match its last
    // dot-separated component (`scion-gallery` or `scion_gallery`) against the process name.
    if let Some(last) = needle.rsplit('.').next()
        && !last.is_empty()
        && (proc_lower.contains(last)
            || proc_lower.contains(&last.replace('-', "_"))
            || proc_lower.contains(&last.replace('_', "-")))
    {
        return true;
    }
    false
}

/// Parses a `KEY=VALUE` environment variable argument for `launch_app`.
pub fn parse_env_pair(raw: &str) -> Result<(String, String), DeployError> {
    let Some((k, v)) = raw.split_once('=') else {
        return Err(DeployError::Device(format!(
            "invalid environment pair '{raw}': expected KEY=VALUE"
        )));
    };
    let key = k.trim();
    if key.is_empty() {
        return Err(DeployError::Device(format!(
            "invalid environment pair '{raw}': variable name cannot be empty"
        )));
    }
    Ok((key.to_string(), v.to_string()))
}

/// Validates deploy CLI arguments before starting signing or device I/O.
pub fn validate_deploy_args(
    app_or_ipa: &Path,
    p12_path: Option<&Path>,
    profile_path: Option<&Path>,
    bundle_id_override: Option<&str>,
    env_pairs: &[String],
) -> Result<Vec<(String, String)>, DeployError> {
    if !app_or_ipa.exists() {
        return Err(DeployError::Io(format!(
            "target bundle or IPA does not exist: {}",
            app_or_ipa.display()
        )));
    }
    if p12_path.is_some() != profile_path.is_some() {
        return Err(DeployError::Signing(
            "both --p12 and --profile must be provided together to sign an app bundle".into(),
        ));
    }
    if let Some(p12) = p12_path
        && !p12.is_file()
    {
        return Err(DeployError::Io(format!(
            ".p12 identity file not found: {}",
            p12.display()
        )));
    }
    if let Some(profile) = profile_path
        && !profile.is_file()
    {
        return Err(DeployError::Io(format!(
            "provisioning profile not found: {}",
            profile.display()
        )));
    }
    if let Some(id) = bundle_id_override
        && (id.trim().is_empty() || id.contains(char::is_whitespace))
    {
        return Err(DeployError::Signing(format!(
            "invalid --bundle-id '{id}': must be a non-empty identifier without whitespace"
        )));
    }
    let mut parsed_env = Vec::with_capacity(env_pairs.len());
    for raw in env_pairs {
        parsed_env.push(parse_env_pair(raw)?);
    }
    Ok(parsed_env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_scion_frames_with_and_without_syslog_prefix() {
        let bare = r#"SCION_FRAMES {"framework":"scion","scenario":"theme_rebuild","probe":"CADisplayLink","hz":60,"frames":600,"interval_ms":{"p50":16.667,"p95":16.668,"p99":16.670,"p999":16.701},"dropped":0}"#;
        let report = parse_scion_frames_line(bare).expect("parse bare SCION_FRAMES");
        assert_eq!(report.framework, "scion");
        assert_eq!(report.scenario, "theme_rebuild");
        assert_eq!(report.probe, "CADisplayLink");
        assert_eq!(report.hz, 60);
        assert_eq!(report.frames, 600);
        assert_eq!(report.dropped, 0);
        assert!((report.interval_ms.p99 - 16.670).abs() < 1e-6);

        let prefixed = format!("Dec 11 07:45:17 Dev-iPhone scion-gallery[412] <Notice>: {bare}");
        let parsed = parse_scion_frames_line(&prefixed).expect("parse prefixed SCION_FRAMES");
        assert_eq!(parsed, report);

        assert!(parse_scion_frames_line("SCION_FRAMES not-json").is_none());
        assert!(parse_scion_frames_line("unrelated log line").is_none());
    }

    #[test]
    fn parses_scion_compare_and_filters_by_bundle_id_or_process() {
        let line = r#"scion-gallery[10]: SCION_COMPARE {"framework":"scion","dropped":0}"#;
        let val = parse_scion_compare_line(line).expect("parse SCION_COMPARE");
        assert_eq!(val["framework"], "scion");

        assert!(matches_log_filter(None, "SpringBoard", "anything"));
        assert!(matches_log_filter(Some("com.example.scion-gallery"), "scion-gallery", "hello"));
        assert!(matches_log_filter(Some("com.example.scion_gallery"), "scion-gallery", "hello"));
        assert!(!matches_log_filter(Some("com.example.scion-gallery"), "SpringBoard", "unrelated"));
    }

    #[test]
    fn validates_deploy_cli_arguments_cleanly() {
        let dir = std::env::temp_dir().join(format!("scion_validate_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let app = dir.join("Demo.app");
        fs::create_dir_all(&app).unwrap();
        let p12 = dir.join("cert.p12");
        let prof = dir.join("dev.mobileprovision");
        fs::write(&p12, b"p12").unwrap();
        fs::write(&prof, b"prof").unwrap();

        // Missing profile when p12 is supplied fails.
        assert!(validate_deploy_args(&app, Some(&p12), None, None, &[]).is_err());
        // Whitespace in bundle ID fails.
        assert!(
            validate_deploy_args(&app, Some(&p12), Some(&prof), Some("com.bad id"), &[]).is_err()
        );
        // Malformed env pair fails.
        assert!(
            validate_deploy_args(&app, Some(&p12), Some(&prof), None, &["NO_EQUALS".into()])
                .is_err()
        );
        // Valid inputs pass and return parsed env pairs.
        let env = validate_deploy_args(
            &app,
            Some(&p12),
            Some(&prof),
            Some("com.example.demo"),
            &["SCION_BENCH=theme_rebuild".into(), "EMPTY=".into()],
        )
        .expect("valid args");
        assert_eq!(
            env,
            vec![
                ("SCION_BENCH".to_string(), "theme_rebuild".to_string()),
                ("EMPTY".to_string(), String::new()),
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
