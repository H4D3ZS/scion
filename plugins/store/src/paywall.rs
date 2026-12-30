//! A paywall that has every state a purchase can be in.
//!
//! [`paywall_state`] says which one it is, from what the store knows, and [`Paywall`] draws it. An app that draws its own
//! keeps the first: what is easy to forget is in there.

use std::rc::Rc;

use scion_core::{Align, ContainerKind, Dimension, NodeBuilder, UiContext};
use scion_store_contract::access::{Access, Entitlement, Without};
use scion_store_contract::catalog::Line;
use scion_store_contract::claim::Refusal;
use scion_store_contract::{Offer, OfferKind, Payment, Period, Product, ProductId, ProductKind, Shop as Which, Unit};
use scion::scion_ui::components::{Button, ButtonVariant, StatusBanner, card, empty_state, skeleton};
use scion::scion_ui::fit::{Fit, in_room, title_that_fits};
use scion::scion_ui::theme::Theme;
use scion::scion_ui::typography::{TextStyle, Typography};

use crate::engine::{Bought, Said, Store, Window, on_sale};
use crate::error::Why;
use crate::ledger::Open;
use crate::shop::{OfferChoice, Order};

/// Something to tell the customer above the prices. None of them takes a button away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Somebody has to approve it, or pay the cash. It can come at any time, or never.
    Waiting(ProductId),
    /// Nobody knows whether it was bought. A tap asks first and buys second.
    Unclear(ProductId),
    /// The store took it, and the app's server has not answered yet.
    Confirming,
    /// It ended.
    Expired,
    /// A payment failed. The customer repairs that in the store, and buys nothing new.
    Unpaid,
    /// The store said no, and nothing was charged.
    Refused,
    /// It was bought by another account of this app, which has to sign in.
    OtherAccount,
    /// The store took it, and it could not be confirmed or written down. It may have been charged, and it comes again.
    Unconfirmed,
    /// There was nothing to restore.
    NothingToRestore,
    /// Restoring did not work.
    NotRestored,
    /// What is counted was bought: thank you.
    Thanks,
}

/// Which paywall to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaywallState {
    /// The store was asked and has not answered.
    Loading,
    /// It has none of the products. **That can also be a missing connection**, for which Apple has no error.
    Empty,
    /// There is no connection.
    Offline,
    /// Nothing can be sold here: this device may not buy, or there is no store. Say so and show no prices.
    Closed,
    /// These are for sale.
    Selling {
        /// In the order of `scion.toml`.
        products: Vec<Product>,
        /// Something to say first.
        note: Option<Note>,
    },
    /// They have it.
    Bought {
        /// How, and until when.
        entitlement: Entitlement,
        /// Whether it is a subscription, which can be changed and stopped.
        is_subscription: bool,
    },
}

