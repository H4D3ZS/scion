# StoreKit 2: the contract Scion should offer

A10, 2026-12-29. Code read at `32ec6c7`; `a268201` changed documents only. Nothing was built, run or bought, and no
account was touched. Companion documents: [server-contract.md](server-contract.md),
[testing-and-sandbox.md](testing-and-sandbox.md), [third-party.md](third-party.md), [gap-matrix.md](gap-matrix.md).

**Sources.** `file:line` is Scion at HEAD. **[SDK n]** is line *n* of `StoreKit.swiftinterface` in the iOS 26.2 SDK on this
Mac (Xcode 26.3). **[Apple]** is Apple's documentation, listed at the end. **[inferred]** is reasoning nothing here
confirmed. Rust and Swift below are sketches; none of it has been compiled.

## Summary

- **Nothing works today.** The catalogue has a `storekit2` entry with five JSON operations and no code behind them.
  One is missing that matters: **there is no way to finish a transaction** (`catalog.toml:88`).
- **StoreKit does not depend on the pending Swift ruling as it is worded.** That question is about Swift *in an app*
  (`SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md:328`). StoreKit needs Swift *in a Scion crate*, and the app stays Rust. The owner has not
  been asked that question. It is one line: may a framework crate carry Swift?
- **The purchase result is not the entitlement.** Access comes from verified transactions, which can arrive from
  a purchase, at launch, from another device, or days later. The contract keeps the two apart.
- **Pending can last for ever.** If a parent declines, Apple sends nothing. `Inconclusive` must never time out into `Failed`, and
  must never lock the buy button.
- **An empty entitlement list proves nothing.** Apple's sequence cannot report an error **[SDK 1410, 1424]**. The contract
  marks it as *unknown freshness*, and it may never remove access that a server confirmed.

## 1. What the Swift ruling changes

| Ruling | What can be built |
|---|---|
| **R0.** No Swift anywhere in Scion | The old Objective-C API only, through `objc2-store-kit`. Apple marks it "No longer supported" since iOS 18. See §9 |
| **R1.** Swift allowed in named framework crates | **Everything in this document.** Apps contain no Swift, no `unsafe`, no Xcode project |
| **R2.** Swift also allowed in one app directory | R1, plus apps may write their own adapters. StoreKit gains nothing from it |

I recommend **R1**, limited to one directory per crate, with the reason recorded as for `unsafe`. Two texts have to change with it:

- `SCION005` refuses `.swift` everywhere in the tree it scans, with an exception for each benchmark directory
  (`check.rs:313`, `:768`, and the list from `:728`). The adapter's directory needs one too.
- `AGENTS.md:192` says "Zero Swift/Objective-C Files". It describes `scion-ios`, and stays true of it.

Everything marked **†** below needs R1. The Rust types, the fake store, the server contract and all rules in §5 do not.

**A related defect.** `scion plugin new` writes `plugins/<crate>/ios/<Name>Plugin.swift` and a `.kt` file into the app
(`plugin.rs:1461-1462`). `scion check` refuses both extensions and does not skip `plugins/` (`check.rs:702-768`). So the scaffold
appears to fail the project's own check, and with it the `scion ship` gate (`ship.rs:1106`, `:1128`). Read, not run. No test covers it:
`plugin_tests.rs:525` checks the files' text and never runs `check`.

## 2. Shape

This extends `scion-plugin` as A14 proposes ([interop.md](../../native-libraries/interop.md) §2). There is no second plugin system.

```
app ─► scion-plugin-storekit2 (typed Rust, hand-written)
         ├─ PluginClient, asynchronous form  ─► host bridge in scion-ios ─► ScionPluginStorekit2 (Swift) †
         └─ FakeStore, for tests and scion verify
```

- The slug, the catalogue entry and `scion plugin add storekit2` stay. The generated `Value`-in, `Value`-out crate is
  replaced by a hand-written one. The generator already prefers a hand-written crate when it finds one (`plugin.rs:1569`),
  but it looks only in the app's own `plugins/` (`plugin.rs:1637`). The catalogue needs a field that names a first-party crate.
- **It depends on three parts of A14's contract:** calls that do not block, exactly one terminal message, and the host bridge.
  The present `PluginClient::call` blocks (`client.rs:22-26`), and a purchase can wait minutes for a person.

## 3. Types

