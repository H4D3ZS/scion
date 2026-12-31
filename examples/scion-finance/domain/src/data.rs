//! What the Finance Lab knows about: accounts, transactions, budgets, goals, recurring bills and
//! alerts, plus the generator that fills a fresh install with a year of plausible history.
//!
//! Nothing here is real. Amounts are integer minor units (cents), because a budget that is a
//! rounding error away from its limit is a bug, not a feature.

use serde::{Deserialize, Serialize};

/// Money in minor units: 1_250 is 12.50 in whatever currency the profile says.
pub type Cents = i64;

/// Which of the theme's tints something is drawn in.
///
/// An index, not a colour: a stored `0xRRGGBBAA` would be frozen in whichever appearance it was
/// chosen in and would be wrong the moment the phone switched to the other one. `ui::tint`
/// resolves it against the theme in force. Values outside the palette wrap.
pub type Tint = u8;

/// What kind of place money sits in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountKind {
    /// Day-to-day current account.
    #[default]
    Checking,
    /// Interest-bearing savings.
    Savings,
    /// A card balance, normally negative.
    Credit,
    /// Long-term holdings.
    Investment,
    /// Notes and coins.
    Cash,
}

impl AccountKind {
    /// Every kind, in the order an accounts screen groups them.
    pub const ALL: [Self; 5] = [Self::Checking, Self::Savings, Self::Credit, Self::Investment, Self::Cash];

    /// Its name in a list header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Checking => "Checking",
            Self::Savings => "Savings",
            Self::Credit => "Credit",
            Self::Investment => "Investments",
            Self::Cash => "Cash",
        }
    }

    /// The system symbol that stands for it.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Checking => "building.columns",
            Self::Savings => "banknote",
            Self::Credit => "creditcard",
            Self::Investment => "chart.line.uptrend.xyaxis",
            Self::Cash => "wallet.pass",
        }
    }

    /// Whether a balance counts against net worth rather than towards it.
    #[must_use]
    pub const fn is_liability(self) -> bool {
        matches!(self, Self::Credit)
    }
}

/// One place money sits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Stable identity, used by transactions and by navigation.
    pub id: u32,
    /// What the owner calls it.
    pub name: String,
    /// What kind of account it is.
    pub kind: AccountKind,
    /// Last four digits, for telling two cards apart.
    pub last4: String,
    /// Balance in cents, negative for money owed.
    pub balance: Cents,
    /// Which of the theme's tints this account is drawn in, as an index rather than a colour:
    /// a stored hex would be the hex of whichever appearance it was picked in.
    pub tint: Tint,
}

/// What a transaction was for. The set is fixed so analytics and budgets agree on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    /// Supermarkets and food shops.
    #[default]
    Groceries,
    /// Restaurants, cafés and takeaway.
    Dining,
    /// Buses, fuel, ride shares.
    Transport,
    /// Rent, mortgage, repairs.
    Housing,
    /// Power, water, internet, phone.
    Utilities,
    /// Clothes, electronics, everything else bought.
    Shopping,
    /// Cinema, games, going out.
    Entertainment,
    /// Doctors, pharmacy, insurance.
    Health,
    /// Streaming and software.
    Subscriptions,
    /// Flights, hotels, holidays.
    Travel,
    /// Salary, refunds, anything coming in.
    Income,
    /// Money moved between the owner's own accounts.
    Transfer,
}

impl Category {
    /// Every category in display order; income and transfers last because they are not spending.
    pub const ALL: [Self; 12] = [
        Self::Groceries,
        Self::Dining,
        Self::Transport,
        Self::Housing,
        Self::Utilities,
        Self::Shopping,
        Self::Entertainment,
        Self::Health,
        Self::Subscriptions,
        Self::Travel,
        Self::Income,
        Self::Transfer,
    ];

    /// The ten categories a budget can be set on: what is actually spent.
    pub const SPENDING: [Self; 10] = [
        Self::Groceries,
        Self::Dining,
        Self::Transport,
        Self::Housing,
        Self::Utilities,
        Self::Shopping,
        Self::Entertainment,
        Self::Health,
        Self::Subscriptions,
        Self::Travel,
    ];

