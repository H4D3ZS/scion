// StoreKit 2 for Scion. It holds no state and takes no decision: it turns Swift's async calls into messages and
// Apple's types into JSON. When to finish, whom to believe and what to give is Rust's (`scion-plugin-store`).
//
// The keys of `methods` are the table of the Rust half (`plugins/storekit2/src/lib.rs`), which is compared with this
// one when the app starts. Do not change a line here alone.
//
// It also compiles for macOS, without UIKit, where `test/run.sh` runs it against Apple's own StoreKit code.

import Foundation
import StoreKit
#if canImport(UIKit)
import UIKit
#endif

@objc(ScionPluginStorekit2)
public final class ScionPluginStorekit2: NSObject {
    private static let methods: [String: (ScionCall) async throws -> Void] = [
        "products call ids:text[] -> products:json[]": { call in
            let ids = call.args["ids"] as? [String] ?? []
            var products: [[String: Any]] = []
            for product in try await Product.products(for: ids) { products.append(await describe(product)) }
            call.pass(["products": products])
        },
        "purchase call product:text quantity:int account:text? offer:json? -> transaction:json": purchase,
        "unfinished call -> transactions:json[]": { call in
            var found: [[String: Any]] = []
            for await result in Transaction.unfinished { found.append(describe(result)) }
            call.pass(["transactions": found])
        },
        "finish call id:text -> nothing": { call in
            // No table of transactions: it is found where StoreKit keeps it.
            for await result in Transaction.unfinished where String(result.unsafePayloadValue.id) == call.text("id") {
                await result.unsafePayloadValue.finish()
                return call.pass()
            }
            call.fail("not_found", "it is not among the unfinished transactions")
        },
        "owned call -> transactions:json[]": { call in call.pass(["transactions": await owned()]) },
        "refunded call -> transactions:json[]": { call in
            // The history has finished consumables only if they were taken back, which is what is asked for here.
            var found: [[String: Any]] = []
            for await result in Transaction.all where result.unsafePayloadValue.revocationDate != nil { found.append(describe(result)) }
            call.pass(["transactions": found])
        },
        "is_test call -> yes:bool?": { call in
            // By the name of the receipt. AppTransaction says it too, and can ask for a password when the app opens.
            // Xcode's own world has a receipt with the name of the App Store's, and without one nothing is said.
            let receipt = Bundle.main.appStoreReceiptURL
            let isTest = receipt?.lastPathComponent == "sandboxReceipt"
            let isThere = receipt.map { FileManager.default.fileExists(atPath: $0.path) } ?? false
            call.pass(["yes": isTest || isThere ? isTest as Any : NSNull()])
        },
        "statuses call groups:text[] -> statuses:json[]": { call in
            var found: [[String: Any]] = []
            for group in call.args["groups"] as? [String] ?? [] {
                found += try await Product.SubscriptionInfo.status(for: group).map(describe)
            }
            call.pass(["statuses": found])
        },
        "restore call -> transactions:json[]": { call in
            try await AppStore.sync()
            call.pass(["transactions": await owned()])
        },
        "refund call id:text -> nothing": { call in
            #if canImport(UIKit)
            guard let id = UInt64(call.text("id")) else { return call.fail("not_found", "that is no id of Apple's") }
            guard let scene = await screen()?.view.window?.windowScene else { return call.noScreen() }
            switch try await Transaction.beginRefundRequest(for: id, in: scene) {
            case .success: call.pass()
            case .userCancelled: call.cancelled()
            @unknown default: call.inconclusive("unknown_case", "a new answer to a refund request")
            }
            #else
            call.unsupported("no_sheet", "a Mac has no sheet for this")
            #endif
        },
        "manage call group:text? -> nothing": { call in
            #if canImport(UIKit)
            guard let scene = await screen()?.view.window?.windowScene else { return call.noScreen() }
            if #available(iOS 17.0, *), let group = call.args["group"] as? String {
                try await AppStore.showManageSubscriptions(in: scene, subscriptionGroupID: group)
            } else {
                try await AppStore.showManageSubscriptions(in: scene)
            }
            call.pass()
            #else
            call.unsupported("no_sheet", "a Mac has no sheet for this")
            #endif
        },
        "redeem call -> nothing": { call in
            #if canImport(UIKit)
            guard #available(iOS 16.0, *) else { return call.unsupported("needs_ios_16", "the sheet for codes needs iOS 16") }
            guard let scene = await screen()?.view.window?.windowScene else { return call.noScreen() }
            try await AppStore.presentOfferCodeRedeemSheet(in: scene)
            call.pass()
            #else
            call.unsupported("no_sheet", "a Mac has no sheet for this")
            #endif
        },
        "events stream -> kind:text value:json": events,
    ]

    // MARK: Buying

    @MainActor private static func purchase(_ call: ScionCall) async throws {
        guard AppStore.canMakePayments else {
            return call.blocked("payments_restricted", "this device may not buy")
        }
        guard let product = try await Product.products(for: [call.text("product")]).first else {
            // Offline, StoreKit brings an empty list too, and no error. Nothing was bought either way.
            return call.blocked("not_for_sale", "the App Store did not bring the product \(call.text("product"))")
        }
        var options: Set<Product.PurchaseOption> = []
        if let quantity = call.args["quantity"] as? Int, quantity > 1 { options.insert(.quantity(quantity)) }
        if let account = (call.args["account"] as? String).flatMap(UUID.init(uuidString:)) { options.insert(.appAccountToken(account)) }
        if let offer = call.args["offer"] as? [String: String] {
            let id = offer["id"] ?? "", jws = offer["jws"] ?? ""
            switch offer["kind"] {
            case "promotional": options.formUnion(Product.PurchaseOption.promotionalOffer(id, compactJWS: jws))
            case "introductory": options.insert(.introductoryOfferEligibility(compactJWS: jws))
            case "win_back":
                guard #available(iOS 18.0, macOS 15.0, *) else { return call.unsupported("needs_ios_18", "win-back offers need iOS 18") }
                guard let found = product.subscription?.winBackOffers.first(where: { $0.id == id }) else {
                    return call.fail("offer", "there is no win-back offer \(id) for this customer")
                }
                options.insert(.winBackOffer(found))
            default: return call.fail("offer", "an offer of a kind that this adapter does not know")
            }
        }
        let result: Product.PurchaseResult
        #if canImport(UIKit)
        guard let screen = screen() else { return call.noScreen() }
        if #available(iOS 18.2, *) {
            result = try await product.purchase(confirmIn: screen, options: options)
        } else if #available(iOS 17.0, *), let scene = screen.view.window?.windowScene {
            result = try await product.purchase(confirmIn: scene, options: options)
        } else {
            result = try await product.purchase(options: options)
        }
        #else
        result = try await product.purchase(options: options)
        #endif
        switch result {
        case .success(let signed): call.pass(["transaction": describe(signed)])  // Also one that is not verified.
        case .pending: call.inconclusive("awaiting_action", "somebody has to approve it")
        case .userCancelled: call.cancelled()
        @unknown default: call.inconclusive("unknown_case", "a new result of a purchase")
        }
    }

    /// The names of the states are in `scion-plugin-store`, which knows no others.
    private static func end(_ call: ScionCall, with error: Error) {
        let text = "\(error)"
        switch error {
        case StoreKitError.userCancelled: call.cancelled()
        case StoreKitError.networkError: call.isPurchase ? call.inconclusive("no_answer", text) : call.blocked("offline", text)
        case StoreKitError.notAvailableInStorefront: call.unsupported("not_in_this_country", text)
        case StoreKitError.notEntitled: call.blocked("not_entitled", text)
        case Product.PurchaseError.purchaseNotAllowed: call.blocked("payments_restricted", text)
        case Product.PurchaseError.productUnavailable: call.blocked("not_for_sale", text)
        case is Product.PurchaseError: call.fail("offer", text)
        case is VerificationResult<Transaction>.VerificationError: call.fail("verification", text)
        case Transaction.RefundRequestError.duplicateRequest: call.fail("duplicate_request", text)
        default:
            if #available(iOS 18.4, macOS 15.4, *), case StoreKitError.unsupported = error { return call.unsupported("unsupported", text) }
            // StoreKit does not say whether the request left, so nobody can say that it failed.
            call.isPurchase ? call.inconclusive("no_answer", text) : call.fail("storekit", text)
        }
    }

    // MARK: What comes by itself

    private static func events(_ call: ScionCall) async throws {
        func send(_ kind: String, _ value: Any = NSNull()) { call.event(["kind": kind, "value": value]) }
        var tasks = [
            Task { for await result in Transaction.updates { send("transaction", describe(result)) } },
            Task { for await status in Product.SubscriptionInfo.Status.updates { send("status", describe(status)) } },
            Task { for await _ in Storefront.updates { send("storefront") } },
        ]
        if #available(iOS 16.4, macOS 14.4, *) {
            tasks.append(Task { for await intent in PurchaseIntent.intents { send("intent", intent.product.id) } })
        }
        call.onStop { [tasks] in tasks.forEach { $0.cancel() }; call.pass() }
    }

    private static func owned() async -> [[String: Any]] {
        var found: [[String: Any]] = []
        for await result in Transaction.currentEntitlements { found.append(describe(result)) }
        return found
    }

    // MARK: Apple's types as JSON

    /// Apple's own JSON of the transaction, its signed text, and why StoreKit does not believe it, if so.
    private static func describe(_ result: VerificationResult<Transaction>) -> [String: Any] {
        var described: [String: Any] = ["json": object(result.unsafePayloadValue.jsonRepresentation), "jws": result.jwsRepresentation]
        if case .unverified(_, let why) = result { described["refused"] = "\(why)" }
        return described
    }

    private static func describe(_ status: Product.SubscriptionInfo.Status) -> [String: Any] {
        var described: [String: Any] = ["state": status.state.rawValue, "transaction": object(status.transaction.unsafePayloadValue.jsonRepresentation),
                                        "renewal": object(status.renewalInfo.unsafePayloadValue.jsonRepresentation)]
        // Two proofs, and a status is worth no more than the weaker one.
        if case .unverified(_, let why) = status.transaction { described["refused"] = "\(why)" }
        if case .unverified(_, let why) = status.renewalInfo { described["refused"] = "\(why)" }
        return described
    }

    private static func describe(_ product: Product) async -> [String: Any] {
        let currency = product.priceFormatStyle.currencyCode
        var described: [String: Any] = [
            "id": product.id, "type": product.type.rawValue, "name": product.displayName, "description": product.description,
            "price": ["display": product.displayPrice, "amount": "\(product.price)", "currency": currency],
            "family": product.isFamilyShareable,
        ]
        if let terms = product.subscription {
            func offer(_ offer: Product.SubscriptionOffer) -> [String: Any] {
                ["id": offer.id as Any? ?? NSNull(), "type": offer.type.rawValue, "payment": offer.paymentMode.rawValue, "times": offer.periodCount,
                 "period": iso(offer.period), "price": ["display": offer.displayPrice, "amount": "\(offer.price)", "currency": currency]]
            }
            var offers = terms.promotionalOffers.map(offer)
            if let introductory = terms.introductoryOffer { offers.insert(offer(introductory), at: 0) }
            if #available(iOS 18.0, macOS 15.0, *) { offers += terms.winBackOffers.map(offer) }
            described["subscription"] = ["group": terms.subscriptionGroupID, "period": iso(terms.subscriptionPeriod), "offers": offers,
                                         "new_customer": await terms.isEligibleForIntroOffer]
        }
        return described
    }

    private static func iso(_ period: Product.SubscriptionPeriod) -> String {
        switch period.unit {
        case .day: return "P\(period.value)D"
        case .week: return "P\(period.value)W"
        case .month: return "P\(period.value)M"
        case .year: return "P\(period.value)Y"
        @unknown default: return ""
        }
    }

    private static func object(_ json: Data) -> Any { (try? JSONSerialization.jsonObject(with: json)) ?? NSNull() }

    #if canImport(UIKit)
    /// The controller on top, which is where the sheet belongs, also while a sheet of the app is open.
    @MainActor private static func screen() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        var top = (scene?.windows.first(where: \.isKeyWindow) ?? scene?.windows.first)?.rootViewController
        while let next = top?.presentedViewController, !next.isBeingDismissed { top = next }
        return top
    }
    #endif
}