```rust
/// Six outcomes. A14's type, with one change: `Inconclusive` says why.
pub enum Outcome<T> {
    Passed(T),
    Failed(StoreFailure),
    Unsupported(Unsupported),
    NotExecuted(NotExecuted),
    Blocked(Blocked),
    Inconclusive(Uncertain),
}

pub enum Uncertain {
    /// StoreKit said `pending`: the customer or a parent has to act. May never resolve.
    AwaitingAction,
    /// The request may have reached the App Store, and no answer came.
    NoAnswer(NativeError),
    /// A value this version of Scion does not know.
    UnknownCase(String),
}

pub struct Product {
    pub id: ProductId,
    pub kind: ProductKind,             // Consumable, NonConsumable, AutoRenewable, NonRenewing, Other(String)
    pub display_name: String,
    pub description: String,
    pub price: Price,
    pub family_shareable: bool,
    pub subscription: Option<SubscriptionTerms>, // group, period, intro, promotional, win-back offers
}

/// `display` is the only text to show. `amount` is a decimal string, never a float.
pub struct Price { pub display: String, pub amount: String, pub currency: String }

/// A transaction with the proof that came with it.
pub struct Signed<T> { pub value: T, pub jws: String, pub check: DeviceCheck }

pub enum DeviceCheck { Verified, Unverified(VerificationReason) }

pub struct Order {
    pub product: ProductId,
    pub quantity: u32,
    pub account: Option<AccountToken>, // a UUID; becomes Apple's appAccountToken
    pub offer: Option<OfferChoice>,    // Promotional{id, jws}, WinBack{id}, IntroEligibility{jws}
}
```

```rust
impl Store {
    pub fn linked() -> Outcome<Store>;
    pub async fn products(&self, ids: &[ProductId]) -> Outcome<Catalog>;      // found + missing
    pub async fn purchase(&self, order: Order) -> Outcome<Signed<Transaction>>;
    pub async fn unfinished(&self) -> Outcome<Vec<Signed<Transaction>>>;
    pub async fn finish(&self, id: TransactionId) -> Outcome<()>;
    pub async fn entitlements(&self) -> Outcome<DeviceSnapshot>;
    pub async fn subscription(&self, group: &GroupId) -> Outcome<Vec<SubscriptionStatus>>;
    pub async fn restore(&self) -> Outcome<DeviceSnapshot>;                   // only from a tap
    pub async fn request_refund(&self, id: TransactionId) -> Outcome<RefundRequested>;
    pub async fn manage_subscriptions(&self, group: Option<GroupId>) -> Outcome<()>;
    pub async fn redeem_code(&self) -> Outcome<()>;
    pub fn events(&self) -> StoreEvents;
}
```

Every call is awaited in `cx.spawn` (`runtime.rs:2666`), as `scion::net` is.

**One transaction type for device and server.** `Transaction.jsonRepresentation` has "the same JSON schema as the
`JWSTransactionDecodedPayload` object" **[Apple]**. So the adapter passes Apple's JSON through and one Rust decoder reads it. New
fields appear without changing the Swift. The decoder must ignore unknown fields, as Apple asks.

**A unit trap.** In that JSON, `price` is in thousandths of the currency. On the Swift `Transaction` it is in whole units **[Apple]**. The Rust type
must decode one source only, and name the field `price_milliunits`.

## 4. How each outcome arises

### Purchase

| StoreKit says | Outcome | Note |
|---|---|---|
| `success(.verified)` | `Passed` | The store took the purchase. Access still follows §5 |
| `success(.unverified(_, reason))` | `Failed(Verification(reason))` | Do not grant. **Do not finish.** Send the JWS to the server, which decides |
| `userCancelled`, or `StoreKitError.userCancelled` | `NotExecuted(UserCancelled)` | An answer, not an error. Show nothing |
| `pending` | `Inconclusive(AwaitingAction)` | Ask to Buy, or a bank check. The result comes as an event, or never |
| throws `networkError`, `systemError` or `unknown` | `Inconclusive(NoAnswer)` | StoreKit does not say whether the request left. Never retry by itself |
| a case the adapter does not know | `Inconclusive(UnknownCase)` | |
| throws `purchaseNotAllowed`; or `canMakePayments` is false before the sheet | `Blocked(PaymentsRestricted)` | Screen Time or a managed device. Hide the store |
| throws `productUnavailable` | `Blocked(ProductNotForSale)` | Not cleared for sale, or not in this storefront |
| throws `notEntitled` | `Blocked(Entitlement)` | |
| throws `notAvailableInStorefront`, or `unsupported` | `Unsupported` | |
| throws an offer or quantity error | `Failed(Rejected(code))` | A bug, or an expired signature. A signed offer needs a new signature |
| adapter not in the build | `Blocked(AdapterMissing)` | A store build should refuse before a user sees it |
| no screen to show the sheet on | `Blocked(NoHost)` | |

