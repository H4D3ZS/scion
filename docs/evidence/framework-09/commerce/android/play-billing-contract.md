# Google Play Billing: the contract Scion should offer

A13, 2026-12-29. Code read at `07f0bf1`; the commits since `32ec6c7` changed documents only. Nothing was built or run, no account was
touched and nothing was bought. Companion documents: [fcm-contract.md](fcm-contract.md),
[gap-matrix.md](../../android-distribution/gap-matrix.md), and A10's
[storekit2-contract.md](../apple/storekit2-contract.md).

**Sources.** `file:line` is Scion at HEAD. **[Google]** is Google's documentation, listed at the end. **[measured]** was read out of
published archives, with the output in [data/closure-cost.txt](data/closure-cost.txt). **[inferred]** is reasoning nothing here
confirmed. The Rust below is a sketch; none of it has been compiled.

## Summary

- **Nothing works today.** The catalogue has a `play-billing` entry with five operations and no code behind them
  (`catalog.toml:101-116`). **There is no `consume` operation**, so a consumable could be bought only once.
- **Pin version 9.2.1**, the current one. Google accepts version 8 for new apps and updates until 31 August 2027, and version 9 until 31 August 2028 **[Google]**.
- **Play Billing cannot be added without Gradle, and it cannot be added without androidx.** It depends directly on
  `androidx.core` and `androidx.activity`. A ruling of "no androidx in any app" means no commerce on Android (§2).
- **Scion's own release check would refuse a correct Billing build** (§2, step 6). This has to change together with the Maven work.
- **A purchase that is not acknowledged is refunded.** The limit is three days, but **half the plan's length for a prepaid plan shorter
  than a week** **[Google]**. Apple has no such rule. The contract must not hide it.
- **The activity's launch mode can close the purchase screen.** Google's documentation describes the mechanism (§6).

## 1. What each part of the library becomes

Every method needs API 23, the library's own minimum. Scion's is 24, so **no method is out of reach of a supported phone**. What
varies is the Play Store app on the phone, which `isFeatureSupported` reports.

| Capability | Java API | Rust | Events to Rust |
|---|---|---|---|
| Connection | `BillingClient.newBuilder(..).setListener(..).enablePendingPurchases(..).enableAutoServiceReconnection()`, `startConnection` | hidden behind `Billing::linked()` | `Connection(Ready \| Lost)` |
| Feature check | `isFeatureSupported` | `supports(Feature)` | none |
| Products and offers | `queryProductDetailsAsync` | `products(&[ProductRef])` → found **and unfetched**, each with its reason | none |
| Buy, upgrade, downgrade, top up | `launchBillingFlow` on the main thread, with an `Activity` | `purchase(Order)` | `Purchases(Vec<Purchase>)` |
| Owned now | `queryPurchasesAsync`, with `includeSuspendedSubscriptions` | `owned(Kind)` | none |
| Acknowledge | `acknowledgePurchase` | `acknowledge(&PurchaseToken)` | none |
| Consume | `consumeAsync` | `consume(&PurchaseToken)` | none |
| Payment problem message | `showInAppMessages` | `show_messages()` | `SubscriptionChanged(token)` |
| Cancel or restore inside the app | `launchSubscriptionManagementActionFlow`, new in 9.2.1 | `manage(token, Action)` | none |
| Play country | `getBillingConfigAsync` | `country()`. Google forbids storing it | none |

Rules for the adapter:

- **One `BillingClient` per process**, owned by the runner. More than one gives duplicate callbacks **[Google]**. It must survive the activity being recreated, so it takes the application context, and asks for the current activity only when launching a flow.
- **Call `owned()` each time the client connects and each time the app resumes** **[Google]**. A purchase can finish while the app is closed, on another device, or after the network drops. The runner should do this, not the app.
- **Do not cache product details.** Stale ones make the purchase fail **[Google]**. The Rust `Product` therefore holds an opaque handle that is valid only for the present connection.
- **Write the adapter in Java.** The present template is Kotlin (`templates/android_adapter.kt.tmpl`), which needs a Kotlin Gradle plugin that the generated project does not have (`gradle.rs:163-165`), and `scion check` refuses `.kt` files in an app but not `.java` (`check.rs:313`).

It extends `scion-plugin` as [interop.md](../../native-libraries/interop.md) §2 proposes, and needs three things from it first: calls that do not block, exactly one final message per call, and a bridge in the Android host. The present `PluginClient::call` blocks (`client.rs:22-26`), while a purchase can wait minutes for a person.

