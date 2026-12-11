//! iOS device/battery/thermal telemetry via `UIDevice`, `NSProcessInfo`, `NSLocale` and
//! `NSTimeZone`.

use objc2::MainThreadMarker;
use objc2_foundation::{NSLocale, NSProcessInfo, NSProcessInfoThermalState, NSTimeZone};
use objc2_ui_kit::{UIDevice, UIDeviceBatteryState};
use scion_platform::sdk::device::{
    BatteryInfo, BatteryState, DeviceInfo, DeviceProvider, ThermalState,
};

/// The iOS device backend.
pub struct IosDevice;

const RTL_LANGUAGES: &[&str] = &["ar", "he", "fa", "ur", "ps", "sd", "yi"];

fn locale_identifier() -> String {
    NSLocale::currentLocale().localeIdentifier().to_string().replace('_', "-")
}

fn is_rtl() -> bool {
    let code = NSLocale::currentLocale().languageCode().to_string();
    RTL_LANGUAGES.contains(&code.as_str())
}

impl DeviceProvider for IosDevice {
    fn info(&self) -> DeviceInfo {
        let (model, os_name, os_version) = match MainThreadMarker::new() {
            Some(mtm) => {
                let device = UIDevice::currentDevice(mtm);
                (
                    device.model().to_string(),
                    device.systemName().to_string(),
                    device.systemVersion().to_string(),
                )
            }
            None => ("iOS device".to_string(), "iOS".to_string(), String::new()),
        };
        DeviceInfo {
            brand: "Apple".to_string(),
            manufacturer: "Apple".to_string(),
            model,
            os_name,
            os_version,
            // The Simulator exports `SIMULATOR_DEVICE_NAME`; a real device does not.
            is_physical_device: std::env::var_os("SIMULATOR_DEVICE_NAME").is_none(),
            locale: locale_identifier(),
            timezone: NSTimeZone::localTimeZone().name().to_string(),
            is_rtl: is_rtl(),
        }
    }

    fn battery(&self) -> BatteryInfo {
        let process = NSProcessInfo::processInfo();
        let low_power_mode = process.isLowPowerModeEnabled();
        let Some(mtm) = MainThreadMarker::new() else {
            return BatteryInfo { level: -1.0, state: BatteryState::Unknown, low_power_mode };
        };
        let device = UIDevice::currentDevice(mtm);
        device.setBatteryMonitoringEnabled(true);
        let state = match device.batteryState() {
            UIDeviceBatteryState::Charging => BatteryState::Charging,
            UIDeviceBatteryState::Full => BatteryState::Full,
            UIDeviceBatteryState::Unplugged => BatteryState::Unplugged,
            _ => BatteryState::Unknown,
        };
        BatteryInfo { level: device.batteryLevel(), state, low_power_mode }
    }

    fn thermal(&self) -> ThermalState {
        match NSProcessInfo::processInfo().thermalState() {
            NSProcessInfoThermalState::Nominal => ThermalState::Nominal,
            NSProcessInfoThermalState::Fair => ThermalState::Fair,
            NSProcessInfoThermalState::Serious => ThermalState::Serious,
            NSProcessInfoThermalState::Critical => ThermalState::Critical,
            _ => ThermalState::Unknown,
        }
    }
}
