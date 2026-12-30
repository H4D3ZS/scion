//! `[store.products]` of `scion.toml`: what the app sells, and what each product opens. The app and its server read
//! the same lines, so they cannot disagree about it.

use std::fmt;

use crate::access::PartialRefund;
use crate::{Item, Period, ProductId, ProductKind, Purchase, Shop};

/// One product of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Its name in the app, and in both stores unless the line says otherwise.
    pub id: ProductId,
    /// What it is.
    pub kind: ProductKind,
    /// What it opens, such as `pro`, or for a consumable what is counted, such as `coins`.
    pub opens: String,
    /// How many of that one of it gives. Only for a consumable.
    pub units: u32,
    /// How long one period is. For a subscription and a pass.
    pub period: Option<Period>,
    /// Whether it is one of Play's prepaid plans, which have a shorter deadline.
    pub is_prepaid: bool,
    /// Its id in the App Store.
    pub apple: String,
    /// Its id at Play.
    pub play: String,
    /// Its base plan at Play. A subscription there can have a monthly and a yearly one.
    pub base_plan: Option<String>,
    /// The offer at Play that the paywall sells it with, whenever Play lists it for the customer. Without one it is sold at its
    /// ordinary price: **Play also lists offers that the app has to decide about, and does not say which they are.**
    pub offer: Option<String>,
}

impl Line {
    /// Its id in `shop`.
    #[must_use]
    pub fn at(&self, shop: Shop) -> &str {
        match shop {
            Shop::AppStore => &self.apple,
            Shop::Play => &self.play,
        }
    }
}

/// Why two lines cannot stand beside each other. A purchase has the id of the store in it, and has to mean one thing.
fn clash(one: &Line, other: &Line) -> Option<String> {
    if one.apple == other.apple {
        return Some(format!("the App Store has one product `{}`, and `{}` is that already; give this one another with apple=", one.apple, one.id));
    }
    if one.play != other.play {
        return None;
    }
    if one.base_plan == other.base_plan || one.base_plan.is_none() || other.base_plan.is_none() {
        return Some(format!("Play has one product `{}`, and `{}` is that already; name the plan of each, as in play={}/monthly", one.play, one.id, one.play));
    }
    if (one.kind, &one.opens) != (other.kind, &other.opens) {
        return Some(format!(
            "it opens something else than `{}`, which is a plan of the same product at Play. A phone hears which product was bought and not which plan, so \
             make it a product of its own",
            one.id
        ));
    }
    None
}

/// What the app sells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    lines: Vec<Line>,
    /// What a refund of a part of the price does: `[store] partial_refund`.
    pub partial_refund: PartialRefund,
}

/// Why `scion.toml` cannot be used, with the line that is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogError(pub String);

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CatalogError {}