The errors are **[SDK 2380-2387]** and **[SDK 1632-1640]**. The mapping is mine.

**`PluginError::is_transient` must not be used here.** It calls any unavailable or system error worth retrying (`error.rs:40-46`). For
a purchase that is a second charge.

### Everything else

| Operation | `Passed` | Not passed |
|---|---|---|
| `products` | List of found **and missing** ids. Apple omits unknown ids without an error | `Blocked(Offline)` on a network error. Zero found of several asked is `Passed` with all missing, and a diagnostic: usually a setup fault |
| `finish` | Always, once called. Apple's `finish()` returns nothing | `Failed(NotFound)` if the id is not among the unfinished |
| `entitlements` | The list, with `freshness: Unknown` | It cannot fail. See the summary |
| `subscription` | One status per member of the group, including family | It throws, so an error is visible: `Blocked(Offline)` or `Failed` |
| `restore` | `AppStore.sync()` finished, then a new snapshot | Cancelled sign-in is `NotExecuted`. Offline is `Blocked` |
| `request_refund` | Apple **received the request**. It is not a refund. That comes later as a revocation | `NotExecuted`; `Failed(DuplicateRequest)` |
| server confirmation | The server checked the signature and stored it | Offline before sending: `Blocked`. Sent, no answer: `Inconclusive`, and safe to repeat |

### Verification, precisely

The brief says a verification that cannot run offline is `blocked`. True, but that is not StoreKit's own check. There are two:

| Check | Where | When it cannot run |
|---|---|---|
| **Device.** StoreKit checks the signature and that it belongs to this device | In the system. It always returns `verified` or `unverified` **[Apple]** | There is no such answer. `unverified` is `Failed`, with one of six reasons **[SDK 1037-1043]** |
| **Server.** Your backend checks the same JWS | Your backend | `Blocked(Offline)`. Keep the last known access and say it is old |

So: `Verified` on the device and `Blocked` on the server is an ordinary state on a train. The app may grant access from the first and must not
claim the second. A JWS signed by Xcode's test certificate is `Failed(WrongEnvironment)` on a production server, never passed.

I found no Apple statement on whether the device check ever needs the network. **Inconclusive.**

## 5. Rules that keep money safe

1. **Listen from launch.** Start `Transaction.updates` when the host starts, not when a paywall opens. Unfinished transactions come through it "once, immediately
   after the app launches" **[Apple]**.
2. **Then read `unfinished`.** This makes a late start safe for transactions. A14 is right that no launch hook exists (`hook_bus.rs:15-23`). It is needed for
   purchase intents, for which I found no replay. It does not block the first version.
3. **Deliver, record, then finish.** Finish only after the server has stored it, or the app has saved it. A crash in between brings the transaction
   back at the next launch. That is Apple's own durable queue, so **do not add `OfflineQueue`**: it drops the oldest entries when full (`queue.rs:19`) and refused ones after
   20 tries (`queue.rs:23`).
4. **Deliver once.** Key by `transactionId`. The same transaction can arrive from the purchase, the listener, `unfinished` and the server.
5. **Never infer "not bought".** A failed or interrupted purchase can be followed by a success. Apple documents that sequence for the old API; how
   `Product.purchase` reports it is not stated.
6. **Do not retry a purchase in code.** Only a person may tap again.
7. **Pending is a message, not a lock.** Show "waiting for approval" and leave the button usable. Apple: "Your app doesn't receive a transaction because you
   declined Ask to Buy."
8. **Purchase events are ordered and never dropped.** Only status and storefront changes may keep the latest value.
9. **Tests must script every answer.** `MockPluginClient` returns `{"ok": true}` for a call nobody scripted (`client.rs:120`). For commerce that is a
   purchase that passes because nobody thought about it. The fake store returns `NotExecuted(Unscripted)`.

