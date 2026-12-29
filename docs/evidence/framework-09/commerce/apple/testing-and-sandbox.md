# Testing purchases without spending money

A10, 2026-12-29. No purchase, no sandbox account, no build and no Simulator was used. **[Apple]** is Apple's documentation; **[SDK]** is the
framework in Xcode 26.3 on this Mac; `file:line` is Scion at `32ec6c7`.

## Summary

- **There are four places to test, and only one of them needs an account.** The brief lists three. The fourth is a fake store in Rust, which is what `scion verify` should use.
- **One thing may be possible on this Mac that the brief assumes is not.** `StoreKitTest` also exists for macOS, where no Simulator, phone, account or network is needed. The purchase half of
  the adapter can be tested there. *Not executed*, because this pass allows no builds. It is not *blocked*.
- **Few flows need a phone with a sandbox account.** They are the ones where Apple's real servers answer. §5 lists them. All are **blocked** here.
- **None of the test environments charges anyone** **[Apple]**.

## 1. The environments

| | Fake store (Rust) | StoreKit Testing in Xcode | Sandbox | TestFlight |
|---|---|---|---|---|
| Runs on | any host | Mac, Simulator, phone **[Apple]** | a device; Macs too **[Apple]** | a device |
| Products from | the test | a `.storekit` file | App Store Connect | App Store Connect |
| Signed by | nobody | **Xcode's** certificate | the App Store | the App Store |
| Network, account | no | no | yes, sandbox Apple Account | yes, any Apple Account that is invited |
| Server notifications | feed them yourself | no | yes, tried once | yes, sandbox |
| Forced errors | yes | yes | no **[Apple]** | no |
| Price increase | yes | yes | **no** **[Apple]** | no |
| Time | virtual clock | from one renewal every 2 seconds **[SDK]** | faster, adjustable | one renewal a day, at most 6 in a week **[Apple]** |
| Proves | Scion's and the app's logic | the adapter against real StoreKit code | the whole chain | the build people get |

Whether the sandbox works in the Simulator is **inconclusive**. Apple's page speaks of "devices" and pairs the Simulator with Xcode testing only. Third-party
guides say it does not.

## 2. Fake store, and `scion verify`

`scion verify` builds a small host program around the app's `build_app` and mounts it at every size (`verify.rs:1940-1948`). No native code runs in it, so
today `Storekit2Plugin::linked()` returns `NotLinked` (`client.rs:55-61`), and a paywall can only be checked in its error state.

**Proposal.** `FakeStore` implements the same Rust interface as the adapter and is registered under the same slug.

- It lives in `scion-plugin-storekit2`, behind `any(debug_assertions, feature = "fake-store")`. **A store build must refuse it.** Add that to `scion check`: a fake store in a
  release is free content for everybody.
- It keeps time on `VirtualClock`, so `advance_clock` moves a subscription through a month without waiting.
- Every reply is scripted. A call without a script is `NotExecuted(Unscripted)`, never success. The present mock does the opposite (`client.rs:120`).
- Its transactions carry `environment: "Fake"`. A server must refuse them.

| Scenario | Script | The app must |
|---|---|---|
| Bought | `Passed` | grant once, then finish |
| Cancelled | `NotExecuted` | show nothing |
| Ask to Buy, approved later | `Inconclusive`, then an event | show "waiting", then grant |
| Ask to Buy, declined | `Inconclusive`, then **silence** | stay usable for ever |
| No answer | `Inconclusive(NoAnswer)`, then an event | not buy twice |
| Bad signature | `Failed(Verification)` | not grant, not finish |
| Crash before finish | drop the store, start again | deliver from `unfinished`, once |
| The same transaction from two routes | duplicate events | grant once |
| Payment fails, grace, recovered | states over time | keep access throughout |
| Payment fails, no grace | states over time | end access, ask for a payment |
| Refund | `Revoked` | take back once |
| Upgrade into a bundle | `Revoked` with reason 2, then a new transaction | **keep** access |
| Offline with a cached entitlement | `Blocked(Offline)` | keep access, and say it is old |
| Purchases restricted | `Blocked(PaymentsRestricted)` | hide the store |
| Some products missing | `Passed` with missing ids | show the rest |
| Long prices and names | `"US$ 1,299.99"`, German text | not truncate, at font scale 2.0 |

The last three are layouts, so they belong in the `verify` matrix. The others are ordinary `cargo test`s.

**What this may claim:** *passed*, tier **headless**, for the app's behaviour. For StoreKit itself the result is *not executed*. A report that says "purchases: passed" from a fake store
would be false.

## 3. StoreKit Testing in Xcode

A `.storekit` file is JSON that describes products, groups and offers. It becomes active in one of two ways.

**By hand.** The scheme names the file. Scion writes the scheme (`xcode.rs:525-549`) and has no such line. `scion open ios` could add one from `[ios] storekit_config`. `scion dev` starts
the app with `simctl launch` (`dev.rs:187`), which uses no scheme, so the file should have no effect there **[inferred]**. Products would come back empty, and the diagnostic should say why.

**In a test.** `SKTestSession` takes the file and drives everything from code:

| To test | Call **[SDK]** |
|---|---|
| Run without dialogs | `disableDialogs = true` |
| Ask to Buy | `askToBuyEnabled`, then `approveAskToBuyTransaction` or `declineAskToBuyTransaction` |
| Interrupted purchase | `interruptedPurchasesEnabled`, then `resolveIssueForTransaction` |
| Purchase outside the app | `buyProduct(identifier:options:)` |
| Renewal, expiry | `timeRate`, `forceRenewalOfSubscription`, `expireSubscription` |
| Billing retry and grace | `billingRetryOnRenewalEnabled`, `billingGracePeriodEnabled` (iOS 15.4) |
| Refund | `refundTransaction` |
| Price increase | `requestPriceIncreaseConsentForTransaction` and its answers (iOS 15.4) |
| Any error, **including a failed verification** | `setSimulatedError(_:forAPI:)` (iOS 17, macOS 14) |
| Another country | `storefront`, `locale` |

