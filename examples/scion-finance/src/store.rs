//! The one place the app's data lives, and the questions screens ask of it.
//!
//! The whole ledger is one signal holding one `Rc<Ledger>`. A change clones it, edits the clone,
//! writes it to `scion::storage` and puts it back, so every screen reading it re-renders and the
//! next launch starts where this one stopped. For a ledger of a few hundred transactions that is
//! both the simplest thing that works and fast enough to be invisible: the queries below are
//! what cost anything, and they are plain iteration.

use std::path::PathBuf;
use std::rc::Rc;

use scion::prelude::*;
use scion::storage::{self, Loaded, SaveFile, StorageFault};

use crate::data::{
    Account, AccountKind, Alert, Appearance, Budget, Category, Cents, Contribution, Day, Goal, Ledger, Profile,
    Recurring, Transaction, generate,
};
use crate::domain::alerts;
use crate::domain::balance::{Removed, Transfer};
use crate::domain::budget::{self, Standing};
use crate::domain::passcode::{Refusal, Request};
use crate::domain::search::{self, Filter, SearchResults};
use crate::domain::{balance, export, recurrence, report};
use crate::security;

mod saved;

use saved::SavedLedger;

/// Where the ledger is kept between launches.
const LEDGER_KEY: &str = "finance.ledger";
/// Bumped when the shape of [`Ledger`] changes in a way an old save cannot survive, which sets every
/// older save aside. A new field is not such a change: see [`saved`].
const LEDGER_VERSION: &str = "finance.version";
/// The current shape.
const VERSION: u32 = 1;
/// The id of the alert that stands for a [`StorageFault`]. It is never saved.
const FAULT_ALERT: u32 = u32::MAX;

/// A handle to the app's data: `Copy`, so a screen keeps one in a closure without ceremony.
#[derive(Clone, Copy)]
pub struct Store {
    ledger: Signal<Rc<Ledger>>,
    /// Counts the changes, so a screen can be keyed on "the ledger moved" without reading it all.
    revision: Signal<u64>,
    /// Today. At midnight the screens are built again, over a store with the next day.
    pub today: Day,
    /// Where to save. `None` is no file at all.
    file: Signal<Option<Rc<SaveFile>>>,
    /// What is wrong between the ledger and the disk, if anything is.
    fault: Signal<Option<StorageFault>>,
}

/// The ledger as the disk has it, read once and before there is a runtime: the whole tree is built for one appearance, and
/// which one the owner picked is in there.
pub struct Opened {
    document: Ledger,
    today: Day,
    file: Option<SaveFile>,
    fault: Option<StorageFault>,
    /// Nothing usable was there, so this has to be written.
    is_new: bool,
}

impl Opened {
    /// Reads the save of this app.
    ///
    /// A save that is there and cannot be used is neither found nor missing: it is kept, the app opens empty, and
    /// [`Store::storage_fault`] and the alerts say so.
    #[must_use]
    pub fn read(today: Day) -> Self {
        // A `wasm32` guest has no disk, so there is nothing to find and nothing to warn about.
        if cfg!(target_family = "wasm") { Self::fresh(today) } else { Self::read_at(today, storage::app_data_path("")) }
    }

    fn read_at(today: Day, root: impl Into<PathBuf>) -> Self {
        let file = SaveFile::new(root, LEDGER_KEY, LEDGER_VERSION, VERSION);
        let (mut document, fault, is_new) = match file.load::<SavedLedger>() {
            Loaded::Found(saved) => (saved.open(today), None, false),
            Loaded::Missing => (generate(today, 7), None, true),
            Loaded::Unusable(fault) => (saved::blank(today, &fault), Some(fault), true),
        };
        // Days have gone by since it was written: what became due in them has moved its account.
        bring_up_to(&mut document, today);
        Self { document, today, file: Some(file), fault, is_new }
    }

    /// What a first launch has, with no file behind it.
    fn fresh(today: Day) -> Self {
        Self { document: generate(today, 7), today, file: None, fault: None, is_new: false }
    }

    /// The appearance the owner picked. A first launch follows the system.
    #[must_use]
    pub fn appearance(&self) -> Appearance {
        self.document.profile.appearance
    }
}

