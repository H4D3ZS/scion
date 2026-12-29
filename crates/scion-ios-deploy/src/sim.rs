//! macOS Xcode iOS Simulator provider (`XcodeSimProvider`) wrapping `xcrun simctl`.
//!
//! Gracefully returns an empty target list on Linux and Windows without erroring.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::DeployError;
use crate::device::{LaunchOptions, LaunchResult};
use crate::target::{
    BoxFuture, IosTarget, IosTargetCapabilities, IosTargetKind, IosTargetProvider, LogLineCb,
    ProgressCb,
};

/// Provider for macOS Xcode iOS Simulators (`xcrun simctl`).
#[derive(Clone, Copy, Debug, Default)]
pub struct XcodeSimProvider;

impl IosTargetProvider for XcodeSimProvider {
    fn provider_name(&self) -> &'static str {
        "xcode_sim"
    }

    fn discover(&self) -> BoxFuture<'_, Result<Vec<IosTarget>, DeployError>> {
        Box::pin(async { discover_simulators().await })
    }

    fn install<'a>(
        &'a self,
        target: &'a IosTarget,
        app_or_ipa: &'a Path,
        progress: ProgressCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (target, app_or_ipa, progress);
                Err(DeployError::Device(
                    "Xcode Simulator installation is only available on macOS".into(),
                ))
            }
            #[cfg(target_os = "macos")]
            {
                progress(10);
                let out = tokio::process::Command::new("xcrun")
                    .args(["simctl", "install", &target.id])
                    .arg(app_or_ipa)
                    .output()
                    .await
                    .map_err(|e| {
                        DeployError::Device(format!("failed to invoke xcrun simctl install: {e}"))
                    })?;
                if !out.status.success() {
                    return Err(DeployError::Device(format!(
                        "xcrun simctl install failed for {}: {}",
                        target.id,
                        String::from_utf8_lossy(&out.stderr).trim()
                    )));
                }
                progress(100);
                Ok(())
            }
        })
    }

    fn launch<'a>(
        &'a self,
        target: &'a IosTarget,
        opts: &'a LaunchOptions,
    ) -> BoxFuture<'a, Result<LaunchResult, DeployError>> {
        Box::pin(async move {
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (target, opts);
                Err(DeployError::Device(
                    "Xcode Simulator launch is only available on macOS".into(),
                ))
            }
            #[cfg(target_os = "macos")]
            {
                let mut cmd = tokio::process::Command::new("xcrun");
                cmd.args(["simctl", "launch"]);
                if opts.kill_existing {
                    cmd.arg("--terminate-running-process");
                }
                cmd.arg(&target.id).arg(&opts.bundle_id);
                for arg in &opts.args {
                    cmd.arg(arg);
                }
                for (k, v) in &opts.env {
                    cmd.env(format!("SIMCTL_CHILD_{k}"), v);
                }
                let out = cmd.output().await.map_err(|e| {
                    DeployError::Device(format!("failed to invoke xcrun simctl launch: {e}"))
                })?;
                if !out.status.success() {
                    return Err(DeployError::Device(format!(
                        "xcrun simctl launch failed for '{}': {}",
                        opts.bundle_id,
                        String::from_utf8_lossy(&out.stderr).trim()
                    )));
                }
                let stdout = String::from_utf8_lossy(&out.stdout);
                let pid = stdout
                    .split_whitespace()
                    .last()
                    .and_then(|s| s.parse::<u64>().ok());
                Ok(LaunchResult {
                    pid: crate::device::launched_pid(&opts.bundle_id, pid)?,
                    method: "simctl".to_string(),
                    stdio: None,
                })
            }
        })
    }

    fn uninstall<'a>(
        &'a self,
        target: &'a IosTarget,
        bundle_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (target, bundle_id);
                Err(DeployError::Device(
                    "Xcode Simulator uninstall is only available on macOS".into(),
                ))
            }
            #[cfg(target_os = "macos")]
            {
                let out = tokio::process::Command::new("xcrun")
                    .args(["simctl", "uninstall", &target.id, bundle_id])
                    .output()
                    .await
                    .map_err(|e| {
                        DeployError::Device(format!("failed to invoke xcrun simctl uninstall: {e}"))
                    })?;
                if !out.status.success() {
                    return Err(DeployError::Device(format!(
                        "xcrun simctl uninstall failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    )));
                }
                Ok(())
            }
        })
    }

    fn screenshot<'a>(
        &'a self,
        target: &'a IosTarget,
        out_path: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, DeployError>> {
        Box::pin(async move {
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (target, out_path);
                Err(DeployError::Device(
                    "Xcode Simulator screenshots are only available on macOS".into(),
                ))
            }
            #[cfg(target_os = "macos")]
            {
                if let Some(parent) = out_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    tokio::fs::create_dir_all(parent).await.map_err(|e| {
                        DeployError::Io(format!("failed to create {}: {e}", parent.display()))
                    })?;
                }
                let out = tokio::process::Command::new("xcrun")
                    .args(["simctl", "io", &target.id, "screenshot"])
                    .arg(out_path)
                    .output()
                    .await
                    .map_err(|e| {
                        DeployError::Device(format!(
                            "failed to invoke xcrun simctl io screenshot: {e}"
                        ))
                    })?;
                if !out.status.success() {
                    return Err(DeployError::Device(format!(
                        "xcrun simctl io screenshot failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    )));
                }
                Ok(out_path.to_path_buf())
            }
        })
    }

    fn stream_logs<'a>(
        &'a self,
        target: &'a IosTarget,
        filter: Option<&'a str>,
        _pid: Option<u32>,
        max_duration: Option<Duration>,
        mut on_line: LogLineCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (target, filter, max_duration, &mut on_line);
                Err(DeployError::Device(
                    "Xcode Simulator log streaming is only available on macOS".into(),
                ))
            }
            #[cfg(target_os = "macos")]
            {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let mut cmd = tokio::process::Command::new("xcrun");
                cmd.args(["simctl", "spawn", &target.id, "log", "stream", "--style", "compact"])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null());
                let mut child = cmd.spawn().map_err(|e| {
                    DeployError::Device(format!("failed to spawn simctl log stream: {e}"))
                })?;
                let Some(stdout) = child.stdout.take() else {
                    let _ = child.kill().await;
                    return Ok(());
                };
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                let deadline = max_duration.map(|d| tokio::time::Instant::now() + d);
                loop {
                    line.clear();
                    let read_fut = reader.read_line(&mut line);
                    let n = match deadline {
                        Some(until) => match tokio::time::timeout_at(until, read_fut).await {
                            Ok(res) => res,
                            Err(_) => break,
                        },
                        None => read_fut.await,
                    }
                    .map_err(|e| {
                        DeployError::Device(format!("failed reading simulator log stream: {e}"))
                    })?;
                    if n == 0 {
                        let _ = child.kill().await;
                        return Err(crate::device::logs_cut("`simctl spawn log stream` exited"));
                    }
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if crate::logs::matches_log_filter(filter, trimmed, trimmed)
                        && !on_line(trimmed)
                    {
                        break;
                    }
                }
                let _ = child.kill().await;
                Ok(())
            }
        })
    }
}

