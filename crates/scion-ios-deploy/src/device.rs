//! Pure-Rust physical iOS device discovery, installation, launch, and log streaming via `idevice`.
//!
//! Uses only async I/O (`tokio::fs`, `tokio::task::spawn_blocking`) so this module never blocks
//! an async runtime (`SCION020`) and works across macOS, Linux, and Windows without Xcode.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use idevice::core_device::{AppServiceClient, OpenStdioSocketClient};
use idevice::dvt::process_control::ProcessControlClient;
use idevice::dvt::remote_server::RemoteServerClient;
use idevice::lockdown::LockdownClient;
use idevice::misagent::MisagentClient;
use idevice::os_trace_relay::OsTraceRelayClient;
use idevice::provider::UsbmuxdProvider;
use idevice::rsd::RsdHandshake;
use idevice::syslog_relay::SyslogRelayClient;
use idevice::usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdConnection, UsbmuxdDevice};
use idevice::{IdeviceService, ReadWrite, core_device_proxy::CoreDeviceProxy};
use plist::{Dictionary, Value};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::DeployError;
use crate::logs::matches_log_filter;

const CLIENT_LABEL: &str = "scion-ios-deploy";

/// Metadata for a connected physical iOS device discovered through `usbmuxd`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IosDeviceInfo {
    /// Device UDID (`UniqueDeviceID`).
    pub udid: String,
    /// Human-readable device name (`DeviceName`), or `"Unknown"` if locked/unpaired.
    pub name: String,
    /// iOS version string (`ProductVersion`), e.g. `"18.3.1"`.
    pub ios_version: String,
    /// Hardware identifier (`ProductType`), e.g. `"iPhone11,8"`.
    pub product_type: String,
    /// Transport description (`"usb"` or `"network:<ip>"`).
    pub connection_type: String,
    /// Session-scoped `usbmuxd` device ID.
    pub device_id: u32,
}

/// Options for launching an installed iOS application on a physical device.
#[derive(Clone, Debug)]
pub struct LaunchOptions {
    /// Target app bundle identifier (`CFBundleIdentifier`).
    pub bundle_id: String,
    /// Command-line arguments passed to the launched process.
    pub args: Vec<String>,
    /// Environment variables (`KEY`, `VALUE`) passed to the launched process.
    pub env: Vec<(String, String)>,
    /// Terminate any existing running instance of the app before launching.
    pub kill_existing: bool,
    /// Request a CoreDevice stdio PTY socket so stdout/stderr can be streamed directly.
    pub attach_stdio: bool,
}

/// Result returned when an iOS application is launched on a physical device.
pub struct LaunchResult {
    /// Process ID assigned on the device.
    pub pid: u64,
    /// Launch transport used (`"core_device.appservice"` or `"dvt.processcontrol"`).
    pub method: String,
    /// Live PTY stream of the app's stdout/stderr when `attach_stdio` succeeded.
    pub stdio: Option<Box<dyn ReadWrite>>,
}

impl std::fmt::Debug for LaunchResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchResult")
            .field("pid", &self.pid)
            .field("method", &self.method)
            .field("has_stdio", &self.stdio.is_some())
            .finish()
    }
}

fn usbmuxd_connect_hint() -> &'static str {
    if cfg!(target_os = "linux") {
        "On Linux, ensure `usbmuxd` is installed and running (e.g. `sudo systemctl start usbmuxd`)."
    } else if cfg!(target_os = "windows") {
        "On Windows, ensure Apple Mobile Device Service (Apple Devices / iTunes USB driver) is installed and running."
    } else {
        "On macOS, verify the device is connected via USB, unlocked, and trusted (`usbmuxd` at /var/run/usbmuxd)."
    }
}

fn resolve_usbmuxd_addr() -> Result<UsbmuxdAddr, DeployError> {
    UsbmuxdAddr::from_env_var().map_err(|e| {
        DeployError::Device(format!(
            "invalid USBMUXD_SOCKET_ADDRESS environment variable: {e}"
        ))
    })
}

async fn connect_usbmuxd() -> Result<(UsbmuxdAddr, UsbmuxdConnection), DeployError> {
    let addr = resolve_usbmuxd_addr()?;
    let conn = addr.connect(0).await.map_err(|e| {
        DeployError::Device(format!(
            "cannot connect to usbmuxd: {e}. {}",
            usbmuxd_connect_hint()
        ))
    })?;
    Ok((addr, conn))
}