## 6. Capabilities

"Min" is iOS. Scion's floor is 15.0 (`store_audit.rs:23`), which is also StoreKit 2's. All rows are **†**.

| Capability | Swift API | Min | Event to surface | Notes |
|---|---|---|---|---|
| Products, localized price | `Product.products(for:)`, `displayPrice`, `displayName` | 15.0 | `StorefrontChanged` | Reload prices on a storefront change. Never build a price string |
| Consumable | `Product.purchase` | 15.0 | `Transaction` | **Not in `currentEntitlements`.** The balance is yours to keep. Refunds arrive on the original transaction |
| Finished consumables in history | plist `SKIncludeConsumableInAppPurchaseHistory` | 18.0 | | Leave off unless the server deduplicates. Apple warns of double delivery after a reinstall |
| Non-consumable | same | 15.0 | `Transaction`, `Revoked` | May be shared with a family: read `ownershipType` |
| Auto-renewable | same, with `SubscriptionInfo` | 15.0 | `Transaction`, `StatusChanged` | |
| Non-renewing | same | 15.0 | `Transaction` | **Trap:** `currentEntitlements` returns these even when long over. The app or server computes the end |
| Purchase sheet | `purchase(options:)` | 15.0 | | |
| | `purchase(confirmIn: scene)` | 17.0 | | |
| | `purchase(confirmIn: viewController)` | 18.2 | | Apple's choice for UIKit. The host already finds the top controller (`mounter/native.rs:483`) |
| Introductory offer | `introductoryOffer`, `isEligibleForIntroOffer` | 15.0 | | Eligibility cannot report an error **[SDK 802]**. Show the normal price beside it |
| Eligibility set by the server | `introductoryOfferEligibility(compactJWS:)` | 15.0 | | The server signs |
| Promotional offer | `promotionalOffer(_:compactJWS:)` | 15.0 | | The older signature form is deprecated since iOS 26 **[SDK 1583-1597]** |
| Win-back offer | `winBackOffers`, `winBackOffer(_:)` | 18.0 | `StoreMessage` | Below 18, `Unsupported`. Apple shows its own sheet by default |
| Offer code | `presentOfferCodeRedeemSheet(in:)` | 16.0, deprecated 27.0 | `Transaction` | The replacement returns the transaction and needs iOS 27 and its SDK |
| Started in the App Store | `PurchaseIntent.intents` | 16.4 | `PurchaseIntent` | Required if products are promoted |
| Pending | `PurchaseResult.pending` | 15.0 | `Transaction`, or nothing | |
| Restore | `currentEntitlements` on launch; `AppStore.sync()` on a tap | 15.0 | | `sync()` asks for a password. Guideline 3.1.1 requires a restore mechanism |
| Renewal state | `SubscriptionInfo.Status`, `Status.updates` | 15.0 | `StatusChanged` | Five states. An unknown one is `Inconclusive` |
| Billing grace | `inGracePeriod`, `gracePeriodExpirationDate` | 15.0 | `StatusChanged` | Give service. Switched on in App Store Connect |
| Billing retry | `inBillingRetryPeriod` | 15.0 | `StatusChanged`, `StoreMessage` | No service. Apple's billing message is 16.4 |
| Refund, revocation | `revocationDate`, `revocationReason` | 15.0 | `Revoked` | **Reason 2 is an upgrade into a bundle, not a loss.** See the server document |
| Partial refund | `revocationPercentage` | 15.0, newer SDK | `Revoked` | Read it from the JSON; the 26.2 SDK has no symbol |
| Ask for a refund | `beginRefundRequest(for:in:)` | 15.0 | | |
| Manage subscription | `showManageSubscriptions(in:)` | 15.0; by group 17.0 | `StatusChanged` | |
| Apple's messages | `Message.messages` | 16.0 | `StoreMessage` | Listening **suppresses** them until the app shows them. Do not listen by default |
| Bought before the app became free | `AppTransaction.shared` | 16.0 | | On iOS compare `CFBundleVersion`, not the marketing version |

