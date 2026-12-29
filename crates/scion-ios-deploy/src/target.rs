//! Unified iOS target discovery and deployment provider abstraction.
//!
//! Covers physical USB/Wi-Fi devices (`UsbmuxdProvider`) and macOS Xcode Simulators
//! (`XcodeSimProvider`) behind one consistent [`IosTarget`] model and [`IosTargetProvider`] trait.
//! A virtual iPhone is a class of its own, which [`TargetPolicy`] blocks.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::DeployError;
use crate::device::{LaunchOptions, LaunchResult, install_app, launch_app, list_devices, stream_logs};

/// Boxed `Send` future returned by object-safe [`IosTargetProvider`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Progress callback (`0..=100`) passed into [`IosTargetProvider::install`].
pub type ProgressCb = Arc<dyn Fn(u64) + Send + Sync>;

/// Streaming log callback passed into [`IosTargetProvider::stream_logs`]; return `false` to stop.
pub type LogLineCb = Box<dyn FnMut(&str) -> bool + Send>;

/// Classification of an iOS deployment target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IosTargetKind {
    /// Physical iOS device attached over USB via `usbmuxd`.
    PhysicalUsb,
    /// Physical iOS device reachable over local network / Wi-Fi via `usbmuxd`.
    PhysicalWifi,
    /// macOS Xcode iOS Simulator managed by `xcrun simctl`.
    XcodeSimulator,
    /// Virtual iPhone. Blocked: see [`TargetPolicy`].
    VPhone,
}

impl IosTargetKind {
    /// Short human-readable label printed in the `KIND` column of `scion devices --ios`.
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::PhysicalUsb => "usb",
            Self::PhysicalWifi => "wifi",
            Self::XcodeSimulator => "sim",
            Self::VPhone => "vphone",
        }
    }

    /// Parses a user-facing `--target` kind selector (`usb`, `wifi`, `sim`; `vphone` is known in order
    /// to be refused).
    #[must_use]
    pub fn parse_selector(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "usb" | "physical_usb" | "physical-usb" => Some(Self::PhysicalUsb),
            "wifi" | "physical_wifi" | "physical-wifi" | "network" => Some(Self::PhysicalWifi),
            "sim" | "simulator" | "xcode_simulator" | "xcode-simulator" => {
                Some(Self::XcodeSimulator)
            }
            "vphone" | "v_phone" | "virtual" | "vm" => Some(Self::VPhone),
            _ => None,
        }
    }
}

/// The reason code of every answer about a virtual iPhone.
pub const VIRTUAL_IOS_NOT_AUTHORIZED: &str = "virtual-ios-not-authorized";

/// Which classes of target may be used at all.
///
/// Virtual iOS execution is blocked until qualified legal review ends (the owner's ruling of
/// 2026-12-29), on every host. No flag, environment variable or `scion.toml` key changes that: the only
/// policy a program can have is [`Self::CURRENT`], and its row changes in a commit that cites a ruling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetPolicy {
    permits_virtual: bool,
}

impl TargetPolicy {
    /// The policy in force.
    pub const CURRENT: Self = Self { permits_virtual: false };

    /// What no program can have: the mock of a virtual iPhone is reached through it.
    #[cfg(test)]
    pub(crate) const PERMITTED: Self = Self { permits_virtual: true };

    /// Refuses `kind` when its class is blocked. Asked before a provider is made, a socket opened or a
    /// file read.
    pub fn require(self, kind: IosTargetKind) -> Result<(), DeployError> {
        if kind != IosTargetKind::VPhone || self.permits_virtual {
            return Ok(());
        }
        Err(DeployError::Blocked(format!(
            "virtual iOS execution is not authorized ({VIRTUAL_IOS_NOT_AUTHORIZED})\n  \
             Scion does not run iOS on a virtual device while the licence question is under review.\n  \
             Nothing was started. Use an iPhone (--target usb), or `scion verify` for layout."
        )))
    }

