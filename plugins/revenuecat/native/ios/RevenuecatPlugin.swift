// RevenueCat's SDK, 5.116.0, for Scion. It turns their answers into JSON and decides nothing. The Swift package is
// named in `scion-plugin.toml`, and an app without this plugin has none of it.
//
// Do not change a key of the table here alone: `plugins/revenuecat/src/lib.rs` has the same lines.

import Foundation
import RevenueCat
import UIKit

@objc(ScionPluginRevenuecat)
public final class ScionPluginRevenuecat: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "configure call key:text user:text? -> nothing": .does { call in
            configure(call)
            call.pass()
        },
        "products call ids:text[] -> products:json[]": .does { call in
            Task {
                let products = await Purchases.shared.products(call.args["ids"] as? [String] ?? [])
                call.pass(["products": products.map(describe)])
            }
        },
        "purchase call product:text -> info:json": .does { call in
            Task {
                let id = call.args["product"] as? String ?? ""
                guard let product = await Purchases.shared.products([id]).first else {
                    return call.blocked("not_for_sale", "RevenueCat did not bring the product \(id)")
                }
                do {
                    let result = try await Purchases.shared.purchase(product: product)
                    if result.userCancelled { return call.notExecuted("user_cancelled", "the customer closed the sheet") }
                    call.pass(["info": describe(result.customerInfo)])
                } catch { end(call, with: error, wasOpen: true) }
            }
        },
        "restore call -> info:json": .does { call in ask(call) { try await Purchases.shared.restorePurchases() } },
        "customer call -> info:json": .does { call in ask(call) { try await Purchases.shared.customerInfo() } },
        "manage call -> nothing": .does { call in
            Task {
                do {
                    try await Purchases.shared.showManageSubscriptions()
                    call.pass()
                } catch { end(call, with: error, wasOpen: false) }
            }
        },
        "events stream -> info:json": .does { call in
            configure(call)
            let updates = Task {
                for await info in Purchases.shared.customerInfoStream { call.event(["info": describe(info)]) }
            }
            call.onStop { updates.cancel(); call.pass() }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static let once = NSLock()

    /// Their SDK is configured once in a process, whoever asks first.
    private static func configure(_ call: ScionCall) {
        once.lock()
        defer { once.unlock() }
        guard !Purchases.isConfigured, let key = call.args["key"] as? String else { return }
        Purchases.configure(withAPIKey: key, appUserID: call.args["user"] as? String)
    }

    private static func ask(_ call: ScionCall, _ work: @escaping () async throws -> CustomerInfo) {
        Task {
            do { call.pass(["info": describe(try await work())]) } catch { end(call, with: error, wasOpen: false) }
        }
    }

    /// After the sheet was open money may have moved, whatever the code says.
    private static func end(_ call: ScionCall, with error: Error, wasOpen: Bool) {
        let text = error.localizedDescription
        switch error as? RevenueCat.ErrorCode {
        case .purchaseCancelledError: call.notExecuted("user_cancelled", text)
        case .paymentPendingError: call.inconclusive("awaiting_action", text)
        case .purchaseNotAllowedError: call.blocked("payments_restricted", text)
        case .productNotAvailableForPurchaseError: call.blocked("not_for_sale", text)
        case .productAlreadyPurchasedError: call.blocked("already_owned", text)
        case .networkError, .offlineConnectionError:
            wasOpen ? call.inconclusive("no_answer", text) : call.blocked("offline", text)
        case .invalidCredentialsError, .configurationError: call.fail("configuration", text)
        default: wasOpen ? call.inconclusive("no_answer", text) : call.fail("revenuecat", text)
        }
    }

    private static func known(_ value: Any?) -> Any { value ?? NSNull() }

    private static func ms(_ date: Date) -> UInt64 { UInt64(max(0, date.timeIntervalSince1970 * 1000)) }

    private static func describe(_ product: StoreProduct) -> [String: Any] {
        var described: [String: Any] = [
            "id": product.productIdentifier, "name": product.localizedTitle, "description": product.localizedDescription,
            "display": product.localizedPriceString, "currency": product.currencyCode ?? "",
            "micros": NSDecimalNumber(decimal: product.price * 1_000_000).uint64Value,
        ]
        if let period = product.subscriptionPeriod {
            let unit: String
            switch period.unit {
            case .day: unit = "D"
            case .week: unit = "W"
            case .month: unit = "M"
            case .year: unit = "Y"
            @unknown default: unit = ""
            }
            described["period"] = "P\(period.value)\(unit)"
        }
        return described
    }

    private static func describe(_ info: CustomerInfo) -> [String: Any] {
        let held: [[String: Any]] = info.entitlements.all.values.map { entitlement in
            [
                "product": entitlement.productIdentifier, "plan": known(entitlement.productPlanIdentifier), "active": entitlement.isActive,
                "until": known(entitlement.expirationDate.map(ms)), "renews": entitlement.willRenew,
                "unpaid": entitlement.billingIssueDetectedAt != nil, "family": entitlement.ownershipType == .familyShared,
                "bought_at": entitlement.latestPurchaseDate.map(ms) ?? 0, "sandbox": entitlement.isSandbox,
            ]
        }
        let bought: [[String: Any]] = info.nonSubscriptions.map { purchase in
            ["id": purchase.transactionIdentifier, "product": purchase.productIdentifier, "at": ms(purchase.purchaseDate), "sandbox": purchase.isSandbox]
        }
        return ["said_at": ms(info.requestDate), "entitlements": held, "purchases": bought]
    }
}