**Left out of the first version,** each `Unsupported` until an app asks: subscription bundles and suites (the entitlement
logic works unchanged, by Apple's account), multi-seat purchases (iOS 27.3), 12-month commitments (26.4), Advanced Commerce (18.4), payment method binding, and
external purchase links. The last needs an entitlement from Apple except on the United States storefront.

**The installed SDK is a limit.** Xcode 26.3 has the iOS 26.2 SDK. Anything from 26.4 or later cannot compile here. Data fields still arrive through the JSON.

## 7. Entitlements

```rust
pub struct Entitlement {
    pub product: ProductId,
    pub access: Access,            // Active{until}, Grace{until}, None{why}, Unknown
    pub basis: Basis,              // Server{as_of}, DeviceVerified, Cached{as_of}
    pub ownership: Ownership,      // Purchased, FamilyShared, Assigned
}
```

| Situation | Access | Basis |
|---|---|---|
| Server says active | Active | Server |
| Server unreachable, device verified | Active | DeviceVerified |
| Server unreachable, device list empty, server said active before | Active until its date | Cached |
| No server in this app, device list empty | None, and offer Restore | DeviceVerified |
| Server says revoked, device still lists it | None | Server |
| Unknown renewal state | Unknown: keep the last access and ask the server | Cached |

- **Any grant wins.** One person can have an expired purchase and an active family share of the same product **[Apple]**. Never take the first status.
- Keep the cached copy in `SecureStorage` with its date. It is a convenience, not protection: someone who controls the phone controls the app.
- An app without a server is legitimate. It then knows only what this Apple Account has, on Apple devices, and it learns of refunds when the app runs.

## 8. The thinnest adapter †

It holds no state and takes no decisions. It turns Swift's async calls into messages, and Apple's types into Apple's JSON.

```swift
@objc(ScionPluginStorekit2)
public final class ScionPluginStorekit2: NSObject {
    // Host contract (A14): exactly one terminal reply per id; events carry the id of their stream.
    @objc public static func invoke(_ id: UInt64, method: String, args: Data,
                                    host: UIViewController?, reply: @escaping (UInt64, Data) -> Void) {
        Task { @MainActor in reply(id, await run(method, args, host)) }
    }

    @MainActor private static func buy(_ p: Product, _ o: Set<Product.PurchaseOption>,
                                       _ host: UIViewController) async -> Data {
        do {
            let result: Product.PurchaseResult
            if #available(iOS 18.2, *) { result = try await p.purchase(confirmIn: host, options: o) }
            else if #available(iOS 17.0, *), let scene = host.view.window?.windowScene {
                result = try await p.purchase(confirmIn: scene, options: o)
            } else { result = try await p.purchase(options: o) }
            switch result {
            case .success(let signed): return transaction(signed)   // both verified and unverified
            case .pending:             return outcome("inconclusive", "awaiting_action")
            case .userCancelled:       return outcome("not_executed", "user_cancelled")
            @unknown default:          return outcome("inconclusive", "unknown_case")
            }
        } catch { return failure(error) }
    }

    // `unverified` keeps its reason and its JWS. It is never dropped and never finished here.
    private static func transaction(_ r: VerificationResult<Transaction>) -> Data { … }

    // No table of transactions: find it where StoreKit keeps it.
    private static func finish(_ id: UInt64) async -> Data {
        for await r in Transaction.unfinished where r.unsafePayloadValue.id == id {
            await r.unsafePayloadValue.finish(); return outcome("passed", nil)
        }
        return outcome("failed", "not_found")
    }
}
```

Methods: `describe`, `products`, `purchase`, `unfinished`, `finish`, `entitlements`, `subscription`, `sync`, `refund`, `manage`, `redeem`, and one `events` stream that merges
up to five sequences. My estimate is 250 to 350 lines of Swift. Binary size: not measured. Swift's runtime is part of iOS, and its concurrency library since 15.0
**[general knowledge]**, so a matching deployment target should need nothing extra.

### Getting it into the app

| Route | Direct build | Xcode build | Needs |
|---|---|---|---|
| **A.** The crate's build script runs `swiftc` into a static archive | should work: `rustc` does the final link **[inferred]** | needs the Swift library directory added; the generated project has only `$(SRCROOT)/build` (`xcode.rs:465`) **[inferred]** | Xcode on a Mac |
| **B.** A pinned `.xcframework`, the present mechanism | **no**: dropped silently (A12, S2) | yes | someone to host and sign it |
| **C.** A prebuilt static archive in the Scion release, pinned by SHA-256 | as A | as A | a release job; serves hosts without Xcode |

**Use A, and add C for Windows and Linux.** Route A is not new: `cranpose-storekit`, `nsh-storekit` and `storekit-rs` each do it (read in their published source).
`cranpose-storekit` records one failure to copy: build Swift and Rust with the same `IPHONEOS_DEPLOYMENT_TARGET`, or the app looks for the concurrency library in the wrong place and
crashes at launch.

**Do not depend on those crates.** `storekit-rs` builds for macOS only. `nsh-storekit` is six days old. `cranpose-storekit` finishes transactions inside its listener, before the
app has heard of them, so a crash loses a consumable. That is rule 3, broken.

## 9. Without Swift (R0)

**Impossible:** `Transaction` and its sequences, `VerificationResult`, renewal status, the refund and manage sheets, win-back offers, messages and
`AppTransaction`. The SDK's Objective-C headers have nothing for them.

**Possible** with `objc2-store-kit` 0.3.2, which binds `SKPaymentQueue`, `SKProduct` and their observers, all deprecated in iOS 18:

- show products, buy, see `deferred` (Ask to Buy), restore, finish, redeem a subscription offer code, and take a promoted purchase;
- take the transaction identifier to a backend and let the App Store Server API answer every question about access.

That is a real product with a server, and a poor one without. Its price: an API Apple calls "No longer supported", no device-side verification worth the name, and no
way to test that it keeps working on the next iOS from here. Choose it only if R1 is refused.

## 10. Not assessed

- Whether any of this compiles or links, and what it adds to the app. No builds in this pass.
- How `Product.purchase` reports an interrupted purchase, and whether purchase intents survive a late listener. Needs a device.
- Whether `scion ship` signs an app whose App ID lacks In-App Purchase. Needs an account.
- The Android side. A13 owns it. The six outcomes are shared; the product model should not be.

## Sources

**SDK:** `StoreKit.swiftinterface` and `SKPaymentQueue.h`, iOS 26.2, Xcode 26.3. **Crates:** source of the named versions from crates.io, read and not built.

**[Apple], read 29 December 2026:**
[Product](https://developer.apple.com/documentation/storekit/product) ·
[products(for:)](https://developer.apple.com/documentation/storekit/product/products(for:)) ·
[purchase(options:)](https://developer.apple.com/documentation/storekit/product/purchase(options:)) ·
[pending](https://developer.apple.com/documentation/storekit/product/purchaseresult/pending) ·
[Transaction](https://developer.apple.com/documentation/storekit/transaction) ·
[updates](https://developer.apple.com/documentation/storekit/transaction/updates) ·
[currentEntitlements](https://developer.apple.com/documentation/storekit/transaction/currententitlements) ·
[finish()](https://developer.apple.com/documentation/storekit/transaction/finish()) ·
[jsonRepresentation](https://developer.apple.com/documentation/storekit/transaction/jsonrepresentation) ·
[VerificationResult](https://developer.apple.com/documentation/storekit/verificationresult) ·
[RenewalState](https://developer.apple.com/documentation/storekit/product/subscriptioninfo/renewalstate) ·
[AppStore.sync()](https://developer.apple.com/documentation/storekit/appstore/sync()) ·
[canMakePayments](https://developer.apple.com/documentation/storekit/appstore/canmakepayments) ·
[Message](https://developer.apple.com/documentation/storekit/message) ·
[PurchaseIntent](https://developer.apple.com/documentation/storekit/purchaseintent) ·
[Offer codes](https://developer.apple.com/documentation/storekit/supporting-offer-codes-in-your-app) ·
[Win-back offers](https://developer.apple.com/documentation/storekit/supporting-win-back-offers-in-your-app) ·
[Signing requests](https://developer.apple.com/documentation/storekit/generating-jws-to-sign-app-store-requests) ·
[Consumable history key](https://developer.apple.com/documentation/bundleresources/information-property-list/skincludeconsumableinapppurchasehistory) ·
[Ask to Buy in Xcode](https://developer.apple.com/documentation/storekit/testing-ask-to-buy-in-xcode) ·
[Interrupted purchase](https://developer.apple.com/documentation/storekit/testing-an-interrupted-purchase) ·
[SKPaymentQueue](https://developer.apple.com/documentation/storekit/skpaymentqueue)
