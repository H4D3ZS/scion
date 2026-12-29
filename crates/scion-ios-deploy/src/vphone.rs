//! Virtual iPhone (`vphone-windows` / `vphone-linux` / `vphone-cli`) target provider.
//!
//! **Blocked, and unreachable from a program.** [`TargetPolicy`](crate::TargetPolicy) refuses the class
//! before this is constructed; what is left here is Scion's side of the interface, tested against a mock
//! that Scion wrote. It says nothing about a real virtual device, and it is no way to run one.
//!
//! Strictly treats `vphone` as a user-supplied external runtime (like `ANDROID_HOME`): never
//! bundles or downloads IPSWs, firmware, ROMs, or QEMU forks.
//!
//! Supports three transports:
//! 1. **Host TCP bridge** (`SCION_VPHONE_ADDR`, e.g. `127.0.0.1:1339`, or runtime metadata in
//!    `SCION_VPHONE_HOME`) for `vphone-windows`, `vphone-cli`, and SSH-forwarded VMs.
//! 2. **Native Linux `AF_VSOCK`** (`#[cfg(target_os = "linux")]`, guest CID from
//!    `SCION_VPHONE_CID`, default `3`, port `1339`) for `vphone-linux`.
//! 3. **CLI bridge fallback** (`SCION_VPHONE_CLIENT` or `$SCION_VPHONE_HOME/vphoned.py`) when
//!    upstream `vphoned` wire framing differs.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use crate::DeployError;
use crate::device::{LaunchOptions, LaunchResult, launched_pid, logs_cut};
use crate::logs::matches_log_filter;
use crate::target::{
    BoxFuture, IosTarget, IosTargetCapabilities, IosTargetKind, IosTargetProvider, LogLineCb,
    ProgressCb,
};

/// Default `vphoned` guest port (TCP bridge and Linux `AF_VSOCK`).
pub const DEFAULT_VPHONE_PORT: u16 = 1339;
/// Default Linux `AF_VSOCK` guest CID for `vphone-linux`.
pub const DEFAULT_VPHONE_CID: u32 = 3;
/// Default discovery probe timeout (short so `scion devices --ios` never hangs).
pub const DEFAULT_DISCOVERY_TIMEOUT: Duration = Duration::from_millis(350);
/// Default launch timeout (generous for QEMU TCG slow first-launch behavior).
pub const DEFAULT_LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);
/// Maximum length-prefixed JSON frame accepted from `vphoned` (64 MiB).
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Environment variable specifying one or more comma-separated TCP endpoints (`host:port`).
pub const VPHONE_ADDR_ENV: &str = "SCION_VPHONE_ADDR";
/// Environment variable pointing at a user's external `vphone` installation directory.
pub const VPHONE_HOME_ENV: &str = "SCION_VPHONE_HOME";
/// Environment variable pointing directly at a `vphoned.py` (or compatible) CLI adapter.
pub const VPHONE_CLIENT_ENV: &str = "SCION_VPHONE_CLIENT";
/// Environment variable overriding the Linux `AF_VSOCK` guest CID (default `3`).
pub const VPHONE_CID_ENV: &str = "SCION_VPHONE_CID";
/// Environment variable overriding the launch timeout in seconds (default `60`).
pub const VPHONE_LAUNCH_TIMEOUT_ENV: &str = "SCION_VPHONE_LAUNCH_TIMEOUT_SECS";
/// Optional SSH-over-usbmuxd host spec (`user@host:port`) used as a fallback for log tailing.
pub const VPHONE_SSH_ENV: &str = "SCION_VPHONE_SSH";

/// Transport used to talk to a `vphoned` guest daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VPhoneTransport {
    /// TCP host bridge (Windows `vphone-windows`, `vphone-cli`, or SSH-forwarded VM).
    Tcp {
        /// Host:port endpoint (e.g. `"127.0.0.1:1339"`).
        addr: String,
    },
    /// Native Linux `AF_VSOCK` guest connection (`vphone-linux`).
    Vsock {
        /// Guest CID (default `3`).
        cid: u32,
        /// `vphoned` port (default `1339`).
        port: u16,
    },
    /// External CLI bridge (`vphoned.py` or compatible executable).
    CliBridge {
        /// Path to `vphoned.py` or client executable.
        client_path: PathBuf,
    },
}

impl VPhoneTransport {
    /// Stable endpoint identifier string used in [`IosTarget::transport_endpoint`].
    #[must_use]
    pub fn endpoint_label(&self) -> String {
        match self {
            Self::Tcp { addr } => format!("tcp:{addr}"),
            Self::Vsock { cid, port } => format!("vsock:{cid}:{port}"),
            Self::CliBridge { client_path } => format!("cli:{}", client_path.display()),
        }
    }
}

/// Configuration for [`VPhoneProvider`].
#[derive(Clone, Debug)]
pub struct VPhoneConfig {
    /// Candidate transports probed during `discover()`.
    pub transports: Vec<VPhoneTransport>,
    /// Non-blocking connect/read timeout used during `discover()`.
    pub discovery_timeout: Duration,
    /// Generous timeout used for `apps.launch` (accounts for QEMU TCG slow boot/launch).
    pub launch_timeout: Duration,
    /// Optional SSH fallback (`user@host:port`) for guest log tailing.
    pub ssh_fallback: Option<String>,
}