impl Store {
    /// Loads the saved ledger, or writes a fresh one on a first launch. See [`Opened`].
    #[must_use]
    pub fn load(cx: &UiContext<'_>, today: Day) -> Self {
        Self::open(cx, Opened::read(today))
    }

    /// A store that saves under `root` instead of the app data directory, for tests.
    #[must_use]
    pub fn at(cx: &UiContext<'_>, today: Day, root: impl Into<PathBuf>) -> Self {
        Self::open(cx, Opened::read_at(today, root))
    }

    /// The store of what was read.
    #[must_use]
    pub fn open(cx: &UiContext<'_>, opened: Opened) -> Self {
        let Opened { document, today, file, fault, is_new } = opened;
        let store = Self {
            ledger: cx.create_signal(Rc::new(document)),
            revision: Self::first_revision(cx),
            today,
            file: cx.create_signal(file.map(Rc::new)),
            fault: cx.create_signal(fault),
        };
        if is_new {
            store.save();
        }
        store.come_to_today()
    }

    /// The ledger of an application that goes on is the one it had, and maybe that of yesterday.
    fn come_to_today(self) -> Self {
        if self.ledger.with_untracked(|ledger| ledger.as_of) != self.today {
            self.update(|_| {});
        }
        self
    }

    /// Screens are keyed on the revision, and what a screen kept while the app was away is found under its key.
    fn first_revision(cx: &UiContext<'_>) -> Signal<u64> {
        let revision = cx.create_signal(0);
        cx.restores(revision);
        revision
    }

    /// A store with no file behind it at all, for a headless layout test.
    #[must_use]
    pub fn in_memory(cx: &UiContext<'_>, today: Day) -> Self {
        Self::open(cx, Opened::fresh(today))
    }

    /// Writes the ledger out. Called for you by every change. A write that fails leaves the last good
    /// save alone, keeps the change in memory for the next one, and is told by
    /// [`Self::storage_fault`].
    pub fn save(self) {
        let Some(file) = self.file.with(Clone::clone) else { return };
        let outcome = self.ledger.with(|ledger| file.save(&**ledger));
        let before = self.storage_fault();
        let after = match outcome {
            Err(fault) => Some(fault),
            // A save that works answers one that did not. It does not bring back what was set aside.
            Ok(()) => before.clone().filter(|f| matches!(f, StorageFault::SetAside { .. })),
        };
        if after != before {
            self.fault.set(after);
        }
    }

    /// What is wrong between the ledger and the disk, if anything is. It subscribes, and its
    /// `title()` and `to_string()` are written for the owner. Ask it after a change, before saying
    /// "Saved".
    #[must_use]
    pub fn storage_fault(self) -> Option<StorageFault> {
        self.fault.get()
    }

    /// Why the last change is not on the disk, if it is not. A save that was set aside is not a
    /// reason: that is about what was there before, and saving works.
    #[must_use]
    pub fn unsaved(self) -> Option<StorageFault> {
        self.storage_fault().filter(|fault| !matches!(fault, StorageFault::SetAside { .. }))
    }

    /// The alert for a fault that is not part of the ledger, because it is about not saving one.
    fn fault_alert(self) -> Option<Alert> {
        self.unsaved().map(|fault| saved::alert(&fault, FAULT_ALERT, self.today))
    }

    /// Reads the ledger without subscribing anything to it.
    #[must_use]
    pub fn snapshot(self) -> Rc<Ledger> {
        self.ledger.get()
    }

    /// Runs `read` over the ledger, subscribing whatever is being evaluated to changes.
    pub fn with<R>(self, read: impl FnOnce(&Ledger) -> R) -> R {
        self.ledger.with(|ledger| read(ledger))
    }

    /// Changes the ledger and saves it.
    ///
    /// A screen that is *bound* to the ledger — a `.reactive(..)` closure, a `VirtualList`, a
    /// `cx.dynamic(..)` keyed on [`Self::revision`] — follows this. A plain stack that read the
    /// ledger while it was being built does not: it keeps whatever it worked out then.
    pub fn update(self, change: impl FnOnce(&mut Ledger)) {
        let mut next = (*self.ledger.get()).clone();
        change(&mut next);
        bring_up_to(&mut next, self.today);
        self.ledger.set(Rc::new(next));
        self.revision.update(|n| *n = n.wrapping_add(1));
        self.save();
    }