    /// Refuses a `--target` that names a virtual iPhone, whether or not there is one.
    pub fn require_selector(self, selector: Option<&str>) -> Result<(), DeployError> {
        match selector.map(str::trim).and_then(|raw| raw.split(':').next()).and_then(IosTargetKind::parse_selector) {
            Some(kind) => self.require(kind),
            None => Ok(()),
        }
    }
}

/// The provider that reaches targets of this kind, if `policy` permits their class.
pub(crate) fn provider_under(
    policy: TargetPolicy,
    kind: IosTargetKind,
) -> Result<Box<dyn IosTargetProvider>, DeployError> {
    policy.require(kind)?;
    Ok(match kind {
        IosTargetKind::PhysicalUsb | IosTargetKind::PhysicalWifi => Box::new(UsbmuxdProvider),
        IosTargetKind::XcodeSimulator => Box::new(crate::sim::XcodeSimProvider),
        IosTargetKind::VPhone => Box::new(crate::vphone::VPhoneProvider::from_env()),
    })
}

/// The provider that installs on, launches on and reads targets of this kind.
///
/// # Errors
/// [`DeployError::Blocked`] for a virtual iPhone, before anything is started.
pub fn provider_for(kind: IosTargetKind) -> Result<Box<dyn IosTargetProvider>, DeployError> {
    provider_under(TargetPolicy::CURRENT, kind)
}

/// Capabilities supported by a discovered [`IosTarget`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IosTargetCapabilities {
    /// Whether installing onto this target requires Apple Developer `.p12` + `.mobileprovision`
    /// signing (always `true` for physical devices; `false` for Simulators and dev `vphone` VMs).
    pub needs_p12_signing: bool,
    /// Whether this target supports direct screenshot capture.
    pub supports_screenshots: bool,
    /// Whether this target supports live log streaming.
    pub supports_logs: bool,
    /// Whether this target exposes foldable / multi-posture geometry (e.g., `vphone` iPhone Duo).
    pub foldable: bool,
}

/// Unified descriptor for any physical, simulated, or virtual iOS target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IosTarget {
    /// Stable target identifier (device UDID, simulator UDID, or `vphone:<endpoint>`).
    pub id: String,
    /// Human-readable target name (e.g. `"Dev-iPhone"`, `"Scion-iPhone16Pro"`, `"vphone (iPhone 16)"`).
    pub name: String,
    /// Target kind (`PhysicalUsb`, `PhysicalWifi`, `XcodeSimulator`, `VPhone`).
    pub kind: IosTargetKind,
    /// iOS version string (e.g. `"18.1"`, `"26.1"`).
    pub ios_version: String,
    /// Hardware product identifier (e.g. `"iPhone11,8"`, `"iPhone17,1"`).
    pub product_type: String,
    /// Runtime state (`"connected"`, `"booted"`, `"shutdown"`, `"ready"`, `"booting"`).
    pub state: String,
    /// Underlying transport descriptor (`"usbmuxd:usb"`, `"simctl:<udid>"`, `"tcp:127.0.0.1:1339"`).
    pub transport_endpoint: String,
    /// Capability flags advertised by the target.
    pub capabilities: IosTargetCapabilities,
}

/// Object-safe asynchronous provider for discovering and controlling a family of iOS targets.
pub trait IosTargetProvider: Send + Sync {
    /// Short provider identifier (`"usbmuxd"`, `"xcode_sim"`, `"vphone"`).
    fn provider_name(&self) -> &'static str;

    /// Discovers currently visible targets. Must never hang when the underlying runtime is absent.
    fn discover(&self) -> BoxFuture<'_, Result<Vec<IosTarget>, DeployError>>;

