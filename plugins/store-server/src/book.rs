//! What this server knows: each purchase written down once, whichever way it came.
//!
//! [`Book`] is the rule, in memory, and can be saved as one document. That is enough for a small shop and for a test. In a
//! database it is three tables, and **their unique keys do the work, not the code around them**:
//!
//! ```sql
//! create table purchases (environment text, shop text, line text, purchase text, owner text, customer text, fact jsonb, said_at bigint,
//!                         primary key (environment, shop, line, purchase));
//! create table effects   (key text primary key, units jsonb, taken jsonb, said_at bigint);  -- one row for each purchase
//! create table spendings (environment text, account text, name text, what text, units bigint,
//!                         primary key (environment, account, name));
//! ```
//!
//! A purchase and its effect on a balance are written in one transaction of the database, and the balance is computed from the
//! rows. **There is no list of messages that were seen**, because doing one twice changes nothing: each says when the store said
//! it, and what is older loses. A list would have to be believed, and the numbers of Google's messages are not signed.

use std::collections::BTreeMap;

use scion_store_contract::access::{Entitlement, Fact, Facts, Source, Standing};
use scion_store_contract::catalog::Catalog;
use scion_store_contract::claim::{Held, Refusal, Spend};
use scion_store_contract::tally::Tally;
use scion_store_contract::{Environment, Ownership, Period, Purchase, PurchaseId, Shop};
use serde::{Deserialize, Serialize};

use crate::Doubt;
use crate::play::Told;

/// One line of purchases, such as a subscription with its renewals.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    /// The account of the app that has it, in small letters. `None` for one that Apple or Google told of before anybody claimed it.
    owner: Option<String>,
    /// Apple's number for the customer's app.
    #[serde(default)]
    customer: Option<String>,
    facts: Facts,
    tally: Tally,
}

/// Something that no code can decide. It stays in the book until somebody has seen to it: [`Book::matters`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matter {
    /// What it is about.
    pub kind: MatterKind,
    /// When it arrived.
    pub at: u64,
    /// The accounts it is about, as far as their purchases say.
    pub accounts: Vec<String>,
    /// Apple's number for the customer's app, to find somebody whom no purchase names.
    pub customer: Option<String>,
    /// The purchase, if it is about one.
    pub purchase: Option<PurchaseId>,
}

/// What a [`Matter`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatterKind {
    /// A parent took back the consent to a child's use of the app. **Nothing was closed**: what has to follow, for the account and
    /// its data, is for a person to say.
    ConsentWithdrawn,
    /// A customer asks for the money back, and Apple asks what they used. It wants an answer within twelve hours, and only
    /// if the customer agreed to that.
    AsksAboutUse,
}

/// Why a purchase was not taken in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotTaken {
    /// It is not this account's.
    Refused(Refusal),
    /// Not now. **Never answer 200 then**: the app would finish a purchase that nobody has.
    Inconclusive(String),
}

/// What this server knows. A test world has a book of its own beside the real one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// `environment shop line`.
    lines: BTreeMap<String, Row>,
    /// `environment account`: what was spent, by its name.
    spent: BTreeMap<String, BTreeMap<String, (String, i64)>>,
    /// What waits for a person, by the number of the message.
    matters: BTreeMap<String, Matter>,
}

fn name(environment: Environment, shop: Shop, line: &str) -> String {
    format!("{environment:?} {shop:?} {line}")
}

/// Two accounts are the same whether a UUID is written in capitals, as Swift does, or not.
fn purse(environment: Environment, account: &str) -> String {
    format!("{environment:?} {}", account.to_ascii_lowercase())
}

