//! Whether somebody has something, from everything that is known about their purchases.
//!
//! [`Facts`] keeps one [`Fact`] for each line of purchases. A fact changes when somebody says something newer
//! about that line, and never because nobody mentioned it: a store that answers with an empty list has said
//! nothing, and [`Facts`] has no function to tell it so. What a fact gives ends with its own date.

use serde::{Deserialize, Serialize};

use crate::{Loss, Ownership, ProductId, ProductKind, Purchase, PurchaseId, Share, Shop, Stage};

/// How a purchase stands with its store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// It is paid. A subscription that was cancelled is still this until its date: taking it away early
    /// breaks Play's rules, and Apple's.
    Active,
    /// A payment failed and the store gives time. **It still opens everything.**
    Grace,
    /// A payment failed and the store goes on trying. It opens nothing.
    Retry,
    /// Play's hold, after grace.
    OnHold,
    /// The customer paused it. Only Play has that.
    Paused,
    /// It ended.
    Expired,
    /// It was taken back.
    Revoked,
    /// The store said a word this version does not know. It changes nothing that was known before.
    Unknown,
}

/// Who said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The store, on this phone.
    Device,
    /// The app's server.
    Server,
}

/// What a refund of a part of the price does. **Neither store says what should follow**, so the app decides,
/// and has to have decided before it is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartialRefund {
    /// Nothing is taken back.
    #[default]
    KeepAll,
    /// Of what is counted the refunded share is taken back, rounded in the customer's favour. Access stays.
    TakeShare,
    /// It counts as a whole refund.
    EndAccess,
}

/// For how long a subscription without a date is good after the store listed it: a week without a connection. Play
/// tells a phone that somebody has one, and not until when.
pub const SEEN_MS: u64 = 7 * 86_400_000;

/// The newest that is known about one line of purchases.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// Where it was bought.
    pub shop: Shop,
    /// The first purchase of the line.
    pub line: PurchaseId,
    /// The purchase this is about.
    pub purchase: PurchaseId,
    /// What was bought.
    pub product: ProductId,
    /// How it stands.
    pub standing: Standing,
    /// When what it gives ends.
    pub until: Option<u64>,
    /// Whether it will renew, if anybody said so.
    pub renews: Option<bool>,
    /// How somebody came to have it.
    pub ownership: Ownership,
    /// When that purchase was made.
    pub bought_at: u64,
    /// When the store said so.
    pub said_at: u64,
    /// When this app heard it.
    pub heard_at: u64,
    /// From whom.
    pub source: Source,
}

impl Fact {
    /// What `purchase` says about `product`, heard at `now`. `None` for what gives no access of its own: a
    /// consumable, whose balance is counted, and a purchase nobody has paid yet.
    ///
    /// `lasts` is how long one period is, in milliseconds. It gives an end to what the store left without one:
    /// a pass, counted from the purchase, and a subscription of Play, counted from `now` each time it is seen and
    /// good for [`SEEN_MS`] at most. Without that a subscription that Play stopped to list would be open for ever,
    /// and a yearly one for up to a year after its end.
    #[must_use]
    pub fn of(purchase: &Purchase, product: &ProductId, kind: ProductKind, lasts: Option<u64>, partial: PartialRefund, now: u64) -> Option<Self> {
        if kind == ProductKind::Consumable || purchase.stage == Stage::Pending {
            return None;
        }
        let until = match (purchase.until, kind) {
            (Some(until), _) => Some(until),
            (None, ProductKind::Pass) => Some(purchase.bought_at.saturating_add(lasts?)),
            (None, ProductKind::Subscription) => Some(now.saturating_add(lasts?.min(SEEN_MS))),
            (None, _) => None,
        };
        let is_lost = purchase.taken.is_some_and(|taken| match (taken.loss, taken.share) {
            (Loss::Upgrade, _) => false,
            (_, Share::Whole) => true,
            (_, Share::Part(_) | Share::Items { .. }) => partial == PartialRefund::EndAccess,
        });
        let standing = match purchase.stage {
            _ if is_lost => Standing::Revoked,
            Stage::Suspended => Standing::OnHold,
            _ => Standing::Active,
        };
        Some(Self {
            shop: purchase.shop,
            line: purchase.line.clone(),
            purchase: purchase.id.clone(),
            product: product.clone(),
            standing,
            until,
            renews: None,
            ownership: purchase.ownership,
            bought_at: purchase.bought_at,
            said_at: purchase.signed_at,
            heard_at: now,
            source: Source::Device,
        })
    }