    /// Shows the app over another ledger, or with a disk that refuses, for a look at a screen in a state that is hard to bring
    /// about. Nothing is written.
    pub(crate) fn pretend(self, change: impl FnOnce(&mut Ledger), fault: Option<StorageFault>) {
        let mut next = (*self.ledger.get_untracked()).clone();
        change(&mut next);
        bring_up_to(&mut next, self.today);
        self.ledger.set(Rc::new(next));
        self.revision.update(|n| *n = n.wrapping_add(1));
        self.fault.set(fault);
    }

    /// How many times the ledger has changed. The key a screen whose content is worked out from
    /// the ledger is rebuilt on: `cx.dynamic(ContainerKind::VStack, move || store.revision(), ..)`.
    #[must_use]
    pub fn revision(self) -> u64 {
        self.revision.get()
    }

    /// Throws away every change and makes a fresh year, for the same person.
    pub fn reset(self) {
        self.start_over(generate(self.today, 7), self.profile());
    }

    /// Throws away every change and leaves nothing, for the same person: no account, no payment, no goal.
    pub fn reset_to_nothing(self) {
        self.start_over(Ledger::empty(Profile::default(), self.today), self.profile());
    }

    /// Throws away everything, the person and their lock included. The passcode goes last, once the
    /// ledger it locked is off the disk.
    pub fn erase(self) {
        self.start_over(generate(self.today, 7), Profile::default());
        if self.unsaved().is_none() {
            security::forget(&mut *security::device());
        }
    }

    /// The copies of saves that could not be read go too, once there is a ledger to take their place:
    /// both of these are asked for with "nothing can be recovered".
    fn start_over(self, fresh: Ledger, profile: Profile) {
        self.update(|ledger| *ledger = Ledger { profile, ..fresh });
        // An export is a copy of what is to go.
        let _ = std::fs::remove_dir_all(exports());
        if self.unsaved().is_some() {
            return;
        }
        if let Some(file) = self.file.with(Clone::clone) {
            self.fault.set(file.erase_copies().err());
        }
    }

    /// Writes the ledger into a file that any other program reads, and says where it is. The one before it goes.
    ///
    /// # Errors
    ///
    /// Why there is no file.
    pub fn export(self) -> std::io::Result<PathBuf> {
        let dir = exports();
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(export::file_name(self.today));
        std::fs::write(&file, self.with(export::csv))?;
        Ok(file)
    }

    // -- the lock ------------------------------------------------------------------------------

    /// Whether `entered` opens the app.
    ///
    /// # Errors
    ///
    /// Why it does not.
    pub fn opens_to(self, entered: &str) -> Result<(), Refusal> {
        security::unlock(&self.profile(), &*security::device(), entered)
    }

    /// Whether the phone may open the lock by recognising its owner.
    #[must_use]
    pub fn may_recognise(self) -> bool {
        security::may_recognise(&self.profile(), &*security::device())
    }

    /// Carries out `request` on this device: the digits in its secure store, the rest in the ledger.
    /// Says which way the lock now is.
    ///
    /// Choosing about the lock is the last step of onboarding, so it finishes it, in the same write. In
    /// two, a launch between them would ask someone still being set up for a passcode they had set.
    ///
    /// # Errors
    ///
    /// Why nothing was changed.
    pub fn change_lock(self, request: &Request) -> Result<bool, Refusal> {
        security::change(&self.profile(), &mut *security::device(), request, |lock| {
            self.update_profile(|p| {
                p.onboarded = true;
                p.lock = lock;
                p.legacy_pin.clear();
            });
            self.unsaved().is_none()
        })
    }

    // -- the questions screens ask -------------------------------------------------------------

    /// The currency symbol every amount is drawn with.
    #[must_use]
    pub fn currency(self) -> String {
        self.with(|l| l.profile.currency.clone())
    }

    /// Everything owned minus everything owed.
    #[must_use]
    pub fn net_worth(self) -> Cents {
        self.with(|l| balance::total(&l.accounts))
    }