impl Catalog {
    /// Reads the text of a `scion.toml`: `Catalog::read(include_str!("../scion.toml"))`.
    ///
    /// ```
    /// use scion_store_contract::{ProductKind, catalog::Catalog};
    /// let catalog = Catalog::read(r#"
    /// [store.products]
    /// pro_monthly = "subscription pro P1M"            # opens `pro`
    /// pro_yearly = "subscription pro P1Y play=pro/yearly"
    /// lifetime = "unlock pro"
    /// season = "pass pro P90D"
    /// coins_100 = "consumable coins 100"              # adds 100 to `coins`
    /// "#).unwrap();
    /// assert_eq!(catalog.lines().len(), 5);
    /// assert_eq!(catalog.get("lifetime").map(|line| line.kind), Some(ProductKind::Unlock));
    /// ```
    ///
    /// # Errors
    /// With the first line that means nothing. An app that sells something else than it says is worse than one
    /// that does not start, and `scion check` reads the same lines.
    pub fn read(toml: &str) -> Result<Self, CatalogError> {
        let mut catalog = Self::default();
        let mut table = String::new();
        for raw in toml.lines() {
            let line = uncommented(raw).trim();
            if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
                name.trim().clone_into(&mut table);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim().trim_matches('"'), value.trim());
            match table.as_str() {
                "store.products" => {
                    let text = value.strip_prefix('"').and_then(|value| value.strip_suffix('"'));
                    let text = text.ok_or_else(|| wrong(key, value, "it is not a text in double quotes"))?;
                    let line = product(key, text).map_err(|why| wrong(key, text, &why))?;
                    if catalog.get(key).is_some() {
                        return Err(wrong(key, text, "it is there twice"));
                    }
                    if let Some(other) = catalog.lines.iter().find_map(|other| clash(other, &line)) {
                        return Err(wrong(key, text, &other));
                    }
                    catalog.lines.push(line);
                }
                "store" if key == "partial_refund" => {
                    catalog.partial_refund = match value.trim_matches('"') {
                        "keep_all" => PartialRefund::KeepAll,
                        "take_share" => PartialRefund::TakeShare,
                        "end_access" => PartialRefund::EndAccess,
                        other => return Err(CatalogError(format!("[store] partial_refund = \"{other}\": it is keep_all, take_share or end_access"))),
                    };
                }
                _ => {}
            }
        }
        Ok(catalog)
    }

    /// Every product, in the order of the file.
    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The product with this name.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Line> {
        self.lines.iter().find(|line| line.id.as_str() == id)
    }

    /// The product that `shop` knows as `id`. A server says `pro/yearly` of a plan at Play. A phone hears `pro`, because a purchase
    /// there does not say which plan it is, and that is the first line with it: all of them open the same.
    #[must_use]
    pub fn of_store(&self, shop: Shop, id: &ProductId) -> Option<&Line> {
        let (product, plan) = match shop {
            Shop::Play => id.as_str().split_once('/').map_or((id.as_str(), None), |(product, plan)| (product, Some(plan))),
            Shop::AppStore => (id.as_str(), None),
        };
        let mut lines = self.lines.iter().filter(|line| line.at(shop) == product);
        plan.and_then(|plan| lines.clone().find(|line| line.base_plan.as_deref() == Some(plan))).or_else(|| lines.next())
    }

    /// Whether every product in `purchase` is sold here. **An app and a server that lack one must not say that they have taken the
    /// purchase**: one of them is older than the other.
    #[must_use]
    pub fn knows(&self, purchase: &Purchase) -> bool {
        !purchase.items.is_empty() && purchase.items.iter().all(|item| self.of_store(purchase.shop, &item.product).is_some())
    }

    /// Everything that `shop` sells under the same id as `line`, that one included.
    pub fn plans_of<'a>(&'a self, shop: Shop, line: &'a Line) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(move |other| other.at(shop) == line.at(shop))
    }

    /// What is in `purchase`, as the app sells it, with how many there are of each.
    #[must_use]
    pub fn items(&self, purchase: &Purchase) -> Vec<(Line, u32)> {
        let line = |item: &Item| Some((self.of_store(purchase.shop, &item.product)?.clone(), item.quantity));
        purchase.items.iter().filter_map(line).collect()
    }

    /// Whether `product` opens `name`.
    #[must_use]
    pub fn opens(&self, product: &ProductId, name: &str) -> bool {
        self.get(product.as_str()).is_some_and(|line| line.opens == name && line.kind != ProductKind::Consumable)
    }

    /// The products that open `name`, or are counted as it.
    pub fn for_sale<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(move |line| line.opens == name)
    }
}

fn wrong(key: &str, value: &str, why: &str) -> CatalogError {
    CatalogError(format!("[store.products] {key} = \"{value}\": {why}"))
}

/// `line` up to a `#` outside quotes.
fn uncommented(line: &str) -> &str {
    let mut quoted = false;
    for (at, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..at],
            _ => {}
        }
    }
    line
}