async fn discover_simulators() -> Result<Vec<IosTarget>, DeployError> {
    #[cfg(not(target_os = "macos"))]
    {
        Ok(Vec::new())
    }
    #[cfg(target_os = "macos")]
    {
        let out = match tokio::process::Command::new("xcrun")
            .args(["simctl", "list", "devices", "available", "--json"])
            .output()
            .await
        {
            Ok(out) if out.status.success() => out,
            _ => return Ok(Vec::new()),
        };
        Ok(parse_simctl_devices_json(&out.stdout))
    }
}

/// Parses `xcrun simctl list devices available --json` output into unified [`IosTarget`]s.
#[must_use]
pub fn parse_simctl_devices_json(bytes: &[u8]) -> Vec<IosTarget> {
    let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let Some(map) = parsed.get("devices").and_then(serde_json::Value::as_object) else {
        return Vec::new();
    };

    let mut result = Vec::new();
    for (runtime, list) in map {
        // Only include iOS runtimes (skip watchOS / tvOS / visionOS).
        if !runtime.contains("iOS") {
            continue;
        }
        let version = runtime
            .rsplit('.')
            .next()
            .unwrap_or(runtime)
            .strip_prefix("iOS-")
            .map_or_else(
                || runtime.rsplit('.').next().unwrap_or(runtime).replace('-', "."),
                |v| v.replace('-', "."),
            );
        let Some(arr) = list.as_array() else {
            continue;
        };
        for item in arr {
            let id = item
                .get("udid")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let name = item
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("iOS Simulator")
                .to_string();
            let state = item
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Shutdown")
                .to_ascii_lowercase();
            let product_type = item
                .get("deviceTypeIdentifier")
                .and_then(serde_json::Value::as_str)
                .and_then(|s| s.rsplit('.').next())
                .unwrap_or("iPhone-Simulator")
                .to_string();

            result.push(IosTarget {
                id: id.to_string(),
                name,
                kind: IosTargetKind::XcodeSimulator,
                ios_version: version.clone(),
                product_type,
                state,
                transport_endpoint: format!("simctl:{id}"),
                capabilities: IosTargetCapabilities {
                    needs_p12_signing: false,
                    supports_screenshots: true,
                    supports_logs: true,
                    foldable: false,
                },
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simctl_json_and_filters_to_ios() {
        let json = br#"{
            "devices": {
                "com.apple.CoreSimulator.SimRuntime.iOS-18-2": [
                    {
                        "udid": "AAA-111",
                        "name": "Scion-iPhone16Pro",
                        "state": "Booted",
                        "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-16-Pro"
                    }
                ],
                "com.apple.CoreSimulator.SimRuntime.watchOS-11-0": [
                    {
                        "udid": "WATCH-1",
                        "name": "Apple Watch",
                        "state": "Shutdown"
                    }
                ]
            }
        }"#;
        let targets = parse_simctl_devices_json(json);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "AAA-111");
        assert_eq!(targets[0].kind, IosTargetKind::XcodeSimulator);
        assert_eq!(targets[0].ios_version, "18.2");
        assert_eq!(targets[0].state, "booted");
        assert!(!targets[0].capabilities.needs_p12_signing);
        assert!(targets[0].capabilities.supports_screenshots);
    }
}