    /// The account with this id.
    #[must_use]
    pub fn account(self, id: u32) -> Option<Account> {
        self.with(|l| l.accounts.iter().find(|a| a.id == id).cloned())
    }

    /// What an account is called, or `Unknown` if it has been deleted under a transaction.
    #[must_use]
    pub fn account_name(self, id: u32) -> String {
        self.account(id).map_or_else(|| "Unknown".to_string(), |a| a.name)
    }

    /// Accounts of one kind, in the order they were added.
    #[must_use]
    pub fn accounts_of(self, kind: AccountKind) -> Vec<Account> {
        self.with(|l| l.accounts.iter().filter(|a| a.kind == kind).cloned().collect())
    }

    /// The transaction with this id.
    #[must_use]
    pub fn transaction(self, id: u32) -> Option<Transaction> {
        self.with(|l| l.transactions.iter().find(|t| t.id == id).cloned())
    }

    /// Transactions matching `filter`, newest first.
    #[must_use]
    pub fn transactions(self, filter: &Filter) -> Vec<Transaction> {
        self.with(|l| l.transactions.iter().filter(|t| filter.matches(t)).cloned().collect())
    }

    /// The day up to which `month` is counted: all of a month that is over, and the running one as far as it has come.
    fn until(self, month: Day) -> Day {
        if month.same_month(self.today) { self.today } else { month.last_of_month() }
    }

    /// The day that `month` is held against: the same day of the month before for the running one, and otherwise all of that month.
    /// Half a month against a whole one says nothing.
    fn before(self, month: Day) -> Day {
        if month.same_month(self.today) { self.today.months_ago(1) } else { month.months_ago(1).last_of_month() }
    }

    /// Spending by category in `month`, biggest first, ignoring income and transfers.
    #[must_use]
    pub fn spending_by_category(self, month: Day) -> Vec<(Category, Cents)> {
        self.with(|l| report::by_category(&l.transactions, self.until(month)))
    }

    /// Everything spent in `month`.
    #[must_use]
    pub fn spent_in(self, month: Day) -> Cents {
        self.with(|l| report::spent(&l.transactions, self.until(month)))
    }

    /// What `month` is held against: what the month before it had cost by the same day.
    #[must_use]
    pub fn spent_before(self, month: Day) -> Cents {
        self.with(|l| report::spent(&l.transactions, self.before(month)))
    }

    /// Everything earned in `month`.
    #[must_use]
    pub fn earned_in(self, month: Day) -> Cents {
        self.with(|l| report::earned(&l.transactions, self.until(month)))
    }

    /// Spent on one category in `month`.
    #[must_use]
    pub fn spent_on(self, category: Category, month: Day) -> Cents {
        self.with(|l| report::spent_on(&l.transactions, category, self.until(month)))
    }

    /// What `month` is held against in one category: the month before by the same day.
    #[must_use]
    pub fn spent_before_on(self, category: Category, month: Day) -> Cents {
        self.with(|l| report::spent_on(&l.transactions, category, self.before(month)))
    }

    /// Earned and spent for each of the last `months` months, oldest first.
    #[must_use]
    pub fn cash_flow(self, months: u32) -> Vec<(Day, Cents, Cents)> {
        self.with(|l| report::cash_flow(&l.transactions, self.today, months))
    }

    /// An account's balance after each of the last `days` days, oldest first, worked backwards
    /// from today's balance through its transactions.
    #[must_use]
    pub fn balance_history(self, account: u32, days: u32) -> Vec<Cents> {
        self.with(|l| {
            let held = l.accounts.iter().find(|a| a.id == account);
            held.map_or_else(Vec::new, |a| balance::history(a, &l.transactions, self.today, days as usize))
        })
    }

    /// What the account with this id held after each of its transactions, by their ids.
    #[must_use]
    pub fn balances_after(self, account: u32) -> Vec<(u32, Cents)> {
        self.with(|l| {
            let held = l.accounts.iter().find(|a| a.id == account);
            held.map_or_else(Vec::new, |a| balance::after_each(a, &l.transactions, self.today))
        })
    }

