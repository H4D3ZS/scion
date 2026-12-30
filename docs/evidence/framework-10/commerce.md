# Purchases, subscriptions and what they open

30 December 2026, workstream commerce. The guide is [COMMERCE.md](../../COMMERCE.md); the contracts are in
[framework-09/commerce](../framework-09/commerce/). No account, no upload and no money: every purchase below was in the fake
store or in Apple's own test world on this Mac.

## What there is

| Crate | What |
|---|---|
| `plugins/store-contract` | Products, prices, purchases, the rule for access, the tally, the claim. Shared by the phone and the server |
| `plugins/store` | The engine, the ledger, the fake store, the paywall, and the two stores behind one `Shop` |
| `plugins/storekit2`, `plugins/play-billing` | Typed clients with their Swift (348 lines, 236 of them the adapter) and Java |
| `plugins/store-server` | Apple's signatures, requests to both stores, the book, three routes, Stripe's webhook |
| `plugins/revenuecat`, `plugins/stripe` | RevenueCat's SDKs behind the same `Shop`; Stripe's hosted page |
| `examples/store-paywall` | The demo, with a route for each of 14 states |

`scion verify --dir examples/store-paywall --all-screens`: 15 of 15 routes verified, each in 24 layouts up to a text size of 3.1.

## What ran

| Tier | What | State |
|---|---|---|
| headless | The sixteen scenarios of the testing document and what the contracts add, over a fake App Store and a fake Play; the engine over scripted adapters | passed |
| headless | The demo through its own buttons: buys, renews, restores on a new phone, loses access, refund, grace, offline | passed |
| headless | The server: signatures with a chain the test makes, three routes, both stores | passed |
| macOS, Apple's StoreKit | The Swift adapter with `StoreKitTest`: 18 scenarios, 75 checks (macOS 26.2, Xcode 26.3) | passed |
| catalyst | The demo app itself: UIKit, bridge, Swift, Apple's StoreKit. Buys, renews, a purchase from elsewhere, grace, refund, restart, Ask to Buy, expiry | passed |
| compiled | The Swift for a phone, the Simulator, Mac Catalyst and macOS, warnings as errors | passed |
| JVM | The Java adapter over the real classes of Play Billing 9.2.1: 15 scenarios, 88 checks | passed |
| compiled | RevenueCat's Java half against 11.12.0, and its Swift half against the module of 5.116.0, which was built once by hand | passed |
| emulator | Anything of Play on Android, and a package with the Maven library | not executed |
| simulator, phone | Anything | not executed |

**Planted faults.** Each was put into the source, and at least one test failed: a double grant; a finish before the grant was
written; a second sheet after a lost answer; a lost answer called failed; a bad signature given; the server not waited for; an
upgrade into a bundle taken for a loss; a refund taken twice; Play told once and never again; another root believed; the purpose of
a certificate not looked at; one subscription for two accounts.

## What Apple's code said that the contract did not know

Measured with Xcode 26.3 on macOS 26.2, in Xcode's test world. The App Store can differ.

1. **An interrupted purchase ends as `pending`**, and comes as an event once it is resolved.
2. **Offline, `Product.products(for:)` returns an empty list and no error.** So an empty shelf is not the fault of a setup, and the
   paywall says both.
3. **The phone hears nothing of the refund of a finished consumable**: no event, no `latest`. Only a server does.
4. An unfinished transaction of an earlier process is in `unfinished` and did **not** come through `Transaction.updates`, as Apple's text has
   it. The engine reads the list at every start.
5. The status list can be empty for a moment after a purchase, and `Storefront.updates` fires at every start.
6. Xcode counts transactions from 0 again when they are deleted, so there the ledger's key has the time in it.
7. A subscription that is refunded while it is in its grace period goes on being listed, and as in grace. The app follows the store.
8. The system answers questions about a subscription from a copy, and brings it up to date when it likes: a changed renewal took
   from one second to more than ten. `AppStore.sync()` makes it ask, and **waits for a person to sign in**.
9. StoreKitTest needs three things and no Xcode project: the entitlement `get-task-allow`, a bundle that LaunchServices knows, and a running
   application. What it sets up stays with the bundle id, so **an app without any test code finds it**. It exists for macOS only, not for
   Mac Catalyst. `setSimulatedError(nil, forAPI: .purchase)` breaks every later purchase; only a reset clears. What was cleared can come back
   while a failed payment is retried, so each run of the two suites is an app with a bundle id of its own.

Both suites failed once in a full run, on 9 and 8 above, after they had passed. They wait for a state now and not for a time, and passed four
and five times in a row.

## Decisions

| Decision | Why |
|---|---|
| A refund of a part keeps everything, unless `[store] partial_refund` says otherwise | the owner's ruling; the setting is `keep_all`, `take_share`, `end_access` |
| Access from a list that came back empty ends with its date only | the rule of the brief. Without a server a refunded unlock at Play therefore stays open: *unsupported* there |
| A subscription at Play is good for a week after it was last listed | Play tells a phone no date. A whole period would have given a year |
| The engine owns the calls to the store, not the screen | the tree is built again when the appearance changes, and the purchase has to go on |
| Real waits are a sleeping thread and no timer of the runtime | any pending timer keeps the display link running |
| `Order` and `Purchase` are shared, against the advice of the Play contract; what only one store has ends as *unsupported* in the other | one paywall for both, and no difference is hidden |
| `rustls-webpki` and `ring` for the server | both were in the lockfile. `x509-certificate` was too, and brings `chrono` with its accepted advisory |

## Blocked, and the step that opens it

| What | Who does what |
|---|---|
| Real products and prices, a transaction signed by the App Store, server notifications, real offers | an Apple Developer account: sign the Paid Apps agreement, make the App ID and the products, then one sandbox pass on a phone |
| Every screen of Play, a real purchase token, the launch mode question of the Play contract §6 | a Play Console account with a payments profile, one uploaded build, and a license tester |
| The requests to Apple's and Google's servers | the In-App Purchase key; a service account that Play Console invited |
| RevenueCat with real purchases | an account there and both of the above |