    /// Its name on screen.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Groceries => "Groceries",
            Self::Dining => "Dining",
            Self::Transport => "Transport",
            Self::Housing => "Housing",
            Self::Utilities => "Utilities",
            Self::Shopping => "Shopping",
            Self::Entertainment => "Entertainment",
            Self::Health => "Health",
            Self::Subscriptions => "Subscriptions",
            Self::Travel => "Travel",
            Self::Income => "Income",
            Self::Transfer => "Transfer",
        }
    }

    /// The system symbol drawn in its circle.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Groceries => "cart",
            Self::Dining => "fork.knife",
            Self::Transport => "bus",
            Self::Housing => "house",
            Self::Utilities => "bolt",
            Self::Shopping => "bag",
            Self::Entertainment => "film",
            Self::Health => "heart",
            Self::Subscriptions => "repeat",
            Self::Travel => "airplane",
            Self::Income => "arrow.down.left",
            Self::Transfer => "arrow.left.arrow.right",
        }
    }

    /// Its colour in charts and category circles, packed `0xRRGGBBAA`.
    #[must_use]
    pub const fn color(self) -> u32 {
        match self {
            Self::Groceries => 0x1D96_7AFF,
            Self::Dining => 0xE06A_2BFF,
            Self::Transport => 0x3B74_D6FF,
            Self::Housing => 0x8B5C_F6FF,
            Self::Utilities => 0xD4A0_17FF,
            Self::Shopping => 0xDB27_77FF,
            Self::Entertainment => 0x0E99_B8FF,
            Self::Health => 0xDC26_26FF,
            Self::Subscriptions => 0x6366_F1FF,
            Self::Travel => 0x0891_B2FF,
            Self::Income => 0x16A3_4AFF,
            Self::Transfer => 0x6B72_80FF,
        }
    }

    /// Whether this category is money going out.
    #[must_use]
    pub const fn is_spending(self) -> bool {
        !matches!(self, Self::Income | Self::Transfer)
    }

    /// The category whose name is `label`, for restoring a saved filter.
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.label() == label)
    }
}

/// A day, stored as a plain year-month-day so there is no timezone to get wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Day {
    /// Four-digit year.
    pub year: i32,
    /// Month, 1 to 12.
    pub month: u32,
    /// Day of the month, 1 to 31.
    pub day: u32,
}

impl Day {
    /// A day, with no checking: the generator and the pickers only make real ones.
    #[must_use]
    pub const fn new(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// Days in `month` of `year`, leap years included.
    #[must_use]
    pub const fn days_in_month(year: i32, month: u32) -> u32 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            _ => 28,
        }
    }

    /// The first of this day's month.
    #[must_use]
    pub const fn first_of_month(self) -> Self {
        Self::new(self.year, self.month, 1)
    }

    /// The same day in the month `months` earlier.
    #[must_use]
    pub fn months_ago(self, months: u32) -> Self {
        let total = self.year * 12 + self.month as i32 - 1 - months as i32;
        let (year, month) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
        Self::new(year, month, self.day.min(Self::days_in_month(year, month)))
    }

    /// This day plus `days`, rolling over months and years.
    #[must_use]
    pub fn plus_days(self, days: u32) -> Self {
        let mut out = self;
        for _ in 0..days {
            let last = Self::days_in_month(out.year, out.month);
            if out.day < last {
                out.day += 1;
            } else if out.month < 12 {
                out = Self::new(out.year, out.month + 1, 1);
            } else {
                out = Self::new(out.year + 1, 1, 1);
            }
        }
        out
    }

    /// Days from the start of 1970, for sorting and for working out a weekday.
    #[must_use]
    pub const fn ordinal(self) -> i64 {
        let (mut year, mut days) = (1970, 0i64);
        while year < self.year {
            days += if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) { 366 } else { 365 };
            year += 1;
        }
        let mut month = 1;
        while month < self.month {
            days += Self::days_in_month(self.year, month) as i64;
            month += 1;
        }
        days + self.day as i64 - 1
    }

    /// 0 is Monday, 6 is Sunday. 1 January 1970 was a Thursday.
    #[must_use]
    pub const fn weekday(self) -> u32 {
        (self.ordinal() + 3).rem_euclid(7) as u32
    }

    /// Whether both fall in the same month of the same year.
    #[must_use]
    pub const fn same_month(self, other: Self) -> bool {
        self.year == other.year && self.month == other.month
    }

    /// The month's name in full.
    #[must_use]
    pub const fn month_name(month: u32) -> &'static str {
        match month {
            1 => "January",
            2 => "February",
            3 => "March",
            4 => "April",
            5 => "May",
            6 => "June",
            7 => "July",
            8 => "August",
            9 => "September",
            10 => "October",
            11 => "November",
            _ => "December",
        }
    }

    /// The month's three-letter name.
    #[must_use]
    pub const fn month_short(month: u32) -> &'static str {
        match month {
            1 => "Jan",
            2 => "Feb",
            3 => "Mar",
            4 => "Apr",
            5 => "May",
            6 => "Jun",
            7 => "Jul",
            8 => "Aug",
            9 => "Sep",
            10 => "Oct",
            11 => "Nov",
            _ => "Dec",
        }
    }
}

