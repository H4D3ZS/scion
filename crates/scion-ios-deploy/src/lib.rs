//! Pure-Rust, cross-platform iOS developer signing, device discovery, installation, launch, and
//! log streaming.
//!
//! Powered by `apple-codesign` and `idevice` so physical iOS deployment works identically on
//! macOS, Linux, and Windows without Xcode or macOS Keychain dependencies. Strictly scoped to
//! official Apple Developer signing (`.p12` + `.mobileprovision`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod device;
pub mod ipa;
pub mod logs;
pub mod phonycode;
pub mod signing;
pub mod sim;
pub mod target;
pub mod vphone;

use std::fmt;

/// Errors returned by iOS signing, packaging, and device deployment operations.
#[derive(Debug)]
pub enum DeployError {
    /// Local filesystem I/O failure.
    Io(String),
    /// Provisioning profile parsing, CMS decoding, or bundle-ID validation failure.
    Profile(String),
    /// PKCS#12 identity loading or `apple-codesign` bundle signing failure.
    Signing(String),
    /// App Store Guideline 2.5.2 release binary violation (`wasmi` / dynamic loader linked).
    ReleaseAudit(String),
    /// `.ipa` packaging or bundle layout validation failure.
    Packaging(String),
    /// Device discovery, AFC staging, `installation_proxy`, launch, or log-streaming failure.
    Device(String),
    /// Something that was not tried because it may not be done.
    Blocked(String),
}

impl fmt::Display for DeployError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked(why) => write!(f, "blocked: {why}"),
            Self::Io(msg)
            | Self::Profile(msg)
            | Self::Signing(msg)
            | Self::ReleaseAudit(msg)
            | Self::Packaging(msg)
            | Self::Device(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for DeployError {}

pub use device::{
    IosDeviceInfo, LaunchOptions, LaunchResult, install_app, install_profile, launch_app,
    list_devices, stream_logs, stream_stdio,
};
pub use ipa::{IpaPackageReport, package_app_to_ipa};
pub use logs::{
    IntervalPercentiles, ScionFrameReport, matches_log_filter, parse_env_pair,
    parse_scion_compare_line, parse_scion_frames_line, validate_deploy_args,
};
pub use phonycode::{
    DEFAULT_DEPLOYMENT_TARGET, DEPLOYMENT_TARGET_ENV, ImportedIosSdk, PHONYCODE_ENV,
    PhonycodeShims, PhonycodeToolchainStatus, SDKS_CONFIG_ENV, SigningPolicy,
    default_phonycode_cache_dir, default_sdks_config_path, detect_phonycode_toolchain,
    import_ios_sdk, load_imported_ios_sdk, materialize_shims, phonycode_build_env,
    resolve_active_ios_sdk, resolve_deployment_target, should_use_phonycode, validate_ios_sdk,
    validate_signing_policy,
};
pub use signing::{
    ForbiddenReleaseSymbol, P12_PASSWORD_ENV, ProvisioningProfile, SignOptions, SignedBundleReport,
    SigningIdentity, app_bundle_binaries, check_release_252_compliance, forbidden_in, is_mach_o_file,
    load_p12_identity, parse_mobileprovision, resolve_p12_password, sign_app_bundle, sign_app_bundle_adhoc,
};
pub use sim::{XcodeSimProvider, parse_simctl_devices_json};
pub use target::{
    BoxFuture, IosTarget, IosTargetCapabilities, IosTargetKind, IosTargetProvider, LogLineCb,
    ProgressCb, ProviderDiscoveryStatus, TargetPolicy, UsbmuxdProvider, VIRTUAL_IOS_NOT_AUTHORIZED,
    discover_from_providers, provider_for, select_target,
};
pub use vphone::{
    DEFAULT_VPHONE_CID, DEFAULT_VPHONE_PORT, VPHONE_ADDR_ENV, VPHONE_CID_ENV, VPHONE_CLIENT_ENV,
    VPHONE_HOME_ENV, VPHONE_LAUNCH_TIMEOUT_ENV, VPHONE_SSH_ENV, VPhoneConfig, VPhoneProvider,
    VPhoneTransport,
};

/// Discovers all currently available iOS targets: physical devices (`usbmuxd`) and macOS Xcode
/// Simulators (`simctl`). Virtual iPhones are not looked for; their row says that they are blocked.
pub async fn discover_all_targets() -> (Vec<IosTarget>, Vec<ProviderDiscoveryStatus>) {
    let providers: [&dyn IosTargetProvider; 2] = [&UsbmuxdProvider, &XcodeSimProvider];
    let (targets, mut statuses) = discover_from_providers(&providers).await;
    statuses.push(ProviderDiscoveryStatus::virtual_blocked());
    (targets, statuses)
}
