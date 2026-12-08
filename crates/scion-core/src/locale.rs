//! Lightweight localization: a thread-local [`LocaleStore`] of `locale -> key -> string` tables
//! and the [`tr!`](crate::tr) lookup macro. Zero proc-macros; `tr!` is a `macro_rules!`.

use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static ACTIVE_LOCALE: RefCell<LocaleStore> = RefCell::new(LocaleStore::new());
}

/// In-memory translation tables keyed by locale code (e.g. `"en"`, `"fr"`), with a current locale
/// and key-fallback lookup.
#[derive(Clone, Debug, Default)]
pub struct LocaleStore {
    current: String,
    tables: HashMap<String, HashMap<String, String>>,
}

impl LocaleStore {
    /// Creates an empty store defaulting to the `"en"` locale.
    pub fn new() -> Self {
        Self {
            current: "en".to_string(),
            tables: HashMap::new(),
        }
    }

    /// Registers (or extends) the `key -> string` table for `locale`.
    pub fn register(
        &mut self,
        locale: impl Into<String>,
        pairs: impl IntoIterator<Item = (String, String)>,
    ) {
        let table = self.tables.entry(locale.into()).or_default();
        for (k, v) in pairs {
            table.insert(k, v);
        }
    }

    /// Sets the active locale.
    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.current = locale.into();
    }

    /// Returns the active locale code.
    pub fn current_locale(&self) -> &str {
        &self.current
    }

    /// Looks up `key` in the active locale, returning the key itself when it is not translated.
    pub fn lookup(&self, key: &str) -> String {
        self.tables
            .get(&self.current)
            .and_then(|t| t.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }
}

/// Runs `f` against the thread-local active [`LocaleStore`] (for registration or locale switching).
pub fn with_active_locale<R>(f: impl FnOnce(&mut LocaleStore) -> R) -> R {
    ACTIVE_LOCALE.with(|cell| f(&mut cell.borrow_mut()))
}

/// Registers translations for `locale` on the thread-local active store.
pub fn register_translations(
    locale: impl Into<String>,
    pairs: impl IntoIterator<Item = (String, String)>,
) {
    with_active_locale(|store| store.register(locale, pairs));
}

/// Sets the active locale on the thread-local store.
pub fn set_locale(locale: impl Into<String>) {
    with_active_locale(|store| store.set_locale(locale));
}

/// Returns the active locale code from the thread-local store.
pub fn current_locale() -> String {
    with_active_locale(|store| store.current_locale().to_string())
}

/// Looks up `key` against the thread-local active [`LocaleStore`], falling back to `key`.
/// Prefer the [`tr!`](crate::tr) macro at call sites.
pub fn tr_lookup(key: &str) -> String {
    ACTIVE_LOCALE.with(|cell| cell.borrow().lookup(key))
}

/// Localized string lookup: `tr!("key")` resolves against the active [`LocaleStore`], returning the
/// key unchanged when untranslated.
#[macro_export]
macro_rules! tr {
    ($key:expr) => {
        $crate::tr_lookup($key)
    };
}