impl VPhoneConfig {
    /// Constructs a provider configuration from environment variables (`SCION_VPHONE_*`).
    ///
    /// Probes configured endpoints only (plus `127.0.0.1:1339` with a short non-blocking timeout),
    /// never downloading or launching any VM automatically.
    #[must_use]
    pub fn from_env() -> Self {
        let mut transports = Vec::new();

        if let Ok(raw) = std::env::var(VPHONE_ADDR_ENV) {
            for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let addr = if part.contains(':') {
                    part.to_string()
                } else {
                    format!("{part}:{DEFAULT_VPHONE_PORT}")
                };
                transports.push(VPhoneTransport::Tcp { addr });
            }
        }

        if let Some(client) = std::env::var_os(VPHONE_CLIENT_ENV).map(PathBuf::from)
            && !client.as_os_str().is_empty()
        {
            transports.push(VPhoneTransport::CliBridge {
                client_path: client,
            });
        }

        if let Some(home) = std::env::var_os(VPHONE_HOME_ENV).map(PathBuf::from) {
            let py = home.join("vphoned.py");
            if py.is_file() {
                transports.push(VPhoneTransport::CliBridge { client_path: py });
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(raw_cid) = std::env::var(VPHONE_CID_ENV)
                && let Ok(cid) = raw_cid.trim().parse::<u32>()
            {
                transports.push(VPhoneTransport::Vsock {
                    cid,
                    port: DEFAULT_VPHONE_PORT,
                });
            } else if transports.is_empty() {
                transports.push(VPhoneTransport::Vsock {
                    cid: DEFAULT_VPHONE_CID,
                    port: DEFAULT_VPHONE_PORT,
                });
            }
        }

        // Always include the standard local TCP bridge as a fast non-blocking probe fallback
        // if no explicit address was configured.
        let default_tcp = format!("127.0.0.1:{DEFAULT_VPHONE_PORT}");
        let has_default_tcp = transports
            .iter()
            .any(|t| matches!(t, VPhoneTransport::Tcp { addr } if addr == &default_tcp));
        if !has_default_tcp && std::env::var_os(VPHONE_ADDR_ENV).is_none() {
            transports.push(VPhoneTransport::Tcp { addr: default_tcp });
        }

        let launch_timeout = std::env::var(VPHONE_LAUNCH_TIMEOUT_ENV)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|s| *s > 0)
            .map_or(DEFAULT_LAUNCH_TIMEOUT, Duration::from_secs);

        let ssh_fallback = std::env::var(VPHONE_SSH_ENV)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Self {
            transports,
            discovery_timeout: DEFAULT_DISCOVERY_TIMEOUT,
            launch_timeout,
            ssh_fallback,
        }
    }

    /// Creates a configuration targeting one explicit TCP endpoint (used in tests and remote VMs).
    #[must_use]
    pub fn tcp(addr: impl Into<String>) -> Self {
        Self {
            transports: vec![VPhoneTransport::Tcp { addr: addr.into() }],
            discovery_timeout: DEFAULT_DISCOVERY_TIMEOUT,
            launch_timeout: DEFAULT_LAUNCH_TIMEOUT,
            ssh_fallback: None,
        }
    }
}

/// Virtual iPhone target provider (`vphone-windows` / `vphone-linux` / `vphone-cli`).
#[derive(Clone, Debug)]
pub struct VPhoneProvider {
    config: VPhoneConfig,
}

impl Default for VPhoneProvider {
    fn default() -> Self {
        Self::from_env()
    }
}

impl VPhoneProvider {
    /// Builds a provider from environment variables (`SCION_VPHONE_*`).
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            config: VPhoneConfig::from_env(),
        }
    }

    /// Builds a provider with explicit configuration.
    #[must_use]
    pub fn new(config: VPhoneConfig) -> Self {
        Self { config }
    }

    /// Active provider configuration.
    #[must_use]
    pub fn config(&self) -> &VPhoneConfig {
        &self.config
    }

    fn transport_for_target(&self, target: &IosTarget) -> Result<VPhoneTransport, DeployError> {
        if let Some(addr) = target.transport_endpoint.strip_prefix("tcp:") {
            return Ok(VPhoneTransport::Tcp {
                addr: addr.to_string(),
            });
        }
        if let Some(rest) = target.transport_endpoint.strip_prefix("vsock:")
            && let Some((cid_s, port_s)) = rest.split_once(':')
            && let (Ok(cid), Ok(port)) = (cid_s.parse::<u32>(), port_s.parse::<u16>())
        {
            return Ok(VPhoneTransport::Vsock { cid, port });
        }
        if let Some(path) = target.transport_endpoint.strip_prefix("cli:") {
            return Ok(VPhoneTransport::CliBridge {
                client_path: PathBuf::from(path),
            });
        }
        self.config
            .transports
            .first()
            .cloned()
            .ok_or_else(|| DeployError::Device("no vphone transport configured".into()))
    }
}