fn product(id: &str, text: &str) -> Result<Line, String> {
    let mut words = text.split_whitespace();
    let kind = match words.next() {
        Some("consumable") => ProductKind::Consumable,
        Some("unlock") => ProductKind::Unlock,
        Some("subscription") => ProductKind::Subscription,
        Some("pass") => ProductKind::Pass,
        _ => return Err("it begins with consumable, unlock, subscription or pass".to_owned()),
    };
    let opens = words.next().filter(|word| !word.contains('=')).ok_or("the second word says what it opens, such as `pro`")?;
    let mut line = Line {
        id: id.into(),
        kind,
        opens: opens.to_owned(),
        units: 0,
        period: None,
        is_prepaid: false,
        apple: id.to_owned(),
        play: id.to_owned(),
        base_plan: None,
        offer: None,
    };
    for word in words {
        if let Some(apple) = word.strip_prefix("apple=") {
            apple.clone_into(&mut line.apple);
        } else if let Some(play) = word.strip_prefix("play=") {
            let (play, plan) = play.split_once('/').map_or((play, None), |(play, plan)| (play, Some(plan.to_owned())));
            (line.play, line.base_plan) = (play.to_owned(), plan);
        } else if let (ProductKind::Subscription, Some(offer)) = (kind, word.strip_prefix("offer=")) {
            line.offer = Some(offer.to_owned());
        } else if word == "prepaid" && kind == ProductKind::Subscription {
            line.is_prepaid = true;
        } else if let (ProductKind::Consumable, Ok(units)) = (kind, word.parse::<u32>()) {
            line.units = units;
        } else if let (ProductKind::Subscription | ProductKind::Pass, Some(period)) = (kind, Period::parse(word)) {
            line.period = Some(period);
        } else {
            return Err(format!("`{word}` means nothing here"));
        }
    }
    match kind {
        ProductKind::Consumable if line.units == 0 => Err("say how many it gives, such as `consumable coins 100`".to_owned()),
        // The stores do not always say when these end, and without an end they would be open for ever.
        ProductKind::Subscription | ProductKind::Pass if line.period.is_none() => {
            Err(format!("say how long it lasts, such as `P1M`: \"{text} P1M\""))
        }
        _ => Ok(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Result<Line, String> {
        Catalog::read(&format!("[store.products]\nx = \"{text}\"\n")).map(|catalog| catalog.lines[0].clone()).map_err(|error| error.0)
    }

    #[test]
    fn a_line_says_what_is_sold_and_what_it_opens() {
        let yearly = one("subscription pro P1Y play=pro/yearly apple=com.shop.yearly").unwrap();
        assert_eq!((yearly.play.as_str(), yearly.base_plan.as_deref(), yearly.apple.as_str()), ("pro", Some("yearly"), "com.shop.yearly"));
        assert!(one("subscription pro P3D prepaid").unwrap().is_prepaid);
        assert_eq!(one("consumable coins 100").unwrap().units, 100);
    }

    #[test]
    fn a_line_that_means_nothing_is_refused_by_name() {
        for (text, part) in [
            ("", "begins with"),
            ("abo pro", "begins with"),
            ("unlock", "what it opens"),
            ("consumable coins", "how many"),
            ("consumable coins 0", "how many"),
            ("subscription pro", "how long"),
            ("pass pro", "how long"),
            ("unlock pro P1M", "means nothing"),
            ("unlock pro prepaid", "means nothing"),
        ] {
            let error = one(text).unwrap_err();
            assert!(error.contains(part) && error.contains("x = "), "{text}: {error}");
        }
        assert!(Catalog::read("[store.products]\na = \"unlock pro\"\na = \"unlock pro\"\n").is_err());
        assert!(Catalog::read("[store]\npartial_refund = \"maybe\"\n").is_err());
    }

    #[test]
    fn a_purchase_means_one_line() {
        let read = |lines: &str| Catalog::read(&format!("[store.products]\n{lines}"));
        let two = |one: &str, other: &str| read(&format!("a = \"{one}\"\nb = \"{other}\"\n")).map_err(|error| error.0);
        let plans = two("subscription pro P1M play=pro/monthly", "subscription pro P1Y play=pro/yearly").unwrap();
        for (id, line) in [("pro", "a"), ("pro/yearly", "b"), ("pro/weekly", "a")] {
            assert_eq!(plans.of_store(Shop::Play, &id.into()).unwrap().id.as_str(), line, "{id}");
        }
        for (one, other, part) in [
            ("subscription basic P1M play=x/basic", "subscription pro P1M play=x/pro", "opens something else"),
            ("subscription pro P1M play=x/monthly", "subscription pro P1Y play=x", "name the plan"),
            ("unlock pro play=x", "consumable coins 5 play=x", "name the plan"),
            ("unlock pro apple=x play=one", "unlock max apple=x play=two", "App Store has one"),
        ] {
            let error = two(one, other).unwrap_err();
            assert!(error.contains(part) && error.contains("b = "), "{one}, {other}: {error}");
        }
    }

    #[test]
    fn other_tables_and_comments_are_left_alone() {
        let toml = "[ios]\nteam_id = \"A#B\" # note\n[store]\npartial_refund = \"take_share\"\n[store.products] # what we sell\nx = \"unlock pro\" # for good\n[android]\nx = 1\n";
        let catalog = Catalog::read(toml).unwrap();
        assert_eq!(catalog.lines().len(), 1);
        assert_eq!(catalog.partial_refund, PartialRefund::TakeShare);
        assert!(catalog.opens(&"x".into(), "pro") && !catalog.opens(&"x".into(), "coins"));
    }
}