There is one test environment for all sessions, so these tests must run one at a time **[Apple]**.

### On this Mac, without a Simulator

`StoreKitTest.framework` ships for macOS, and `purchase(options:)`, `Transaction.updates`, `currentEntitlements` and `finish()` exist there from macOS 12 **[SDK]**. So a small Mac test
application can run the adapter's own Swift file against real StoreKit code. A published crate does exactly this: `nsh-storekit` 0.2.0 has a Mac host app, signed ad hoc, and a refund test (`tests/storekit-test/project.yml`).

| Covered | Not covered |
|---|---|
| Products, all four product kinds | UIKit: the sheet, `confirmIn:` with a view controller or scene |
| All purchase results, pending both ways | Refund, manage and offer-code sheets on iOS |
| Every StoreKit error and verification error | Linking Swift into a Scion iOS app |
| Finish, unfinished, restart | iOS 15 to 17 behaviour |
| Renewal, grace, retry, refund | App-Store-signed data |

Cost: a second Xcode target outside the shipped product, a few seconds of `xcodebuild`, no download. **State: not executed.** It needs the lock and ruling R1. It would raise the adapter from *compiled* to
*tested on macOS*, and that is the name to give it. It is not iOS evidence.

## 4. Sandbox and TestFlight: what an owner must set up

Each step changes an account, so **a person does it, not an agent and not the CLI**:

1. Developer Program membership, and the Paid Applications Agreement signed by the Account Holder.
2. An explicit App ID, and an app record.
3. Products with at least a reference name, an id, a name in one language and a price. A new one can take an hour to appear.
4. A sandbox Apple Account. It works only for apps of the same team.
5. A phone in Developer Mode, a development-signed build, and a sandbox sign-in under Settings, Developer.
6. For the server: an HTTPS address for sandbox notifications, and the In-App Purchase key.

For TestFlight, sandbox controls need a sign-out of the normal account under Media & Purchases. Apple recommends a separate test phone.

The first product of each kind must be submitted **with** a new app version. `scion ship` neither knows nor says this. A line in its checklist would do.

## 5. Only with a sandbox account

These need Apple's servers. **Blocked** on this machine: no phone is attached, creating a Simulator is not allowed, there is no account, and the owner's rule forbids creating one.

| Flow | Why nothing else will do |
|---|---|
| Products and prices as App Store Connect has them | The `.storekit` file is typed by hand and has no price tiers |
| A transaction signed by the App Store | Xcode signs with its own certificate |
| Any call to the App Store Server API, any real notification | They know nothing of Xcode's purchases |
| `appAccountToken` from phone to notification | The same |
| `AppStore.sync()` with a password prompt | Real sign-in |
| Real offer codes; eligibility that Apple decides | Created in App Store Connect |
| Promotional offer signed by your key | Apple checks the key. Xcode can only simulate it |
| Declined and partial refunds through Apple | The words `DECLINE` and `GRANT_PRORATED` in the request sheet work in the sandbox |
| Bought on one phone, seen on another | One account, two devices |
| Family Sharing with a sandbox family | App Store Connect sets it up |
| The TestFlight build | Needs an upload |

**Needs a phone, but no account:** the purchase sheet over a Scion screen, the sheet while a Scion sheet is open, and start-up order. StoreKit Testing covers these on a phone run from Xcode. A Simulator would do
for the first two if the owner allowed one. **Blocked** here by the lack of both.

**Never testable without a real charge:** production billing. After release, buy one item with a real card and refund it. That is the owner's act.

## 6. Order

1. `FakeStore` and the scenarios above. No ruling, no Mac, no account.
2. Server tests with a certificate chain made by the test itself. No account.
3. The Mac test target, once R1 is given.
4. Section 5, once, by the owner, from a written checklist with one of the six states for each line.

## Sources

**[Apple], read 29 December 2026:**
[Testing at all stages](https://developer.apple.com/documentation/storekit/testing-at-all-stages-of-development-with-xcode-and-the-sandbox) ·
[Setting up StoreKit Testing](https://developer.apple.com/documentation/xcode/setting-up-storekit-testing-in-xcode) ·
[StoreKit Test](https://developer.apple.com/documentation/storekittest) ·
[SKTestSession](https://developer.apple.com/documentation/storekittest/sktestsession) ·
[Sandbox](https://developer.apple.com/documentation/storekit/testing-in-app-purchases-with-sandbox) ·
[Ask to Buy in Xcode](https://developer.apple.com/documentation/storekit/testing-ask-to-buy-in-xcode) ·
[Testing refunds](https://developer.apple.com/documentation/storekit/testing-refund-requests) ·
[TestFlight subscriptions](https://developer.apple.com/help/app-store-connect/test-a-beta-version/testing-subscriptions-and-in-app-purchases-in-testflight) ·
[Submitting a product](https://developer.apple.com/help/app-store-connect/manage-submissions-to-app-review/submit-an-in-app-purchase).
**[SDK]:** `SKTestSession.h` and the `StoreKitTest` Swift interface, Xcode 26.3.
**Third party, for the Simulator question only:** [AppsOps](https://appsops.store/blog/storekit-sandbox-testing-guide), [OpenIAP](https://www.openiap.dev/docs/guides/testing), from search results.
