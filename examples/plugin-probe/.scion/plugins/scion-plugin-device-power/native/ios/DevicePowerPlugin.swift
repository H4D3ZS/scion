// iOS half of the `device-power` plugin. `scion plugin add device-power` writes it, and every Scion build of the
// app compiles it.
//
// `level` is a part of 1, and is absent when the device does not know it. `charging` is also true for a full
// battery on power, as on Android. `thermal` is one of `nominal`, `fair`, `serious`, `critical` and `unknown`,
// the words of `sdk::device::ThermalState`.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
import UIKit
#if targetEnvironment(macCatalyst)
import IOKit.ps
#endif

@objc(ScionPluginDevicePower)
public final class ScionPluginDevicePower: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "battery_state call -> level:float? charging:bool low_power:bool thermal:text": .does { call in
            measuring(true)
            call.pass(state())
            measuring(false)
        },
        "keep_awake call on:bool -> nothing": .does { call in
            UIApplication.shared.isIdleTimerDisabled = call.args["on"] as? Bool ?? false
            call.pass()
        },
        "watch_power_state stream -> level:float? charging:bool low_power:bool thermal:text": .does(watch),
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    /// One event at once, and one for every change.
    private static func watch(_ call: ScionCall) {
        measuring(true)
        let changes: [Notification.Name] = [
            UIDevice.batteryLevelDidChangeNotification,
            UIDevice.batteryStateDidChangeNotification,
            .NSProcessInfoPowerStateDidChange,
            ProcessInfo.thermalStateDidChangeNotification,
        ]
        let observers = changes.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in call.event(state()) }
        }
        call.onStop {
            DispatchQueue.main.async {
                observers.forEach(NotificationCenter.default.removeObserver)
                measuring(false)
            }
            call.pass()
        }
        call.event(state())
    }

    /// How many calls need the battery measured. It is the main thread's.
    private static var measurers = 0

    /// UIKit reports no level and no state while nobody measures.
    private static func measuring(_ on: Bool) {
        measurers += on ? 1 : -1
        UIDevice.current.isBatteryMonitoringEnabled = measurers > 0
    }

    private static func state() -> [String: Any] {
        let level = Self.level()
        let battery = UIDevice.current.batteryState
        return [
            "level": level.map { ($0 * 100).rounded() / 100 as Any } ?? NSNull(),
            "charging": battery == .charging || battery == .full,
            "low_power": ProcessInfo.processInfo.isLowPowerModeEnabled,
            "thermal": thermal(),
        ]
    }

    #if targetEnvironment(macCatalyst)
    /// From the Mac itself: in an app on macOS 26 UIKit says 0.01 for a full battery.
    private static func level() -> Double? {
        guard let info = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
              let sources = IOPSCopyPowerSourcesList(info)?.takeRetainedValue() as? [CFTypeRef] else { return nil }
        for source in sources {
            let battery = IOPSGetPowerSourceDescription(info, source)?.takeUnretainedValue() as? [String: Any]
            if let now = battery?[kIOPSCurrentCapacityKey] as? Double, let full = battery?[kIOPSMaxCapacityKey] as? Double, full > 0 {
                return now / full
            }
        }
        return nil
    }
    #else
    private static func level() -> Double? {
        let level = UIDevice.current.batteryLevel
        return level < 0 ? nil : Double(level)
    }
    #endif

    private static func thermal() -> String {
        switch ProcessInfo.processInfo.thermalState {
        case .nominal: return "nominal"
        case .fair: return "fair"
        case .serious: return "serious"
        case .critical: return "critical"
        @unknown default: return "unknown"
        }
    }
}