## 2. What adding the library costs

**[measured]** for `com.android.billingclient:billing:9.2.1`, everything it depends on, before any shrinking:

| | Amount | What it means |
|---|---|---|
| Archives | 47, of 8.1 MB. 26 are androidx, 6 Kotlin, 5 Play services | The library's own archive is 0.6 MB |
| Classes | 5,219, 17.4 MB uncompressed | The runner's whole dex is 0.26 MB |
| Method references | 41,267 | Fits in one dex, whose limit is 65,536. **Billing and FCM together reach 63,168, and the runner adds 2,351.** That is 17 below the limit, so plan for two dex files |
| Resources | 336 files | Need compiling, plus an `R` class for each library |
| Manifest entries | 3 permissions beside its own, 3 activities, 2 services, 2 receivers, 1 provider, one `<queries>` block, and one `${applicationId}` placeholder | Must be merged. One service and the provider are each declared in two archives and must become one entry |
| Native libraries | none | Nothing for the 16 KB check |

**The size added to a download is not measured.** That needs `d8` or R8, which is a build.

### On the direct path, without Gradle: not worth doing

`assemble_apk` copies exactly one dex file (`android_package.rs:126`) and does nothing with a library. To support Billing, Scion would need a Maven
resolver, archive checksums, a manifest merger, resource compilation for each library, generated `R` classes compiled with `javac`, `d8` over 47 archives, and several dex files.
That is Gradle's job. I agree with A14.

### On the staged path, with Gradle: six changes

1. **Read the `maven` key.** The generator writes it (`generator.rs:113`). The parser drops it, because `assign_array` has no case for it (`plugin.rs:319-332`), and `AndroidPluginConfig` has no field for it (`plugin.rs:40-49`).
2. **Write `implementation("group:name:version")`** beside the present `fileTree` line (`gradle.rs:186-188`). Exact versions only.
3. **Compile the plugin's Java** into the generated project, and commit Gradle's dependency verification file to the app's repository.
4. **Make Gradle required when a plugin names a Maven library.** Today only a pinned `.aar` does that (`release.rs:638`). Without this change `--stage` with no Gradle would build an app **with no billing in it, and say only "packaged without Gradle"**. `scion dev` and a plain `scion ship` must refuse too.
5. **Restrict the ABIs.** The generated project sets no `abiFilters` (`gradle.rs:167-188`). It does not matter for Billing, and matters a great deal for FCM ([fcm-contract.md](fcm-contract.md) §2).
6. **Tell the release audit that vendor code is present.** SCION016 treats `PathClassLoader` and `DelegateLastClassLoader` in a dex as an **error** unless a plugin has an `aar_url` (`release_audit.rs:29-34`, `:153-157`; `release.rs:1139`). `play-services-basement` uses both **[measured]**. So a correct Billing build that came through `maven` **would be refused** **[inferred: the rule was read, the dex was not built]**.

Android Gradle Plugin 8.10.1 is new enough: the strictest archive asks for `compileSdk` 35, and Scion sets 36.

### What the androidx ruling decides