impl IosTargetProvider for VPhoneProvider {
    fn provider_name(&self) -> &'static str {
        "vphone"
    }

    fn discover(&self) -> BoxFuture<'_, Result<Vec<IosTarget>, DeployError>> {
        Box::pin(async move {
            let mut found = Vec::new();
            let mut transports = self.config.transports.clone();

            // Check optional runtime metadata file under SCION_VPHONE_HOME if configured.
            if let Some(home) = std::env::var_os(VPHONE_HOME_ENV).map(PathBuf::from) {
                for name in ["runtime.json", "vphone.json"] {
                    let meta_path = home.join(name);
                    if let Ok(raw) = tokio::fs::read_to_string(&meta_path).await
                        && let Ok(val) = serde_json::from_str::<Value>(&raw)
                        && let Some(addr) = extract_metadata_tcp_addr(&val)
                        && !transports
                            .iter()
                            .any(|t| matches!(t, VPhoneTransport::Tcp { addr: a } if a == &addr))
                    {
                        transports.push(VPhoneTransport::Tcp { addr });
                    }
                }
            }

            let mut unanswered = None;
            for transport in &transports {
                match probe_transport(transport, self.config.discovery_timeout).await {
                    Ok(target) if found.iter().any(|t: &IosTarget| t.id == target.id) => {}
                    Ok(target) => found.push(target),
                    Err(why) => unanswered = Some(why),
                }
            }
            // An absent provider is not a provider with nothing to list.
            match unanswered {
                Some(why) if found.is_empty() => Err(why),
                _ => Ok(found),
            }
        })
    }

    fn install<'a>(
        &'a self,
        target: &'a IosTarget,
        app_or_ipa: &'a Path,
        progress: ProgressCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            let transport = self.transport_for_target(target)?;
            install_ipa_over_transport(&transport, app_or_ipa, progress).await
        })
    }

    fn launch<'a>(
        &'a self,
        target: &'a IosTarget,
        opts: &'a LaunchOptions,
    ) -> BoxFuture<'a, Result<LaunchResult, DeployError>> {
        Box::pin(async move {
            let transport = self.transport_for_target(target)?;
            launch_over_transport(&transport, opts, self.config.launch_timeout).await
        })
    }

    fn uninstall<'a>(
        &'a self,
        target: &'a IosTarget,
        bundle_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            let transport = self.transport_for_target(target)?;
            uninstall_over_transport(&transport, bundle_id).await
        })
    }

    fn screenshot<'a>(
        &'a self,
        target: &'a IosTarget,
        out_path: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, DeployError>> {
        Box::pin(async move {
            let transport = self.transport_for_target(target)?;
            screenshot_over_transport(&transport, out_path).await
        })
    }

    fn stream_logs<'a>(
        &'a self,
        target: &'a IosTarget,
        filter: Option<&'a str>,
        _pid: Option<u32>,
        max_duration: Option<Duration>,
        on_line: LogLineCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            let transport = self.transport_for_target(target)?;
            stream_logs_over_transport(
                &transport,
                filter,
                max_duration,
                self.config.ssh_fallback.as_deref(),
                on_line,
            )
            .await
        })
    }
}

fn extract_metadata_tcp_addr(val: &Value) -> Option<String> {
    if let Some(addr) = val.get("addr").or_else(|| val.get("vphoned_addr")).and_then(Value::as_str)
        && !addr.is_empty()
    {
        return Some(addr.to_string());
    }
    let port = val
        .get("port")
        .or_else(|| val.get("vphoned_port"))
        .and_then(Value::as_u64)?;
    let host = val.get("host").and_then(Value::as_str).unwrap_or("127.0.0.1");
    Some(format!("{host}:{port}"))
}

async fn probe_transport(
    transport: &VPhoneTransport,
    timeout: Duration,
) -> Result<IosTarget, DeployError> {
    let req = json!({ "cmd": "device.info" });
    let resp = send_request(transport, &req, timeout).await?;
    Ok(target_from_info_response(transport, &resp))
}

fn target_from_info_response(transport: &VPhoneTransport, resp: &Value) -> IosTarget {
    let model = resp
        .get("model")
        .or_else(|| resp.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("Virtual iPhone")
        .to_string();
    let product_type = resp
        .get("product_type")
        .or_else(|| resp.get("hardware"))
        .and_then(Value::as_str)
        .unwrap_or("iPhone17,1")
        .to_string();
    let ios_version = resp
        .get("ios_version")
        .or_else(|| resp.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let state = resp
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("ready")
        .to_ascii_lowercase();
    let foldable = resp
        .get("foldable")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            let lower = model.to_ascii_lowercase();
            lower.contains("duo") || lower.contains("fold")
        });
    let endpoint = transport.endpoint_label();
    let id = resp
        .get("udid")
        .or_else(|| resp.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("vphone:{endpoint}"), ToString::to_string);

    IosTarget {
        id,
        name: format!("vphone ({model})"),
        kind: IosTargetKind::VPhone,
        ios_version,
        product_type,
        state,
        transport_endpoint: endpoint,
        capabilities: IosTargetCapabilities {
            needs_p12_signing: false,
            supports_screenshots: true,
            supports_logs: true,
            foldable,
        },
    }
}