    /// What everything together was worth after each of the last `days` days, oldest first.
    #[must_use]
    pub fn worth_history(self, days: usize) -> Vec<Cents> {
        self.with(|l| balance::worth(&l.accounts, &l.transactions, self.today, days))
    }

    /// Spent this month so far, and in the month before by the same day.
    #[must_use]
    pub fn pace(self) -> (Cents, Cents) {
        (self.spent_in(self.today), self.spent_before(self.today))
    }

    /// What this month had cost after each of its days, and what the whole month before had.
    #[must_use]
    pub fn running_totals(self) -> (Vec<Cents>, Vec<Cents>) {
        self.with(|l| {
            let before = self.today.months_ago(1).last_of_month();
            (report::running_total(&l.transactions, self.today), report::running_total(&l.transactions, before))
        })
    }

    /// Each budget with how it stands this month, the one in most trouble first.
    #[must_use]
    pub fn standings(self) -> Vec<(Budget, Standing)> {
        self.with(|l| budget::worst_first(l, self.today))
    }

    /// How one budget stands this month.
    #[must_use]
    pub fn standing(self, budget: &Budget) -> Standing {
        self.with(|l| Standing::today(budget, l, self.today))
    }

    /// Bills, income and planned payments due in the next `days` days, soonest first.
    #[must_use]
    pub fn upcoming(self, days: u32) -> Vec<Recurring> {
        self.with(|l| recurrence::upcoming(l, self.today, days))
    }

    /// Every bill, with the day it is due next.
    #[must_use]
    pub fn bills(self) -> Vec<Recurring> {
        self.with(|l| l.recurring.iter().map(|bill| recurrence::next_unpaid(bill, &l.transactions, self.today)).collect())
    }

    /// What is due on one day and has not been paid, and what is already written down for it.
    #[must_use]
    pub fn day_agenda(self, day: Day) -> (Vec<Recurring>, Vec<Transaction>) {
        self.with(|l| {
            let moved = l.transactions.iter().filter(|t| t.date == day).cloned().collect();
            (recurrence::due_on(&l.recurring, &l.transactions, day), moved)
        })
    }

    /// The days of `month` that something is due on, for the calendar's markers.
    #[must_use]
    pub fn due_days(self, month: Day) -> Vec<u32> {
        self.with(|l| recurrence::days_due(&l.recurring, &l.transactions, month))
    }

    /// What a month's bills and subscriptions add up to.
    #[must_use]
    pub fn monthly_commitments(self) -> Cents {
        self.with(|l| recurrence::commitments(&l.recurring).1)
    }

    /// How many alerts have not been read.
    #[must_use]
    pub fn unread_alerts(self) -> usize {
        self.with(|l| l.alerts.iter().filter(|a| !a.read).count()) + usize::from(self.fault_alert().is_some())
    }

    /// Everything matching `query`, grouped by what it is.
    #[must_use]
    pub fn search(self, query: &str) -> SearchResults {
        self.with(|l| search::everywhere(l, query))
    }

    /// Remembers a search, newest first, keeping the last six.
    pub fn remember_search(self, query: &str) {
        if !query.trim().is_empty() {
            self.update(|l| search::remember(&mut l.recent_searches, query));
        }
    }

    // -- changes -------------------------------------------------------------------------------

    /// Adds a transaction and moves the account's balance with it. One that repeats has a bill that follows it.
    pub fn add_transaction(self, transaction: Transaction) {
        self.update(|l| {
            balance::record(l, transaction);
        });
    }

    /// Replaces a transaction, correcting the balances of both accounts if it moved.
    pub fn edit_transaction(self, edited: Transaction) {
        self.update(|l| balance::amend(l, edited));
    }

    /// Moves money between two of the owner's accounts, in place of transaction `instead_of` where there is one. Says whether it could.
    pub fn transfer(self, instead_of: Option<u32>, moved: Transfer) -> bool {
        let mut is_done = false;
        self.update(|l| is_done = balance::transfer(l, instead_of, moved).is_some());
        is_done
    }

    /// The transfer that a transaction is one half of.
    #[must_use]
    pub fn transfer_of(self, id: u32) -> Option<Transfer> {
        self.with(|l| balance::transfer_of(l, id))
    }