    /// Whether `self` and `other` are about the same thing. Apple moves a line from one product to another at an
    /// upgrade; one purchase at Play can hold several products side by side.
    fn is_about(&self, other: &Self) -> bool {
        self.shop == other.shop && self.line == other.line && (self.shop != Shop::Play || self.product == other.product)
    }

    /// Whether `new` says more than this.
    fn gives_way_to(&self, new: &Self) -> bool {
        if new.standing == Standing::Unknown {
            return false;
        }
        if self.standing == Standing::Unknown {
            return true;
        }
        if self.purchase != new.purchase {
            // A purchase from months ago can be handed over today, signed today.
            return new.bought_at >= self.bought_at;
        }
        // The phone lists what the server knows to be refunded, until it hears of it.
        let lifts = new.standing == Standing::Active && self.standing != Standing::Active;
        if self.source == Source::Server && new.source == Source::Device && (lifts || new.standing == self.standing) {
            return false;
        }
        new.said_at >= self.said_at
    }

    /// Whether it opens something at `now`.
    #[must_use]
    pub fn is_open(&self, now: u64) -> bool {
        self.access(now).is_open()
    }

    fn access(&self, now: u64) -> Access {
        let is_over = self.until.is_some_and(|until| until <= now);
        match self.standing {
            Standing::Active if !is_over => Access::Active { until: self.until },
            Standing::Grace if !is_over => Access::Grace { until: self.until },
            Standing::Unknown if !is_over => Access::Unknown,
            Standing::Grace | Standing::Retry | Standing::OnHold => Access::None(Without::Unpaid),
            Standing::Paused => Access::None(Without::Paused),
            Standing::Revoked => Access::None(Without::Revoked),
            Standing::Active | Standing::Expired | Standing::Unknown => Access::None(Without::Expired),
        }
    }
}

/// Why somebody has no access. It decides what to show them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Without {
    /// Nothing is known that would give it.
    Never,
    /// It was taken back.
    Revoked,
    /// It ended.
    Expired,
    /// The customer paused it.
    Paused,
    /// A payment failed. The customer can repair that, and buys nothing new.
    Unpaid,
}

/// Whether somebody has access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Yes, until then. Without a date: for good.
    Active {
        /// The end.
        until: Option<u64>,
    },
    /// Yes, and a payment has to be repaired before then.
    Grace {
        /// The end.
        until: Option<u64>,
    },
    /// The store said something this version does not know, and nothing was known before. Ask a server.
    Unknown,
    /// No.
    None(Without),
}

impl Access {
    /// Whether to open the door.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Active { .. } | Self::Grace { .. })
    }

    /// Any grant wins, the longer one over the shorter.
    fn rank(self) -> (u8, u64) {
        let end = |until: Option<u64>| until.unwrap_or(u64::MAX);
        match self {
            Self::Active { until } => (3, end(until)),
            Self::Grace { until } => (2, end(until)),
            Self::Unknown => (1, 0),
            Self::None(why) => (0, why as u64),
        }
    }
}

/// What an answer about access rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The app's server, at that time.
    Server {
        /// When.
        as_of: u64,
    },
    /// The store on this phone, since the app was opened.
    Device,
    /// What was known at that time. Nobody confirmed it since: say so where it matters.
    Cached {
        /// When.
        as_of: u64,
    },
    /// Nothing.
    Nothing,
}

/// Whether somebody has something, and how that is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entitlement {
    /// Whether.
    pub access: Access,
    /// How that is known.
    pub basis: Basis,
    /// The product it comes from.
    pub product: Option<ProductId>,
    /// How they came to have it.
    pub ownership: Ownership,
    /// Whether it renews by itself.
    pub renews: Option<bool>,
}

