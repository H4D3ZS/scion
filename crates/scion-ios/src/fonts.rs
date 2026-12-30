//! Bundled custom-font registration via CoreText (`CTFontManagerRegisterGraphicsFont`) and a
//! shared `(family, FontWeight) -> PostScript name` map resolved by the mounter's text styling.
//!
//! `MutationOp::RegisterFont` bytes are wrapped in a `CFData`, turned into a `CGFont` through a
//! `CGDataProvider`, and registered with CoreText so `UIFont::fontWithName:size:` resolves the
//! bundled face. The resolved PostScript name is cached keyed by the user-facing family name (the
//! value passed to `.font_family(...)`) and the requested [`FontWeight`].
//!
//! [`font`] is the one place a text style becomes a `UIFont`, for measuring and for drawing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ptr;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFData, CFIndex, CGFloat};
use objc2_core_graphics::{CGDataProvider, CGFont};
#[allow(deprecated)]
use objc2_core_text::CTFontManagerRegisterGraphicsFont;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use objc2_ui_kit::{
    UIAccessibilityIsBoldTextEnabled, UIFont, UIFontDescriptor, UIFontDescriptorFamilyAttribute,
    UIFontDescriptorFeatureSettingsAttribute,
    UIFontDescriptorSystemDesignMonospaced, UIFontDescriptorSystemDesignRounded, UIFontDescriptorSystemDesignSerif,
    UIFontDescriptorTraitsAttribute, UIFontFeatureSelectorIdentifierKey, UIFontFeatureTypeIdentifierKey, UIFontWeightTrait,
};
use scion_core::FontWeight;
use scion_layout::{FontFamily, TextTraits};

use crate::common::{bolder, css_weight_to_uikit_weight};

/// Fonts by family, size, weight and tabular digits. One request, one `UIFont` instance: text
/// rendering tells fonts apart by pointer.
type FontCache = HashMap<(FontFamily, u64, u16, bool), Retained<UIFont>>;

thread_local! {
    static SHARED: FontRegistry = FontRegistry::new();
    static FONTS: RefCell<FontCache> = RefCell::default();
}

/// The `UIFont` for text of `size` points and CSS `weight` set with `traits`.
///
/// A family is, in this order: `rounded`, `serif` or `monospace` (the system's own designs), a
/// font the app registered, a font installed on the device, or else the system font.
///
/// UIKit makes only its own labels bolder for Bold Text, and most of Scion's text is not one. So the font is made
/// so here, for measuring and for drawing. A change of the setting shows when the app starts again.
pub(crate) fn font(traits: &TextTraits, size: CGFloat, weight: u16) -> Retained<UIFont> {
    /// Sizes animate through Dynamic Type changes only, so a full cache is a rare event.
    const MAX_FONTS: usize = 256;
    /// Read once: text that is drawn already would keep its weight, and a page would show both.
    static BOLD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let weight = if *BOLD.get_or_init(|| UIAccessibilityIsBoldTextEnabled()) { bolder(weight) } else { weight };
    let size = size.max(1.0);
    let tabular = traits.tabular_numerals;
    let Some(family) = traits.family else {
        return system(size, weight, tabular);
    };
    let key = (family, size.to_bits(), weight, tabular);
    if let Some(font) = FONTS.with_borrow(|fonts| fonts.get(&key).cloned()) {
        return font;
    }
    let font = named(family.name(), size, weight, tabular);
    FONTS.with_borrow_mut(|fonts| {
        if fonts.len() >= MAX_FONTS {
            fonts.clear();
        }
        fonts.insert(key, font.clone());
    });
    font
}

fn system(size: CGFloat, weight: u16, tabular: bool) -> Retained<UIFont> {
    let weight = css_weight_to_uikit_weight(weight);
    if tabular {
        UIFont::monospacedDigitSystemFontOfSize_weight(size, weight)
    } else {
        UIFont::systemFontOfSize_weight(size, weight)
    }
}

