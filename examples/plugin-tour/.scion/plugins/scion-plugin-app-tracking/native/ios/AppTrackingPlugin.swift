// iOS half of the `app-tracking` plugin. `scion plugin add app-tracking` writes it, and every Scion build of the app compiles it.
//
// `request_tracking` shows the system's question once. After an answer it only says what the answer was.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import AdSupport
import AppTrackingTransparency
import Foundation

@objc(ScionPluginAppTracking)
public final class ScionPluginAppTracking: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        // Without the permission the system hands out zeros, which are nobody's identifier.
        "advertising_id call -> id:text?": .does { call in
            let allowed = ATTrackingManager.trackingAuthorizationStatus == .authorized
            call.pass(["id": orNull(allowed ? ASIdentifierManager.shared().advertisingIdentifier.uuidString : nil)])
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [
        "tracking": (
            status: .does { call in call.pass(["status": status()]) },
            request: .does { call in
                // The system asks only while the app is in front, and answers "not asked" otherwise.
                ATTrackingManager.requestTrackingAuthorization { _ in call.pass(["status": status()]) }
            }
        ),
    ]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static func status() -> String {
        switch ATTrackingManager.trackingAuthorizationStatus {
        case .authorized: return "granted"
        case .denied: return "denied"
        case .restricted: return "restricted"
        case .notDetermined: return "not_asked"
        @unknown default: return "denied"
        }
    }
}