impl Entitlement {
    /// Of somebody nothing is known about.
    #[must_use]
    pub const fn nothing() -> Self {
        Self { access: Access::None(Without::Never), basis: Basis::Nothing, product: None, ownership: Ownership::Purchased, renews: None }
    }
}

/// Everything that is known, one [`Fact`] for each line of purchases.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Facts(Vec<Fact>);

impl Facts {
    /// Takes in what somebody said, unless something newer is known. Returns whether it changed anything but the
    /// time at which it was heard.
    pub fn learn(&mut self, new: Fact) -> bool {
        let Some(old) = self.0.iter_mut().find(|old| old.is_about(&new)) else {
            self.0.push(new);
            return true;
        };
        if !old.gives_way_to(&new) {
            return false;
        }
        let same = Fact { heard_at: old.heard_at, said_at: old.said_at, ..new.clone() } == *old;
        // Only a status says whether it renews. A purchase leaves that open.
        let renews = new.renews.or(if old.purchase == new.purchase { old.renews } else { None });
        *old = Fact { renews, ..new };
        !same
    }

    /// Forgets everything about one line of purchases, because it is not this account's after all.
    pub fn forget(&mut self, shop: Shop, line: &PurchaseId) {
        self.0.retain(|fact| fact.shop != shop || fact.line != *line);
    }

    /// Forgets what a phone itself made of one line at Play, because a server has said how it stands. Play tells a phone neither the
    /// plan nor the date.
    pub fn yield_to_server(&mut self, line: &PurchaseId) {
        self.0.retain(|fact| fact.shop != Shop::Play || fact.line != *line || fact.source == Source::Server);
    }

    /// Ends what a purchase at Play gave beside `products`, which is everything that is in it now. After a change of plan at the
    /// renewal the same token has another product.
    pub fn only(&mut self, line: &PurchaseId, products: &[ProductId], now: u64) {
        let is_gone = |fact: &&mut Fact| fact.shop == Shop::Play && fact.line == *line && !products.contains(&fact.product);
        for fact in self.0.iter_mut().filter(is_gone).filter(|fact| fact.access(now).is_open()) {
            (fact.standing, fact.said_at, fact.heard_at) = (Standing::Expired, now, now);
        }
    }

    /// Whether somebody has one of the products that `opens` names, at `now`. What was heard before `opened` is
    /// cached. **Any grant wins**: one person can have a purchase that ended and the share of a family.
    #[must_use]
    pub fn entitlement(&self, opens: impl Fn(&ProductId) -> bool, now: u64, opened: u64) -> Entitlement {
        let best = self.0.iter().filter(|fact| opens(&fact.product)).max_by_key(|fact| fact.access(now).rank());
        let Some(fact) = best else { return Entitlement::nothing() };
        let basis = match fact.source {
            _ if fact.heard_at < opened => Basis::Cached { as_of: fact.heard_at },
            Source::Server => Basis::Server { as_of: fact.heard_at },
            Source::Device => Basis::Device,
        };
        let (product, ownership, renews) = (Some(fact.product.clone()), fact.ownership, fact.renews);
        Entitlement { access: fact.access(now), basis, product, ownership, renews }
    }

    /// The facts that open something at `now`.
    pub fn open(&self, now: u64) -> impl Iterator<Item = &Fact> {
        self.0.iter().filter(move |fact| fact.access(now).is_open())
    }

    /// The next moment after `now` at which something ends by itself.
    #[must_use]
    pub fn next_end(&self, now: u64) -> Option<u64> {
        self.0.iter().filter(|fact| fact.access(now).is_open()).filter_map(|fact| fact.until).min()
    }