/// One movement of money.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    /// Stable identity.
    pub id: u32,
    /// Which account it moved through.
    pub account: u32,
    /// Who was paid, or who paid.
    pub merchant: String,
    /// What it was for.
    pub category: Category,
    /// Cents, negative for money going out.
    pub amount: Cents,
    /// When it happened.
    pub date: Day,
    /// Whatever the owner wrote on it.
    pub note: String,
    /// Whether it repeats; the recurring list owns the schedule.
    pub recurring: bool,
    /// Whether the owner has checked it off.
    pub cleared: bool,
}

impl Transaction {
    /// Whether this is money going out (ignoring transfers, which net to nothing).
    #[must_use]
    pub const fn is_expense(&self) -> bool {
        self.amount < 0 && self.category.is_spending()
    }
}

/// How often a budget or a bill comes round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Period {
    /// Every week.
    Weekly,
    /// Every month.
    #[default]
    Monthly,
    /// Every three months.
    Quarterly,
    /// Once a year.
    Yearly,
}

impl Period {
    /// Every period, in picker order.
    pub const ALL: [Self; 4] = [Self::Weekly, Self::Monthly, Self::Quarterly, Self::Yearly];

    /// Its name on screen.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
            Self::Quarterly => "Quarterly",
            Self::Yearly => "Yearly",
        }
    }

    /// `amount` every period, as an amount every month.
    #[must_use]
    pub const fn per_month(self, amount: Cents) -> Cents {
        match self {
            Self::Weekly => amount * 52 / 12,
            Self::Monthly => amount,
            Self::Quarterly => amount / 3,
            Self::Yearly => amount / 12,
        }
    }

    /// Days between one occurrence and the next, near enough for a projection.
    #[must_use]
    pub const fn days(self) -> u32 {
        match self {
            Self::Weekly => 7,
            Self::Monthly => 30,
            Self::Quarterly => 91,
            Self::Yearly => 365,
        }
    }
}

/// A limit the owner set on one category.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    /// Stable identity.
    pub id: u32,
    /// The category it caps.
    pub category: Category,
    /// The cap in cents, always positive.
    pub limit: Cents,
    /// How often it resets.
    pub period: Period,
    /// Whether what is left rolls into the next period.
    pub carry_over: bool,
}

/// Something the owner is saving towards.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    /// Stable identity.
    pub id: u32,
    /// What it is for.
    pub name: String,
    /// The system symbol on its ring.
    pub symbol: String,
    /// What it will cost, in cents.
    pub target: Cents,
    /// What has been put aside so far.
    pub saved: Cents,
    /// When it is wanted by.
    pub due: Day,
    /// Which of the theme's tints the ring and the icon are drawn in.
    pub tint: Tint,
    /// What has been paid in, newest last.
    pub contributions: Vec<Contribution>,
}

/// Whether a goal will be reached by its date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// It is all there.
    Reached,
    /// Nothing has been put aside, so there is nothing to judge.
    NotBegun,
    /// As much is put aside each month as the date asks for.
    OnTrack,
    /// Less is, or the date has gone.
    Behind,
}

impl Goal {
    /// How far along, 0.0 to 1.0.
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.target <= 0 {
            return 1.0;
        }
        (self.saved as f32 / self.target as f32).clamp(0.0, 1.0)
    }

    /// What is still to find.
    #[must_use]
    pub const fn remaining(&self) -> Cents {
        if self.saved >= self.target { 0 } else { self.target - self.saved }
    }

    /// Whether it will be reached, if each month brings what the last ones did.
    #[must_use]
    pub fn pace(&self, today: Day) -> Pace {
        if self.remaining() == 0 {
            return Pace::Reached;
        }
        if self.saved == 0 && self.contributions.is_empty() && self.due > today {
            return Pace::NotBegun;
        }
        let Some(needed) = self.a_month_from(today) else { return Pace::Behind };
        let recent = today.months_ago(3);
        let paid: Cents = self.contributions.iter().filter(|c| c.date > recent).map(|c| c.amount).sum();
        if paid / 3 >= needed { Pace::OnTrack } else { Pace::Behind }
    }

    /// What to put aside each month from `today` to have it all in time, or `None` in the month it is
    /// due and after it.
    #[must_use]
    pub fn a_month_from(&self, today: Day) -> Option<Cents> {
        let months = i64::from(self.due.year - today.year) * 12 + i64::from(self.due.month) - i64::from(today.month);
        (months > 0).then(|| self.remaining() / months)
    }
}

