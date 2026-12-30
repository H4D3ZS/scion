//! What this server knows: each purchase written down once, whichever way it came.
//!
//! [`Book`] is the rule, in memory, and can be saved as one document. That is enough for a small shop and for a test. In a
//! database it is three tables, and **their unique keys do the work, not the code around them**:
//!
//! ```sql
//! create table inbox     (id text primary key, raw text not null, done_at bigint);
//! create table purchases (environment text, shop text, line text, purchase text, owner text, fact jsonb, said_at bigint,
//!                         primary key (environment, shop, line, purchase));
//! create table effects   (key text primary key, units jsonb, taken jsonb, said_at bigint);  -- one row for each purchase
//! ```
//!
//! A purchase, its effect on a balance and the mark on its message are written in one transaction of the database. Then a
//! crash half way leaves the message in the inbox, and doing it again changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use scion_store_contract::access::{Entitlement, Fact, Facts, Source, Standing};
use scion_store_contract::catalog::Catalog;
use scion_store_contract::claim::{Claimed, Refusal};
use scion_store_contract::tally::Tally;
use scion_store_contract::{Environment, Ownership, Period, Purchase, Shop};
use serde::{Deserialize, Serialize};

/// One line of purchases, such as a subscription with its renewals.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    /// The account of the app that has it. `None` for one that Apple or Google told of before anybody claimed it.
    owner: Option<String>,
    facts: Facts,
    tally: Tally,
}

/// What this server knows. A test world has a book of its own beside the real one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// `environment shop line`.
    lines: BTreeMap<String, Row>,
    /// `environment account name`: what was spent.
    spent: BTreeMap<String, i64>,
    /// The messages that were taken in.
    inbox: BTreeSet<String>,
    version: u64,
}

fn name(environment: Environment, shop: Shop, line: &str) -> String {
    format!("{environment:?} {shop:?} {line}")
}

impl Book {
    /// Takes in a purchase that `account` says is theirs, and answers with everything the account has.
    ///
    /// # Errors
    /// [`Refusal::BelongsToAnotherAccount`] when the purchase names another account, or another one has it already. A
    /// person decides then: otherwise one subscription opens the app for everybody who knows its owner.
    pub fn claim(&mut self, catalog: &Catalog, account: &str, purchase: &Purchase, status: Option<Fact>, now: u64) -> Result<Claimed, Refusal> {
        let line = self.lines.get(&name(purchase.environment, purchase.shop, purchase.line.as_str()));
        // A purchase that the family shares cannot name an account. Each member claims it, and Apple gives each their own.
        let named = purchase.account.as_deref().filter(|_| purchase.ownership == Ownership::Purchased);
        let owner = line.and_then(|line| line.owner.as_deref());
        if named.is_some_and(|named| !named.eq_ignore_ascii_case(account)) || owner.is_some_and(|owner| owner != account) {
            return Err(Refusal::BelongsToAnotherAccount);
        }
        self.record(catalog, purchase, status, now);
        if let Some(line) = self.lines.get_mut(&name(purchase.environment, purchase.shop, purchase.line.as_str())) {
            line.owner = Some(account.to_owned());
        }
        Ok(self.of(account, purchase.environment))
    }

    /// Takes in what a store said by itself, under the number of its message. `false`: it was known, and nothing was
    /// done. Both are answered with a 200.
    pub fn hear(&mut self, catalog: &Catalog, message: &str, purchase: &Purchase, status: Option<Fact>, now: u64) -> bool {
        if self.inbox.contains(message) {
            return false;
        }
        self.record(catalog, purchase, status, now);
        self.inbox.insert(message.to_owned())
    }

    /// Notes a message that says nothing about a purchase.
    pub fn note(&mut self, message: &str) -> bool {
        self.inbox.insert(message.to_owned())
    }

    /// Ends the subscription of `token`, because another purchase took its place.
    pub fn retire(&mut self, environment: Environment, shop: Shop, token: &str, now: u64) {
        let Some(row) = self.lines.get_mut(&name(environment, shop, token)) else { return };
        let ended: Vec<Fact> = row.facts.iter().map(|fact| Fact { standing: Standing::Expired, said_at: now, heard_at: now, ..fact.clone() }).collect();
        for fact in ended {
            row.facts.learn(fact);
        }
        self.version += 1;
    }

    fn record(&mut self, catalog: &Catalog, purchase: &Purchase, status: Option<Fact>, now: u64) {
        let line = self.lines.entry(name(purchase.environment, purchase.shop, purchase.line.as_str())).or_default();
        if line.owner.is_none() && purchase.ownership == Ownership::Purchased {
            line.owner = purchase.account.as_ref().map(|account| account.to_ascii_lowercase());
        }
        let items = catalog.items(purchase);
        line.tally.give(purchase, &items, catalog.partial_refund);
        for (sold, _) in &items {
            let lasts = sold.period.map(Period::about_ms);
            if let Some(fact) = Fact::of(purchase, &sold.id, sold.kind, lasts, catalog.partial_refund, now) {
                line.facts.learn(Fact { source: Source::Server, ..fact });
            }
        }
        // It says more than the transaction: grace, retry, and whether it renews.
        if let Some(status) = status
            && let Some(sold) = catalog.of_store(status.shop, &status.product)
        {
            line.facts.learn(Fact { product: sold.id.clone(), source: Source::Server, ..status });
        }
        self.version += 1;
    }

    /// Everything that `account` has in this world. An account is a UUID, and it is compared without regard to case.
    #[must_use]
    pub fn of(&self, account: &str, environment: Environment) -> Claimed {
        let lines = self.lines_of(account, environment);
        let mut claimed = Claimed { version: self.version, ..Claimed::default() };
        for line in lines {
            claimed.facts.extend(line.facts.iter().cloned());
            for (name, balance) in line.tally.balances() {
                *claimed.balances.entry(name.to_owned()).or_default() += balance;
            }
        }
        for (name, balance) in &mut claimed.balances {
            *balance -= self.spent.get(&spent_key(environment, account, name)).copied().unwrap_or(0);
        }
        claimed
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

    /// Spends of what is counted, or says that there is not so much.
    pub fn spend(&mut self, account: &str, environment: Environment, what: &str, units: u32) -> bool {
        let balance = self.of(account, environment).balances.get(what).copied().unwrap_or(0);
        if balance < i64::from(units) {
            return false;
        }
        *self.spent.entry(spent_key(environment, account, what)).or_default() += i64::from(units);
        self.version += 1;
        true
    }

    fn lines_of<'a>(&'a self, account: &'a str, environment: Environment) -> impl Iterator<Item = &'a Row> {
        let world = format!("{environment:?} ");
        let is_theirs = move |line: &Row| line.owner.as_ref().is_some_and(|owner| owner.eq_ignore_ascii_case(account));
        self.lines.iter().filter(move |(name, line)| name.starts_with(&world) && is_theirs(line)).map(|(_, line)| line)
    }
}

fn spent_key(environment: Environment, account: &str, what: &str) -> String {
    format!("{environment:?} {} {what}", account.to_ascii_lowercase())
}