    /// Deletes a transaction and takes its amount back off the account. What it hands back can be put back.
    pub fn delete_transaction(self, id: u32) -> Option<Removed> {
        let mut gone = None;
        self.update(|l| gone = balance::remove(l, id));
        gone
    }

    /// Puts back what was deleted, as it was.
    pub fn restore_transaction(self, gone: Removed) {
        self.update(|l| balance::restore(l, gone));
    }

    /// Moves a transaction to another category, which is what a swipe does.
    pub fn recategorize(self, id: u32, category: Category) {
        self.update(|l| balance::recategorize(l, id, category));
    }

    /// Adds an account, or replaces the one with the same id. A balance that was changed is a correction, and the ledger has a
    /// line that says so.
    pub fn save_account(self, account: Account) {
        self.update(|l| {
            balance::keep_account(l, account);
        });
    }

    /// Deletes an account and everything that went through it.
    pub fn delete_account(self, id: u32) {
        self.update(|l| balance::remove_account(l, id));
    }

    /// Has an account stand in front of the others.
    pub fn put_account_first(self, id: u32) {
        self.update(|l| balance::put_first(l, id));
    }

    /// Writes down that a bill has been paid, and says on which day. `None` when there is no account to pay it from.
    pub fn pay_bill(self, id: u32) -> Option<Day> {
        let mut paid = None;
        self.update(|l| paid = recurrence::pay(l, id, self.today));
        paid
    }

    /// Adds a budget, or replaces the one with the same id.
    pub fn save_budget(self, mut budget: Budget) {
        self.update(|l| {
            if let Some(existing) = l.budgets.iter_mut().find(|b| b.id == budget.id) {
                *existing = budget;
            } else {
                budget.id = l.budgets.iter().map(|b| b.id).max().unwrap_or(0) + 1;
                l.budgets.push(budget);
            }
        });
    }

    /// Forgets a budget.
    pub fn delete_budget(self, id: u32) {
        self.update(|l| l.budgets.retain(|b| b.id != id));
    }

    /// Whether a category already has a budget other than `except`.
    #[must_use]
    pub fn budget_exists(self, category: Category, except: u32) -> bool {
        self.with(|l| l.budgets.iter().any(|b| b.category == category && b.id != except))
    }

    /// Pays into a goal, and records it.
    pub fn contribute(self, goal: u32, amount: Cents) {
        let today = self.today;
        self.update(|l| {
            if let Some(g) = l.goals.iter_mut().find(|g| g.id == goal) {
                g.saved += amount;
                g.contributions.push(Contribution { date: today, amount });
            }
        });
    }

    /// Starts saving for something, and says which goal that is.
    pub fn add_goal(self, name: impl Into<String>, target: Cents, due: Day) -> u32 {
        let id = self.with(|l| l.goals.iter().map(|g| g.id).max().unwrap_or(0)) + 1;
        let goal = Goal { id, name: name.into(), symbol: "target".into(), target, saved: 0, due, tint: (id % 6) as u8, contributions: Vec::new() };
        self.update(|l| l.goals.push(goal));
        id
    }

    /// Forgets a goal. What was put aside was never on an account, so no balance moves.
    pub fn delete_goal(self, id: u32) {
        self.update(|l| l.goals.retain(|g| g.id != id));
    }

    /// Puts a goal back that was forgotten by mistake.
    pub fn keep_goal(self, goal: Goal) {
        self.update(|l| {
            if l.goals.iter().all(|g| g.id != goal.id) {
                l.goals.push(goal);
                l.goals.sort_by_key(|g| g.id);
            }
        });
    }

    /// Pauses or restarts a recurring bill.
    pub fn toggle_recurring(self, id: u32) {
        self.update(|l| {
            if let Some(r) = l.recurring.iter_mut().find(|r| r.id == id) {
                r.paused = !r.paused;
            }
        });
    }

    /// Forgets a recurring bill.
    pub fn delete_recurring(self, id: u32) {
        self.update(|l| l.recurring.retain(|r| r.id != id));
    }

    /// Puts a bill back that was forgotten by mistake.
    pub fn keep_recurring(self, bill: Recurring) {
        self.update(|l| {
            if l.recurring.iter().all(|r| r.id != bill.id) {
                l.recurring.push(bill);
                l.recurring.sort_by_key(|r| r.id);
            }
        });
    }

