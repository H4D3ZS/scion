# Selling: purchases, subscriptions and what they open

> **Not ready to sell, 30 December 2026.** An independent reading found six faults that can cost money or give access away, all of them where the phone and the server meet: with a server, coins that were spent come back; a server that was
> restored or does not know a product can let a paid purchase be finished with nothing given; a status can open what was refused. They are being corrected. Use it with the fake store until this note is gone.

One Rust API over StoreKit 2 and Google Play Billing 9, a paywall in every state, and a fake store for tests.

## In an app

```sh
scion plugin add store
```

```toml
# scion.toml: the app, its server and `scion check` read these lines
[store.products]
pro_monthly = "subscription pro P1M play=pro/monthly"   # opens `pro`; a base plan of the product `pro` at Play
lifetime    = "unlock pro"
season      = "pass pro P90D"                           # ends, and does not renew
coins_100   = "consumable coins 100"                    # adds 100 to `coins`
```

```rust
use scion_plugin_store::{Store, paywall};

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let store = Store::selling(cx, include_str!("../scion.toml"));
        PageScaffold::new(theme).mount(cx, move |cx| {
            paywall(cx, &store, "pro", theme);
        });
    });
}
```

**Open the store once, at the top,** not in the paywall: a purchase of yesterday, of another device or of a parent who said yes arrives
when the app starts. `scion_plugin_store::declare()` before `run_app` logs a missing adapter.

| Ask | With |
|---|---|
| May they in? | `store.has("pro")`, or `store.entitlement("pro")` for until when and how that is known |
| How many are left? | `store.balance("coins")`, `store.spend("coins", 5)` |
| Buy, restore, change a plan | `store.buy("pro_monthly")`, `store.restore()`, `store.manage(None)`: from a tap |
| What came of it? | `store.said()` |
| Your own words and features | `Paywall::new("pro", theme).title(..).feature(..).link("Terms", ..).words(..)` |
| Your own paywall | `paywall_state(&store, "pro")`: `Loading`, `Empty`, `Offline`, `Closed`, `Selling { note }`, `Bought` |

Apple wants a restore button, the terms and the privacy policy beside a subscription. The first is there; give the other two as links.

## What it does with money, so that you need not

- **Gives, writes down, and only then finishes.** What finishes a purchase can only be made by the book, after it was saved.
- **Gives once.** The same purchase comes from the sheet, as an event, at the next start and from the server.
- **"No answer" is not "no".** Such a purchase stays *inconclusive*. Nothing repeats it, and before a person can, the store is asked.
- **An empty list takes nothing away.** Offline, StoreKit answers with one and reports no error. Access ends with its date, a refund, or a
  server's word.
- **Waiting locks nothing.** When a parent declines, Apple says nothing at all.
- **Play pays back what nobody acknowledges in three days**, or in half of a prepaid plan shorter than a week. It is told until it has heard.
- **A refund of a part of the price takes nothing back.** Neither store says what should follow, so it is yours to say:
  `[store] partial_refund = "keep_all"` (without the line), `"take_share"` of what is counted, or `"end_access"`.

## Where the stores differ

| | App Store | Google Play |
|---|---|---|
| How many | `Order::quantity` | the customer chooses, up to ten |
| Offers | the introductory one applies by itself; others need your server's signature | `OfferChoice::Play(token)`; Scion never picks between two prices |
| Another plan | buy it: Apple moves them inside the group | `Order::replaces(old, Move::…)` |
| Waiting | no transaction until it is approved | a purchase with a token, and it can last days |
| Until when | the phone knows | only a server knows; the phone opens for a week after Play last listed it |
| Grace and retry | the phone knows | only a server can tell them from a pause |
| A refund | an event; **of a finished consumable the phone hears nothing** | the phone hears nothing |
| Ask for a refund, enter a code | `request_refund`, `redeem_code` | *unsupported* |

So without a server an app learns of some refunds late or never. `AppStore::over` and `Play::over` reach what only one of them has.

## A server

`scion-store-server` has the other half: it checks what Apple signs against a pinned root, reads Google's answers, writes each purchase
down once, and answers `POST /store/purchases`, `/store/apple` and `/store/play`. It opens no socket and brings no HTTP client.

```sh
cargo run -p scion-store-server --example server     # http://127.0.0.1:8787, for development
```

In the app: `Setup { server: Some(Rc::new(HttpServer::new("https://…/store/purchases", session_headers))), ..Setup::default() }`. The app then finishes a
purchase only after the server has it, and the server counts the coins.

**The In-App Purchase key, Google's service account and Stripe's secret key belong to the server.** Nothing of the app needs them.

## Tests without money

| | Proves | Needs |
|---|---|---|
| `FakeStore`, in every debug build | your app: buy, wait, lose the answer, renew, refund, a month with `advance_clock`. `fake.faults()` lists what would have cost somebody money | nothing |
| `scion verify --all-screens` with a route for each state, as `examples/store-paywall` has them | that no price is cut | nothing |
| `cargo test -p scion-plugin-storekit2 --test apple_storekit -- --ignored` | the Swift against Apple's own StoreKit code | Xcode, macOS 15 |
| `cargo test -p store-paywall --test catalyst -- --ignored` | the whole app against it, as a Mac Catalyst app | the same |
| `cargo test -p scion-plugin-play-billing --test jvm -- --ignored` | the Java against the real library | a JDK, an Android platform |

A purchase that no test has scripted ends as *not executed* and never as bought. `scion check` refuses a release with the fake store (SCION031).

## Before the first sale

`scion doctor` says what it can see. These need your account, and no tool does them for you:

1. **App Store Connect:** sign the Paid Apps agreement and give bank and tax details. Make an explicit App ID with In-App Purchase. Create each
   product with a price and a name; one can take an hour to appear. Send the first of each kind to review **together with** an app version.
2. **Play Console:** set up a payments profile. Upload one build with the library to any track, or no product can be made. Create the products,
   and the base plans that `scion.toml` names.
3. **A server:** in App Store Connect its address for notifications, version 2, production and sandbox. In Play Console a Pub/Sub topic, with "all
   one-time products" chosen.
4. **One pass with a tester's account** on a phone, on each store: buy, cancel, renew, refund, restore. It costs nothing.

## Not for everything

- **Goods and services used outside the app** (shipped goods, food, tickets, rides) must not go through the stores. `scion-plugin-stripe` pays them
  on Stripe's own page, without an SDK or a key in the app. The page's return proves nothing; your server hears of the payment.
- **Everything used inside the app must** (App Store 3.1.1, Play's payments policy). A licence key or a card for a feature gets the app rejected. On the
  United States storefront an app may also link to another way to pay; elsewhere only with Apple's entitlement.
- **RevenueCat** (`scion plugin add revenuecat`) keeps the books of both stores behind the same API: `Setup { shop: Some(Rc::new(RevenueCat::new(key, None))), .. }`. Its SDK
  finishes purchases itself. Worth it for two stores and no server; it costs a share of the revenue, and another company is in the path.