/// The paywall for `name`, such as `pro`. It reads signals, so call it in a `reactive` or `keyed` closure.
#[must_use]
pub fn paywall_state(store: &Store, name: &str) -> PaywallState {
    let entitlement = store.entitlement(name);
    if entitlement.access.is_open() {
        let kind = entitlement.product.as_ref().and_then(|product| store.catalog().get(product.as_str())).map(|line| line.kind);
        return PaywallState::Bought { entitlement, is_subscription: kind == Some(ProductKind::Subscription) };
    }
    let said = store.said();
    let refused = match &said {
        Some(Said::Purchase(_, Err(error))) => Some(&error.why),
        _ => None,
    };
    if refused == Some(&Why::PaymentsRestricted) {
        return PaywallState::Closed;
    }
    let shelf = match store.window() {
        Window::Loading => return PaywallState::Loading,
        Window::Closed(error) if matches!(error.why, Why::Offline | Why::NoAnswer) => return PaywallState::Offline,
        Window::Closed(_) => return PaywallState::Closed,
        Window::Open(shelf) => shelf,
    };
    let products = on_sale(store, &shelf, name);
    if products.is_empty() {
        return PaywallState::Empty;
    }
    let open = products.iter().find_map(|product| {
        Some(match store.is_open(&product.id)? {
            Open::Waiting => Note::Waiting(product.id.clone()),
            Open::NoAnswer => Note::Unclear(product.id.clone()),
        })
    });
    // What was said about something else is not said here.
    let ours = |product: &ProductId| products.iter().find(|ours| ours.id == *product);
    let after_a_tap = match (&said, refused) {
        (Some(Said::Purchase(product, _)), _) if ours(product).is_none() => None,
        (Some(Said::Purchase(_, Ok(Bought::Confirming))), _) => Some(Note::Confirming),
        // Everything else that was bought is open, and this is not where they would read of it. If it is not open any
        // more, that is what they have to know.
        (Some(Said::Purchase(product, Ok(Bought::Given))), _) => {
            ours(product).filter(|product| product.kind == ProductKind::Consumable).map(|_| Note::Thanks)
        }
        // They closed the sheet themselves, or it waits, which is said above.
        (_, Some(Why::Refused(Refusal::BelongsToAnotherAccount))) => Some(Note::OtherAccount),
        (_, Some(Why::Cancelled | Why::Busy | Why::Waiting | Why::NoAnswer | Why::UnknownAnswer(_))) => None,
        (_, Some(Why::Verification(_) | Why::Refused(_) | Why::NotStored | Why::NotInCatalog)) => Some(Note::Unconfirmed),
        (_, Some(_)) => Some(Note::Refused),
        (Some(Said::Restore(Ok(0))), _) => Some(Note::NothingToRestore),
        (Some(Said::Restore(Err(error))), _) => match error.why {
            Why::Cancelled => None,
            Why::Refused(Refusal::BelongsToAnotherAccount) => Some(Note::OtherAccount),
            Why::Refused(_) | Why::Verification(_) | Why::NotStored | Why::NotInCatalog => Some(Note::Unconfirmed),
            _ => Some(Note::NotRestored),
        },
        _ => None,
    };
    let from_before = match entitlement.access {
        Access::None(Without::Expired | Without::Paused) => Some(Note::Expired),
        Access::None(Without::Unpaid) => Some(Note::Unpaid),
        _ => None,
    };
    PaywallState::Selling { products, note: open.or(after_a_tap).or(from_before) }
}

/// The offer that a tap buys with, if there is one for this customer.
///
/// Apple applies the introductory one by itself, to new customers. At Play it is the one that `scion.toml` names with
/// `offer=`, whenever Play lists it. **No other one is taken**: Play leaves out what is not for this customer only for offers
/// to new customers and for upgrades. One that the app has to decide about comes for everybody, and looks the same.
#[must_use]
pub fn offer_of<'a>(product: &'a Product, line: &Line, shop: Which) -> Option<&'a Offer> {
    let terms = product.terms.as_ref()?;
    let mut offers = terms.offers.iter().filter(|offer| offer.kind == OfferKind::Introductory);
    match shop {
        Which::Play => offers.find(|offer| line.offer.is_some() && offer.id == line.offer),
        Which::AppStore if terms.is_new_customer == Some(true) => offers.next(),
        Which::AppStore => None,
    }
}

type Say<A, B> = Rc<dyn Fn(A, B) -> String>;
type Tell<A> = Rc<dyn Fn(&str, A) -> String>;
type TellOffer = Rc<dyn Fn(&Offer, &str) -> String>;

/// Everything the paywall says, for an app in another language. Prices, names and descriptions come from the store, in
/// the language of the account.
#[derive(Clone)]
pub struct Words {
    /// Restores purchases. Apple wants a button for it.
    pub restore: String,
    /// Loads the products again.
    pub try_again: String,
    /// Opens the store's page for the subscription.
    pub manage: String,
    /// On the button for a subscription.
    pub subscribe: String,
    /// On the button for everything else.
    pub buy: String,
    /// They have it.
    pub bought: String,
    /// Each note as a sentence.
    pub note: Rc<dyn Fn(&Note) -> String>,
    /// Title and sentence of [`PaywallState::Empty`].
    pub empty: (String, String),
    /// Title and sentence of [`PaywallState::Offline`].
    pub offline: (String, String),
    /// Title and sentence of [`PaywallState::Closed`].
    pub closed: (String, String),
    /// `$4.99 a month`, from the price of the store and a period.
    pub each: Tell<Period>,
    /// What an offer costs before the ordinary price begins, from the text of that price.
    pub offer: TellOffer,
    /// Until when, from milliseconds since 1970 and whether it renews.
    pub until: Say<u64, Option<bool>>,
    /// A payment failed and there is time to repair it.
    pub grace: String,
}

