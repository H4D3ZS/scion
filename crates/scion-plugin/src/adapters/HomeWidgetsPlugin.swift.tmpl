// iOS half of the `home-widgets` plugin. `scion plugin add home-widgets` writes it, and every Scion build of the app
// compiles it. The widget itself is an extension: `scion open ios --new-extension glance --kind widget`, in a build
// with Xcode. The app writes what it shows with `app_group::show`, and then asks here for it to be drawn.
//
// iOS draws a widget that people look at some 40 to 70 times a day and counts what the app asks for while it is closed.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
import WidgetKit

@objc(ScionPluginHomeWidgets)
public final class ScionPluginHomeWidgets: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "reload call name:text? -> nothing": .does { call in
            if let name = call.text("name") {
                WidgetCenter.shared.reloadTimelines(ofKind: name)
            } else {
                WidgetCenter.shared.reloadAllTimelines()
            }
            call.pass()
        },
        "installed call -> names:text[]": .does { call in
            WidgetCenter.shared.getCurrentConfigurations { found in
                switch found {
                case let .success(widgets): call.pass(["names": widgets.map(\.kind)])
                case let .failure(error): call.fail("widgets", error.localizedDescription)
                }
            }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]
}
