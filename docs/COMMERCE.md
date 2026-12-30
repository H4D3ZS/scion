# Selling: purchases, subscriptions and what they open

> **Not ready to sell, 31 December 2026.** A second independent reading found that a purchase does not yet belong reliably to the account that paid for it: when a second account uses the same Apple ID or the same phone, the wrong one can have
> the subscription. It is being corrected, and this note goes when a reader has said yes. Use it with the fake store until then.

One Rust API over StoreKit 2 and Google Play Billing 9, a paywall in every state, and a fake store for tests. **No purchase has been made in a real store yet**: "Before the first sale" says
what that takes. An independent reading found 28 faults, and [what became of each](evidence/framework-10/commerce-review.md) is on record.

## In an app

```sh
scion plugin add store
```

```toml
# scion.toml: the app, its server and `scion check` read these lines
[store.products]
pro_monthly = "subscription pro P1M play=pro/monthly"   # opens `pro`; a base plan of the product `pro` at Play
pro_yearly  = "subscription pro P1Y play=pro/yearly offer=trial"   # and an offer of Play that everybody may have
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
| How many are left? | `store.balance("coins")` |
| Take five | `store.spend("coins", 5, \|end\| ..)`. **Give what they are for when `end` is `Ok(true)`**, and not before |
| Buy, restore | `store.buy("pro_monthly")`, `store.restore()`: from a tap |
| Another plan | `store.change_plan("pro_yearly", Move::WithTime)`, or `store.manage(None)` for the store's own page |
| What came of it? | `store.said()` |
| Your own words and features | `Paywall::new("pro", theme).title(..).feature(..).link("Terms", ..).words(..)` |
| Your own paywall | `paywall_state(&store, "pro")`: `Loading`, `Empty`, `Offline`, `Closed`, `Selling { note }`, `Bought` |

**An app with accounts** names them, so that what one bought is not the next one's: `Setup { account: Account::issued(uuid), .. }` when it opens, and
`store.sign_in(..)` together with every change of the session. Each account has a book of its own; the first that signs in gets what was bought
before anybody had. The UUID is one that your server gave the account, or `Account::derived(app, user_id)`. Never an email address.

Apple wants a restore button, the terms and the privacy policy beside a subscription. The first is there; give the other two as links.

## What it does with money, so that you need not

- **Gives, writes down, and only then finishes.** What finishes a purchase can only be made by the book, after it was saved.
- **Gives once.** The same purchase comes from the sheet, as an event, at the next start and from the server.
- **"No answer" is not "no".** Such a purchase stays *inconclusive*. Nothing repeats it, and before a person can, the store is asked.
- **Nobody reads what nobody knows.** "Nothing to restore" is said when the store and the server have said so, and not when one of them was away.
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
| Offers | the introductory one applies by itself; others need your server's signature | the paywall sells with the one that `offer=` names, if Play lists it, and else at the ordinary price. **Play lists offers with "developer determined" eligibility to everybody**, so name only one that everybody may have, and give the others with `OfferChoice::Play(token)` |
| Another plan | `change_plan`: Apple moves them inside the group by itself | `change_plan`: it tells Play which plan is left. Buying a second product beside it is refused, because both would be paid |
| Waiting | no transaction until it is approved | a purchase with a token, and it can last days |
| Until when | the phone knows | only a server knows; the phone opens for a week after Play last listed it |
| Grace and retry | the phone knows | only a server can tell them from a pause |
| A refund | an event while the app is open; at every start the history is asked for what was taken back. Apple says that finished consumables are in it; Xcode's test world does not show them | the phone hears nothing |
| Ask for a refund, enter a code | `request_refund`, `redeem_code` | *unsupported* |

So without a server an app at Play never learns of a refund, and a phone that is new has no coins: what is counted is in the app's own book, on that phone. `AppStore::over` and `Play::over` reach what only one of them has.

## A server

`scion-store-server` has the other half: it checks what Apple signs against a pinned root, reads Google's answers, writes each purchase
down once, and answers `POST /store/account`, `/store/apple` and `/store/play`. It opens no socket and brings no HTTP client.

```sh
cargo run -p scion-store-server --example server     # http://127.0.0.1:8787, for development
```

In the app: `Setup { server: Some(Rc::new(HttpServer::new("https://…/store/account", session_headers))), account, ..Setup::default() }`.

**The app asks one question, and every answer is everything that the account has.** It asks when it starts, when somebody comes back, on
"restore", for each purchase and for each spending. So a new phone has the coins, a refund that only Google told the server closes the door, and what
was bought on an iPhone opens on Android. The answer names what the server has, and a purchase is finished only when its name is there:

| The server | The app |
|---|---|
| 200, and names the purchase | gives it and finishes it with the store |
| 200 without the name, 401, 503, nothing, a page of the hotel's Wi-Fi | keeps it unfinished and asks again. An unlock that Apple signed is open meanwhile |
| 409, 422 with a reason | gives nothing, finishes nothing, and closes what was open meanwhile |

- **The server counts the coins.** `spend` goes to it, once for each spending however often it is asked. Without a connection nothing is spent.
- **Bring a new product to the server first,** and leave an old one in its `scion.toml` for as long as anybody has it. The server answers 503 to a purchase it cannot
  read. Apple gives up after five tries in three days, and Play pays back what is not acknowledged in three.
- **After a backup** the phones hand in again what the server lost, the last 16 consumables and spendings of each account on each phone, and everything the stores
  still list. For the rest ask Apple for the history of its notifications and give each to `Desk::take`.
- **`Book::matters` waits for a person.** A parent who took back the consent to a child's use of the app, and Apple's question about a refund, which wants
  an answer in twelve hours. Nothing is closed by itself.
- **Turn on authentication for the Pub/Sub push** and check the token in `Authorization`: Google's signature, the audience, and the service account's `email`. A forged push gives
  nothing here, and each one costs a question to Google.
- **What costs you something is given by the server,** in one transaction with `Book::spend` or after `Book::entitlement` for `Environment::Production`. What a phone says about itself can
  be changed by who holds it.

**The In-App Purchase key, Google's service account and Stripe's secret key belong to the server.** Nothing of the app needs them.

## Tests without money

| | Proves | Needs |
|---|---|---|
| `FakeStore`, in every debug build. `signed_by` has your real server check its purchases, as `plugins/store/tests/joined.rs` does | your app: buy, wait, lose the answer, renew, refund, a month with `advance_clock`. `fake.faults()` lists what would have cost somebody money | nothing |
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
