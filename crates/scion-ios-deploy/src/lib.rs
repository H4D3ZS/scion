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
pub mod signing;
pub mod sim;
pub mod target;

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
}

impl fmt::Display for DeployError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
pub use signing::{
    ForbiddenReleaseSymbol, P12_PASSWORD_ENV, ProvisioningProfile, SignOptions, SignedBundleReport,
    SigningIdentity, check_release_252_compliance, load_p12_identity, parse_mobileprovision,
    resolve_p12_password, sign_app_bundle, sign_app_bundle_adhoc,
};
pub use sim::{XcodeSimProvider, parse_simctl_devices_json};
pub use target::{
    BoxFuture, IosTarget, IosTargetCapabilities, IosTargetKind, IosTargetProvider, LogLineCb,
    ProgressCb, ProviderDiscoveryStatus, UsbmuxdProvider, discover_from_providers, select_target,
};