/// One payment into a goal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contribution {
    /// When it was paid in.
    pub date: Day,
    /// How much, in cents.
    pub amount: Cents,
}

/// A bill or subscription that comes round on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurring {
    /// Stable identity.
    pub id: u32,
    /// Who is paid.
    pub name: String,
    /// What it counts as.
    pub category: Category,
    /// Cents per occurrence, negative for a bill.
    pub amount: Cents,
    /// How often.
    pub period: Period,
    /// When it is next due.
    pub next: Day,
    /// Whether it is paused.
    pub paused: bool,
}

impl Recurring {
    /// What this costs in a month, whatever its period.
    #[must_use]
    pub fn monthly_cost(&self) -> Cents {
        if self.paused { 0 } else { self.period.per_month(self.amount) }
    }
}

/// Why an alert was raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertKind {
    /// A budget is past its limit.
    BudgetExceeded,
    /// A bill is due soon.
    BillDue,
    /// A savings goal was reached.
    GoalReached,
    /// Something worth knowing about spending.
    Insight,
    /// The ledger could not be read, or is not being saved.
    Storage,
}

impl AlertKind {
    /// The system symbol in the alert's circle.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::BudgetExceeded => "exclamationmark.triangle",
            Self::BillDue => "calendar",
            Self::GoalReached => "checkmark.seal",
            Self::Insight => "sparkles",
            Self::Storage => "externaldrive",
        }
    }
}

/// One line in the notification centre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    /// Stable identity.
    pub id: u32,
    /// Why it was raised.
    pub kind: AlertKind,
    /// One line of headline.
    pub title: String,
    /// The detail under it.
    pub body: String,
    /// When it was raised.
    pub date: Day,
    /// Whether it has been read.
    pub read: bool,
}

/// Which appearance the owner picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    /// Follow the system.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl Appearance {
    /// Every choice, in segmented-control order.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// Its name on the control.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// Who is using the app, and how they want it to behave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Their name.
    pub name: String,
    /// Their email.
    pub email: String,
    /// The currency symbol in front of every amount.
    pub currency: String,
    /// Light, dark, or whatever the system says.
    pub appearance: Appearance,
    /// Whether the app asks for a passcode on launch. The passcode itself is not in the ledger: see
    /// [`crate::passcode`].
    pub lock: bool,
    /// Whether the phone may recognise its owner in place of the passcode.
    #[serde(default)]
    pub recognise: bool,
    /// The passcode of a ledger saved when it was kept here, until it has been moved out. Never
    /// written once it is empty, and nothing puts one in.
    #[serde(default, rename = "pin", skip_serializing_if = "String::is_empty")]
    pub legacy_pin: String,
    /// Whether onboarding has been done.
    pub onboarded: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: String::new(),
            email: String::new(),
            currency: "USD".to_string(),
            appearance: Appearance::System,
            lock: false,
            recognise: false,
            legacy_pin: String::new(),
            onboarded: false,
        }
    }
}

/// Everything the app knows, as one saved document.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ledger {
    /// Who is using it.
    pub profile: Profile,
    /// Their accounts.
    pub accounts: Vec<Account>,
    /// Every transaction, newest first.
    pub transactions: Vec<Transaction>,
    /// Their budgets.
    pub budgets: Vec<Budget>,
    /// Their savings goals.
    pub goals: Vec<Goal>,
    /// Bills and subscriptions.
    pub recurring: Vec<Recurring>,
    /// The notification centre.
    pub alerts: Vec<Alert>,
    /// What has been searched for before, newest first.
    pub recent_searches: Vec<String>,
}

/// A small deterministic generator, so a demo looks the same every run and nothing drags in a
/// random-number crate for data that only has to look plausible.
struct Seeded(u64);

impl Seeded {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// xorshift64*, which is plenty for picking merchants.
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in `low..=high`.
    fn range(&mut self, low: i64, high: i64) -> i64 {
        if high <= low {
            return low;
        }
        low + (self.next() % (high - low + 1) as u64) as i64
    }

    /// One of `items`.
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next() % items.len() as u64) as usize]
    }

    /// One category, each as likely as its weight says.
    fn weighted(&mut self, items: &[(Category, u8)]) -> Category {
        let total: u32 = items.iter().map(|(_, w)| u32::from(*w)).sum();
        let mut ticket = (self.next() % u64::from(total)) as u32;
        for (category, weight) in items {
            if ticket < u32::from(*weight) {
                return *category;
            }
            ticket -= u32::from(*weight);
        }
        items[0].0
    }
}