    /// Installs (or upgrades) an `.app` bundle or `.ipa` archive onto `target`.
    fn install<'a>(
        &'a self,
        target: &'a IosTarget,
        app_or_ipa: &'a Path,
        progress: ProgressCb,
    ) -> BoxFuture<'a, Result<(), DeployError>>;

    /// Launches an installed app on `target`.
    fn launch<'a>(
        &'a self,
        target: &'a IosTarget,
        opts: &'a LaunchOptions,
    ) -> BoxFuture<'a, Result<LaunchResult, DeployError>>;

    /// Uninstalls `bundle_id` from `target`.
    fn uninstall<'a>(
        &'a self,
        target: &'a IosTarget,
        bundle_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DeployError>>;

    /// Captures a screenshot from `target` and writes it to `out_path`.
    fn screenshot<'a>(
        &'a self,
        target: &'a IosTarget,
        out_path: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, DeployError>>;

    /// Streams logs from `target`, invoking `on_line` until EOF, `max_duration`, or `false`.
    fn stream_logs<'a>(
        &'a self,
        target: &'a IosTarget,
        filter: Option<&'a str>,
        pid: Option<u32>,
        max_duration: Option<Duration>,
        on_line: LogLineCb,
    ) -> BoxFuture<'a, Result<(), DeployError>>;
}

/// Physical iOS device provider backed by pure-Rust `idevice` over `usbmuxd`.
#[derive(Clone, Copy, Debug, Default)]
pub struct UsbmuxdProvider;

impl IosTargetProvider for UsbmuxdProvider {
    fn provider_name(&self) -> &'static str {
        "usbmuxd"
    }

    fn discover(&self) -> BoxFuture<'_, Result<Vec<IosTarget>, DeployError>> {
        Box::pin(async {
            let devices = list_devices().await?;
            let targets = devices
                .into_iter()
                .map(|dev| {
                    let is_usb = dev.connection_type == "usb";
                    IosTarget {
                        id: dev.udid,
                        name: dev.name,
                        kind: if is_usb {
                            IosTargetKind::PhysicalUsb
                        } else {
                            IosTargetKind::PhysicalWifi
                        },
                        ios_version: dev.ios_version,
                        product_type: dev.product_type,
                        state: "connected".to_string(),
                        transport_endpoint: format!("usbmuxd:{}", dev.connection_type),
                        capabilities: IosTargetCapabilities {
                            needs_p12_signing: true,
                            supports_screenshots: false,
                            supports_logs: true,
                            foldable: false,
                        },
                    }
                })
                .collect();
            Ok(targets)
        })
    }

    fn install<'a>(
        &'a self,
        target: &'a IosTarget,
        app_or_ipa: &'a Path,
        progress: ProgressCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            install_app(Some(target.id.as_str()), app_or_ipa, move |pct| progress(pct)).await
        })
    }

    fn launch<'a>(
        &'a self,
        target: &'a IosTarget,
        opts: &'a LaunchOptions,
    ) -> BoxFuture<'a, Result<LaunchResult, DeployError>> {
        Box::pin(async move { launch_app(Some(target.id.as_str()), opts).await })
    }

    fn uninstall<'a>(
        &'a self,
        target: &'a IosTarget,
        bundle_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            Err(DeployError::Device(format!(
                "uninstall of '{bundle_id}' on physical device '{}' is not yet exposed over usbmuxd",
                target.id
            )))
        })
    }

    fn screenshot<'a>(
        &'a self,
        target: &'a IosTarget,
        _out_path: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, DeployError>> {
        Box::pin(async move {
            Err(DeployError::Device(format!(
                "screenshots over usbmuxd are not supported on physical device '{}'; \
                 on a Mac, the Simulator takes them (--target sim)",
                target.id
            )))
        })
    }

    fn stream_logs<'a>(
        &'a self,
        target: &'a IosTarget,
        filter: Option<&'a str>,
        pid: Option<u32>,
        max_duration: Option<Duration>,
        mut on_line: LogLineCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async move {
            stream_logs(
                Some(target.id.as_str()),
                filter,
                pid,
                max_duration,
                move |line| on_line(line),
            )
            .await
        })
    }
}