    /// Every fact.
    pub fn iter(&self) -> impl Iterator<Item = &Fact> {
        self.0.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(purchase: &str, at: u64, standing: Standing, until: Option<u64>) -> Fact {
        Fact {
            shop: Shop::AppStore,
            line: "1".into(),
            purchase: purchase.into(),
            product: "monthly".into(),
            standing,
            until,
            renews: None,
            ownership: Ownership::Purchased,
            bought_at: at,
            said_at: at,
            heard_at: at,
            source: Source::Device,
        }
    }

    fn known(facts: impl IntoIterator<Item = Fact>) -> Facts {
        let mut known = Facts::default();
        for fact in facts {
            known.learn(fact);
        }
        known
    }

    fn at(facts: &Facts, now: u64) -> Access {
        facts.entitlement(|_| true, now, 0).access
    }

    #[test]
    fn any_grant_wins_over_what_ended() {
        let ended = fact("1", 10, Standing::Expired, Some(20));
        let shared = Fact { line: "9".into(), ownership: Ownership::FamilyShared, ..fact("9", 5, Standing::Active, Some(100)) };
        for order in [[ended.clone(), shared.clone()], [shared, ended]] {
            let entitlement = known(order).entitlement(|_| true, 50, 0);
            assert_eq!(entitlement.access, Access::Active { until: Some(100) });
            assert_eq!(entitlement.ownership, Ownership::FamilyShared);
        }
    }

    #[test]
    fn old_news_does_not_undo_new_news() {
        let mut facts = known([fact("2", 200, Standing::Active, Some(300))]);
        assert!(!facts.learn(Fact { said_at: 999, ..fact("1", 100, Standing::Expired, Some(200)) }), "signed today, bought before");
        assert!(!facts.learn(Fact { said_at: 150, ..fact("2", 200, Standing::Revoked, None) }));
        assert_eq!(at(&facts, 250), Access::Active { until: Some(300) });
        assert!(facts.learn(Fact { said_at: 260, ..fact("2", 200, Standing::Revoked, None) }));
        assert_eq!(at(&facts, 270), Access::None(Without::Revoked));
        assert!(facts.learn(Fact { said_at: 280, ..fact("2", 200, Standing::Active, Some(300)) }), "the refund was reversed");
        assert_eq!(at(&facts, 290), Access::Active { until: Some(300) });
    }

    #[test]
    fn what_the_server_took_back_is_not_opened_by_the_phone() {
        let revoked = Fact { source: Source::Server, ..fact("1", 100, Standing::Revoked, None) };
        let mut facts = known([revoked]);
        assert!(!facts.learn(Fact { said_at: 500, ..fact("1", 100, Standing::Active, Some(900)) }));
        assert_eq!(at(&facts, 600), Access::None(Without::Revoked));
        assert!(facts.learn(fact("2", 550, Standing::Active, Some(900))), "bought again");
        assert_eq!(at(&facts, 600), Access::Active { until: Some(900) });
    }

    #[test]
    fn grace_opens_and_retry_does_not_and_a_date_ends_both() {
        assert!(at(&known([fact("1", 1, Standing::Grace, Some(20))]), 10).is_open());
        assert_eq!(at(&known([fact("1", 1, Standing::Grace, Some(20))]), 20), Access::None(Without::Unpaid));
        assert_eq!(at(&known([fact("1", 1, Standing::Retry, Some(20))]), 10), Access::None(Without::Unpaid));
        assert_eq!(at(&known([fact("1", 1, Standing::Active, Some(20))]), 20), Access::None(Without::Expired));
        assert_eq!(at(&known([fact("1", 1, Standing::Active, None)]), u64::MAX), Access::Active { until: None });
    }

    #[test]
    fn an_unknown_word_changes_nothing_that_was_known() {
        let mut facts = known([fact("1", 1, Standing::Active, Some(50))]);
        assert!(!facts.learn(fact("1", 9, Standing::Unknown, Some(50))));
        assert!(at(&facts, 10).is_open());
        assert_eq!(at(&known([fact("1", 9, Standing::Unknown, Some(50))]), 10), Access::Unknown);
    }

    #[test]
    fn what_was_heard_before_the_app_was_opened_is_cached() {
        let facts = known([fact("1", 5, Standing::Active, None)]);
        assert_eq!(facts.entitlement(|_| true, 9, 7).basis, Basis::Cached { as_of: 5 });
        assert_eq!(facts.entitlement(|_| true, 9, 5).basis, Basis::Device);
        assert_eq!(facts.entitlement(|_| false, 9, 5), Entitlement::nothing());
    }
}
