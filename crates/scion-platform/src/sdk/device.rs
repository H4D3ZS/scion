//! `scion::sdk::device` — device, battery and thermal telemetry. The host installs a native
//! provider (iOS `UIDevice` / `NSProcessInfo` / `NSLocale`; Android `Build` / `BatteryManager` /
//! `PowerManager`); a desktop/test host reports a best-effort profile from the Rust std env.

use std::sync::{Mutex, OnceLock, PoisonError};

/// Static device identity and locale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Marketing brand (`Apple`, `Google`, `Samsung`, ...).
    pub brand: String,
    /// Hardware manufacturer.
    pub manufacturer: String,
    /// Model identifier (`iPhone15,2`, `Pixel 8`, ...).
    pub model: String,
    /// OS name (`iOS`, `Android`, or the host OS).
    pub os_name: String,
    /// OS version string.
    pub os_version: String,
    /// `false` on a simulator / emulator.
    pub is_physical_device: bool,
    /// BCP-47 locale (`en-US`).
    pub locale: String,
    /// IANA timezone (`America/New_York`).
    pub timezone: String,
    /// `true` when the current locale lays out right-to-left.
    pub is_rtl: bool,
}

/// Battery charge state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryState {
    /// Charging on external power.
    Charging,
    /// Fully charged.
    Full,
    /// Discharging on battery.
    Unplugged,
    /// Unknown / not reported.
    Unknown,
}

/// Battery level and power mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatteryInfo {
    /// Charge fraction `0.0..=1.0`, or `-1.0` when unknown.
    pub level: f32,
    /// Charge state.
    pub state: BatteryState,
    /// Whether Low Power Mode / battery saver is on.
    pub low_power_mode: bool,
}

/// System thermal pressure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermalState {
    /// Normal.
    Nominal,
    /// Slightly elevated.
    Fair,
    /// Hot; throttling likely.
    Serious,
    /// Critical; shed load.
    Critical,
    /// Not reported.
    Unknown,
}

/// The native device-telemetry backend.
pub trait DeviceProvider: Send + Sync {
    /// Static device identity.
    fn info(&self) -> DeviceInfo;
    /// Current battery state.
    fn battery(&self) -> BatteryInfo;
    /// Current thermal state.
    fn thermal(&self) -> ThermalState;
}

type Provider = Box<dyn DeviceProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native device backend (host only).
pub fn install(provider: impl DeviceProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// Static device identity and locale.
#[must_use]
pub fn info() -> DeviceInfo {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.info(),
        None => host_info(),
    }
}

/// Current battery state.
#[must_use]
pub fn battery() -> BatteryInfo {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.battery(),
        None => BatteryInfo { level: -1.0, state: BatteryState::Unknown, low_power_mode: false },
    }
}

/// Current thermal state.
#[must_use]
pub fn thermal_state() -> ThermalState {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.thermal(),
        None => ThermalState::Unknown,
    }
}

fn host_info() -> DeviceInfo {
    DeviceInfo {
        brand: "unknown".to_string(),
        manufacturer: "unknown".to_string(),
        model: "host".to_string(),
        os_name: std::env::consts::OS.to_string(),
        os_version: String::new(),
        is_physical_device: false,
        locale: "en-US".to_string(),
        timezone: "UTC".to_string(),
        is_rtl: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_fallback_reports_a_coherent_profile() {
        let info = info();
        assert_eq!(info.os_name, std::env::consts::OS);
        assert!(!info.is_physical_device);
        assert_eq!(battery().state, BatteryState::Unknown);
        assert_eq!(thermal_state(), ThermalState::Unknown);
    }
}