/// How often each category shows up in a month, relative to the others: groceries and dining are
/// most of a statement, a flight is not.
const WEIGHTS: [(Category, u8); 10] = [
    (Category::Groceries, 4),
    (Category::Dining, 4),
    (Category::Transport, 3),
    (Category::Shopping, 2),
    (Category::Entertainment, 2),
    (Category::Subscriptions, 2),
    (Category::Health, 1),
    (Category::Utilities, 1),
    (Category::Housing, 1),
    (Category::Travel, 1),
];

/// Merchants worth seeing in a list, by category.
const MERCHANTS: [(Category, &[&str]); 10] = [
    (Category::Groceries, &["Greenbelt Market", "Dayrise Grocers", "Corner Fruit", "Northline Foods"]),
    (Category::Dining, &["Kettle & Co", "Blue Fig", "Ramen Mori", "The Breakfast Club"]),
    (Category::Transport, &["Metro Card", "Lumen Rides", "Fuel Stop 24", "City Parking"]),
    (Category::Housing, &["Harbour Lofts", "Keyline Repairs", "Home Insurance"]),
    (Category::Utilities, &["Northgrid Power", "Clearwater", "Fibrelink", "Cell Plus"]),
    (Category::Shopping, &["Studio Supply", "Merino & Co", "Paper Lane", "Volt Electronics"]),
    (Category::Entertainment, &["Odeon 7", "Arcadia Games", "Riverside Club"]),
    (Category::Health, &["Lakeside Clinic", "Pharmacy 9", "Vita Dental"]),
    (Category::Subscriptions, &["Lumen Music", "Cloudstore 200GB", "Forge IDE", "Streamline+"]),
    (Category::Travel, &["Skyward Air", "Harbour Hotel", "Rail Pass"]),
];

