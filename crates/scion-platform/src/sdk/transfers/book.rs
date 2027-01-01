//! Which transfers the app means, on disk. The system goes on with a transfer whatever becomes of the app, and says of one
//! only what it was started with. So each has a number beside its name, and what comes from one that is not in the book
//! goes nowhere: it was replaced, or it is of somebody who has signed out.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use scion_core::Failure;

use super::Label;

struct Book {
    /// Where it is kept. Only in memory without one.
    file: Option<PathBuf>,
    current: BTreeMap<String, u64>,
}

static BOOK: Mutex<Book> = Mutex::new(Book { file: None, current: BTreeMap::new() });

fn with_book<T>(f: impl FnOnce(&mut Book) -> T) -> T {
    f(&mut BOOK.lock().unwrap_or_else(PoisonError::into_inner))
}

impl Book {
    /// Puts `next` in place of what is there, or changes nothing.
    fn turn(&mut self, next: BTreeMap<String, u64>) -> Result<(), Failure> {
        if let Some(file) = &self.file {
            let fresh = file.with_extension("new");
            fs::write(&fresh, serde_json::to_vec(&next)?)?;
            fs::rename(&fresh, file)?;
        }
        self.current = next;
        Ok(())
    }
}

/// Reads what an earlier process left in `folder`, which no backup has: the system does not move a transfer to another
/// phone.
pub(super) fn open(folder: PathBuf) {
    let _ = fs::create_dir_all(&folder);
    let file = folder.join("book.json");
    let current = fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    *BOOK.lock().unwrap_or_else(PoisonError::into_inner) = Book { file: Some(file), current };
}

/// A number that no earlier transfer has. Two of one moment follow each other.
fn number(current: &BTreeMap<String, u64>) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
    let last = current.values().max().copied().unwrap_or_default();
    u64::try_from(now).unwrap_or_default().max(last + 1)
}

/// Enters a new transfer `id` in place of an earlier one. Returns its number, and what undoes it.
pub(super) fn enter(id: &str) -> Result<(u64, impl FnOnce() + use<>), Failure> {
    with_book(|book| {
        let made = number(&book.current);
        let mut next = book.current.clone();
        let before = next.insert(id.to_owned(), made);
        book.turn(next)?;
        let id = id.to_owned();
        let undo = move || {
            with_book(|book| {
                let mut next = book.current.clone();
                match before {
                    Some(before) => next.insert(id, before),
                    None => next.remove(&id),
                };
                let _ = book.turn(next);
            });
        };
        Ok((made, undo))
    })
}

pub(super) fn has(label: &Label) -> bool {
    with_book(|book| book.current.get(&label.id) == Some(&label.made))
}

/// The transfer of `label` has ended.
pub(super) fn strike(label: &Label) {
    with_book(|book| {
        if book.current.get(&label.id) == Some(&label.made) {
            let mut next = book.current.clone();
            next.remove(&label.id);
            // Without room it is gone from memory at least.
            if book.turn(next).is_err() {
                book.current.remove(&label.id);
            }
        }
    });
}

pub(super) fn all() -> Vec<String> {
    with_book(|book| book.current.keys().cloned().collect())
}

pub(super) fn clear() -> Result<(), Failure> {
    with_book(|book| book.turn(BTreeMap::new()))
}

/// The numbers of what is in the book.
#[cfg(test)]
pub(super) fn numbers() -> Vec<u64> {
    with_book(|book| book.current.values().copied().collect())
}

/// One test at a time has the book.
#[cfg(test)]
pub(super) fn alone(test: impl FnOnce()) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    test();
}