// The rest is the bridge, as `scion plugin new` writes it, without permissions, hooks and views.

/// One call from Rust. The first end counts, and later ones are dropped.
private final class ScionCall {
    let args: [String: Any]
    let isPurchase: Bool
    private let id: UInt64
    private let reply: (UInt64, String) -> Void
    private let lock = NSLock()
    private var open = true
    private var stop: (() -> Void)?

    init(_ id: UInt64, _ method: String, _ args: String, _ reply: @escaping (UInt64, String) -> Void) {
        self.id = id
        isPurchase = method == "purchase"
        self.args = (try? JSONSerialization.jsonObject(with: Data(args.utf8))) as? [String: Any] ?? [:]
        self.reply = reply
    }

    func text(_ name: String) -> String { args[name] as? String ?? "" }

    func pass(_ value: Any = NSNull()) { end("passed", value) }
    func fail(_ code: String, _ message: String) { end("failed", ["code": code, "message": message]) }
    func unsupported(_ code: String, _ message: String) { end("unsupported", ["code": code, "message": message]) }
    func blocked(_ code: String, _ message: String) { end("blocked", ["code": code, "message": message]) }
    func inconclusive(_ code: String, _ message: String) { end("inconclusive", ["code": code, "message": message]) }
    func cancelled() { end("not_executed", ["code": "user_cancelled", "message": "the customer closed the sheet"]) }
    func noScreen() { blocked("no_screen", "there is no screen to show the sheet on") }