/// Builds a year of plausible history for a fresh install.
///
/// Deterministic: the same `seed` always makes the same ledger, so a screenshot taken today and
/// one taken next week show the same numbers.
#[must_use]
pub fn generate(today: Day, seed: u64) -> Ledger {
    let mut rng = Seeded::new(seed);
    let accounts = vec![
        Account { id: 1, name: "Everyday".into(), kind: AccountKind::Checking, last4: "4412".into(), balance: 428_355, tint: 0 },
        Account { id: 2, name: "Rainy Day".into(), kind: AccountKind::Savings, last4: "8820".into(), balance: 1_265_000, tint: 2 },
        Account { id: 3, name: "Everyday Card".into(), kind: AccountKind::Credit, last4: "0317".into(), balance: -82_940, tint: 4 },
        Account { id: 4, name: "Index Fund".into(), kind: AccountKind::Investment, last4: "5521".into(), balance: 3_140_800, tint: 5 },
        Account { id: 5, name: "Pocket".into(), kind: AccountKind::Cash, last4: "—".into(), balance: 12_400, tint: 1 },
    ];

    let mut transactions = Vec::new();
    let mut id = 1u32;
    // Twelve months back, so analytics and the calendar both have something to show.
    for months in (0..12).rev() {
        let month = today.months_ago(months).first_of_month();
        let last_day = Day::days_in_month(month.year, month.month);
        let in_month = if months == 0 { today.day } else { last_day };

        // Salary on the 1st, rent on the 3rd: the two that anchor a month.
        transactions.push(Transaction {
            id,
            account: 1,
            merchant: "Northwind Studio".into(),
            category: Category::Income,
            amount: 452_000 + rng.range(-8_000, 12_000),
            date: Day::new(month.year, month.month, 1),
            note: "Monthly salary".into(),
            recurring: true,
            cleared: true,
        });
        id += 1;
        if in_month >= 3 {
            transactions.push(Transaction {
                id,
                account: 1,
                merchant: "Harbour Lofts".into(),
                category: Category::Housing,
                amount: -148_000,
                date: Day::new(month.year, month.month, 3),
                note: "Rent".into(),
                recurring: true,
                cleared: true,
            });
            id += 1;
        }

        for _ in 0..rng.range(16, 26) {
            let day = rng.range(1, i64::from(in_month)).max(1) as u32;
            let category = rng.weighted(&WEIGHTS);
            let names = MERCHANTS.iter().find(|(c, _)| *c == category).map_or(&[][..], |(_, n)| *n);
            let merchant = (*rng.pick(names)).to_string();
            let amount = match category {
                Category::Housing => rng.range(-40_000, -8_000),
                Category::Travel => rng.range(-120_000, -15_000),
                Category::Utilities => rng.range(-12_000, -3_500),
                Category::Subscriptions => rng.range(-2_400, -599),
                Category::Groceries => rng.range(-14_000, -1_800),
                _ => rng.range(-9_000, -800),
            };
            let account = if amount < -20_000 { 1 } else { *rng.pick(&[1u32, 1, 3, 3, 5]) };
            transactions.push(Transaction {
                id,
                account,
                merchant,
                category,
                amount,
                date: Day::new(month.year, month.month, day),
                note: String::new(),
                recurring: false,
                cleared: months > 0 || day + 2 < in_month,
            });
            id += 1;
        }
    }
    // Newest first is what every list wants; ties break on id so the order never wobbles.
    transactions.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));

    let budgets = vec![
        Budget { id: 1, category: Category::Groceries, limit: 60_000, period: Period::Monthly, carry_over: false },
        Budget { id: 2, category: Category::Dining, limit: 30_000, period: Period::Monthly, carry_over: false },
        Budget { id: 3, category: Category::Transport, limit: 18_000, period: Period::Monthly, carry_over: true },
        Budget { id: 4, category: Category::Shopping, limit: 25_000, period: Period::Monthly, carry_over: false },
        Budget { id: 5, category: Category::Entertainment, limit: 12_000, period: Period::Monthly, carry_over: false },
        Budget { id: 6, category: Category::Subscriptions, limit: 8_000, period: Period::Monthly, carry_over: false },
    ];

    let goals = vec![
        Goal {
            id: 1,
            name: "Emergency fund".into(),
            symbol: "umbrella".into(),
            target: 900_000,
            saved: 612_000,
            due: today.months_ago(0).plus_days(240),
            tint: 2,
            contributions: (0..6)
                .map(|i| Contribution { date: today.months_ago(5 - i).first_of_month(), amount: 85_000 + i64::from(i) * 4_000 })
                .collect(),
        },
        Goal {
            id: 2,
            name: "Japan in spring".into(),
            symbol: "airplane".into(),
            target: 420_000,
            saved: 184_500,
            due: today.months_ago(0).plus_days(150),
            tint: 1,
            contributions: (0..4)
                .map(|i| Contribution { date: today.months_ago(3 - i).first_of_month(), amount: 46_000 })
                .collect(),
        },
        Goal {
            id: 3,
            name: "New laptop".into(),
            symbol: "laptopcomputer".into(),
            target: 260_000,
            saved: 260_000,
            due: today.plus_days(20),
            tint: 5,
            contributions: (0..5).map(|i| Contribution { date: today.months_ago(4 - i).first_of_month(), amount: 52_000 }).collect(),
        },
    ];

    let recurring = vec![
        Recurring { id: 1, name: "Harbour Lofts".into(), category: Category::Housing, amount: -148_000, period: Period::Monthly, next: next_on(today, 3), paused: false },
        Recurring { id: 2, name: "Northgrid Power".into(), category: Category::Utilities, amount: -9_400, period: Period::Monthly, next: next_on(today, 11), paused: false },
        Recurring { id: 3, name: "Fibrelink".into(), category: Category::Utilities, amount: -5_900, period: Period::Monthly, next: next_on(today, 14), paused: false },
        Recurring { id: 4, name: "Lumen Music".into(), category: Category::Subscriptions, amount: -1_199, period: Period::Monthly, next: next_on(today, 18), paused: false },
        Recurring { id: 5, name: "Cloudstore 200GB".into(), category: Category::Subscriptions, amount: -599, period: Period::Monthly, next: next_on(today, 22), paused: false },
        Recurring { id: 6, name: "Forge IDE".into(), category: Category::Subscriptions, amount: -18_000, period: Period::Yearly, next: next_on(today, 27), paused: true },
        Recurring { id: 7, name: "Metro Card".into(), category: Category::Transport, amount: -4_500, period: Period::Weekly, next: today.plus_days(2), paused: false },
        Recurring { id: 8, name: "Northwind Studio".into(), category: Category::Income, amount: 452_000, period: Period::Monthly, next: next_on(today, 1), paused: false },
    ];

    let alerts = first_alerts(today, &transactions, &budgets, &recurring);

    Ledger {
        profile: Profile::default(),
        accounts,
        transactions,
        budgets,
        goals,
        recurring,
        alerts,
        recent_searches: Vec::new(),
    }
}