fn format_connection_type(conn: &Connection) -> String {
    match conn {
        Connection::Usb => "usb".to_string(),
        Connection::Network(ip) => format!("network:{ip}"),
        Connection::Unknown(other) => format!("unknown:{other}"),
    }
}

/// Enumerates all connected physical iOS devices visible through `usbmuxd`.
pub async fn list_devices() -> Result<Vec<IosDeviceInfo>, DeployError> {
    let (addr, mut mux) = connect_usbmuxd().await?;
    let raw_devices = mux.get_devices().await.map_err(|e| {
        DeployError::Device(format!("usbmuxd failed to enumerate iOS devices: {e}"))
    })?;

    // Prefer USB entries first when the same UDID is visible over both USB and Wi-Fi.
    let mut devices = raw_devices;
    devices.sort_by_key(|d| usize::from(!matches!(d.connection_type, Connection::Usb)));

    let mut out = Vec::with_capacity(devices.len());
    for dev in devices {
        let provider = dev.to_provider(addr.clone(), CLIENT_LABEL);
        let (name, ios_version, product_type) = query_lockdown_info(&provider).await;
        out.push(IosDeviceInfo {
            udid: dev.udid,
            name,
            ios_version,
            product_type,
            connection_type: format_connection_type(&dev.connection_type),
            device_id: dev.device_id,
        });
    }
    Ok(out)
}

async fn query_lockdown_info(provider: &UsbmuxdProvider) -> (String, String, String) {
    let Ok(mut lockdown) = LockdownClient::connect(provider).await else {
        return ("Unknown".into(), "Unknown".into(), "Unknown".into());
    };
    let name = lockdown_string(&mut lockdown, "DeviceName").await;
    let ios_version = lockdown_string(&mut lockdown, "ProductVersion").await;
    let product_type = lockdown_string(&mut lockdown, "ProductType").await;
    (name, ios_version, product_type)
}