async fn install_ipa_over_transport(
    transport: &VPhoneTransport,
    app_or_ipa: &Path,
    progress: ProgressCb,
) -> Result<(), DeployError> {
    let meta = tokio::fs::metadata(app_or_ipa).await.map_err(|e| {
        DeployError::Io(format!("cannot read {}: {e}", app_or_ipa.display()))
    })?;

    progress(5);
    let (ipa_path, temp_ipa): (PathBuf, Option<PathBuf>) = if meta.is_dir() {
        let app_dir = app_or_ipa.to_path_buf();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp = std::env::temp_dir().join(format!(
            "scion_vphone_{}_{nanos}.ipa",
            std::process::id()
        ));
        let out_copy = temp.clone();
        tokio::task::spawn_blocking(move || crate::ipa::package_app_to_ipa(&app_dir, &out_copy))
            .await
            .map_err(|e| DeployError::Packaging(format!("vphone IPA packaging task failed: {e}")))??;
        (temp.clone(), Some(temp))
    } else {
        (app_or_ipa.to_path_buf(), None)
    };

    progress(25);
    let result = match transport {
        VPhoneTransport::CliBridge { client_path } => {
            let out = invoke_cli_bridge(
                client_path,
                &["install", &ipa_path.display().to_string()],
                Duration::from_secs(120),
            )
            .await?;
            progress(100);
            let _ = out;
            Ok(())
        }
        VPhoneTransport::Tcp { .. } | VPhoneTransport::Vsock { .. } => {
            let bytes = tokio::fs::read(&ipa_path).await.map_err(|e| {
                DeployError::Io(format!("failed to read IPA {}: {e}", ipa_path.display()))
            })?;
            progress(50);
            let filename = ipa_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("app.ipa");
            let req = json!({
                "cmd": "apps.install",
                "filename": filename,
                "size": bytes.len(),
                "data": BASE64.encode(&bytes),
            });
            let _resp = send_request(transport, &req, Duration::from_secs(120)).await?;
            progress(100);
            Ok(())
        }
    };

    if let Some(temp) = temp_ipa {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result
}

async fn launch_over_transport(
    transport: &VPhoneTransport,
    opts: &LaunchOptions,
    timeout: Duration,
) -> Result<LaunchResult, DeployError> {
    if let VPhoneTransport::CliBridge { client_path } = transport {
        let out = invoke_cli_bridge(client_path, &["launch", &opts.bundle_id], timeout).await?;
        let pid = out
            .split_whitespace()
            .rev()
            .find_map(|tok| tok.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u64>().ok());
        return Ok(LaunchResult {
            pid: launched_pid(&opts.bundle_id, pid)?,
            method: "vphone.cli_bridge".to_string(),
            stdio: None,
        });
    }

    let env_map: serde_json::Map<String, Value> = opts
        .env
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let req = json!({
        "cmd": "apps.launch",
        "bundle_id": opts.bundle_id,
        "args": opts.args,
        "env": env_map,
        "kill_existing": opts.kill_existing,
    });
    let resp = send_request(transport, &req, timeout).await?;
    let pid = resp.get("pid").and_then(Value::as_u64);
    Ok(LaunchResult {
        pid: launched_pid(&opts.bundle_id, pid)?,
        method: "vphone.vphoned".to_string(),
        stdio: None,
    })
}

async fn uninstall_over_transport(
    transport: &VPhoneTransport,
    bundle_id: &str,
) -> Result<(), DeployError> {
    if let VPhoneTransport::CliBridge { client_path } = transport {
        let _ = invoke_cli_bridge(
            client_path,
            &["uninstall", bundle_id],
            Duration::from_secs(30),
        )
        .await?;
        return Ok(());
    }
    let req = json!({
        "cmd": "apps.uninstall",
        "bundle_id": bundle_id,
    });
    let _ = send_request(transport, &req, Duration::from_secs(30)).await?;
    Ok(())
}

async fn screenshot_over_transport(
    transport: &VPhoneTransport,
    out_path: &Path,
) -> Result<PathBuf, DeployError> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            DeployError::Io(format!("failed to create {}: {e}", parent.display()))
        })?;
    }

    if let VPhoneTransport::CliBridge { client_path } = transport {
        let _ = invoke_cli_bridge(
            client_path,
            &["screenshot", &out_path.display().to_string()],
            Duration::from_secs(30),
        )
        .await?;
        return Ok(out_path.to_path_buf());
    }

    let format = out_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg"))
        .unwrap_or_else(|| "png".to_string());
    let req = json!({
        "cmd": "screenshot",
        "format": format,
    });
    let resp = send_request(transport, &req, Duration::from_secs(30)).await?;
    let encoded = resp
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            DeployError::Device("vphoned screenshot response missing base64 'data' field".into())
        })?;
    let bytes = BASE64.decode(encoded).map_err(|e| {
        DeployError::Device(format!("vphoned screenshot payload is not valid base64: {e}"))
    })?;
    tokio::fs::write(out_path, &bytes).await.map_err(|e| {
        DeployError::Io(format!(
            "failed to write screenshot {}: {e}",
            out_path.display()
        ))
    })?;
    Ok(out_path.to_path_buf())
}