/// The news of a fresh ledger. Each line is worked out from the ledger it is about, so that it is true on whatever day the
/// application is opened for the first time.
fn first_alerts(today: Day, transactions: &[Transaction], budgets: &[Budget], recurring: &[Recurring]) -> Vec<Alert> {
    let spent = |category: Category, month: Day, until: u32| -> Cents {
        let counts = |t: &&Transaction| t.category == category && t.amount < 0 && t.date.same_month(month) && t.date.day <= until;
        transactions.iter().filter(counts).map(|t| -t.amount).sum()
    };
    // The budget in most trouble, as a share of its limit.
    let share = |budget: &Budget| spent(budget.category, today, 31) * 100 / budget.limit.max(1);
    let (tightest, used) = budgets.iter().map(|b| (b.category, share(b))).max_by_key(|(_, used)| *used).unwrap_or((Category::Dining, 0));
    let name = tightest.label();
    let left = Day::days_in_month(today.year, today.month) - today.day;
    let days = if left == 1 { "1 day".to_string() } else { format!("{left} days") };
    let budget = if used > 100 {
        (AlertKind::BudgetExceeded, format!("{name} is over budget"), format!("It is {}% past its limit, with {days} of the month to go.", used - 100))
    } else {
        (AlertKind::Insight, format!("{name} is closest to its limit"), format!("{used}% of it is spent, with {days} of the month to go."))
    };
    let on = |day: Day| format!("{} {}", day.day, Day::month_short(day.month));
    let bill = recurring.iter().filter(|r| !r.paused && r.amount < 0 && r.period == Period::Monthly).min_by_key(|r| r.next.ordinal());
    let (bill, bill_day) = bill.map_or(("A bill", today), |bill| (bill.name.as_str(), bill.next));
    // Half a month is held against the same half of the last one.
    let (now, then) = (spent(Category::Groceries, today, 31), spent(Category::Groceries, today.months_ago(1), today.day));
    let groceries = match (now - then) * 100 / then.max(1) {
        _ if then == 0 => "Groceries have a new month".to_string(),
        0 => "Groceries are as they were".to_string(),
        down if down < 0 => format!("Groceries are down {}%", -down),
        up => format!("Groceries are up {up}%"),
    };
    let news = [
        (budget.0, budget.1, budget.2, false),
        (AlertKind::BillDue, format!("{bill} is due on {}", on(bill_day)), "It goes out on its own. See that there is enough for it.".into(), false),
        (AlertKind::GoalReached, "New laptop is fully funded".into(), "It is all there. Spend it whenever you like.".into(), false),
        (AlertKind::Insight, groceries, "Compared with this day last month.".into(), true),
        (AlertKind::Insight, "Forge IDE is paused".into(), "It is not counted in what goes out every month. Delete it if you are done with it.".into(), true),
    ];
    (1..).zip(news).map(|(id, (kind, title, body, read))| Alert { id, kind, title, body, date: today, read }).collect()
}