fn named(family: &str, size: CGFloat, weight: u16, tabular: bool) -> Retained<UIFont> {
    // SAFETY: UIKit constants; the descriptor is read on the calling thread only.
    let design = unsafe {
        match family {
            "rounded" => Some(UIFontDescriptorSystemDesignRounded),
            "serif" => Some(UIFontDescriptorSystemDesignSerif),
            "monospace" => Some(UIFontDescriptorSystemDesignMonospaced),
            _ => None,
        }
    };
    if let Some(design) = design {
        let base = system(size, weight, tabular);
        // SAFETY: reading the descriptor of a valid font.
        let descriptor = unsafe { base.fontDescriptor() }.fontDescriptorWithDesign(design);
        return descriptor.map_or(base, |d| UIFont::fontWithDescriptor_size(&d, size));
    }
    let name = NSString::from_str(family);
    let registered = SHARED
        .with(|fonts| fonts.resolve(family, FontWeight::from_numeric(weight)))
        .and_then(|name| UIFont::fontWithName_size(&NSString::from_str(&name), size));
    let font = registered.or_else(|| {
        if UIFont::fontNamesForFamilyName(&name).count() > 0 {
            Some(installed(&name, size, weight))
        } else {
            // A single face, by its PostScript name.
            UIFont::fontWithName_size(&name, size)
        }
    });
    match font {
        Some(font) if tabular => tabular_digits(&font, size),
        Some(font) => font,
        None => system(size, weight, tabular),
    }
}

/// The face of an installed family nearest to `weight`.
fn installed(family: &NSString, size: CGFloat, weight: u16) -> Retained<UIFont> {
    let weight = NSNumber::numberWithDouble(css_weight_to_uikit_weight(weight));
    // SAFETY: descriptor attribute constants with values of the documented types.
    let descriptor = unsafe {
        let traits = NSDictionary::<NSString, AnyObject>::from_slices(&[UIFontWeightTrait], &[weight.as_ref()]);
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[UIFontDescriptorFamilyAttribute, UIFontDescriptorTraitsAttribute],
            &[family.as_ref(), traits.as_ref()],
        );
        UIFontDescriptor::fontDescriptorWithFontAttributes(&attributes)
    };
    UIFont::fontWithDescriptor_size(&descriptor, size)
}

/// `font` with digits of one width, if it has them.
fn tabular_digits(font: &UIFont, size: CGFloat) -> Retained<UIFont> {
    // `kNumberSpacingType`, `kMonospacedNumbersSelector` (`SFNTLayoutTypes.h`).
    let (kind, selector) = (NSNumber::numberWithInt(6), NSNumber::numberWithInt(0));
    // SAFETY: descriptor attribute constants with values of the documented types.
    let descriptor = unsafe {
        let feature = NSDictionary::<NSString, AnyObject>::from_slices(
            &[UIFontFeatureTypeIdentifierKey, UIFontFeatureSelectorIdentifierKey],
            &[kind.as_ref(), selector.as_ref()],
        );
        let features = NSArray::from_retained_slice(&[feature]);
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[UIFontDescriptorFeatureSettingsAttribute],
            &[features.as_ref()],
        );
        font.fontDescriptor().fontDescriptorByAddingAttributes(&attributes)
    };
    UIFont::fontWithDescriptor_size(&descriptor, size)
}

/// Shared, cheaply-cloneable `(family, weight) -> PostScript name` registry.
///
/// Backed by an `Rc<RefCell<..>>` so it can be shared across main-thread consumers (the mounter
/// uses it to resolve `SetTextStyle.font_family`). All access is single-threaded (UIKit main thread).
#[derive(Clone, Default)]
pub struct FontRegistry {
    inner: Rc<RefCell<HashMap<(String, FontWeight), String>>>,
    /// Hash of the bytes each entry came from.
    sources: Rc<RefCell<HashMap<(String, FontWeight), u64>>>,
}

impl FontRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// This thread's registry, which the measurer and the mounter both resolve families in.
    pub fn shared() -> Self {
        SHARED.with(Clone::clone)
    }

    /// Registers raw TTF/OTF `bytes` with CoreText and records the resolved PostScript name keyed
    /// by `(family, weight)`. A no-op for empty byte payloads or undecodable font data.
    pub fn register(&self, family: &str, weight: FontWeight, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // The measurer and the mounter each register every font of a frame.
        let source = {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            hasher.finish()
        };
        if self.sources.borrow_mut().insert((family.to_string(), weight), source) == Some(source) {
            return;
        }
        FONTS.with_borrow_mut(HashMap::clear);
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

    /// Resolves the native font name (PostScript name) for `(family, weight)`, falling back to the
    /// nearest registered weight of the same family. Returns `None` when the family was never registered.
    pub fn resolve(&self, family: &str, weight: FontWeight) -> Option<String> {
        let map = self.inner.borrow();
        if let Some(name) = map.get(&(family.to_string(), weight)) {
            return Some(name.clone());
        }
        // Nearest weight; a tie goes to the heavier face, so the choice does not depend on the map.
        map.iter()
            .filter(|((f, _), _)| f == family)
            .min_by_key(|((_, w), _)| (w.to_numeric().abs_diff(weight.to_numeric()), std::cmp::Reverse(w.to_numeric())))
            .map(|(_, name)| name.clone())
    }
}