async fn stream_logs_over_transport(
    transport: &VPhoneTransport,
    filter: Option<&str>,
    max_duration: Option<Duration>,
    ssh_fallback: Option<&str>,
    mut on_line: LogLineCb,
) -> Result<(), DeployError> {
    match transport {
        VPhoneTransport::Tcp { addr } => {
            let mut stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
                .await
                .map_err(|_| {
                    DeployError::Device(format!("timed out connecting to vphoned at {addr}"))
                })?
                .map_err(|e| {
                    DeployError::Device(format!("failed to connect to vphoned at {addr}: {e}"))
                })?;

            let req = json!({
                "cmd": "logs.stream",
                "filter": filter.unwrap_or(""),
            });
            write_framed_json(&mut stream, &req).await?;

            let deadline = max_duration.map(|d| tokio::time::Instant::now() + d);
            loop {
                let frame_fut = read_framed_json(&mut stream);
                let frame = match deadline {
                    Some(until) => match tokio::time::timeout_at(until, frame_fut).await {
                        Ok(res) => res,
                        Err(_) => return Ok(()),
                    },
                    None => frame_fut.await,
                };
                match frame {
                    Ok(val) => {
                        if val.get("eof").and_then(Value::as_bool) == Some(true) {
                            return Ok(());
                        }
                        if val.get("ok").and_then(Value::as_bool) == Some(false) {
                            let err = val
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("vphoned log stream error");
                            return Err(DeployError::Device(err.to_string()));
                        }
                        if let Some(line) = val.get("line").and_then(Value::as_str) {
                            let proc = val.get("process").and_then(Value::as_str).unwrap_or("");
                            if matches_log_filter(filter, proc, line) && !on_line(line) {
                                return Ok(());
                            }
                        }
                    }
                    Err(why) => return Err(logs_cut(why)),
                }
            }
        }
        VPhoneTransport::CliBridge { client_path } => {
            let mut cmd = build_cli_bridge_command(client_path);
            cmd.arg("logs");
            if let Some(f) = filter
                && !f.is_empty()
            {
                cmd.arg(f);
            }
            stream_child_stdout(cmd, filter, max_duration, on_line).await
        }
        VPhoneTransport::Vsock { cid, port } => {
            if let Some(ssh_target) = ssh_fallback {
                let mut cmd = tokio::process::Command::new("ssh");
                cmd.args([ssh_target, "log", "stream", "--style", "compact"]);
                return stream_child_stdout(cmd, filter, max_duration, on_line).await;
            }
            let req = json!({
                "cmd": "logs.stream",
                "filter": filter.unwrap_or(""),
            });
            let resp = send_vsock_request(*cid, *port, &req, max_duration.unwrap_or(Duration::from_secs(5))).await?;
            if let Some(lines) = resp.get("lines").and_then(Value::as_array) {
                for l in lines.iter().filter_map(Value::as_str) {
                    if matches_log_filter(filter, l, l) && !on_line(l) {
                        break;
                    }
                }
            }
            Ok(())
        }
    }
}

async fn stream_child_stdout(
    mut cmd: tokio::process::Command,
    filter: Option<&str>,
    max_duration: Option<Duration>,
    mut on_line: LogLineCb,
) -> Result<(), DeployError> {
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| DeployError::Device(format!("failed to spawn vphone log stream: {e}")))?;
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
        .map_err(|e| DeployError::Device(format!("failed reading vphone log output: {e}")))?;
        if n == 0 {
            let _ = child.kill().await;
            return Err(logs_cut("the client exited"));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if matches_log_filter(filter, trimmed, trimmed) && !on_line(trimmed) {
            break;
        }
    }
    let _ = child.kill().await;
    Ok(())
}

async fn send_request(
    transport: &VPhoneTransport,
    req: &Value,
    timeout: Duration,
) -> Result<Value, DeployError> {
    match transport {
        VPhoneTransport::Tcp { addr } => {
            let mut stream = tokio::time::timeout(timeout, TcpStream::connect(addr))
                .await
                .map_err(|_| {
                    DeployError::Device(format!(
                        "timed out connecting to vphoned TCP endpoint {addr}"
                    ))
                })?
                .map_err(|e| {
                    DeployError::Device(format!(
                        "cannot connect to vphoned TCP endpoint {addr}: {e}"
                    ))
                })?;

            tokio::time::timeout(timeout, async {
                write_framed_json(&mut stream, req).await?;
                let resp = read_framed_json(&mut stream).await?;
                check_vphoned_ok(&resp)?;
                Ok(resp)
            })
            .await
            .map_err(|_| {
                DeployError::Device(format!(
                    "vphoned request timed out after {}s on {addr}",
                    timeout.as_secs()
                ))
            })?
        }
        VPhoneTransport::Vsock { cid, port } => {
            let resp = send_vsock_request(*cid, *port, req, timeout).await?;
            check_vphoned_ok(&resp)?;
            Ok(resp)
        }
        VPhoneTransport::CliBridge { client_path } => {
            let cmd_name = req.get("cmd").and_then(Value::as_str).unwrap_or("info");
            let arg = if cmd_name == "device.info" {
                "info"
            } else {
                cmd_name
            };
            let out = invoke_cli_bridge(client_path, &[arg], timeout).await?;
            serde_json::from_str::<Value>(out.trim()).map_err(|e| {
                DeployError::Device(format!(
                    "vphone CLI bridge {} returned non-JSON output: {e}",
                    client_path.display()
                ))
            })
        }
    }
}

