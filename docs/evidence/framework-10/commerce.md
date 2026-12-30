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
| headless | **Both halves joined**: the real `Desk` behind the real `Store`, with signed purchases and JSON in between. Lost answers, a server from a backup, an old catalogue, two accounts, three phones, and 60 random lives of 40 steps each in which every coin has to be accounted for | passed |
| macOS, Apple's StoreKit | The Swift adapter with `StoreKitTest`: 18 scenarios, 79 checks (macOS 26.2, Xcode 26.3) | passed |
| catalyst | The demo app itself: UIKit, bridge, Swift, Apple's StoreKit. Buys, renews, a purchase from elsewhere, grace, refund, restart, Ask to Buy, expiry | passed |
| compiled | The Swift for a phone, the Simulator, Mac Catalyst and macOS, warnings as errors | passed |
| JVM | The Java adapter over the real classes of Play Billing 9.2.1: 16 scenarios, 92 checks | passed |
| compiled | RevenueCat's Java half against 11.12.0, and its Swift half against the module of 5.116.0, which was built once by hand | passed |
| emulator | Anything of Play on Android, and a package with the Maven library | not executed |
| simulator, phone | Anything | not executed |

**Planted faults.** 27 were put into the source one at a time, and at least one test failed for each: a double grant; a finish before the grant
was written; a second sheet after a lost answer; a lost answer called failed; a bad signature given; a 200 without the name taken for a yes; the server not
waited for; a refusal that closes nothing; a status that opens what was refused; a server from a backup that is not told again; a spending with a new
name each time, taken each time, or two at once taken for one; an old catalogue that says yes; a phone with nothing that asks nothing; one book for all
accounts; a session of another account served; what waits for one account handed in for the next; a test world taken for the real one; each plan ending
with the last one; an upgrade into a bundle taken for a loss; a refund taken twice; another root believed; the purpose of a certificate not looked at; one
subscription for two accounts; Play told once and never again; every offer of Play taken. Three were missed at first. One of them was a fault: what named nobody and
waited for the server went to whoever signed in next.

## The independent reading

A reviewer read the first version and found 28 faults, six of them critical, most of those where the phone and the server meet:
[the text, and the state of each](commerce-review.md). The joined test was written first and failed for the three it was meant to show: coins
that were spent came back (100 in place of 0), a purchase was finished with nothing given for it, and a new phone had nothing.

Four of the six were one fault. The phone could say one thing to the server, "this was bought", and took any 200 for "I have it". Now there is one question and
one answer, and the answer names what the server has.

## What Apple's code said that the contract did not know

Measured with Xcode 26.3 on macOS 26.2, in Xcode's test world. The App Store can differ.

1. **An interrupted purchase ends as `pending`**, and comes as an event once it is resolved.
2. **Offline, `Product.products(for:)` returns an empty list and no error.** So an empty shelf is not the fault of a setup, and the
   paywall says both.
3. **No event comes of the refund of a finished consumable.** Apple's documentation says that `Transaction.all` has it, and there the app looks
   at every start. **In Xcode's world it was not there**, so only the App Store can show it: *blocked*, and a server hears of it in any case.
4. An unfinished transaction of an earlier process is in `unfinished` and did **not** come through `Transaction.updates`, as Apple's text has
   it. The engine reads the list at every start.
5. The status list can be empty for a moment after a purchase, and `Storefront.updates` fires at every start.
6. Xcode counts transactions from 0 again when they are deleted, so there the ledger's key has the time in it.
7. A subscription that is refunded while it is in its grace period goes on being listed, and as in grace. The app follows the store.
8. The system answers questions about a subscription from a copy, and brings it up to date when it likes: a changed renewal took
   from one second to more than ten. `AppStore.sync()` makes it ask, and **waits for a person to sign in**.
9. Xcode's world has a receipt with the name of the App Store's, `receipt`. Only `sandboxReceipt` says something.
10. StoreKitTest needs three things and no Xcode project: the entitlement `get-task-allow`, a bundle that LaunchServices knows, and a running
   application. What it sets up stays with the bundle id, so **an app without any test code finds it**. It exists for macOS only, not for
   Mac Catalyst. `setSimulatedError(nil, forAPI: .purchase)` breaks every later purchase; only a reset clears. What was cleared can come back
   while a failed payment is retried, so each run of the two suites is an app with a bundle id of its own.

Both suites failed once in a full run, on 10 and 8 above, after they had passed. They wait for a state now and not for a time, and passed four
and five times in a row.

## Decisions

| Decision | Why |
|---|---|
| A refund of a part keeps everything, unless `[store] partial_refund` says otherwise | the owner's ruling; the setting is `keep_all`, `take_share`, `end_access` |
| Access from a list that came back empty ends with its date only | the rule of the brief. Without a server a refunded unlock at Play therefore stays open: *unsupported* there |
| No number of a version between phone and server, and no list of messages that were seen | a number says that something is older and not that it was taken. One question is under way at a time, and everything can be done twice |
| A phone keeps the last 16 consumables and 16 spendings of each account to hand them in again | no store brings a finished consumable again. A transaction of Apple is about 4 KB |
| A spending without an answer is the next one of the same amount | nobody got anything for it. To undo it instead would let a phone take back what it was given something for |
| The first account that signs in gets what was bought before, and a purchase that names somebody else is not given | the same rule as at the server |
| A withdrawn consent closes nothing by itself | the notification names a customer's app and no purchase; what follows is a question of law. It waits in `Book::matters` |
| An offer of Play is used only if `scion.toml` names it | Play lists offers that the app has to decide about to everybody, and does not mark them |
| A receipt's name says whether a copy is for tests, and not `AppTransaction` | that one can ask for a password when the app opens |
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
