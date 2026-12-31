### Sell inside the app: a paywall, subscriptions, unlocks, restore purchases

`scion plugin add store` puts both stores, a paywall in every state and a fake store for tests behind one API.

> No purchase has been made in a real store yet, and a purchase does not yet belong reliably to the account that paid when two accounts share
> a phone or an Apple ID. Build and test with the fake store; read `docs/COMMERCE.md` of Scion before you sell.

What is sold stands in `scion.toml`; the app, its server and `scion check` read the same lines:

```toml
[store.products]
pro_monthly = "subscription pro P1M play=pro/monthly"   # opens `pro`; a base plan of the product `pro` at Play
pro_yearly  = "subscription pro P1Y play=pro/yearly"
lifetime    = "unlock pro"
coins_100   = "consumable coins 100"                    # adds 100 to `coins`
```

```rust,ignore
use scion::prelude::*;
use scion_plugin_store::{Paywall, Store};

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        // Once, at the top, and not in the paywall: a purchase of yesterday arrives when the app starts.
        let store = Store::selling(cx, include_str!("../scion.toml"));
        PageScaffold::new(theme).mount(cx, move |cx| {
            Paywall::new("pro", theme)
                .title("Free delivery on every order")
                .link("Terms", || { /* sdk::browser::open("https://example.com/terms", BrowserOptions::default()) */ })
                .link("Privacy", || { /* the same */ })
                .mount(cx, &store);
        });
    });
}
```

- `Store` is cloned, not copied: `let store = store.clone();` before a closure that runs again, such as the one of a route.
- The paywall has the plans with the store's prices, the button and **restore**. Apple wants the terms and the privacy policy beside a subscription.
- May they in? `store.has("pro")`. How many are left? `store.balance("coins")`, and `store.spend("coins", 5, |end| ..)`: give what they are
  for when `end` is `Ok(true)`, and not before. Your own paywall: `paywall_state(&store, "pro")`, `store.buy(..)`, `store.restore()`.
- **"No answer" is not "no".** Such a purchase stays *inconclusive*, and nothing buys it again by itself.
- A screen in a crate of its own takes `scion-plugin-store.workspace = true` in its `Cargo.toml`, and `&Store` as an argument.
- **Store rule: what is used inside the app** (a feature, content, credits, a digital subscription) must be sold this way (App Store guideline
  3.1.1; Google Play's payments policy), and not by card. Goods and services used outside the app must not. Some countries allow a link to
  another way to pay: read the store's current rules.