    /// The bill with this id.
    #[must_use]
    pub fn recurring(self, id: u32) -> Option<Recurring> {
        self.with(|l| l.recurring.iter().find(|r| r.id == id).cloned())
    }

    /// The goal with this id.
    #[must_use]
    pub fn goal(self, id: u32) -> Option<Goal> {
        self.with(|l| l.goals.iter().find(|g| g.id == id).cloned())
    }

    /// The budget with this id.
    #[must_use]
    pub fn budget(self, id: u32) -> Option<Budget> {
        self.with(|l| l.budgets.iter().find(|b| b.id == id).cloned())
    }

    /// Marks an alert read.
    pub fn read_alert(self, id: u32) {
        self.update(|l| {
            if let Some(a) = l.alerts.iter_mut().find(|a| a.id == id) {
                a.read = true;
            }
        });
    }

    /// Marks every alert read.
    pub fn read_all_alerts(self) {
        self.update(|l| {
            for alert in &mut l.alerts {
                alert.read = true;
            }
        });
    }

    /// Dismisses an alert.
    pub fn dismiss_alert(self, id: u32) {
        self.update(|l| alerts::dismiss(l, id));
    }

    /// Every alert, newest first.
    #[must_use]
    pub fn alerts(self) -> Vec<Alert> {
        self.fault_alert().into_iter().chain(self.with(|l| l.alerts.clone())).collect()
    }

    /// Changes the profile.
    pub fn update_profile(self, change: impl FnOnce(&mut Profile)) {
        self.update(|l| change(&mut l.profile));
    }

    /// The profile as it stands.
    #[must_use]
    pub fn profile(self) -> Profile {
        self.with(|l| l.profile.clone())
    }
}

/// Where an exported ledger is kept until the next one.
fn exports() -> PathBuf {
    storage::app_data_path("exports")
}

