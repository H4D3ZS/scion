//! Lets a program use the app without a finger, and say what it shows. Debug builds only; `tests/catalyst.rs` runs it as
//! a Mac Catalyst app against Apple's own StoreKit code.
//!
//! `SCION_STORE_DRIVE="buy coins_100,buy pro_monthly"` taps in that order, each after the one before has ended.
//! `SCION_STORE_BOOK=<file>` keeps the book there: an app that is not signed by a team has no Keychain.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use scion::prelude::*;
use scion_plugin_store::{Keep, PaywallState, Setup, Store, Window, paywall_state};

struct FileKeep(PathBuf);

impl Keep for FileKeep {
    fn load(&self) -> Result<Option<String>, String> {
        match fs::read_to_string(&self.0) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, text: &str) -> Result<(), String> {
        let next = self.0.with_extension("next");
        fs::write(&next, text).and_then(|()| fs::rename(&next, &self.0)).map_err(|e| e.to_string())
    }
}

/// `setup` with the book that was asked for.
pub(crate) fn with_book(setup: Setup) -> Setup {
    match std::env::var_os("SCION_STORE_BOOK") {
        Some(path) => Setup { keep: Some(Rc::new(FileKeep(path.into()))), ..setup },
        None => setup,
    }
}

/// One line for each change of what somebody would see.
fn said(store: &Store) -> String {
    let what = match paywall_state(store, "pro") {
        PaywallState::Selling { products, note } => {
            let prices: Vec<String> = products.iter().map(|product| format!("{} {}", product.id, product.price.display)).collect();
            format!("selling [{}] note {note:?}", prices.join(", "))
        }
        PaywallState::Bought { entitlement, .. } => format!("bought {:?} {:?} renews {:?}", entitlement.product, entitlement.access, entitlement.renews),
        other => format!("{other:?}"),
    };
    format!("store: {what}; coins {}; last {:?}", store.balance("coins"), store.said())
}

/// Does what was asked for.
pub(crate) fn run(cx: &mut UiContext<'_>, store: &Store) {
    let Ok(steps) = std::env::var("SCION_STORE_DRIVE") else { return };
    let (shown, last) = (store.clone(), Rc::new(std::cell::RefCell::new(String::new())));
    cx.use_effect(move || {
        let line = said(&shown);
        if last.replace(line.clone()) != line {
            println!("{line}");
        }
    });
    let store = store.clone();
    cx.spawn(async move {
        while !matches!(store.window(), Window::Open(_)) {
            sleep_ms(100).await;
        }
        for step in steps.split(',') {
            match step.trim().split_once(' ') {
                Some(("buy", product)) => store.buy(product),
                _ if step.trim() == "restore" => store.restore(),
                _ => continue,
            }
            while store.buying().is_some() {
                sleep_ms(100).await;
            }
            sleep_ms(500).await;
        }
        println!("store: driven");
    });
}