/// The next time the month reaches `day`, counting today as already past.
fn next_on(today: Day, day: u32) -> Day {
    if day > today.day {
        Day::new(today.year, today.month, day.min(Day::days_in_month(today.year, today.month)))
    } else {
        let next = if today.month == 12 { Day::new(today.year + 1, 1, 1) } else { Day::new(today.year, today.month + 1, 1) };
        Day::new(next.year, next.month, day.min(Day::days_in_month(next.year, next.month)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Day = Day::new(2026, 12, 12);

    #[test]
    fn a_day_knows_its_calendar() {
        assert_eq!(Day::days_in_month(2024, 2), 29, "a leap year");
        assert_eq!(Day::days_in_month(2026, 2), 28);
        assert_eq!(Day::days_in_month(1900, 2), 28, "a century that is not a leap year");
        assert_eq!(Day::new(2026, 1, 31).plus_days(1), Day::new(2026, 2, 1));
        assert_eq!(Day::new(2026, 12, 31).plus_days(1), Day::new(2027, 1, 1));
        assert_eq!(Day::new(2026, 3, 31).months_ago(1), Day::new(2026, 2, 28), "no 31st of February");
        assert_eq!(Day::new(2026, 1, 15).months_ago(2), Day::new(2025, 11, 15));
        // 1 January 1970 was a Thursday; 12 December 2026 is a Saturday.
        assert_eq!(Day::new(1970, 1, 1).weekday(), 3);
        assert_eq!(TODAY.weekday(), 5);
        assert!(Day::new(2026, 12, 1) < Day::new(2026, 12, 2));
    }

    #[test]
    fn the_same_seed_always_makes_the_same_year() {
        let a = generate(TODAY, 7);
        let b = generate(TODAY, 7);
        assert_eq!(a, b, "a demo must look the same every launch");
        assert_ne!(generate(TODAY, 8).transactions, a.transactions, "a different seed is a different year");
    }

    #[test]
    fn a_generated_year_is_plausible_enough_to_show() {
        let ledger = generate(TODAY, 7);
        assert_eq!(ledger.accounts.len(), 5);
        assert!(ledger.transactions.len() > 200, "{}", ledger.transactions.len());
        assert!(ledger.transactions.windows(2).all(|p| p[0].date >= p[1].date), "newest first");
        assert!(ledger.transactions.iter().all(|t| t.date <= TODAY), "nothing is from the future");
        assert!(ledger.transactions.iter().any(|t| t.category == Category::Income));
        assert!(ledger.transactions.iter().filter(|t| t.is_expense()).count() > 150);
        let income: Cents = ledger.transactions.iter().filter(|t| t.amount > 0).map(|t| t.amount).sum();
        let spent: Cents = ledger.transactions.iter().filter(|t| t.amount < 0).map(|t| t.amount).sum();
        assert!(income + spent > 0, "a year that saves nothing is a depressing demo");
        assert!(ledger.goals.iter().any(|g| g.progress() >= 1.0), "one goal is reached, to show that state");
        assert_eq!(ledger.goals[0].remaining(), 288_000);
    }

    #[test]
    fn the_first_news_is_true_on_any_day() {
        for today in [TODAY, Day::new(2027, 2, 28), Day::new(2027, 6, 1), Day::new(2028, 2, 29)] {
            let ledger = generate(today, 7);
            let bill = ledger.recurring.iter().filter(|r| r.amount < 0 && !r.paused && r.period == Period::Monthly).min_by_key(|r| r.next.ordinal());
            let bill = bill.expect("a bill");
            assert_eq!(ledger.alerts[1].title, format!("{} is due on {} {}", bill.name, bill.next.day, Day::month_short(bill.next.month)));
            let is_over = ledger.budgets.iter().any(|budget| {
                let of_it = |t: &&Transaction| t.category == budget.category && t.is_expense() && t.date.same_month(today);
                -ledger.transactions.iter().filter(of_it).map(|t| t.amount).sum::<Cents>() > budget.limit + budget.limit / 100
            });
            assert_eq!(is_over, ledger.alerts[0].kind == AlertKind::BudgetExceeded, "{today:?}: {}", ledger.alerts[0].body);
        }
    }

    #[test]
    fn a_goal_knows_what_a_month_has_to_bring() {
        let goal = generate(TODAY, 7).goals.swap_remove(1);
        let due = |due| Goal { target: 100_000, saved: 40_000, due, ..goal.clone() };
        assert_eq!(due(Day::new(2027, 2, 1)).a_month_from(TODAY), Some(30_000), "across a year end");
        assert_eq!(due(Day::new(2026, 12, 31)).a_month_from(TODAY), None, "there is no month left to spread it over");
        assert_eq!(due(Day::new(2025, 1, 1)).a_month_from(TODAY), None);
        assert_eq!(Goal { saved: 100_000, ..due(Day::new(2027, 2, 1)) }.a_month_from(TODAY), Some(0));
    }

    #[test]
    fn a_goal_knows_whether_it_will_be_reached() {
        let goal = generate(TODAY, 7).goals.swap_remove(1);
        let paid = |amount| (1..=3).map(|back| Contribution { date: TODAY.months_ago(back - 1).first_of_month(), amount }).collect();
        // Sixty thousand to go, in two months.
        let of = |amount| Goal { target: 100_000, saved: 40_000, due: Day::new(2027, 2, 1), contributions: paid(amount), ..goal.clone() };
        assert_eq!(of(30_000).pace(TODAY), Pace::OnTrack);
        assert_eq!(of(29_000).pace(TODAY), Pace::Behind);
        assert_eq!(Goal { due: Day::new(2026, 12, 31), ..of(30_000) }.pace(TODAY), Pace::Behind, "no month is left");
        assert_eq!(Goal { saved: 100_000, ..of(0) }.pace(TODAY), Pace::Reached);
        let begun_today = Goal { saved: 0, contributions: Vec::new(), ..of(0) };
        assert_eq!(begun_today.pace(TODAY), Pace::NotBegun, "nobody is behind on the first day");
        assert_eq!(Goal { due: Day::new(2026, 1, 1), ..begun_today }.pace(TODAY), Pace::Behind);
    }

    #[test]
    fn a_recurring_bill_knows_what_it_costs_a_month() {
        let yearly = Recurring { id: 1, name: "Forge".into(), category: Category::Subscriptions, amount: -18_000, period: Period::Yearly, next: TODAY, paused: false };
        assert_eq!(yearly.monthly_cost(), -1_500);
        let weekly = Recurring { period: Period::Weekly, amount: -4_500, ..yearly.clone() };
        assert_eq!(weekly.monthly_cost(), -19_500);
        let paused = Recurring { paused: true, ..yearly };
        assert_eq!(paused.monthly_cost(), 0, "a paused bill costs nothing");
    }
}
