/// A product: the end of its `test_id`s, its name and its price in cents.
pub struct Product {
    /// End of the `test_id`s.
    pub slug: &'static str,
    /// Name on the menu.
    pub name: &'static str,
    /// Price in cents.
    pub cents: i64,
}

/// The menu.
pub const MENU: [Product; 3] = [
    Product { slug: "flat-white", name: "Flat white", cents: 320 },
    Product { slug: "cinnamon-bun", name: "Cinnamon bun", cents: 280 },
    Product { slug: "toastie", name: "Toastie", cents: 655 },
];

/// How many of each product are in the basket.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Order(pub [i64; 3]);

impl Order {
    /// Number of items.
    pub fn items(self) -> i64 {
        self.0.iter().sum()
    }

    /// Price of all items in cents.
    pub fn subtotal(self) -> i64 {
        self.0.iter().zip(&MENU).map(|(n, product)| n * product.cents).sum()
    }

    /// A tenth off from $20.00, rounded down to a cent.
    pub fn discount(self) -> i64 {
        if self.subtotal() >= 2000 { (self.subtotal() + 9) / 10 } else { 0 }
    }

    /// What there is to pay.
    pub fn total(self) -> i64 {
        self.subtotal() - self.discount()
    }
}

/// Cents as dollars.
pub fn money(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}