    func event(_ value: Any) {
        lock.lock()
        let isOpen = open
        lock.unlock()
        if isOpen { send("event", value) }
    }

    /// Runs when the app no longer waits, or at once if it has stopped already.
    func onStop(_ stop: @escaping () -> Void) {
        lock.lock()
        let isOpen = open
        if isOpen { self.stop = stop }
        lock.unlock()
        if !isOpen { stop() }
    }

    func cancel() {
        lock.lock()
        let stop = self.stop
        self.stop = nil
        lock.unlock()
        stop?()
        inconclusive("stopped", "stopped while it ran")
    }

    private func end(_ key: String, _ value: Any) {
        lock.lock()
        let isFirst = open
        open = false
        stop = nil
        lock.unlock()
        guard isFirst else { return }
        ScionCall.running.remove(id)
        send(key, value)
    }

    private func send(_ key: String, _ value: Any) {
        let message = [key: value]
        guard JSONSerialization.isValidJSONObject(message), let data = try? JSONSerialization.data(withJSONObject: message) else {
            // The work was done, and what it returned cannot be told.
            return reply(id, "{\"inconclusive\":{\"code\":\"unreadable_reply\",\"message\":\"the answer is no JSON\"}}")
        }
        reply(id, String(decoding: data, as: UTF8.self))
    }

