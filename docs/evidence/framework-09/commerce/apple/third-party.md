# RevenueCat, Apple Pay and Stripe

A10, 2026-12-29. This extends A14's [interop.md](../../native-libraries/interop.md) §5, which has licences, SDK versions, archive sizes and the store-rule table. They are not repeated.
**[Apple]** and others are linked at the end. Crate facts are from crates.io and GitHub on the same day; sources were read, not built.

## Summary

- **They are not three choices for one job.** StoreKit sells digital things. Apple Pay and cards sell physical ones. RevenueCat sells nothing: it keeps the books for
  StoreKit and Play Billing.
- **Apple Pay needs no Swift and no vendor SDK.** PassKit is Objective-C and `objc2-pass-kit` binds the payment sheet. A payment provider must still turn the token into a charge.
- **Stripe's hosted page is the cheapest correct start** for physical goods: no SDK, no card data in the app.
- **RevenueCat's SDK is not needed to sell subscriptions**, and it cannot remove the need for a StoreKit adapter unless you ship theirs.
- **One catalogue entry invites a rejection:** `lemon-squeezy` unlocks software with licence keys on iOS (`catalog.toml:366-377`). Guideline 3.1.1 forbids exactly that.

## 1. Which one

| The app sells | Use | Never |
|---|---|---|
| A feature, content, credits, a digital subscription | **StoreKit** | Apple Pay, Stripe in the app. Hosted checkout by link: see §5 |
| Goods that are shipped, food, tickets, rides, hotel rooms | **Apple Pay or a card**, for example Stripe | StoreKit. "You must use purchase methods other than in-app purchase" (3.1.3(e)) |
| A live lesson between two people | either (3.1.3(d)) | One to many: StoreKit only |
| Seats sold to an organisation directly | outside the app (3.1.3(c)) | Consumer or family sales: StoreKit |
| Access bought on your website | show it (3.1.3(b)) | without also offering it in the app |

The dividing line is **where the thing is used**, not how it is paid.

## 2. Apple Pay

| | |
|---|---|
| Is | A way to authorise a card payment. **Not** a store, a subscription service or a provider |
| API | `PKPaymentAuthorizationController`, iOS 10, Objective-C |
| Rust | `objc2-pass-kit` 0.3.2, same maintenance risk as every `objc2` framework crate (A14, apple.md) |
| Swift needed | **No.** It depends on neither ruling |
| Needs | Merchant ID, a payment processing certificate, `com.apple.developer.in-app-payments`, and a provider that takes the token |
| Binary cost | System framework, plus the glue |
| Licence cost | None. The provider charges as for a card |
| In Scion | Missing. PassKit appears only in the Stripe, Adyen and Square entries (`catalog.toml:56`, `:236`, `:262`). No plugin offers Apple Pay alone |
| Review | 4.9: show all material information before the sale, use Apple's button and wording. `PKPaymentButton` is a native view, so use `platform_view` rather than drawing one |

**The outcomes differ from StoreKit's.** Face ID says the customer *agreed*. The charge happens on your server while the sheet waits.

| Event | Outcome |
|---|---|
| Server charged the token | `Passed` |
| Sheet closed | `NotExecuted` |
| Provider refused | `Failed`; tell the sheet, so the customer can choose another card |
| Token sent, no answer | `Inconclusive`. Ask your server with the order id. Never charge again with a new one |
| No card set up | `Blocked(NoCard)`; offer Apple's set-up button |
| Device or country without Apple Pay | `Unsupported` |

Here an **idempotency key is required**, unlike StoreKit. The server makes it with the order. The rule is already in Scion's skill (`skills/scion-rust-ddd/references/bloc-and-ports.md`, "Idempotent submit").

**Testing.** Apple's sample runs in the Simulator without a card, with some features missing. A device needs a card in its Wallet. **Blocked** here.

## 3. Stripe

| Route | Native SDK | Card data in the app | Apple Pay | For |
|---|---|---|---|---|
| **Hosted Checkout** in the browser | none | none | the page offers it **[general knowledge]** | start here |
| Own Apple Pay module, Stripe on the server | none for iOS | none | yes | iOS polish without 103 MB of build input |
| Payment Sheet | `stripe-ios`, MIT, **iOS 15**, Swift | inside Stripe's code | yes | saved cards, many payment methods |

- **Hosted Checkout works only when Scion can come back from it.** Return by custom scheme today; universal links do nothing on iOS (A12, S4).
- **The return is not proof of payment.** Anyone can open that link. Deliver when the server receives Stripe's signed webhook. Until then the state is `Inconclusive`.
- **The Rust crate is for servers.** `async-stripe` needs the secret key. It belongs nowhere near an app. A14 says so; I repeat it because the name invites the mistake.
- **Payment Sheet waits** for the host bridge and is refused by the direct build path (A12, S2).
- The catalogue entry adds a camera permission text to every app that uses it (`catalog.toml:57`). Card scanning is optional. A permission nobody uses gets questions at review.

## 4. RevenueCat, and the server library