/// Discovery outcome for one provider (used by `scion phonycode doctor` and aggregation).
#[derive(Clone, Debug, Serialize)]
pub struct ProviderDiscoveryStatus {
    /// Provider name (`"usbmuxd"`, `"xcode_sim"`, `"vphone"`).
    pub provider: String,
    /// `passed`, `failed`, or `blocked` for a class that was not asked because it may not be used.
    pub state: &'static str,
    /// The reason code of a blocked class.
    pub reason: Option<&'static str>,
    /// `true` when discovery succeeded without transport errors.
    pub ok: bool,
    /// Number of targets discovered.
    pub count: usize,
    /// Optional diagnostic when the provider is unavailable (e.g. `usbmuxd` not running).
    pub note: Option<String>,
}

impl ProviderDiscoveryStatus {
    /// The row for the class of virtual iPhones, which are not looked for.
    pub(crate) fn virtual_blocked() -> Self {
        let why = TargetPolicy::CURRENT.require(IosTargetKind::VPhone).err().map(|blocked| blocked.to_string());
        Self {
            provider: "vphone".to_string(),
            state: "blocked",
            reason: Some(VIRTUAL_IOS_NOT_AUTHORIZED),
            ok: false,
            count: 0,
            // One line of a table: the first one says it.
            note: why.and_then(|why| why.lines().next().map(str::to_string)),
        }
    }
}

/// Aggregates discovered targets across a slice of providers, isolating individual provider
/// failures so an offline `usbmuxd` never breaks discovery of other targets.
pub async fn discover_from_providers(
    providers: &[&dyn IosTargetProvider],
) -> (Vec<IosTarget>, Vec<ProviderDiscoveryStatus>) {
    let mut targets = Vec::new();
    let mut statuses = Vec::with_capacity(providers.len());

    for provider in providers {
        match provider.discover().await {
            Ok(found) => {
                statuses.push(ProviderDiscoveryStatus {
                    provider: provider.provider_name().to_string(),
                    state: "passed",
                    reason: None,
                    ok: true,
                    count: found.len(),
                    note: None,
                });
                targets.extend(found);
            }
            Err(err) => {
                statuses.push(ProviderDiscoveryStatus {
                    provider: provider.provider_name().to_string(),
                    state: "failed",
                    reason: None,
                    ok: false,
                    count: 0,
                    note: Some(err.to_string()),
                });
            }
        }
    }

    // Stable deterministic ordering: USB -> Wi-Fi -> vphone -> Booted Sim -> Shutdown Sim.
    targets.sort_by_key(|t| {
        let kind_rank = match t.kind {
            IosTargetKind::PhysicalUsb => 0u8,
            IosTargetKind::PhysicalWifi => 1,
            IosTargetKind::VPhone => 2,
            IosTargetKind::XcodeSimulator => {
                if t.state.eq_ignore_ascii_case("booted") {
                    3
                } else {
                    4
                }
            }
        };
        (kind_rank, t.name.clone(), t.id.clone())
    });

    (targets, statuses)
}

/// Resolves a `--target <id|name|kind>` selector deterministically against discovered targets.
///
/// # Errors
/// When nothing or more than one target fits, and [`DeployError::Blocked`] when a virtual iPhone is
/// named. One is never chosen for the user, whatever else is missing.
pub fn select_target<'a>(
    targets: &'a [IosTarget],
    selector: Option<&str>,
) -> Result<&'a IosTarget, DeployError> {
    select_target_under(TargetPolicy::CURRENT, targets, selector)
}

pub(crate) fn select_target_under<'a>(
    policy: TargetPolicy,
    targets: &'a [IosTarget],
    selector: Option<&str>,
) -> Result<&'a IosTarget, DeployError> {
    policy.require_selector(selector)?;
    let target = find_target(targets, selector)?;
    policy.require(target.kind)?;
    Ok(target)
}