async fn lockdown_string(lockdown: &mut LockdownClient, key: &str) -> String {
    lockdown
        .get_value(Some(key), None)
        .await
        .ok()
        .and_then(|v| v.as_string().map(ToString::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown".to_string())
}

async fn resolve_provider(udid: Option<&str>) -> Result<(UsbmuxdDevice, UsbmuxdProvider), DeployError> {
    let (addr, mut mux) = connect_usbmuxd().await?;
    let mut devices = mux.get_devices().await.map_err(|e| {
        DeployError::Device(format!("usbmuxd failed to enumerate iOS devices: {e}"))
    })?;

    if devices.is_empty() {
        return Err(DeployError::Device(format!(
            "no physical iOS devices connected via usbmuxd. {}",
            usbmuxd_connect_hint()
        )));
    }

    // Prefer USB over network when the same device appears twice.
    devices.sort_by_key(|d| usize::from(!matches!(d.connection_type, Connection::Usb)));

    let selected = match udid.map(str::trim).filter(|s| !s.is_empty()) {
        Some(target) => devices
            .into_iter()
            .find(|d| d.udid.eq_ignore_ascii_case(target))
            .ok_or_else(|| {
                DeployError::Device(format!(
                    "iOS device '{target}' not found in usbmuxd (run `scion devices --ios` to list connected UDIDs)"
                ))
            })?,
        None => {
            // Deduplicate by UDID (USB + Wi-Fi for one physical phone counts as one device).
            let mut unique_udids: Vec<&str> = Vec::new();
            for d in &devices {
                if !unique_udids.iter().any(|u| u.eq_ignore_ascii_case(&d.udid)) {
                    unique_udids.push(&d.udid);
                }
            }
            if unique_udids.len() > 1 {
                return Err(DeployError::Device(format!(
                    "multiple iOS devices connected ({}); pass --udid <udid> to select one",
                    unique_udids.join(", ")
                )));
            }
            devices
                .into_iter()
                .next()
                .ok_or_else(|| DeployError::Device("no iOS devices available".into()))?
        }
    };

    let provider = selected.to_provider(addr, CLIENT_LABEL);
    Ok((selected, provider))
}

/// Installs a `.mobileprovision` provisioning profile onto the target device via `misagent`.
pub async fn install_profile(
    udid: Option<&str>,
    profile_bytes: Vec<u8>,
) -> Result<(), DeployError> {
    let (_dev, provider) = resolve_provider(udid).await?;
    let mut client = MisagentClient::connect(&provider).await.map_err(|e| {
        DeployError::Device(format!("failed to connect to misagent service: {e}"))
    })?;
    client.install(profile_bytes).await.map_err(|e| {
        DeployError::Device(format!(
            "misagent rejected provisioning profile install: {e}"
        ))
    })
}

/// Stages and installs (or upgrades) a signed `.app` bundle or `.ipa` archive onto a physical
/// iOS device using AFC + `installation_proxy`, streaming install progress (`0..=100`).
pub async fn install_app<F>(
    udid: Option<&str>,
    app_or_ipa_path: &Path,
    progress_cb: F,
) -> Result<(), DeployError>
where
    F: Fn(u64) + Send + Sync + 'static,
{
    let (_dev, provider) = resolve_provider(udid).await?;
    let meta = tokio::fs::metadata(app_or_ipa_path).await.map_err(|e| {
        DeployError::Io(format!(
            "cannot read {}: {e}",
            app_or_ipa_path.display()
        ))
    })?;

    let (ipa_bytes, temp_ipa_to_clean): (Vec<u8>, Option<PathBuf>) = if meta.is_dir() {
        let app_dir = app_or_ipa_path.to_path_buf();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp_ipa = std::env::temp_dir().join(format!(
            "scion_deploy_{}_{nanos}.ipa",
            std::process::id()
        ));
        let ipa_out = temp_ipa.clone();
        tokio::task::spawn_blocking(move || crate::ipa::package_app_to_ipa(&app_dir, &ipa_out))
            .await
            .map_err(|e| DeployError::Packaging(format!("IPA packaging task failed: {e}")))??;
        let bytes = tokio::fs::read(&temp_ipa).await.map_err(|e| {
            DeployError::Io(format!(
                "failed to read staged IPA {}: {e}",
                temp_ipa.display()
            ))
        })?;
        (bytes, Some(temp_ipa))
    } else {
        let bytes = tokio::fs::read(app_or_ipa_path).await.map_err(|e| {
            DeployError::Io(format!(
                "failed to read IPA {}: {e}",
                app_or_ipa_path.display()
            ))
        })?;
        (bytes, None)
    };

    let cb = Arc::new(progress_cb);
    let result = idevice::utils::installation::upgrade_bytes_with_callback(
        &provider,
        ipa_bytes,
        None,
        |(percent, cb): (u64, Arc<F>)| async move {
            cb(percent);
        },
        cb,
    )
    .await;

    if let Some(temp) = temp_ipa_to_clean {
        let _ = tokio::fs::remove_file(&temp).await;
    }

    result.map_err(|e| {
        DeployError::Device(format!(
            "failed to install app via AFC / installation_proxy: {e}. \
             Verify the device is unlocked, trusted, and its UDID is included in the provisioning profile."
        ))
    })
}

/// Launches an installed iOS application via iOS 17+ `core_device_proxy` + RemoteXPC
/// (`AppServiceClient`, with DVT `ProcessControlClient` fallback).
pub async fn launch_app(
    udid: Option<&str>,
    opts: &LaunchOptions,
) -> Result<LaunchResult, DeployError> {
    let (_dev, provider) = resolve_provider(udid).await?;

    let proxy = CoreDeviceProxy::connect(&provider).await.map_err(|e| {
        DeployError::Device(format!(
            "failed to connect to CoreDeviceProxy on iOS device: {e}. \
             Ensure the device is unlocked, runs iOS 17+, and Developer Mode is enabled \
             (Settings -> Privacy & Security -> Developer Mode)."
        ))
    })?;
    let rsd_port = proxy.tunnel_info().server_rsd_port;
    let adapter = proxy.create_software_tunnel().map_err(|e| {
        DeployError::Device(format!("failed to create CoreDevice software TCP tunnel: {e}"))
    })?;
    let mut handle = adapter.to_async_handle();

    let rsd_stream = handle.connect(rsd_port).await.map_err(|e| {
        DeployError::Device(format!(
            "failed to connect to Remote Service Discovery (RSD) port {rsd_port}: {e}"
        ))
    })?;
    let handshake = RsdHandshake::new(rsd_stream).await.map_err(|e| {
        DeployError::Device(format!("RSD handshake failed: {e}"))
    })?;

    // Primary path: iOS 17+ CoreDevice AppService (supports arguments, environment, and PTY stdio).
    if let Some(app_port) = handshake
        .services
        .get("com.apple.coredevice.appservice")
        .map(|s| s.port)
        && let Ok(app_stream) = handle.connect(app_port).await
        && let Ok(mut app_service) = AppServiceClient::new(Box::new(app_stream) as Box<dyn ReadWrite>).await
    {
        let (stdio_uuid, stdio_stream) = if opts.attach_stdio
            && let Some(stdio_port) = handshake
                .services
                .get("com.apple.coredevice.openstdiosocket")
                .map(|s| s.port)
            && let Ok(stdio_raw) = handle.connect(stdio_port).await
        {
            let mut stdio_client = OpenStdioSocketClient {
                inner: Box::new(stdio_raw),
            };
            match stdio_client.read_uuid().await {
                Ok(uuid) => (Some(uuid), Some(stdio_client.inner)),
                Err(_) => (None, None),
            }
        } else {
            (None, None)
        };

        let env_dict = if opts.env.is_empty() {
            None
        } else {
            let mut d = Dictionary::new();
            for (k, v) in &opts.env {
                d.insert(k.clone(), Value::String(v.clone()));
            }
            Some(d)
        };
        let arg_refs: Vec<&str> = opts.args.iter().map(String::as_str).collect();

        let launched = app_service
            .launch_application(
                &opts.bundle_id,
                &arg_refs,
                opts.kill_existing,
                false,
                env_dict,
                None,
                stdio_uuid,
            )
            .await
            .map_err(|e| {
                DeployError::Device(format!(
                    "CoreDevice app launch failed for '{}': {e}. \
                     Check that the app is installed, Developer Mode is enabled, the device is \
                     unlocked, and the Personalized Developer Disk Image (DDI) is mounted.",
                    opts.bundle_id
                ))
            })?;

        return Ok(LaunchResult {
            pid: launched_pid(&opts.bundle_id, Some(u64::from(launched.pid)))?,
            method: "core_device.appservice".to_string(),
            stdio: stdio_stream,
        });
    }

    // Fallback path: DVT RemoteServerClient + ProcessControlClient over RSD.
    let dvt_port = handshake
        .services
        .get("com.apple.instruments.dtservicehub")
        .map(|s| s.port)
        .ok_or_else(|| {
            DeployError::Device(
                "neither CoreDevice AppService nor DVT RemoteServer is advertised on device. \
                 Ensure Developer Mode is enabled and the Developer Disk Image (DDI) is mounted."
                    .into(),
            )
        })?;
    let dvt_stream = handle.connect(dvt_port).await.map_err(|e| {
        DeployError::Device(format!(
            "failed to connect to DVT RemoteServer port {dvt_port}: {e}"
        ))
    })?;
    let mut dvt = RemoteServerClient::new(Box::new(dvt_stream) as Box<dyn ReadWrite>);
    dvt.read_message(0)
        .await
        .map_err(|e| DeployError::Device(format!("DVT handshake failed: {e}")))?;

    let mut pc = ProcessControlClient::new(&mut dvt)
        .await
        .map_err(|e| DeployError::Device(format!("DVT process control channel failed: {e}")))?;

    let env_dict = if opts.env.is_empty() {
        None
    } else {
        let mut d = Dictionary::new();
        for (k, v) in &opts.env {
            d.insert(k.clone(), Value::String(v.clone()));
        }
        Some(d)
    };
    let args_dict = if opts.args.is_empty() {
        None
    } else {
        let mut d = Dictionary::new();
        for (idx, arg) in opts.args.iter().enumerate() {
            d.insert(idx.to_string(), Value::String(arg.clone()));
        }
        Some(d)
    };

    let pid = pc
        .launch_app(
            &opts.bundle_id,
            env_dict,
            args_dict,
            false,
            opts.kill_existing,
        )
        .await
        .map_err(|e| {
            DeployError::Device(format!(
                "DVT ProcessControl launch failed for '{}': {e}. \
                 Ensure Developer Mode is enabled and the Developer Disk Image (DDI) is mounted.",
                opts.bundle_id
            ))
        })?;

    Ok(LaunchResult {
        pid: launched_pid(&opts.bundle_id, Some(pid))?,
        method: "dvt.processcontrol".to_string(),
        stdio: None,
    })
}

/// The process id that a launch reported. Without one nothing says that the app started, and a target
/// that gave none was reported as launched, with the process id 0.
pub(crate) fn launched_pid(bundle_id: &str, pid: Option<u64>) -> Result<u64, DeployError> {
    pid.filter(|pid| *pid > 0).ok_or_else(|| {
        DeployError::Device(format!(
            "inconclusive: the target gave no process id for '{bundle_id}', so nothing says that it is running (launch-unconfirmed)"
        ))
    })
}

/// A log stream that ended although nobody asked it to.
pub(crate) fn logs_cut(why: impl std::fmt::Display) -> DeployError {
    DeployError::Device(format!("inconclusive: the log stream ended by itself, so lines may be missing (connection-lost): {why}"))
}

/// Streams stdout/stderr lines from an attached CoreDevice PTY stream (`LaunchResult::stdio`),
/// invoking `on_line` for every line until EOF, `max_duration` elapses, or `on_line` returns
/// `false`.
pub async fn stream_stdio<F>(
    stdio: Box<dyn ReadWrite>,
    max_duration: Option<Duration>,
    mut on_line: F,
) -> Result<(), DeployError>
where
    F: FnMut(&str) -> bool,
{
    let mut reader = BufReader::new(stdio);
    let mut line = String::new();
    let deadline = max_duration.map(|d| tokio::time::Instant::now() + d);

    loop {
        line.clear();
        let read_fut = reader.read_line(&mut line);
        let n = match deadline {
            Some(until) => match tokio::time::timeout_at(until, read_fut).await {
                Ok(res) => res,
                Err(_) => return Ok(()),
            },
            None => read_fut.await,
        }
        .map_err(|e| DeployError::Device(format!("error reading device app stdio: {e}")))?;

        if n == 0 {
            return Ok(());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if !on_line(trimmed) {
            return Ok(());
        }
    }
}

/// Streams real-time device logs via `os_trace_relay` (with `syslog_relay` fallback), passing
/// matching lines to `on_line` until `max_duration` elapses or `on_line` returns `false`.
pub async fn stream_logs<F>(
    udid: Option<&str>,
    filter: Option<&str>,
    pid: Option<u32>,
    max_duration: Option<Duration>,
    mut on_line: F,
) -> Result<(), DeployError>
where
    F: FnMut(&str) -> bool,
{
    let (_dev, provider) = resolve_provider(udid).await?;
    let deadline = max_duration.map(|d| tokio::time::Instant::now() + d);

    if let Ok(client) = OsTraceRelayClient::connect(&provider).await
        && let Ok(mut rx) = client.start_trace(pid).await
    {
        loop {
            let next_fut = rx.next();
            let entry = match deadline {
                Some(until) => match tokio::time::timeout_at(until, next_fut).await {
                    Ok(res) => res,
                    Err(_) => return Ok(()),
                },
                None => next_fut.await,
            }
            .map_err(|e| DeployError::Device(format!("os_trace_relay stream error: {e}")))?;

            let proc_name = Path::new(&entry.filename)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&entry.filename);
            if matches_log_filter(filter, proc_name, &entry.message) {
                let formatted = format!(
                    "{} {}[{}]: {}",
                    entry.timestamp, proc_name, entry.pid, entry.message
                );
                if !on_line(&formatted) {
                    return Ok(());
                }
            }
        }
    }

    // Fallback to classic `syslog_relay` when `os_trace_relay` is unavailable.
    let mut syslog = SyslogRelayClient::connect(&provider).await.map_err(|e| {
        DeployError::Device(format!(
            "failed to connect to both os_trace_relay and syslog_relay: {e}"
        ))
    })?;

    loop {
        let next_fut = syslog.next();
        let line = match deadline {
            Some(until) => match tokio::time::timeout_at(until, next_fut).await {
                Ok(res) => res,
                Err(_) => return Ok(()),
            },
            None => next_fut.await,
        }
        .map_err(|e| DeployError::Device(format!("syslog_relay stream error: {e}")))?;

        let trimmed = line.trim_end_matches(['\r', '\n', '\0']);
        if matches_log_filter(filter, trimmed, trimmed) && !on_line(trimmed) {
            return Ok(());
        }
    }
}