fn check_vphoned_ok(resp: &Value) -> Result<(), DeployError> {
    if resp.get("ok").and_then(Value::as_bool) == Some(false) {
        let msg = resp
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("vphoned returned ok=false");
        return Err(DeployError::Device(format!("vphoned error: {msg}")));
    }
    Ok(())
}

/// Sends a length-prefixed JSON frame over native Linux `AF_VSOCK` without unsafe code.
async fn send_vsock_request(
    cid: u32,
    port: u16,
    req: &Value,
    timeout: Duration,
) -> Result<Value, DeployError> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (cid, port, req, timeout);
        Err(DeployError::Device(
            "native AF_VSOCK vphone transport is only available on Linux (use SCION_VPHONE_ADDR TCP bridge on macOS/Windows)"
                .into(),
        ))
    }
    #[cfg(target_os = "linux")]
    {
        let payload = serde_json::to_string(req)
            .map_err(|e| DeployError::Device(format!("failed to encode vphoned request: {e}")))?;
        let script = r#"
import socket, struct, sys
cid, port, body = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3].encode('utf-8')
s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
s.settimeout(float(sys.argv[4]))
s.connect((cid, port))
s.sendall(struct.pack('>I', len(body)) + body)
hdr = s.recv(4)
if len(hdr) < 4:
    raise RuntimeError('truncated vsock frame header')
length = struct.unpack('>I', hdr)[0]
buf = bytearray()
while len(buf) < length:
    chunk = s.recv(length - len(buf))
    if not chunk:
        break
    buf.extend(chunk)