impl Default for Words {
    fn default() -> Self {
        let text = str::to_owned;
        Self {
            restore: text("Restore purchases"),
            try_again: text("Try again"),
            // Short, because a button cannot break a word, at any size of type.
            manage: text("Manage plan"),
            subscribe: text("Subscribe"),
            buy: text("Buy"),
            bought: text("It is yours"),
            note: Rc::new(|note| {
                let said = match note {
                    Note::Waiting(_) => "Waiting for approval. You can go on, and it opens as soon as the answer comes.",
                    Note::Unclear(_) => "We could not confirm your last purchase. You have not lost anything: tap again and we check before anything is charged.",
                    Note::Confirming => "Thank you. We are confirming your purchase.",
                    Note::Expired => "Your access has ended. Choose a plan to go on.",
                    Note::Unpaid => "Your last payment did not go through. Update your payment method in the store to go on.",
                    Note::Refused => "The purchase did not go through. You were not charged.",
                    Note::OtherAccount => "This was bought by another account of this app. Sign in with that one, or contact us.",
                    Note::Unconfirmed => "We could not confirm your purchase yet. If you were charged, it is not lost: open the app again later, or contact us.",
                    Note::NothingToRestore => "There is nothing to restore for this account.",
                    Note::NotRestored => "Your purchases could not be restored. Please try again.",
                    Note::Thanks => "Thank you. Your purchase is here.",
                };
                said.to_owned()
            }),
            empty: (text("Nothing to buy right now"), text("The store did not send any products. Check your connection and try again.")),
            offline: (text("You are offline"), text("Connect to see the prices. What you have bought stays yours.")),
            closed: (text("Purchases are not available"), text("This device cannot make purchases.")),
            each: Rc::new(|price, period| format!("{price} {}", each(period))),
            offer: Rc::new(offered),
            until: Rc::new(|at, renews| match renews {
                Some(true) => format!("Renews on {}", day(at)),
                _ => format!("Until {}", day(at)),
            }),
            grace: text("Your last payment did not go through. Update your payment method to keep your access."),
        }
    }
}

const fn unit(unit: Unit) -> &'static str {
    match unit {
        Unit::Day => "day",
        Unit::Week => "week",
        Unit::Month => "month",
        Unit::Year => "year",
    }
}

fn length(period: Period) -> String {
    format!("{} {}{}", period.count, unit(period.unit), if period.count == 1 { "" } else { "s" })
}

fn each(period: Period) -> String {
    if period.count == 1 { format!("a {}", unit(period.unit)) } else { format!("every {}", length(period)) }
}

fn offered(offer: &Offer, then: &str) -> String {
    let Some(first) = offer.phases.first() else { return then.to_owned() };
    let whole = Period::new(first.period.count * first.times.unwrap_or(1).max(1), first.period.unit);
    match first.payment {
        Payment::FreeTrial => format!("{} free, then {then}", length(whole)),
        Payment::UpFront => format!("{} for {}, then {then}", first.price.display, length(whole)),
        Payment::EachPeriod => format!("{} {} for {}, then {then}", first.price.display, each(first.period), length(whole)),
    }
}

