//! `scion device <list|boot|screenshot|tap>` — Unified JSON device control hub
//! wrapping `xcrun simctl` (iOS) and `emulator`/`adb` (Android).

use std::path::Path;
use std::process::Command;

use serde::Serialize;
use serde_json::Value;

use crate::paths::{find_adb, find_android_sdk};

/// Normalized device descriptor returned by `scion device list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    /// Platform (`"ios"` or `"android"`).
    pub platform: String,
    /// Simulator UDID, Android serial (`emulator-5554`), or AVD name.
    pub id: String,
    /// Human-readable device name.
    pub name: String,
    /// OS version or runtime description.
    pub version: String,
    /// Whether the device is currently booted/online.
    pub booted: bool,
}

/// Lists all available iOS Simulators and Android emulators/AVDs as a unified JSON-serializable vector.
pub fn list_devices() -> Vec<DeviceInfo> {
    let mut devices = Vec::new();
    devices.extend(crate::mac_host::device());
    devices.extend(list_ios_simulators());
    devices.extend(list_android_devices());
    devices
}

pub(crate) fn list_ios_simulators() -> Vec<DeviceInfo> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let Ok(out) = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "--json"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Vec::new();
    };
    let Some(map) = parsed.get("devices").and_then(Value::as_object) else {
        return Vec::new();
    };

    let mut result = Vec::new();
    for (runtime, list) in map {
        let version = runtime
            .rsplit('.')
            .next()
            .unwrap_or(runtime)
            .replace('-', " ");
        if let Some(arr) = list.as_array() {
            for item in arr {
                let id = item
                    .get("udid")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let booted = item.get("state").and_then(Value::as_str) == Some("Booted");
                if !id.is_empty() {
                    result.push(DeviceInfo {
                        platform: "ios".to_string(),
                        id,
                        name,
                        version: version.clone(),
                        booted,
                    });
                }
            }
        }
    }
    result
}

/// The Android devices and emulators that `adb devices -l` reports online.
pub fn attached_android_devices() -> Vec<DeviceInfo> {
    let mut result = Vec::new();
    if let Some(adb) = find_adb()
        && let Ok(out) = Command::new(&adb).args(["devices", "-l"]).output()
            && out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 && parts[1] == "device" {
                        let serial = parts[0].to_string();
                        let model = parts
                            .iter()
                            .find_map(|p| p.strip_prefix("model:"))
                            .unwrap_or(&serial)
                            .to_string();
                        result.push(DeviceInfo {
                            platform: "android".to_string(),
                            id: serial,
                            name: model,
                            version: "Android".to_string(),
                            booted: true,
                        });
                    }
                }
            }

    result
}

fn list_android_devices() -> Vec<DeviceInfo> {
    let mut result = attached_android_devices();
    let Some(sdk) = find_android_sdk() else {
        return result;
    };

    // Installed AVDs from `emulator -list-avds` (native binary — zero Java dependency!)
    let emulator = sdk.join("emulator").join("emulator");
    if emulator.is_file()
        && let Ok(out) = Command::new(&emulator).arg("-list-avds").output()
            && out.status.success() {
                for avd in String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    result.push(DeviceInfo {
                        platform: "android".to_string(),
                        id: avd.to_string(),
                        name: avd.to_string(),
                        version: "Android AVD".to_string(),
                        booted: false,
                    });
                }
            }

    result
}

/// Boots an iOS Simulator (by UDID) or Android AVD (by name).
pub fn boot_device(platform: &str, id: &str) -> Result<String, String> {
    match platform {
        "ios" if id == crate::mac_host::DEVICE => {
            Ok("this Mac needs no start: `scion dev --platform ios --device mac` opens the app in a window".to_string())
        }
        "ios" => {
            let status = Command::new("xcrun")
                .args(["simctl", "boot", id])
                .status()
                .map_err(|e| format!("failed to run xcrun simctl boot: {e}"))?;
            if status.success() {
                Ok(format!("booted iOS simulator {id}"))
            } else {
                Ok(format!("iOS simulator {id} already booted or boot requested"))
            }
        }
        "android" => {
            let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
            let emulator = sdk.join("emulator").join("emulator");
            Command::new(&emulator)
                .args(["-avd", id, "-no-snapshot-load", "-no-audio"])
                .spawn()
                .map_err(|e| format!("failed to spawn {}: {e}", emulator.display()))?;
            Ok(format!("started Android emulator AVD '{id}'"))
        }
        other => Err(format!("unsupported platform '{other}' (expected ios or android)")),
    }
}

/// Captures a PNG screenshot from a booted iOS Simulator or Android device.
pub fn screenshot_device(platform: &str, id: &str, out_path: &Path) -> Result<String, String> {
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match platform {
        "ios" if id == crate::mac_host::DEVICE => {
            Err("this Mac is not photographed: `scion verify --native` writes a picture of every screen of an app".to_string())
        }
        "ios" => {
            let status = Command::new("xcrun")
                .args(["simctl", "io", id, "screenshot", &out_path.display().to_string()])
                .status()
                .map_err(|e| format!("failed to run xcrun simctl io screenshot: {e}"))?;
            if status.success() {
                Ok(out_path.display().to_string())
            } else {
                Err(format!("xcrun simctl io screenshot failed for {id}"))
            }
        }
        "android" => {
            let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
            let adb = sdk.join("platform-tools").join("adb");
            let out = Command::new(&adb)
                .args(["-s", id, "exec-out", "screencap", "-p"])
                .output()
                .map_err(|e| format!("failed to run adb screencap: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "adb screencap failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            std::fs::write(out_path, &out.stdout)
                .map_err(|e| format!("failed to write screenshot {}: {e}", out_path.display()))?;
            Ok(out_path.display().to_string())
        }
        other => Err(format!("unsupported platform '{other}'")),
    }
}

/// Dispatches a coordinate tap on a booted Android device (or reports iOS accessibility tap guidance).
pub fn tap_device(platform: &str, id: &str, x: f32, y: f32) -> Result<String, String> {
    match platform {
        "android" => {
            let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
            let adb = sdk.join("platform-tools").join("adb");
            let status = Command::new(&adb)
                .args([
                    "-s",
                    id,
                    "shell",
                    "input",
                    "tap",
                    &format!("{}", x.round() as i32),
                    &format!("{}", y.round() as i32),
                ])
                .status()
                .map_err(|e| format!("failed to run adb input tap: {e}"))?;
            if status.success() {
                Ok(format!("tapped Android {id} at ({x}, {y})"))
            } else {
                Err(format!("adb input tap failed for {id}"))
            }
        }
        "ios" => Ok(format!(
            "for deterministic iOS tapping on {id}, use `scion mcp` (`tap_node`) or `agent-device press`"
        )),
        other => Err(format!("unsupported platform '{other}'")),
    }
}