| Ruling | Effect on billing |
|---|---|
| **The runner bundles no androidx; an app may pull it in through a plugin** (A14's recommendation, and mine) | Everything in this document. Apps without the plugin pay nothing |
| **androidx in the runner** | The same contract. Every app pays for `androidx.core`. The plugin adds less |
| **No androidx in any app** | **Billing is `Unsupported`.** So are FCM, Play Integrity and the Credential Manager library. There is no way round: Play requires a supported Billing Library version for the billing permission, and reads it from the manifest **[Google]** |

One detail favours the first ruling. From version 9.0.0, the clear answer for a phone where Play is blocked, as in a kids' mode, needs `androidx.core` 1.9
or later **[Google]**. The library brings 1.15.0 itself, so nothing has to be added.

## 3. Types

The six outcomes are A14's, with A10's change that `Inconclusive` says why. The shape is shared. **The payloads are not.**

```rust
pub struct Order {
    pub product: ProductRef,                 // id + Kind::{OneTime, Subscription}
    pub offer: OfferToken,                   // from ProductDetails; required, never guessed
    pub account: ObfuscatedAccount,          // see §7
    pub change: Option<PlanChange>,          // old token + ReplacementMode
    pub personalised_price: bool,            // EU disclosure
}

pub struct Purchase {
    pub token: PurchaseToken,                // the primary key. Unique, for ever
    pub order_id: Option<String>,            // absent for promotions and rewards
    pub items: Vec<Item>,                    // product, quantity, auto-renewing: per item since 9.2.1
    pub state: PurchaseState,                // Purchased, Pending, Unspecified
    pub acknowledged: bool,
    pub suspended: bool,                     // on hold or paused: owned, but gives no access
    pub account: Option<String>,             // absent when bought outside the app
    pub signed_json: String,
    pub signature: String,
}

pub enum Uncertain {
    /// Play returned a purchase in the PENDING state. It can take days, or never finish.
    AwaitingPayment(PurchaseToken),
    /// Play said cancelled, or the connection broke, after the sheet was open. Query before believing it.
    Unsettled { code: i32, message: String },
    /// A state this version does not know.
    Unknown(String),
}
```

Two rules the types enforce:

- **There is no function from `Purchase` to "entitled".** The function that grants access takes a server's answer.
- **`order_id` is optional**, because Google says some purchases have none, and says not to use it as a key **[Google]**.

## 4. How each answer maps to the six states

| Play says | State | What the app may do |
|---|---|---|
| `OK`, purchase `PURCHASED` | `Passed` | Send the token to the server. **Not yet access** |
| `OK`, purchase `PENDING` | **`Inconclusive(AwaitingPayment)`** | Show "waiting for payment". Grant nothing, acknowledge nothing |
| `USER_CANCELED` | `NotExecuted(UserDeclined)`, **after one `owned()` call finds nothing new** | See below |
| `ITEM_ALREADY_OWNED` | `Blocked(AlreadyOwned)` | Call `owned()`. Google says this clears a stale cache |
| `BILLING_UNAVAILABLE` | `Blocked(Account)` | Old Play app, unsupported country, blocked by an administrator, payment declined. Offer a manual retry |
| `FEATURE_NOT_SUPPORTED` | `Unsupported` | Hide the product |
| `ITEM_UNAVAILABLE`, or an unfetched product | `Blocked(Configuration)` | Show nothing for sale |
| `DEVELOPER_ERROR` | `Failed` | A bug, or a missing permission. Loud in debug |
| `NETWORK_ERROR`, `SERVICE_UNAVAILABLE`, `SERVICE_DISCONNECTED`, `ERROR` **before** the sheet opened | `Failed`, transient | Retry a few times |
| The same **after** the sheet opened | **`Inconclusive(Unsettled)`** | Query. **Never retry the purchase automatically** |
| `ITEM_NOT_OWNED` on acknowledge or consume | `Failed` | Query and reconcile |
| No Play Store on the phone | `Unsupported` | |
| The adapter is not in the build | `Blocked(AdapterMissing)`, and `scion ship` should refuse the build first | |

**Why a cancelled purchase needs a second look.** Since 8.3.0, `USER_CANCELED` with the message `BILLING_ACTIVITY_PAUSED` means the user left to pay in another app
and did not come back **[Google]**. That is not the same as pressing Back, and the launch mode in §6 can close the screen as well.

## 5. The life of a purchase

### One-time products

```
purchase() ─► PENDING ──(paid)──► PURCHASED ─► server verifies ─► grant ─► acknowledge   (kept for good)
                 └──(not paid)──► CANCELED                              └► consume       (can be bought again)
```

- Consuming also acknowledges. A consumable must be consumed or it cannot be bought again **[Google]**.
- **Quantity can be up to 10.** Granting one item for a purchase of three is a real bug; read `items[].quantity`.
- A one-time product can now have several purchase options and offers, including rental and pre-order. A pre-order stays `PENDING` until release **[Google]**.
- **A refused purchase must be refunded by the server at once**, with `orders.refund` and `revoke=true`. Letting the deadline pass is "ambiguous to Google Play" **[Google]**.

### The acknowledgement deadline

| Purchase | Deadline **[Google]** |
|---|---|
| One-time, new auto-renewing subscription, plan change, sign-up again, Play Games reward | 3 days |
| Prepaid plan of a week or more, and every top-up | 3 days |
| **Prepaid plan shorter than a week** | **half its length.** A three-day plan: 1.5 days |
| Renewal | none |
| License test purchase | about 3 minutes, so a missing call shows quickly |

Missing the deadline on a prepaid **top-up also cancels the time that was left** **[Google]**. The server should acknowledge. The device is the fallback for apps with no server, and the runner should retry with increasing waits until it succeeds.

The contract should make the omission visible: in a debug build, log an error for every purchase that is `PURCHASED`, not acknowledged and older than a minute.

### Subscriptions

A subscription has **base plans** (auto-renewing, prepaid, or instalments in some countries) and **offers** on top of them. The user can be
eligible for up to 50 offers. **The app must choose one and pass its token.** Scion must not pick the cheapest for the app without saying so.

| Server state | Access? | Returned by `owned()`? | Notification |
|---|---|---|---|
| `ACTIVE` | yes | yes | `PURCHASED` (4), `RENEWED` (2) |
| `IN_GRACE_PERIOD` | **yes** | yes, and it looks active | `IN_GRACE_PERIOD` (6) |
| `ON_HOLD` | **no** | only if suspended ones are asked for | `ON_HOLD` (5) |
| `PAUSED` | **no** | only if suspended ones are asked for | `PAUSED` (10) |
| `CANCELED` | **yes, until it expires.** Taking it away early breaks Play's policy | yes, until it expires | `CANCELED` (3) |
| `EXPIRED` | no | no | `EXPIRED` (13), `REVOKED` (12) |
| `PENDING` | no | yes, as pending | not looked up |
| `PENDING_PURCHASE_CANCELED` | no. An older plan may still be active: follow `linkedPurchaseToken` | no | 20 |

- **A phone alone cannot tell grace, hold and pause apart.** `owned()` gives `suspended`, not the reason. The reason comes from the server.
- **"Restore" has two meanings in Play.** *Restore* undoes a cancellation before it expires and keeps the token. *Resubscribe* after expiry is a new purchase, with a new token, made outside the app, and must be acknowledged too **[Google]**. Neither is Apple's "restore purchases" button, which Play does not need because `owned()` does that work.
- **A plan change makes a new token** and names the old one in `linkedPurchaseToken`. If the server does not retire the old token, two people can share one subscription **[Google]**.
- **A plan change is blocked until the present plan is acknowledged** **[Google]**.

## 6. The launch mode can close the purchase screen

Scion's activity is `singleTask` (`ship.rs:1557`). Google documents what follows: when an intent arrives for a `singleTask` activity,
"all of the other activities on top of it are destroyed" ([tasks](https://developer.android.com/guide/components/activities/tasks-and-back-stack)). The
Play purchase screen is started by an activity of the Billing Library, `ProxyBillingActivity`, which sits on top of Scion's **[measured]**. So any of these can close
it: tapping the app's icon again after approving in a bank app, a deep link, or a tapped notification **[inferred]**.

A14 found this in RevenueCat's guide and noted that Google's billing guide does not mention it. I searched six Billing pages and none does. The
task documentation is enough to act on.

**Recommendation:** use `singleTop` for an app with the billing plugin. It has a price: a link that arrives while another activity is on top can create a second `ScionActivity`,
and a process holds one Scion runtime. **An emulator test must come before the change**: open the purchase screen with a license tester, press Home, tap the icon. Until then, §4's extra `owned()` call limits the harm.

## 7. The server

**No access without a server's answer.** The app sends the token; the server asks Google.

| Step | Google Play Developer API |
|---|---|
| Read a subscription | `purchases.subscriptionsv2.get`. The older `subscriptions.get` is deprecated |
| Read a one-time purchase | `purchases.productsv2.getproductpurchasev2` |
| Acknowledge or consume | `purchases.subscriptions.acknowledge`, `purchases.products.acknowledge`, `purchases.products.consume` |
| Refuse | `purchases.subscriptionsv2.revoke` with a full refund, or `orders.refund` with `revoke=true` |
| Refunds and chargebacks | `purchases.voidedpurchases.list`. It looks back **30 days only** |

**The credential** is a Google Cloud service account, invited in Play Console with "View financial data" and "Manage orders and subscriptions". **It must never be in an app, in `scion.toml`, or in a build.** Scion's part is
a check that refuses to package a file that looks like a service account key.

**Real-time notifications.** Google publishes to a Pub/Sub topic that the developer owns. The server must:

1. Treat a message as a hint. It holds a token and a type, not the state. **Always read the state from the API** **[Google]**.
2. Remove duplicates by `messageId`, and make every change safe to repeat, keyed by the purchase token.
3. Accept unknown fields and types. Types 17 to 22 were added over time, and so was `pendingRefundReviewNotification`.
4. Choose "all one-time products" in Play Console. By default one-time purchases send nothing.
5. Use the separate topic for license testers, so test purchases stay out of production.

A subscription token stops working 60 days after expiry **[Google]**, so the server keeps its own history.

**The account identifier.** `setObfuscatedAccountId` takes at most 64 characters. **An email address in it gets the purchase blocked** **[Google]**. The type
`ObfuscatedAccount` should have two constructors only: a UUID the server issued, or a SHA-256 the framework computes. It should have no constructor from `&str`. Purchases made outside the app have no identifier, so the server
must handle one that arrives without it.

## 8. Where Play and Apple differ, and must stay different

| | Google Play | Apple |
|---|---|---|
| Finishing | **Acknowledge within 3 days or it is refunded** | `finish()`. No refund if it is late |
| Buying again | Needs `consume` | The product type decides |
| Pending | A purchase **exists, with a token**, and the state changes | No transaction until it is approved |
| Pending refused | A cancellation notice, if configured | Nothing is sent |
| Offers | The app picks an `offerToken` from a list | Introductory offers apply themselves; others need a signature |
| Quantity | The user chooses, up to 10 | The app chooses |
| Grace and hold | Two states, on by default | Grace and billing retry, set up separately |
| Pause | Yes | No |
| Prepaid, instalments | Yes | No |
| Account identifier | Any text up to 64 characters | A UUID |
| Restore | Automatic | A button is required |

**So:** share `Outcome`, the event stream, and one server-side `Entitlement { product, until, source }`. **Do not share `purchase()`, `Order` or `Purchase`.** Apps write
`#[cfg]` or two small functions. A10 reaches the same conclusion from the other side.

**When Play Billing must not be used:** physical goods and services, and person-to-person payments. Play's payments policy lists them. The US rules and the external-payment programmes are in A14's
[interop.md](../../native-libraries/interop.md) §5. I did not design for those programmes; the library has separate calls for them.

## 9. How to test it

| Test | Needs | State now |
|---|---|---|
| Mapping of every code in §4, the deadline rules, unknown states | `FakeBilling` in Rust, no device | not executed |
| The adapter compiles and the bridge finds it | Gradle, one gated build | not executed |
| Real sheets: approve, decline, slow, chargeback | A Play account set as license tester. **A debug build installed by hand is enough: Google says test purchases need no upload and no matching signature.** The products must exist in Play Console, which needs a developer account and one published build | **blocked**: no Play Console account |
| Grace, hold, price change | Google's Play Billing Lab app | blocked, same reason |
| The launch mode, §6 | The emulator with a Play Store image, and a license tester | blocked, same reason |
| Real money | A person, on purpose | **never by an agent** |

The pre-launch report cannot help: its devices cannot buy anything **[Google]**.

## 10. Order of work

1. The asynchronous `PluginClient` and the Android bridge (A14's contract).
2. §2, steps 1 to 6, with one test each. None needs an account.
3. The Java adapter and `FakeBilling`, including `consume`.
4. The launch-mode test, then the decision.
5. The owner's Play Console account, then license testing.

## Sources and limits

**Google, read 29 December 2026:** [release notes](https://developer.android.com/google/play/billing/release-notes) ·
[version deadlines](https://developer.android.com/google/play/billing/deprecation-faq) ·
[integration](https://developer.android.com/google/play/billing/integrate) ·
[subscriptions](https://developer.android.com/google/play/billing/subscriptions) ·
[subscription lifecycle](https://developer.android.com/google/play/billing/lifecycle/subscriptions) ·
[one-time lifecycle](https://developer.android.com/google/play/billing/lifecycle/one-time) ·
[response codes](https://developer.android.com/google/play/billing/errors) ·
[notifications](https://developer.android.com/google/play/billing/rtdn-reference) ·
[setup](https://developer.android.com/google/play/billing/getting-ready) ·
[fraud](https://developer.android.com/google/play/billing/security) ·
[testing](https://developer.android.com/google/play/billing/test) ·
[`BillingFlowParams.Builder`](https://developer.android.com/reference/com/android/billingclient/api/BillingFlowParams.Builder) ·
[`subscriptionsv2`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.subscriptionsv2) ·
[voided purchases](https://developers.google.com/android-publisher/voided-purchases) ·
[API access](https://developers.google.com/android-publisher/getting_started) ·
[payments policy](https://support.google.com/googleplay/android-developer/answer/9858738).

The Apple column of §8 is from A10's contract and general knowledge; I did not check it against Apple's pages.

**Not assessed:** the size added to an app; whether the adapter compiles; anything that needs a Play Console account; the external-payment and alternative-billing programmes; tax, prices and regional law.