    final class Running {
        private let lock = NSLock()
        private var calls: [UInt64: ScionCall] = [:]
        func add(_ id: UInt64, _ call: ScionCall) { lock.lock(); calls[id] = call; lock.unlock() }
        func remove(_ id: UInt64) { lock.lock(); calls[id] = nil; lock.unlock() }
        func find(_ id: UInt64) -> ScionCall? { lock.lock(); defer { lock.unlock() }; return calls[id] }
    }

    static let running = Running()
}

extension ScionPluginStorekit2 {
    @objc(scionDescribe)
    public static func scionDescribe() -> String {
        let description: [String: Any] = ["contract": 1, "plugin": "storekit2", "methods": Array(methods.keys), "permissions": [], "hooks": [], "views": [],
                                          "missing": [:]]
        guard let data = try? JSONSerialization.data(withJSONObject: description) else { return "" }
        return String(decoding: data, as: UTF8.self)
    }

    @objc(scionInvoke:method:args:reply:)
    public static func scionInvoke(_ id: UInt64, method: String, args: String, reply: @escaping (UInt64, String) -> Void) {
        let call = ScionCall(id, method, args, reply)
        ScionCall.running.add(id, call)
        guard let work = methods.first(where: { $0.key.prefix { $0 != " " } == method })?.value else {
            return call.unsupported("method_missing", "the adapter has no \(method)")
        }
        Task {
            do { try await work(call) } catch { end(call, with: error) }
        }
    }

    @objc(scionCancel:)
    public static func scionCancel(_ id: UInt64) { ScionCall.running.find(id)?.cancel() }

    @objc(scionNotify:payload:)
    public static func scionNotify(_ hook: String, payload: String) {}
}