| | RevenueCat | Your own backend |
|---|---|---|
| Gives | receipts checked, one entitlement model for two stores, webhooks, paywalls, charts | the contract in [server-contract.md](server-contract.md) |
| Costs | free below $2,500 tracked revenue a month; then **1% of all of it, before Apple's cut** | a service to run |
| Holds the truth | RevenueCat's servers. Another party in the path of access, and in your privacy statement | you |
| Leaving | their customer ids and webhooks have to be replaced | |
| Native SDK | yes, for its Swift and Kotlin libraries. iOS 13 or later | no |

**When it is worth it:** both stores, no backend team, and paywall experiments. **When not:** one store, or a backend that already has accounts.

**Correction to A14.** Its table says "none" for a RevenueCat crate. There is one now, though not from RevenueCat:

| Crate | What it is | Verdict |
|---|---|---|
| `revenuecat-rs` 1.2.6, MIT | A direct port of RevenueCat's client in Rust, since August 2026. One person, 1 star, 186 downloads in 90 days. It has a simulated store, and a trait for real ones | **Watch.** The shape fits: a StoreKit adapter below, their HTTP protocol above. The protocol is not a public contract, and this is the money path |
| `app-store-server-library` 7.0.0, MIT | A Rust version of Apple's server library. **Not by Apple**, whose four are Swift, Java, Python and Node. 35 releases since 2023, 87,703 downloads in 90 days, last commit yesterday | **Good for a Rust backend. Never a dependency of an app or of Scion** |
| `storekit-rs`, `cranpose-storekit`, `nsh-storekit`, `tauri-plugin-iap` | StoreKit 2 through Swift that they carry | Read them, do not depend on them. See [storekit2-contract.md](storekit2-contract.md) §8 |

**A cheaper use of RevenueCat:** its webhooks and REST API on the *server*, and Scion's StoreKit adapter on the phone. Whether their terms and API accept purchases sent by
someone else's client has to be checked before anyone relies on it. **Not assessed.**

## 5. Store rules, as of the guidelines of 16 October 2026

- **Links to other payment** for digital goods: allowed without an entitlement on the **United States** storefront. Elsewhere only with one, in the regions Apple names, with its own API and reports.
- **It is one storefront, not one build.** The same app serves every country. Read `Storefront` each time and hide the link elsewhere.
- **The commission on US links is in court.** A web search on this day reported a December 2025 appeal ruling that some fee may be allowed, and a case still open. I did not
  read the filings. Do not plan prices on it.
- **Restore** must exist for restorable purchases. **Credits** bought in the app may not expire.
- **Subscriptions** last at least seven days, work on all of the user's devices, and say what they give before asking.

**Where Scion can help.** `scion docs --task` answers a request that mentions Stripe or subscriptions by naming plugins, and gives no rule: both notes are empty
(`task_context.rs:236-246`). An agent asked to "sell a subscription with Stripe" gets both lists and no hint that one leads to a rejection. Two sentences fix it:

> *In-app purchases:* "Digital goods must use this on iOS (guideline 3.1.1)."
> *Card payments:* "Only for physical goods and services used outside the app (3.1.3(e))."

**Do not enforce it in `scion check`.** The tool cannot know what an app sells. A warning when a build has a card plugin and no in-app purchase plugin would be wrong for every shop.

## 6. Corrections to the catalogue

| Entry | Now | Should be |
|---|---|---|
| `storekit2` | tier B, five operations | first-party, typed; add `finish`, `unfinished`, subscription status |
| `revenuecat` | tier B, "over native billing" (`:24`) | tier C (A14) |
| `adapty`, `qonversion` | tier B, the same words (`:126`, `:178`) | **tier C**: they are vendor SDKs too |
| `lemon-squeezy` | iOS, Android and web | remove iOS, or say that it must not unlock digital features there |
| *(missing)* | | `apple-pay`, tier B, no vendor |

## Sources

[App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/), last updated 16 October 2026 ·
[PassKit](https://developer.apple.com/documentation/passkit) ·
[PKPaymentAuthorizationController](https://developer.apple.com/documentation/passkit/pkpaymentauthorizationcontroller) ·
[Apple Pay sample](https://developer.apple.com/documentation/passkit/offering-apple-pay-in-your-app) ·
[External Purchase](https://developer.apple.com/documentation/storekit/external-purchase) ·
[Stripe for digital goods](https://docs.stripe.com/mobile/digital-goods) ·
[RevenueCat pricing](https://www.revenuecat.com/pricing) ·
[revenuecat-rs](https://github.com/1eedaegon/revenuecat-rs) ·
[app-store-server-library-rust](https://github.com/namecare/app-store-server-library-rust) ·
minimum iOS versions from each SDK's `Package.swift`.
US links: [Fenwick on the appeal](https://www.fenwick.com/insights/publications/ninth-circuit-largely-upholds-ruling-in-epic-v-apple), seen as a search result.

**Not assessed:** what any SDK adds to an app's download; RevenueCat's and Stripe's data terms; providers other than these three; Apple Pay for recurring payments.
