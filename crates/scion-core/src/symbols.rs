//! System symbols on the platforms that do not have them.
//!
//! An icon names an SF Symbol (`sf:heart.fill`), which iOS draws itself. Android and the web draw the ones here,
//! made by `scripts/gen-symbols.py` from Material Symbols (Copyright Google LLC, Apache License 2.0).

mod names {
    include!("symbol_names.rs");
}

pub use names::SYMBOL_NAMES;

/// The drawings of [`SYMBOL_NAMES`] as zlib-compressed text. Each line lists the names that share a drawing,
/// separated by spaces, then a tab and SVG path data for the view box `0 -960 960 960`.
pub static SYMBOL_DRAWINGS: &[u8] = include_bytes!("symbols.z");

/// Whether Android and the web can draw the system symbol `name`.
#[must_use]
pub fn has_symbol(name: &str) -> bool {
    SYMBOL_NAMES.binary_search(&name).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_names_are_sorted_so_lookup_finds_every_one() {
        assert!(SYMBOL_NAMES.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(SYMBOL_NAMES.iter().all(|name| has_symbol(name)));
        assert!(has_symbol("heart") && has_symbol("heart.fill") && !has_symbol("no.such.symbol"));
    }
}