fn find_target<'a>(targets: &'a [IosTarget], selector: Option<&str>) -> Result<&'a IosTarget, DeployError> {
    if targets.is_empty() {
        return Err(DeployError::Device(
            "no iOS targets discovered (run `scion devices --ios` or `scion phonycode doctor`)"
                .into(),
        ));
    }

    let Some(raw) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
        // Default selection order when --target is omitted: the single USB device, the single booted
        // Simulator, the single target. A virtual iPhone is no substitute for either, so it is not
        // among them.
        let targets: Vec<&IosTarget> = targets.iter().filter(|t| t.kind != IosTargetKind::VPhone).collect();
        let usb: Vec<&IosTarget> = targets.iter().copied().filter(|t| t.kind == IosTargetKind::PhysicalUsb).collect();
        if usb.len() == 1 {
            return Ok(usb[0]);
        }
        let booted_sims: Vec<&IosTarget> = targets
            .iter()
            .copied()
            .filter(|t| {
                t.kind == IosTargetKind::XcodeSimulator && t.state.eq_ignore_ascii_case("booted")
            })
            .collect();
        if booted_sims.len() == 1 && usb.is_empty() {
            return Ok(booted_sims[0]);
        }
        if targets.len() == 1 {
            return Ok(targets[0]);
        }
        if targets.is_empty() {
            return Err(DeployError::Device(
                "no iPhone or Simulator discovered (run `scion devices --ios`)".into(),
            ));
        }
        let summary: Vec<String> = targets
            .iter()
            .map(|t| format!("{} ({}, {})", t.id, t.kind.short_label(), t.name))
            .collect();
        return Err(DeployError::Device(format!(
            "multiple iOS targets available; pass --target <id|name|kind>: {}",
            summary.join(", ")
        )));
    };

    // 1. Exact ID match (case-insensitive).
    if let Some(t) = targets.iter().find(|t| t.id.eq_ignore_ascii_case(raw)) {
        return Ok(t);
    }

    // 2. Exact kind selector (`usb`, `wifi`, `sim`).
    if let Some(kind) = IosTargetKind::parse_selector(raw) {
        let matching: Vec<&IosTarget> = targets.iter().filter(|t| t.kind == kind).collect();
        if matching.len() == 1 {
            return Ok(matching[0]);
        }
        if kind == IosTargetKind::XcodeSimulator {
            let booted: Vec<&IosTarget> = matching
                .iter()
                .copied()
                .filter(|t| t.state.eq_ignore_ascii_case("booted"))
                .collect();
            if booted.len() == 1 {
                return Ok(booted[0]);
            }
        }
        if matching.is_empty() {
            return Err(DeployError::Device(format!(
                "no iOS target of kind '{}' found (run `scion devices --ios`)",
                kind.short_label()
            )));
        }
        let ids: Vec<&str> = matching.iter().map(|t| t.id.as_str()).collect();
        return Err(DeployError::Device(format!(
            "multiple '{}' iOS targets found ({}); pass an explicit --target <id>",
            kind.short_label(),
            ids.join(", ")
        )));
    }

    // 3. Exact name match (case-insensitive).
    let exact_name: Vec<&IosTarget> = targets
        .iter()
        .filter(|t| t.name.eq_ignore_ascii_case(raw))
        .collect();
    if exact_name.len() == 1 {
        return Ok(exact_name[0]);
    }

    // 4. Unambiguous substring match on id or name.
    let needle = raw.to_ascii_lowercase();
    let partial: Vec<&IosTarget> = targets
        .iter()
        .filter(|t| {
            t.id.to_ascii_lowercase().contains(&needle)
                || t.name.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    if partial.len() == 1 {
        return Ok(partial[0]);
    }
    if partial.len() > 1 {
        let names: Vec<String> = partial
            .iter()
            .map(|t| format!("{} ({})", t.id, t.name))
            .collect();
        return Err(DeployError::Device(format!(
            "ambiguous --target '{raw}' matches: {}",
            names.join(", ")
        )));
    }

    Err(DeployError::Device(format!(
        "iOS target '{raw}' not found (run `scion devices --ios` to list available targets)"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, name: &str, kind: IosTargetKind, state: &str) -> IosTarget {
        IosTarget {
            id: id.into(),
            name: name.into(),
            kind,
            ios_version: "18.1".into(),
            product_type: "iPhone17,1".into(),
            state: state.into(),
            transport_endpoint: "test".into(),
            capabilities: IosTargetCapabilities {
                needs_p12_signing: matches!(
                    kind,
                    IosTargetKind::PhysicalUsb | IosTargetKind::PhysicalWifi
                ),
                supports_screenshots: matches!(
                    kind,
                    IosTargetKind::XcodeSimulator | IosTargetKind::VPhone
                ),
                supports_logs: true,
                foldable: false,
            },
        }
    }

    #[test]
    fn target_selector_resolves_by_id_kind_and_name() {
        let list = vec![
            target("00008020-USB", "Dev-iPhone", IosTargetKind::PhysicalUsb, "connected"),
            target("vphone:127.0.0.1:1339", "vphone (iPhone 16)", IosTargetKind::VPhone, "ready"),
            target("SIM-BOOTED", "Scion-iPhone16Pro", IosTargetKind::XcodeSimulator, "booted"),
            target("SIM-OFF", "iPhone 15", IosTargetKind::XcodeSimulator, "shutdown"),
        ];

        assert_eq!(select_target(&list, Some("00008020-usb")).unwrap().name, "Dev-iPhone");
        assert_eq!(select_target(&list, Some("sim")).unwrap().id, "SIM-BOOTED");
        assert_eq!(select_target(&list, Some("Dev-iPhone")).unwrap().id, "00008020-USB");
        // Default prefers the single physical USB device.
        assert_eq!(select_target(&list, None).unwrap().id, "00008020-USB");
    }

    /// R4 of the virtual-iPhone contract: it was the default when no USB iPhone was attached. R7: nor
    /// does it stand in for a phone that was asked for.
    #[test]
    fn a_virtual_iphone_is_never_chosen_for_the_user() {
        let phone = target("vphone:127.0.0.1:1339", "vphone", IosTargetKind::VPhone, "ready");
        let sim = |state| target("SIM", "iPhone 15", IosTargetKind::XcodeSimulator, state);
        for policy in [TargetPolicy::CURRENT, TargetPolicy::PERMITTED] {
            for asked in [None, Some("usb"), Some("wifi")] {
                assert!(select_target_under(policy, std::slice::from_ref(&phone), asked).is_err(), "{policy:?}, {asked:?}");
            }
            for state in ["shutdown", "booted"] {
                let list = [phone.clone(), sim(state)];
                assert_eq!(select_target_under(policy, &list, None).unwrap().id, "SIM", "{policy:?}, {state}");
            }
        }
    }

    fn blocked<T>(answer: Result<T, DeployError>) -> bool {
        matches!(answer, Err(DeployError::Blocked(ref why)) if why.contains(VIRTUAL_IOS_NOT_AUTHORIZED))
    }

    /// R1: every operation goes through the provider of its target, and there is none for this class.
    /// The policy has no host in it, so the answer is the same on the three of them.
    #[test]
    fn a_virtual_iphone_has_no_provider_and_cannot_be_named() {
        assert!(blocked(provider_for(IosTargetKind::VPhone)));
        for kind in [IosTargetKind::PhysicalUsb, IosTargetKind::PhysicalWifi, IosTargetKind::XcodeSimulator] {
            assert!(provider_for(kind).is_ok(), "{kind:?}");
        }

        let phone = target("6F1C", "Lab phone", IosTargetKind::VPhone, "ready");
        let list = [target("00008020-USB", "Dev-iPhone", IosTargetKind::PhysicalUsb, "connected"), phone];
        for named in ["vphone", "VPhone", " virtual ", "vm", "v_phone", "vphone:127.0.0.1:1339"] {
            assert!(blocked(TargetPolicy::CURRENT.require_selector(Some(named))), "{named}");
            assert!(blocked(select_target(&list, Some(named))), "{named}");
            assert!(blocked(select_target(&[], Some(named))), "{named}, with nothing discovered");
        }
        // One that a provider listed under a name of its own.
        assert!(blocked(select_target(&list, Some("6F1C"))) && blocked(select_target(&list, Some("Lab phone"))));
        for named in [None, Some("usb"), Some("sim"), Some("Dev-iPhone"), Some("vphone-lab")] {
            assert!(TargetPolicy::CURRENT.require_selector(named).is_ok(), "{named:?}");
        }
    }
}