impl Book {
    /// Takes in a purchase that `account` says is theirs, as the store itself told of it.
    ///
    /// # Errors
    /// [`Refusal::BelongsToAnotherAccount`] when the purchase names another account, or another one has it already. A person
    /// decides then: otherwise one subscription opens the app for everybody who knows its owner.
    /// [`NotTaken::Inconclusive`] when `catalog` lacks something in it: this server is older than the app, and the
    /// purchase has to come again.
    pub fn claim(&mut self, catalog: &Catalog, account: &str, told: &Told, now: u64) -> Result<(), NotTaken> {
        let purchase = &told.purchase;
        let line = self.lines.get(&name(purchase.environment, purchase.shop, purchase.line.as_str()));
        // A purchase that the family shares cannot name an account. Each member claims it, and Apple gives each their own.
        let named = purchase.account.as_deref().filter(|_| purchase.ownership == Ownership::Purchased);
        let owner = line.and_then(|line| line.owner.as_deref());
        if [named, owner].into_iter().flatten().any(|theirs| !theirs.eq_ignore_ascii_case(account)) {
            return Err(NotTaken::Refused(Refusal::BelongsToAnotherAccount));
        }
        self.hear(catalog, told, now).map_err(|doubt| NotTaken::Inconclusive(format!("{doubt:?}")))?;
        if let Some(line) = self.lines.get_mut(&name(purchase.environment, purchase.shop, purchase.line.as_str())) {
            line.owner = Some(account.to_ascii_lowercase());
        }
        Ok(())
    }

    /// Takes in what a store said, whichever way it came. The same news twice, or older news after newer, changes nothing.
    ///
    /// # Errors
    /// [`Doubt::Inconclusive`] when `catalog` lacks something in it. Have the store send it again: a refund that is thrown
    /// away here is given to whoever hands in the purchase later.
    pub fn hear(&mut self, catalog: &Catalog, told: &Told, now: u64) -> Result<(), Doubt> {
        let Told { purchase, status, replaces } = told;
        if !catalog.knows(purchase) {
            let products: Vec<&str> = purchase.items.iter().map(|item| item.product.as_str()).collect();
            return Err(Doubt::Inconclusive(format!("[store.products] of this server does not have all of {products:?}")));
        }
        let line = self.lines.entry(name(purchase.environment, purchase.shop, purchase.line.as_str())).or_default();
        if line.owner.is_none() && purchase.ownership == Ownership::Purchased {
            line.owner = purchase.account.as_ref().map(|account| account.to_ascii_lowercase());
        }
        let items = catalog.items(purchase);
        line.tally.give(purchase, &items, catalog.partial_refund);
        // Google says of each plan how it stands, and then the purchase as a whole says nothing more.
        if purchase.shop == Shop::AppStore || status.is_empty() {
            for (sold, _) in &items {
                let lasts = sold.period.map(Period::about_ms);
                if let Some(fact) = Fact::of(purchase, &sold.id, sold.kind, lasts, catalog.partial_refund, now) {
                    line.facts.learn(Fact { source: Source::Server, ..fact });
                }
            }
        }
        // It says more than the transaction: grace, retry, and whether it renews.
        for status in status {
            if let Some(sold) = catalog.of_store(status.shop, &status.product) {
                line.facts.learn(Fact { product: sold.id.clone(), source: Source::Server, ..status.clone() });
            }
        }
        if purchase.shop == Shop::Play {
            let products: Vec<_> = items.iter().map(|(sold, _)| sold.id.clone()).collect();
            line.facts.only(&purchase.line, &products, now);
        }
        if let Some(old) = replaces {
            self.retire(purchase.environment, purchase.shop, old, now);
        }
        Ok(())
    }

    /// Notes which customer of Apple's a line belongs to, so that a [`Matter`] can say whose it is.
    pub(crate) fn belongs_to(&mut self, purchase: &Purchase, customer: Option<&str>) {
        if let (Some(customer), Some(line)) = (customer, self.lines.get_mut(&name(purchase.environment, purchase.shop, purchase.line.as_str()))) {
            line.customer = Some(customer.to_owned());
        }
    }

    /// The account that has the line of `purchase`.
    pub(crate) fn owner_of(&self, purchase: &Purchase) -> Option<String> {
        self.lines.get(&name(purchase.environment, purchase.shop, purchase.line.as_str()))?.owner.clone()
    }

    /// Ends the subscription of `token`, because another purchase took its place.
    fn retire(&mut self, environment: Environment, shop: Shop, token: &str, now: u64) {
        let Some(row) = self.lines.get_mut(&name(environment, shop, token)) else { return };
        let ended: Vec<Fact> = row.facts.open(now).map(|fact| Fact { standing: Standing::Expired, said_at: now, heard_at: now, ..fact.clone() }).collect();
        for fact in ended {
            row.facts.learn(fact);
        }
    }

