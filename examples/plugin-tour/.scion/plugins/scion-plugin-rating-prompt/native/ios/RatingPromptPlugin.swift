// iOS half of the `rating-prompt` plugin. `scion plugin add rating-prompt` writes it, and every Scion build of the app compiles it.
//
// The system decides whether it shows the question, and tells nobody. So `request_review` passes when the system was
// asked, and says nothing of a rating.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
import StoreKit
import UIKit

@objc(ScionPluginRatingPrompt)
public final class ScionPluginRatingPrompt: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "request_review call -> nothing": .does { call in
            guard let scene = ScionCall.topViewController()?.view.window?.windowScene else { return call.blocked("no_window", "there is no window to ask over") }
            SKStoreReviewController.requestReview(in: scene)
            call.pass()
        },
        "open_store_page call app_id:text -> nothing": .does { call in
            let id = call.text("app_id") ?? ""
            guard !id.isEmpty, id.allSatisfy(\.isNumber), let page = URL(string: "https://apps.apple.com/app/id\(id)?action=write-review") else {
                return call.fail("app_id", "the App Store's number of the app is needed, and \(id) is none")
            }
            UIApplication.shared.open(page) { opened in
                if opened { call.pass() } else { call.blocked("no_store", "nothing here opens the App Store") }
            }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]
}