/// `30 December 2026`, in UTC.
fn day(at: u64) -> String {
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    // Counted from a March, so that the day that is there only sometimes is the last one of a year.
    let days = at / 86_400_000 + 719_468;
    let (era, of_era) = (days / 146_097, days % 146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 { (month + 2, 0) } else { (month - 10, 1) };
    format!("{day} {} {}", MONTHS[usize::try_from(month).unwrap_or(0) % 12], era * 400 + year + next)
}

type Links = Vec<(String, Rc<dyn Fn()>)>;

/// The screen that sells `name`.
///
/// ```
/// use scion_core::Runtime;
/// use scion_plugin_store::{Paywall, Store};
/// use scion::theme::Theme;
///
/// fn build_app(rt: &mut Runtime) {
///     rt.build(|cx| {
///         // include_str!("../scion.toml")
///         let store = Store::selling(cx, "[store.products]\npro_monthly = \"subscription pro P1M\"\n");
///         Paywall::new("pro", Theme::light())
///             .title("Everything in Pro")
///             .feature("Unlimited projects")
///             .link("Terms", || { /* open them */ })
///             .mount(cx, &store);
///     });
/// }
/// # build_app(&mut Runtime::new());
/// ```
pub struct Paywall {
    name: String,
    theme: Theme,
    title: Option<String>,
    features: Vec<String>,
    links: Links,
    words: Words,
}

impl Paywall {
    /// For everything in `[store.products]` that opens `name`, or is counted as it.
    #[must_use]
    pub fn new(name: impl Into<String>, theme: Theme) -> Self {
        Self { name: name.into(), theme, title: None, features: Vec::new(), links: Vec::new(), words: Words::default() }
    }

    /// The headline.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// One thing they get. Apple asks an app to say it before the price.
    #[must_use]
    pub fn feature(mut self, feature: impl Into<String>) -> Self {
        self.features.push(feature.into());
        self
    }

    /// A link below the prices. **Apple asks for the terms and the privacy policy** beside a subscription.
    #[must_use]
    pub fn link(mut self, label: impl Into<String>, open: impl Fn() + 'static) -> Self {
        self.links.push((label.into(), Rc::new(open)));
        self
    }

    /// In other words.
    #[must_use]
    pub fn words(mut self, words: Words) -> Self {
        self.words = words;
        self
    }

    /// Builds it. It changes by itself with what the store knows.
    pub fn mount<'a>(self, cx: &'a mut UiContext<'_>, store: &Store) -> NodeBuilder<'a> {
        let theme = self.theme;
        let (store, name) = (store.clone(), self.name.clone());
        let paywall = Rc::new(self);
        cx.vstack(move |cx| {
            if let Some(title) = &paywall.title {
                let style = title_that_fits(cx.viewport(), TextStyle::headline(theme), title);
                cx.text(title.clone()).text_style(style).width(Dimension::Percent(100.0));
            }
            for feature in &paywall.features {
                cx.text(format!("✓  {feature}")).text_style(TextStyle::body(theme)).width(Dimension::Percent(100.0));
            }
            let (known, shown) = (store.clone(), Rc::clone(&paywall));
            cx.keyed(ContainerKind::VStack, move || vec![paywall_state(&known, &name)], move |cx, state: &PaywallState| shown.state(cx, &store, state))
                .width(Dimension::Percent(100.0));
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
    }

    fn state<'b>(&self, cx: &'b mut UiContext<'_>, store: &Store, state: &PaywallState) -> NodeBuilder<'b> {
        let (theme, words) = (self.theme, &self.words);
        match state {
            PaywallState::Loading => cx
                .vstack(|cx| {
                    for _ in 0..2 {
                        skeleton(cx, Dimension::Percent(100.0), 96.0, theme);
                    }
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0)),
            PaywallState::Empty => self.message(cx, store, "cart", &words.empty, true),
            PaywallState::Offline => self.message(cx, store, "wifi.slash", &words.offline, true),
            PaywallState::Closed => self.message(cx, store, "lock", &words.closed, false),
            PaywallState::Bought { entitlement, is_subscription } => self.bought(cx, store, entitlement, *is_subscription),
            PaywallState::Selling { products, note } => self.selling(cx, store, products, note.as_ref()),
        }
    }

    fn message<'b>(&self, cx: &'b mut UiContext<'_>, store: &Store, icon: &str, (title, text): &(String, String), again: bool) -> NodeBuilder<'b> {
        let (theme, label, store) = (self.theme, self.words.try_again.clone(), store.clone());
        empty_state(cx, icon, title.clone(), text.clone(), theme, move |cx| {
            if again {
                Button::new(label, theme).variant(ButtonVariant::Secondary).mount(cx, move || store.reload()).test_id("paywall.again");
            }
        })
    }

    fn bought<'b>(&self, cx: &'b mut UiContext<'_>, store: &Store, entitlement: &Entitlement, is_subscription: bool) -> NodeBuilder<'b> {
        let (theme, words, store, entitlement) = (self.theme, self.words.clone(), store.clone(), entitlement.clone());
        cx.vstack(move |cx| {
            match entitlement.access {
                Access::Grace { .. } => StatusBanner::warning(words.grace.clone(), theme).mount(cx),
                // In one sentence: the title of a banner is in its accent color, which is too pale on green for WCAG AA.
                Access::Active { until: Some(until) } => StatusBanner::success(format!("{}. {}.", words.bought, (words.until)(until, entitlement.renews)), theme).mount(cx),
                _ => StatusBanner::success(words.bought.clone(), theme).mount(cx),
            };
            if is_subscription {
                let product = entitlement.product;
                Button::new(words.manage.clone(), theme).variant(ButtonVariant::Secondary).mount(cx, move || store.manage(product.as_ref())).test_id("paywall.manage");
            }
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
    }

    fn selling<'b>(&self, cx: &'b mut UiContext<'_>, store: &Store, products: &[Product], note: Option<&Note>) -> NodeBuilder<'b> {
        let (theme, words, links) = (self.theme, self.words.clone(), self.links.clone());
        let (store, products, note) = (store.clone(), products.to_vec(), note.cloned());
        cx.vstack(move |cx| {
            if let Some(note) = &note {
                tell(cx, &store, &words, note, theme);
            }
            let open = store.clone();
            // Only while a sheet is open. A purchase that waits for somebody locks nothing.
            let is_buying = cx.use_derived(move || open.buying().is_some());
            for product in products {
                let offer = store.catalog().get(product.id.as_str()).and_then(|line| offer_of(&product, line, store.shop())).cloned();
                let price = product.terms.as_ref().map_or_else(|| product.price.display.clone(), |terms| (words.each)(&product.price.display, terms.period));
                let price = offer.as_ref().map_or_else(|| price.clone(), |offer| (words.offer)(offer, &price));
                let verb = if product.kind == ProductKind::Subscription { &words.subscribe } else { &words.buy };
                let (verb, label) = (verb.clone(), format!("{verb}, {}, {price}", product.name));
                let mut order = Order::new(product.id.clone());
                if let Some(token) = offer.and_then(|offer| offer.token) {
                    order = order.offer(OfferChoice::Play(token));
                }
                let (buys, id) = (store.clone(), format!("paywall.buy.{}", product.id));
                let room = Fit::of(cx.viewport()).in_card(theme).room();
                card(cx, theme, move |cx| {
                    in_room(cx, room, |cx| {
                        // The words are the store's, in the language of the account, and some are long.
                        for (text, style) in [(product.name, TextStyle::title(theme)), (price, TextStyle::body(theme)), (product.description, TextStyle::caption(theme))] {
                            if !text.is_empty() {
                                let style = title_that_fits(cx.viewport(), style, &text);
                                cx.text(text).text_style(style).width(Dimension::Percent(100.0));
                            }
                        }
                        Button::new(verb, theme).disabled(is_buying).mount(cx, move || buys.buy(order.clone())).a11y_label(label).test_id(id);
                    });
                });
            }
            let restores = store.clone();
            Button::new(words.restore.clone(), theme).variant(ButtonVariant::Ghost).mount(cx, move || restores.restore()).test_id("paywall.restore");
            for (label, open) in links {
                Button::new(label, theme).variant(ButtonVariant::Ghost).mount(cx, move || open());
            }
        })
        .align_items(Align::Stretch)
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
    }
}

fn tell(cx: &mut UiContext<'_>, store: &Store, words: &Words, note: &Note, theme: Theme) {
    let text = (words.note)(note);
    let store = store.clone();
    match note {
        // It can wait for ever, so they can stop to hear of it.
        Note::Waiting(product) => {
            let product = product.clone();
            StatusBanner::info(text, theme).mount_dismissible(cx, move || store.dismiss(&product)).test_id("paywall.waiting");
        }
        Note::Unclear(_) | Note::Expired | Note::NothingToRestore | Note::Confirming => {
            StatusBanner::info(text, theme).mount(cx);
        }
        Note::Thanks => {
            StatusBanner::success(text, theme).mount(cx);
        }
        Note::Refused | Note::Unconfirmed | Note::OtherAccount | Note::NotRestored => {
            StatusBanner::danger(text, theme).mount(cx);
        }
        Note::Unpaid => {
            StatusBanner::warning(text, theme).mount(cx);
            Button::new(words.manage.clone(), theme).mount(cx, move || store.manage(None)).test_id("paywall.manage");
        }
    }
}

/// The paywall for `name` with nothing said about it. See [`Paywall`] for the rest.
pub fn paywall<'a>(cx: &'a mut UiContext<'_>, store: &Store, name: &str, theme: Theme) -> NodeBuilder<'a> {
    Paywall::new(name, theme).mount(cx, store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_store_contract::catalog::Catalog;
    use scion_store_contract::{Phase, Price, Terms};

    #[test]
    fn the_calendar_is_the_calendar() {
        for (at, text) in [(0, "1 January 1970"), (951_825_600_000, "29 February 2000"), (1_798_600_000_000, "30 December 2026"), (1_835_481_599_999, "29 February 2028")] {
            assert_eq!(day(at), text);
        }
    }

    /// Play lists an offer that the app has to decide about to everybody.
    #[test]
    fn an_offer_of_play_is_taken_only_by_its_name() {
        let price = Price::from_micros("$4.99", 4_990_000, "USD");
        let offer = |id: Option<&str>| Offer {
            id: id.map(str::to_owned),
            base_plan: Some("monthly".into()),
            token: Some(format!("token {id:?}")),
            kind: if id.is_some() { OfferKind::Introductory } else { OfferKind::BasePlan },
            phases: vec![],
        };
        let terms = Terms { group: "pro".into(), period: Period::new(1, Unit::Month), offers: vec![offer(Some("students")), offer(Some("trial")), offer(None)], is_new_customer: None };
        let product = Product { id: "pro".into(), kind: ProductKind::Subscription, name: String::new(), description: String::new(), price, is_family_shareable: false, terms: Some(terms) };
        let id = |line: &str| {
            let catalog = Catalog::read(&format!("[store.products]\npro = \"subscription pro P1M play=pro/monthly {line}\"\n")).unwrap();
            offer_of(&product, &catalog.lines()[0], Which::Play).and_then(|offer| offer.id.clone())
        };
        assert_eq!((id(""), id("offer=trial"), id("offer=over")), (None, Some("trial".to_owned()), None));
    }

    #[test]
    fn an_offer_says_what_comes_after_it() {
        let offer = |payment, times, period| {
            let price = Price::from_micros("$1.99", 1_990_000, "USD");
            Offer { id: None, base_plan: None, token: None, kind: OfferKind::Introductory, phases: vec![Phase { price, period, times, payment }] }
        };
        let month = Period::new(1, Unit::Month);
        let then = "$4.99 a month";
        assert_eq!(offered(&offer(Payment::FreeTrial, Some(1), Period::new(1, Unit::Week)), then), "1 week free, then $4.99 a month");
        assert_eq!(offered(&offer(Payment::EachPeriod, Some(3), month), then), "$1.99 a month for 3 months, then $4.99 a month");
        assert_eq!(offered(&offer(Payment::UpFront, Some(1), Period::new(6, Unit::Month)), then), "$1.99 for 6 months, then $4.99 a month");
        assert_eq!(each(Period::new(3, Unit::Month)), "every 3 months");
    }
}