    /// Everything that `account` has in this world, and which of the names in `about` this server knows of it: the answer to an
    /// [`Ask`](scion_store_contract::claim::Ask).
    #[must_use]
    pub fn held(&self, account: &str, world: Environment, about: &[String]) -> Held {
        let lines: Vec<&Row> = self.lines_of(account, world).collect();
        let spent = self.spent.get(&purse(world, account));
        let mut balances: BTreeMap<String, i64> = BTreeMap::new();
        for (name, balance) in lines.iter().flat_map(|line| line.tally.balances()) {
            *balances.entry(name.to_owned()).or_default() += balance;
        }
        for (what, units) in spent.iter().flat_map(|spent| spent.values()) {
            *balances.entry(what.clone()).or_default() -= units;
        }
        let is_known = |name: &&String| spent.is_some_and(|spent| spent.contains_key(*name)) || lines.iter().any(|line| line.tally.knows(name));
        Held {
            world,
            facts: lines.iter().flat_map(|line| line.facts.iter().cloned()).collect(),
            balances,
            known: about.iter().filter(is_known).cloned().collect(),
        }
    }

    /// What is left of `what`. Below zero after a refund of what was spent.
    #[must_use]
    pub fn balance(&self, account: &str, world: Environment, what: &str) -> i64 {
        self.held(account, world, &[]).balances.get(what).copied().unwrap_or(0)
    }

    /// Whether `account` has what `opens` names, now. This is the question before every answer that costs something.
    #[must_use]
    pub fn entitlement(&self, catalog: &Catalog, account: &str, environment: Environment, opens: &str, now: u64) -> Entitlement {
        let mut facts = Facts::default();
        for fact in self.lines_of(account, environment).flat_map(|line| line.facts.iter()) {
            facts.learn(fact.clone());
        }
        facts.entitlement(|product| catalog.opens(product, opens), now, 0)
    }

    /// Spends of what is counted, once for each name, or says that there is not so much. What costs you something is given in
    /// the same transaction as this, here and not on the phone.
    pub fn spend(&mut self, account: &str, world: Environment, spend: &Spend) -> bool {
        let is_known = self.spent.get(&purse(world, account)).is_some_and(|spent| spent.contains_key(&spend.name()));
        if is_known {
            return true;
        }
        if spend.units == 0 || self.balance(account, world, &spend.what) < i64::from(spend.units) {
            return false;
        }
        self.spent.entry(purse(world, account)).or_default().insert(spend.name(), (spend.what.clone(), i64::from(spend.units)));
        true
    }

    /// What waits for a person, by its number. Look at it every day, or have somebody written to when there is something new.
    pub fn matters(&self) -> impl Iterator<Item = (&str, &Matter)> {
        self.matters.iter().map(|(id, matter)| (id.as_str(), matter))
    }

    /// Somebody has seen to it.
    pub fn close_matter(&mut self, id: &str) -> Option<Matter> {
        self.matters.remove(id)
    }

    /// Puts something down for a person. The accounts of `customer` are added to it.
    pub(crate) fn open_matter(&mut self, id: &str, mut matter: Matter) {
        if let Some(customer) = matter.customer.as_deref() {
            let theirs = self.lines.values().filter(|line| line.customer.as_deref() == Some(customer)).filter_map(|line| line.owner.clone());
            matter.accounts.extend(theirs);
            matter.accounts.sort();
            matter.accounts.dedup();
        }
        self.matters.entry(id.to_owned()).or_insert(matter);
    }

    fn lines_of<'a>(&'a self, account: &'a str, environment: Environment) -> impl Iterator<Item = &'a Row> {
        let world = format!("{environment:?} ");
        let is_theirs = move |line: &Row| line.owner.as_ref().is_some_and(|owner| owner.eq_ignore_ascii_case(account));
        self.lines.iter().filter(move |(name, line)| name.starts_with(&world) && is_theirs(line)).map(|(_, line)| line)
    }
}