sys.stdout.buffer.write(buf)
"#;
        let out = tokio::time::timeout(
            timeout,
            tokio::process::Command::new("python3")
                .args([
                    "-c",
                    script,
                    &cid.to_string(),
                    &port.to_string(),
                    &payload,
                    &timeout.as_secs_f64().to_string(),
                ])
                .output(),
        )
        .await
        .map_err(|_| {
            DeployError::Device(format!("AF_VSOCK request to cid={cid} port={port} timed out"))
        })?
        .map_err(|e| DeployError::Device(format!("failed invoking AF_VSOCK bridge: {e}")))?;
        if !out.status.success() {
            return Err(DeployError::Device(format!(
                "AF_VSOCK cid={cid}:{port} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        serde_json::from_slice(&out.stdout)
            .map_err(|e| DeployError::Device(format!("invalid JSON from AF_VSOCK vphoned: {e}")))
    }
}

fn build_cli_bridge_command(client_path: &Path) -> tokio::process::Command {
    if client_path.extension().and_then(|e| e.to_str()) == Some("py") {
        let mut cmd = tokio::process::Command::new("python3");
        cmd.arg(client_path);
        cmd
    } else {
        tokio::process::Command::new(client_path)
    }
}

async fn invoke_cli_bridge(
    client_path: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<String, DeployError> {
    let mut cmd = build_cli_bridge_command(client_path);
    cmd.args(args);
    let out = tokio::time::timeout(timeout, cmd.output())
        .await
        .map_err(|_| {
            DeployError::Device(format!(
                "vphone CLI bridge {} timed out after {}s",
                client_path.display(),
                timeout.as_secs()
            ))
        })?
        .map_err(|e| {
            DeployError::Device(format!(
                "failed to invoke vphone CLI bridge {}: {e}",
                client_path.display()
            ))
        })?;
    if !out.status.success() {
        return Err(DeployError::Device(format!(
            "vphone CLI bridge failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Writes a 4-byte big-endian length-prefixed JSON frame to `writer`.
pub async fn write_framed_json<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    value: &Value,
) -> Result<(), DeployError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|e| DeployError::Device(format!("failed to serialize vphoned JSON: {e}")))?;
    let len = u32::try_from(bytes.len())
        .map_err(|_| DeployError::Device("vphoned JSON payload exceeds u32::MAX".into()))?;
    writer
        .write_all(&len.to_be_bytes())
        .await
        .map_err(|e| DeployError::Device(format!("failed writing vphoned header: {e}")))?;
    writer
        .write_all(&bytes)
        .await
        .map_err(|e| DeployError::Device(format!("failed writing vphoned body: {e}")))?;
    writer
        .flush()
        .await
        .map_err(|e| DeployError::Device(format!("failed flushing vphoned frame: {e}")))?;
    Ok(())
}

/// Reads a 4-byte big-endian length-prefixed JSON frame from `reader`.
pub async fn read_framed_json<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<Value, DeployError> {
    let mut hdr = [0u8; 4];
    reader
        .read_exact(&mut hdr)
        .await
        .map_err(|e| DeployError::Device(format!("failed reading vphoned header: {e}")))?;
    let len = u32::from_be_bytes(hdr) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(DeployError::Device(format!(
            "invalid vphoned frame length {len} bytes"
        )));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| DeployError::Device(format!("failed reading vphoned body: {e}")))?;
    serde_json::from_slice(&buf)
        .map_err(|e| DeployError::Device(format!("invalid JSON from vphoned: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::net::TcpListener;

    /// Deterministic mock `vphoned` TCP server speaking the length-prefixed JSON protocol.
    async fn spawn_mock_vphoned(fail_launch: bool) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let Ok(req) = read_framed_json(&mut stream).await else {
                        return;
                    };
                    let cmd = req.get("cmd").and_then(Value::as_str).unwrap_or("");
                    match cmd {
                        "device.info" => {
                            let resp = json!({
                                "ok": true,
                                "id": "vphone-duo-01",
                                "model": "iPhone Duo",
                                "product_type": "iPhone99,11",
                                "ios_version": "26.1",
                                "state": "ready",
                                "foldable": true
                            });
                            let _ = write_framed_json(&mut stream, &resp).await;
                        }
                        "apps.install" => {
                            let data_b64 = req.get("data").and_then(Value::as_str).unwrap_or("");
                            let decoded = BASE64.decode(data_b64).unwrap_or_default();
                            // Verify uploaded payload starts with PK zip signature.
                            let ok = decoded.starts_with(b"PK");
                            let resp = if ok {
                                json!({ "ok": true, "installed": true })
                            } else {
                                json!({ "ok": false, "error": "invalid IPA archive" })
                            };
                            let _ = write_framed_json(&mut stream, &resp).await;
                        }
                        "apps.launch" => {
                            let resp = if fail_launch {
                                json!({ "ok": false, "error": "app not installed" })
                            } else {
                                json!({ "ok": true, "pid": 4242 })
                            };
                            let _ = write_framed_json(&mut stream, &resp).await;
                        }
                        "apps.uninstall" => {
                            let _ = write_framed_json(&mut stream, &json!({ "ok": true })).await;
                        }
                        "screenshot" => {
                            // Minimal PNG signature bytes.
                            let png = b"\x89PNG\r\n\x1a\nMOCK";
                            let resp = json!({
                                "ok": true,
                                "format": "png",
                                "data": BASE64.encode(png)
                            });
                            let _ = write_framed_json(&mut stream, &resp).await;
                        }
                        "logs.stream" => {
                            let _ = write_framed_json(
                                &mut stream,
                                &json!({ "ok": true, "process": "SpringBoard", "line": "noise" }),
                            )
                            .await;
                            let _ = write_framed_json(
                                &mut stream,
                                &json!({
                                    "ok": true,
                                    "process": "hello-lippie",
                                    "line": r#"SCION_FRAMES {"framework":"scion","scenario":"hero_morph","probe":"CADisplayLink","hz":60,"frames":10,"interval_ms":{"p50":16.6,"p95":16.6,"p99":16.7,"p999":16.7},"dropped":0}"#
                                }),
                            )
                            .await;
                            let _ = write_framed_json(&mut stream, &json!({ "eof": true })).await;
                        }
                        _ => {
                            let _ = write_framed_json(
                                &mut stream,
                                &json!({ "ok": false, "error": "unknown cmd" }),
                            )
                            .await;
                        }
                    }
                });
            }
        });
        (addr, handle)
    }

    #[tokio::test]
    async fn mock_vphoned_end_to_end_discover_install_launch_screenshot_logs() {
        let (addr, server) = spawn_mock_vphoned(false).await;
        let provider = VPhoneProvider::new(VPhoneConfig::tcp(&addr));

        // 1. Discover
        let targets = provider.discover().await.expect("discover vphone");
        assert_eq!(targets.len(), 1);
        let t = &targets[0];
        assert_eq!(t.id, "vphone-duo-01");
        assert_eq!(t.kind, IosTargetKind::VPhone);
        assert_eq!(t.ios_version, "26.1");
        assert!(t.capabilities.foldable);
        assert!(!t.capabilities.needs_p12_signing);
        assert!(t.capabilities.supports_screenshots);

        // 2. Install from .app directory (auto-packaged into uncompressed .ipa)
        let dir = std::env::temp_dir().join(format!("scion_vphone_test_{}", std::process::id()));
        let app = dir.join("Demo.app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Info.plist"), b"<plist/>").unwrap();
        std::fs::write(app.join("Demo"), b"macho").unwrap();

        let last_pct = Arc::new(AtomicU64::new(0));
        let pct_clone = Arc::clone(&last_pct);
        provider
            .install(
                t,
                &app,
                Arc::new(move |pct| {
                    pct_clone.store(pct, Ordering::SeqCst);
                }),
            )
            .await
            .expect("install ipa onto mock vphone");
        assert_eq!(last_pct.load(Ordering::SeqCst), 100);

        // 3. Launch
        let launch = provider
            .launch(
                t,
                &LaunchOptions {
                    bundle_id: "dev.scion.hello-lippie".into(),
                    args: vec![],
                    env: vec![("SCION_BENCH".into(), "hero_morph".into())],
                    kill_existing: true,
                    attach_stdio: false,
                },
            )
            .await
            .expect("launch on mock vphone");
        assert_eq!(launch.pid, 4242);
        assert_eq!(launch.method, "vphone.vphoned");

        // 4. Screenshot
        let shot = dir.join("shot.png");
        provider
            .screenshot(t, &shot)
            .await
            .expect("capture screenshot");
        assert!(std::fs::read(&shot).unwrap().starts_with(b"\x89PNG"));

        // 5. Log streaming (filtered by bundle ID -> captures SCION_FRAMES)
        let captured = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let cap_clone = Arc::clone(&captured);
        provider
            .stream_logs(
                t,
                Some("dev.scion.hello-lippie"),
                None,
                Some(Duration::from_secs(3)),
                Box::new(move |line| {
                    cap_clone.lock().unwrap().push(line.to_string());
                    true
                }),
            )
            .await
            .expect("stream logs");
        {
            let lines = captured.lock().unwrap();
            assert_eq!(lines.len(), 1);
            assert!(crate::logs::parse_scion_frames_line(&lines[0]).is_some());
        }

        // 6. Uninstall
        provider
            .uninstall(t, "dev.scion.hello-lippie")
            .await
            .expect("uninstall");

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn unreachable_vphone_is_an_error_quickly_and_not_an_empty_list() {
        // Bind and drop an ephemeral port so connecting refuses immediately.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = listener.local_addr().unwrap().to_string();
        drop(listener);

        let mut cfg = VPhoneConfig::tcp(dead_addr);
        cfg.discovery_timeout = Duration::from_millis(200);
        let provider = VPhoneProvider::new(cfg);

        let start = std::time::Instant::now();
        assert!(provider.discover().await.is_err(), "an absent provider passed with nothing to list");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    fn phone_at(addr: &str) -> IosTarget {
        target_from_info_response(&VPhoneTransport::Tcp { addr: addr.to_string() }, &json!({}))
    }

    fn launch_of(bundle_id: &str) -> LaunchOptions {
        LaunchOptions { bundle_id: bundle_id.into(), args: vec![], env: vec![], kill_existing: false, attach_stdio: false }
    }

    /// Answers every connection to it with the bytes `answer`, and closes.
    async fn answering(answer: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let _ = read_framed_json(&mut stream).await;
                let _ = stream.write_all(&answer).await;
            }
        });
        addr
    }

    fn frame(value: &Value) -> Vec<u8> {
        let body = value.to_string().into_bytes();
        [&(body.len() as u32).to_be_bytes()[..], &body].concat()
    }

    /// R5: with the policy of a test every operation reaches the mock, and passes or fails there.
    #[tokio::test]
    async fn a_policy_that_no_program_has_reaches_the_mock() {
        use crate::target::{TargetPolicy, provider_under, select_target_under};
        for fails in [false, true] {
            let (addr, server) = spawn_mock_vphoned(fails).await;
            let phones = [phone_at(&addr)];
            let phone = select_target_under(TargetPolicy::PERMITTED, &phones, Some("vphone")).unwrap();
            let provider = provider_under(TargetPolicy::PERMITTED, phone.kind).unwrap();
            assert_eq!(provider.launch(phone, &launch_of("dev.scion.hello")).await.is_ok(), !fails);
            provider.uninstall(phone, "dev.scion.hello").await.unwrap();
            provider.stream_logs(phone, None, None, Some(Duration::from_secs(3)), Box::new(|_| true)).await.unwrap();
            server.abort();
        }
    }

    /// R6, as far as this client can be asked it: what does not say that something happened never passes,
    /// and nothing waits for ever.
    #[tokio::test]
    async fn an_answer_that_confirms_nothing_never_passes() {
        let cut_short = frame(&json!({ "ok": true, "pid": 7 }))[..9].to_vec();
        for (what, answer) in [
            ("process id 0", frame(&json!({ "ok": true, "pid": 0 }))),
            ("no process id", frame(&json!({ "ok": true }))),
            ("no result", Vec::new()),
            ("a cut result", cut_short),
            ("a length and nothing after it", vec![0, 0, 0, 9]),
            ("not JSON", [&4u32.to_be_bytes()[..], b"pass"].concat()),
        ] {
            let addr = answering(answer).await;
            let provider = VPhoneProvider::new(VPhoneConfig::tcp(&addr));
            let (phone, app) = (phone_at(&addr), launch_of("dev.scion.hello"));
            let launched = tokio::time::timeout(Duration::from_secs(5), provider.launch(&phone, &app)).await.expect(what);
            assert!(launched.is_err(), "{what} passed as a launch");
        }

        // Some lines, and then the connection is gone without an `eof`.
        let addr = answering(frame(&json!({ "ok": true, "line": "first" }))).await;
        let seen = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&seen);
        let logs = VPhoneProvider::new(VPhoneConfig::tcp(&addr))
            .stream_logs(&phone_at(&addr), None, None, Some(Duration::from_secs(5)), Box::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                true
            }))
            .await;
        assert!(logs.unwrap_err().to_string().contains("inconclusive"));
        assert_eq!(seen.load(Ordering::SeqCst), 1, "what was read before the cut is kept");
    }

    #[tokio::test]
    async fn vphoned_error_response_propagates_cleanly() {
        let (addr, server) = spawn_mock_vphoned(true).await;
        let provider = VPhoneProvider::new(VPhoneConfig::tcp(&addr));
        let targets = provider.discover().await.unwrap();
        let err = provider
            .launch(
                &targets[0],
                &LaunchOptions {
                    bundle_id: "dev.scion.missing".into(),
                    args: vec![],
                    env: vec![],
                    kill_existing: false,
                    attach_stdio: false,
                },
            )
            .await
            .expect_err("must report vphoned error");
        assert!(err.to_string().contains("app not installed"), "{err}");
        server.abort();
    }
}