/// Has `ledger` be about `today`: what has become due has moved its account, and the alerts say what is true now.
fn bring_up_to(ledger: &mut Ledger, today: Day) {
    balance::settle(ledger, today);
    alerts::refresh(ledger, today, crate::format::short_date);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Period, Transaction};

    const TODAY: Day = Day::new(2026, 12, 12);

    fn store(rt: &mut Runtime) -> Store {
        rt.build(|cx| Store::in_memory(cx, TODAY))
    }

    #[test]
    fn the_numbers_a_dashboard_shows_add_up() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        let net: Cents = store.with(|l| l.accounts.iter().map(|a| a.balance).sum());
        assert_eq!(store.net_worth(), net);
        let by_category = store.spending_by_category(TODAY);
        assert!(!by_category.is_empty());
        assert!(by_category.windows(2).all(|p| p[0].1 >= p[1].1), "biggest first");
        let total: Cents = by_category.iter().map(|(_, c)| c).sum();
        assert_eq!(total, store.spent_in(TODAY), "the ring and the total agree");
        assert!(by_category.iter().all(|(c, _)| c.is_spending()), "income is not spending");
        assert!(store.earned_in(TODAY) > 0);
    }

    #[test]
    fn adding_editing_and_deleting_moves_the_balance_back_where_it_was() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        let before = store.account(1).unwrap().balance;
        let count = store.with(|l| l.transactions.len());

        store.add_transaction(Transaction {
            id: 0,
            account: 1,
            merchant: "Kettle & Co".into(),
            category: Category::Dining,
            amount: -4_250,
            date: TODAY,
            note: "Lunch".into(),
            recurring: false,
            cleared: false,
        });
        assert_eq!(store.account(1).unwrap().balance, before - 4_250);
        assert_eq!(store.with(|l| l.transactions.len()), count + 1);
        let added = store.with(|l| l.transactions.iter().find(|t| t.note == "Lunch").cloned()).unwrap();
        assert_eq!(store.with(|l| l.transactions[0].id), added.id, "today's transaction is at the top");

        // Move it to another account and make it bigger: both balances follow.
        let moved = Transaction { account: 5, amount: -6_000, ..added.clone() };
        store.edit_transaction(moved);
        assert_eq!(store.account(1).unwrap().balance, before);
        assert_eq!(store.account(5).unwrap().balance, 12_400 - 6_000);

        store.delete_transaction(added.id);
        assert_eq!(store.account(5).unwrap().balance, 12_400);
        assert_eq!(store.with(|l| l.transactions.len()), count);
    }

    #[test]
    fn a_balance_history_ends_on_the_balance_the_account_says_it_has() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        let history = store.balance_history(1, 30);
        assert_eq!(history.len(), 30);
        assert_eq!(*history.last().unwrap(), store.account(1).unwrap().balance);
        let flow = store.cash_flow(6);
        assert_eq!(flow.len(), 6);
        assert!(flow[0].0 < flow[5].0, "oldest first");
        assert!(flow.iter().all(|(_, earned, _)| *earned > 0));
    }

    #[test]
    fn what_was_asked_is_remembered_in_the_ledger() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        assert_eq!(store.search("japan").total(), 1);
        store.remember_search("Japan");
        store.remember_search("rent");
        store.remember_search("japan");
        assert_eq!(store.with(|l| l.recent_searches.clone()), vec!["japan", "rent"], "newest first, no duplicates");
    }

    #[test]
    fn money_put_into_a_goal_stays_there_and_is_recorded() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        let before = store.goal(2).unwrap();
        store.contribute(2, 25_000);
        let after = store.goal(2).unwrap();
        assert_eq!(after.saved, before.saved + 25_000);
        assert_eq!(after.contributions.len(), before.contributions.len() + 1);
        assert_eq!(after.contributions.last().unwrap().date, TODAY);
        assert!(after.progress() > before.progress());
        assert_eq!(store.goal(3).unwrap().remaining(), 0, "a funded goal needs nothing");
    }

    #[test]
    fn a_budget_cannot_quietly_double_up_on_a_category() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        assert!(store.budget_exists(Category::Dining, 0));
        assert!(!store.budget_exists(Category::Dining, 2), "except itself, when editing");
        assert!(!store.budget_exists(Category::Travel, 0));
        store.save_budget(crate::data::Budget { id: 0, category: Category::Travel, limit: 40_000, period: Period::Monthly, carry_over: false });
        assert!(store.budget_exists(Category::Travel, 0));
        let added = store.with(|l| l.budgets.last().cloned()).unwrap();
        assert_eq!(added.id, 7, "ids keep going up");
        store.delete_budget(added.id);
        assert!(!store.budget_exists(Category::Travel, 0));
    }

    #[test]
    fn bills_come_round_in_the_order_they_are_due() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        let soon = store.upcoming(30);
        assert!(!soon.is_empty());
        assert!(soon.windows(2).all(|p| p[0].next.ordinal() <= p[1].next.ordinal()), "soonest first");
        assert!(soon.iter().all(|r| !r.paused), "a paused bill is not due");
        assert!(store.monthly_commitments() < 0, "bills are money going out");
        let days = store.due_days(TODAY);
        assert!(days.windows(2).all(|p| p[0] < p[1]), "sorted, no duplicates");
        store.toggle_recurring(1);
        assert!(store.recurring(1).unwrap().paused);
        assert!(!store.upcoming(60).iter().any(|r| r.id == 1));
    }

    #[test]
    fn alerts_can_be_read_and_dismissed() {
        let mut rt = Runtime::new();
        let store = store(&mut rt);
        let all = store.alerts();
        let unread = all.iter().filter(|alert| !alert.read).count();
        assert!(unread >= 2 && unread < all.len(), "{all:#?}");
        assert_eq!(store.unread_alerts(), unread);
        let ids: Vec<u32> = all.iter().filter(|alert| !alert.read).map(|alert| alert.id).collect();
        store.read_alert(ids[0]);
        assert_eq!(store.unread_alerts(), unread - 1);
        store.dismiss_alert(ids[1]);
        assert_eq!(store.alerts().len(), all.len() - 1);
        store.read_all_alerts();
        assert_eq!(store.unread_alerts(), 0);
        store.contribute(1, 100);
        assert_eq!((store.unread_alerts(), store.alerts().len()), (0, all.len() - 1), "another change brings none of them back");
    }
}
