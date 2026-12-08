//! Bundled custom-font registration via CoreText (`CTFontManagerRegisterGraphicsFont`) and a
//! shared `(family, FontWeight) -> PostScript name` map resolved by the mounter's text styling.
//!
//! `MutationOp::RegisterFont` bytes are wrapped in a `CFData`, turned into a `CGFont` through a
//! `CGDataProvider`, and registered with CoreText so `UIFont::fontWithName:size:` resolves the
//! bundled face. The resolved PostScript name is cached keyed by the user-facing family name (the
//! value passed to `.font_family(...)`) and the requested [`FontWeight`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr;
use std::rc::Rc;

use objc2_core_foundation::{CFData, CFIndex};
use objc2_core_graphics::{CGDataProvider, CGFont};
#[allow(deprecated)]
use objc2_core_text::CTFontManagerRegisterGraphicsFont;
use scion_core::FontWeight;

/// Shared, cheaply-cloneable `(family, weight) -> PostScript name` registry.
///
/// Backed by an `Rc<RefCell<..>>` so it can be shared across main-thread consumers (the mounter
/// uses it to resolve `SetTextStyle.font_family`). All access is single-threaded (UIKit main thread).
#[derive(Clone, Default)]
pub struct FontRegistry {
    inner: Rc<RefCell<HashMap<(String, FontWeight), String>>>,
}

impl FontRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers raw TTF/OTF `bytes` with CoreText and records the resolved PostScript name keyed
    /// by `(family, weight)`. A no-op for empty byte payloads or undecodable font data.
    pub fn register(&self, family: &str, weight: FontWeight, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // SAFETY: `bytes` is a valid slice; `CFDataCreate` copies `len` bytes from the pointer.
        let Some(data) = (unsafe { CFData::new(None, bytes.as_ptr(), bytes.len() as CFIndex) })
        else {
            return;
        };
        let Some(provider) = CGDataProvider::with_cf_data(Some(&data)) else {
            return;
        };
        let Some(font) = CGFont::with_data_provider(&provider) else {
            return;
        };
        // `CTFontManagerRegisterGraphicsFont` is the documented graphics-font registration entry
        // point; it is marked deprecated in the SDK in favor of the URL-based APIs, but those
        // require an on-disk font file. A re-registration returns `false`, which is harmless — the
        // PostScript name still resolves.
        #[allow(deprecated)]
        // SAFETY: `font` is a valid `CGFont`; a null error pointer is permitted by the API.
        let registered = unsafe { CTFontManagerRegisterGraphicsFont(&font, ptr::null_mut()) };
        let ps_name = CGFont::post_script_name(Some(&font)).map(|s| s.to_string());
        if let Some(name) = ps_name {
            self.inner
                .borrow_mut()
                .insert((family.to_string(), weight), name);
        } else if registered {
            // Font registered but no PostScript name exposed: fall back to the family name so
            // `UIFont::fontWithName:` can still attempt a lookup.
            self.inner
                .borrow_mut()
                .insert((family.to_string(), weight), family.to_string());
        }
    }

    /// Resolves the native font name (PostScript name) for `(family, weight)`, falling back to any
    /// registered weight of the same family. Returns `None` when the family was never registered.
    pub fn resolve(&self, family: &str, weight: FontWeight) -> Option<String> {
        let map = self.inner.borrow();
        if let Some(name) = map.get(&(family.to_string(), weight)) {
            return Some(name.clone());
        }
        map.iter()
            .find(|((f, _), _)| f == family)
            .map(|(_, name)| name.clone())
    }
}
