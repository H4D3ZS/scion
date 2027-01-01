//! The ledger as a table that any other program reads.

use crate::data::{Category, Day, Ledger};

/// Every transaction, oldest first, as comma-separated values (RFC 4180) under a line with the names of the columns. Dates are
/// `2026-12-31` and amounts `-12.50` everywhere: this is read by a program, and not by the owner of a phone in one place.
#[must_use]
pub fn csv(ledger: &Ledger) -> String {
    let mut out = String::from("date,account,payee,category,amount,currency,note,status\r\n");
    for t in ledger.transactions.iter().rev() {
        let account = ledger.accounts.iter().find(|a| a.id == t.account).map_or("", |a| a.name.as_str());
        let sign = if t.amount < 0 { "-" } else { "" };
        let amount = format!("{sign}{}.{:02}", t.amount.unsigned_abs() / 100, t.amount.unsigned_abs() % 100);
        let status = if t.date > ledger.as_of { "planned" } else if t.cleared { "cleared" } else { "pending" };
        let cells = [&date(t.date), account, &t.merchant, Category::label(t.category), &amount, &ledger.profile.currency, &t.note, status];
        out.push_str(&cells.map(cell).join(","));
        out.push_str("\r\n");
    }
    out
}

/// What to call the file.
#[must_use]
pub fn file_name(today: Day) -> String {
    format!("ledger-{}.csv", date(today))
}

fn date(day: Day) -> String {
    format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

/// A cell with what would end it in quotes.
fn cell(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Account, AccountKind, Transaction, generate};

    #[test]
    fn a_row_says_everything_and_no_text_breaks_it() {
        let today = Day::new(2027, 1, 9);
        let account = Account { id: 1, name: "Main, joint".into(), kind: AccountKind::Checking, last4: String::new(), balance: 0, tint: 0 };
        let paid = |amount, date| Transaction {
            id: 1, account: 1, merchant: "The \"Fig\"".into(), category: Category::Dining, amount, date, note: "two\nlines".into(), recurring: false, cleared: true,
        };
        let ledger = Ledger { accounts: vec![account], transactions: vec![paid(5, today.plus_days(1)), paid(-1_250, today)], as_of: today, ..Ledger::default() };
        assert_eq!(
            csv(&ledger),
            "date,account,payee,category,amount,currency,note,status\r\n\
             2027-01-09,\"Main, joint\",\"The \"\"Fig\"\"\",Dining,-12.50,USD,\"two\nlines\",cleared\r\n\
             2027-01-10,\"Main, joint\",\"The \"\"Fig\"\"\",Dining,0.05,USD,\"two\nlines\",planned\r\n"
        );
        assert_eq!(file_name(today), "ledger-2027-01-09.csv");
    }

    #[test]
    fn nothing_is_left_out() {
        let ledger = generate(Day::new(2027, 1, 9), 7);
        assert_eq!(csv(&ledger).lines().count(), ledger.transactions.len() + 1);
    }
}
