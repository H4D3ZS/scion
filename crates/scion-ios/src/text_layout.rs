//! Lines of text laid out by CoreText, shared by the measurer and the mounter: a text measured
//! with a line height, letter spacing or line limit is drawn from the same lines.
//!
//! **The lines end where those of a `UILabel` end.** A label does not leave a word alone on the last line, and keeps the words of
//! Korean together. CoreText does neither, also when the paragraph style asks for it, so in the texts where that matters TextKit
//! says where the lines end, and CoreText sets them there. Only the ends are TextKit's: its lines are not as high as those of a label.

use std::cell::RefCell;
use std::ptr::{self, NonNull};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::AnyThread;
use objc2_core_foundation::{CFAttributedString, CFIndex, CFRange, CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGPath;
use objc2_core_text::{CTFrame, CTFramesetter, CTLine, CTLineTruncationType};
use objc2_foundation::{NSAttributedString, NSAttributedStringKey, NSDictionary, NSMutableAttributedString, NSNumber, NSRange, NSString};
use objc2_ui_kit::{
    NSFontAttributeName, NSForegroundColorAttributeName, NSKernAttributeName, NSLineBreakMode, NSLineBreakStrategy,
    NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSTextAlignment, NSTextContainer, NSTextContentStorage,
    NSTextElementProvider, NSTextLayoutFragment, NSTextLayoutFragmentEnumerationOptions, NSTextLayoutManager, UIColor, UIFont,
};
use scion_core::TextAlign;
use scion_layout::TextTraits;

/// Line spacing, letter spacing, alignment and line limit in points, resolved for one text size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Setting {
    /// Distance from one line to the next (`None` = the font's own).
    pub line_height: Option<CGFloat>,
    pub kern: CGFloat,
    pub align: NSTextAlignment,
    /// `0` = no limit.
    pub max_lines: usize,
}

impl Setting {
    /// `size` is the final (Dynamic-Type-scaled) font size.
    pub(crate) fn new(traits: &TextTraits, size: CGFloat, rtl: bool) -> Self {
        Self {
            line_height: traits.line_height.map(|multiple| CGFloat::from(multiple) * size),
            kern: CGFloat::from(traits.letter_spacing) * size,
            align: match (traits.align, rtl) {
                (TextAlign::Start, _) => NSTextAlignment::Natural,
                (TextAlign::Center, _) => NSTextAlignment::Center,
                (TextAlign::End, false) => NSTextAlignment::Right,
                (TextAlign::End, true) => NSTextAlignment::Left,
            },
            max_lines: usize::from(traits.max_lines),
        }
    }

    /// Whether a `UILabel` with the font alone would measure this text the same.
    pub(crate) fn is_plain(&self) -> bool {
        self.line_height.is_none() && self.kern == 0.0 && self.max_lines == 0
    }
}

/// `text` in one font and color, set as `setting` says.
pub(crate) fn attributed(text: &str, font: &UIFont, color: Option<&UIColor>, setting: &Setting) -> Retained<NSAttributedString> {
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    paragraph.setLineBreakStrategy(NSLineBreakStrategy::Standard);
    paragraph.setAlignment(setting.align);
    let kern = NSNumber::numberWithDouble(setting.kern);
    // SAFETY: UIKit attribute-name constants with values of the documented types.
    unsafe {
        let mut keys: Vec<&NSAttributedStringKey> = vec![NSFontAttributeName, NSParagraphStyleAttributeName];
        let mut values: Vec<&AnyObject> = vec![font.as_ref(), paragraph.as_ref()];
        if let Some(color) = color {
            keys.push(NSForegroundColorAttributeName);
            values.push(color.as_ref());
        }
        if setting.kern != 0.0 {
            keys.push(NSKernAttributeName);
            values.push(kern.as_ref());
        }
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(&keys, &values);
        NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(text), Some(&attributes))
    }
}

fn bridged(string: &NSAttributedString) -> &CFAttributedString {
    // SAFETY: `NSAttributedString` is toll-free bridged to `CFAttributedString`.
    unsafe { &*ptr::from_ref(string).cast::<CFAttributedString>() }
}

/// One line and where its baseline starts, from the top left of the text block.
pub(crate) struct Line {
    pub line: CFRetained<CTLine>,
    pub x: CGFloat,
    pub baseline: CGFloat,
}

/// A laid-out text block.
pub(crate) struct Lines {
    pub lines: Vec<Line>,
    /// Where each of them ends in the text, in units of UTF-16. The audit asks for it.
    #[cfg(scion_capture)]
    pub ends: Vec<usize>,
    pub width: CGFloat,
    pub height: CGFloat,
}

/// Breaks `string` (made by [`attributed`]) into lines of at most `width` points.
pub(crate) fn lay_out(string: &NSAttributedString, font: &UIFont, setting: &Setting, width: CGFloat) -> Lines {
    let (mut frame, mut ends) = set(string, width);
    if may_end_elsewhere(string, &ends) {
        let wanted = ends_of_a_label(string, width);
        if wanted != ends {
            let (parted, found) = set(&part(string, &wanted), width);
            // Each of its lines fits the width. Should CoreText find otherwise at the very edge of it, its own lines stay.
            if found.len() == wanted.len() {
                (frame, ends) = (parted, wanted);
            }
        }
    }
    // SAFETY: `CTFrameGetLines` returns the frame's own array of `CTLine`s.
    let all = unsafe { frame.lines() };
    let total = ends.len();
    let mut origins = vec![CGPoint::ZERO; total];
    if let Some(buffer) = NonNull::new(origins.as_mut_ptr()) {
        // SAFETY: `origins` has room for one origin per line.
        unsafe { frame.line_origins(CFRange { location: 0, length: 0 }, buffer) };
    }
    let shown = if setting.max_lines == 0 { total } else { total.min(setting.max_lines) };
    // SAFETY: reading metrics of a valid font.
    let (ascender, font_height) = unsafe { (font.ascender(), font.lineHeight()) };
    let first = origins.first().map_or(0.0, |o| o.y);
    let mut lines = Vec::with_capacity(shown);
    let mut widest: CGFloat = 0.0;
    for (i, origin) in origins.iter().enumerate().take(shown) {
        // SAFETY: the index is in bounds and the array holds `CTLine`s, retained before use.
        let Some(line) = NonNull::new(unsafe { all.value_at_index(i as CFIndex) }.cast::<CTLine>().cast_mut())
            .map(|line| unsafe { CFRetained::retain(line) })
        else {
            continue;
        };
        let (line, x) = if i + 1 == shown && shown < total {
            let line = cut(string, i.checked_sub(1).map_or(0, |before| ends[before]), ends[i], width);
            // SAFETY: a valid line.
            let x = unsafe { line.pen_offset_for_flush(flush(setting.align), width) };
            (line, x)
        } else {
            (line, origin.x)
        };
        // Space after the last word of a wrapped line takes no room.
        // SAFETY: a valid line; null out-pointers are allowed.
        let line_width = unsafe {
            line.typographic_bounds(ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) - line.trailing_whitespace_width()
        };
        widest = widest.max(line_width);
        // CoreText's origins count upwards from the bottom of the column.
        let baseline = match setting.line_height {
            Some(height) => i as CGFloat * height + (height - font_height) / 2.0 + ascender,
            None => ascender + first - origin.y,
        };
        lines.push(Line { line, x, baseline });
    }
    let height = match (setting.line_height, lines.last()) {
        (_, None) => 0.0,
        (Some(height), Some(_)) => lines.len() as CGFloat * height,
        (None, Some(last)) => last.baseline - ascender + font_height,
    };
    Lines {
        lines,
        #[cfg(scion_capture)]
        ends: {
            ends.truncate(shown);
            ends
        },
        width: widest,
        height,
    }
}

/// `string` set by CoreText in a column of `width` points, and where its lines end.
fn set(string: &NSAttributedString, width: CGFloat) -> (CFRetained<CTFrame>, Vec<usize>) {
    /// Tall enough for any text.
    const COLUMN: CGFloat = 1.0e6;
    // SAFETY: a valid attributed string with font and paragraph attributes; a null transform is
    // allowed; an empty range lays out the whole string.
    let frame = unsafe {
        let framesetter = CTFramesetter::with_attributed_string(bridged(string));
        let path = CGPath::with_rect(CGRect::new(CGPoint::ZERO, CGSize::new(width, COLUMN)), ptr::null());
        framesetter.frame(CFRange { location: 0, length: 0 }, &path, None)
    };
    // SAFETY: `CTFrameGetLines` returns the frame's own array of `CTLine`s.
    let lines = unsafe { frame.lines() };
    let ends = (0..lines.count()).map(|i| {
        // SAFETY: the index is in bounds, and the frame keeps the line.
        let range = unsafe { (*lines.value_at_index(i).cast::<CTLine>()).string_range() };
        usize::try_from(range.location + range.length).unwrap_or(0)
    });
    let ends = ends.collect();
    (frame, ends)
}

/// Whether a label may end the lines of `string` elsewhere than at `ends`: a paragraph of several lines ends in a line of one word,
/// or it has Korean in it. To ask TextKit takes longer than to set the text, and most texts have neither.
fn may_end_elsewhere(string: &NSAttributedString, ends: &[usize]) -> bool {
    if ends.len() < 2 {
        return false;
    }
    let units: Vec<u16> = string.string().to_string().encode_utf16().collect();
    let space = |unit: &u16| char::from_u32(u32::from(*unit)).is_some_and(char::is_whitespace);
    let ends_paragraph = |end: usize| end == units.len() || units[end - 1] == u16::from(b'\n');
    let lone = ends.windows(2).any(|two| {
        let (start, end) = (two[0], two[1].min(units.len()));
        let line = units.get(start..end).unwrap_or_default();
        let line = line.iter().rposition(|unit| !space(unit)).map_or(&line[..0], |last| &line[..=last]);
        !line.is_empty() && !ends_paragraph(start) && ends_paragraph(end) && !line.iter().any(space)
    });
    lone || units.iter().any(|unit| matches!(unit, 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF))
}

/// Where a `UILabel` of this width ends the lines of `string`: a label of today sets its text with this layout manager. The older
/// `NSLayoutManager` ends one in a hundred elsewhere.
fn ends_of_a_label(string: &NSAttributedString, width: CGFloat) -> Vec<usize> {
    let content = NSTextContentStorage::new();
    let layout = NSTextLayoutManager::new();
    content.addTextLayoutManager(&layout);
    let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), CGSize::new(width, 1.0e6));
    container.setLineFragmentPadding(0.0);
    layout.setTextContainer(Some(&container));
    content.setAttributedString(Some(string));
    let (whole, ends) = (content.documentRange(), RefCell::new(Vec::new()));
    let begin = whole.location();
    layout.ensureLayoutForRange(&whole);
    let each = RcBlock::new(|paragraph: NonNull<NSTextLayoutFragment>| {
        // SAFETY: the layout manager passes a fragment that lives for the call.
        let paragraph = unsafe { paragraph.as_ref() };
        let at = usize::try_from(content.offsetFromLocation_toLocation(&begin, &paragraph.rangeInElement().location())).unwrap_or(0);
        let lines = paragraph.textLineFragments();
        let lines = lines.iter().map(|line| line.characterRange()).filter(|line| line.length > 0);
        ends.borrow_mut().extend(lines.map(|line| at + line.end()));
        Bool::YES
    });
    layout.enumerateTextLayoutFragmentsFromLocation_options_usingBlock(
        Some(&begin),
        NSTextLayoutFragmentEnumerationOptions::EnsuresLayout,
        &each,
    );
    drop(each);
    ends.into_inner()
}

/// `string` with a line separator after each of `ends` but the last, where no paragraph ends anyway.
fn part(string: &NSAttributedString, ends: &[usize]) -> Retained<NSAttributedString> {
    let parted = NSMutableAttributedString::initWithAttributedString(NSMutableAttributedString::alloc(), string);
    let text = string.string();
    for &end in ends.iter().rev().skip(1).filter(|end| **end > 0) {
        if text.characterAtIndex(end - 1) != u16::from(b'\n') {
            parted.insertAttributedString_atIndex(&like(string, end - 1, "\u{2028}"), end);
        }
    }
    parted.into_super()
}

/// CoreText's position of a line between the edges: `0` left, `1` right.
fn flush(align: NSTextAlignment) -> CGFloat {
    if align == NSTextAlignment::Center {
        0.5
    } else if align == NSTextAlignment::Right {
        1.0
    } else {
        0.0
    }
}

/// The last visible line: everything from its start, ending in an ellipsis where it runs out of
/// room or where a paragraph below it was left out.
fn cut(string: &NSAttributedString, start: usize, end: usize, width: CGFloat) -> CFRetained<CTLine> {
    let text = string.string();
    let ends_paragraph = end > start && {
        // SAFETY: `end - 1` is inside the string.
        let last = text.characterAtIndex(end - 1);
        last == u16::from(b'\n')
    };
    let rest = if ends_paragraph {
        // The paragraph fits, but text follows it: mark that with an ellipsis of its own.
        let shown = string.attributedSubstringFromRange(NSRange::new(start, end - 1 - start));
        let marked = NSMutableAttributedString::initWithAttributedString(NSMutableAttributedString::alloc(), &shown);
        marked.appendAttributedString(&like(string, start, "\u{2026}"));
        marked.into_super()
    } else {
        string.attributedSubstringFromRange(NSRange::new(start, string.length() - start))
    };
    // SAFETY: valid attributed strings; the token is a line in the same attributes.
    unsafe {
        let whole = CTLine::with_attributed_string(bridged(&rest));
        let token = CTLine::with_attributed_string(bridged(&like(string, start, "\u{2026}")));
        whole.truncated_line(width, CTLineTruncationType::End, Some(&token)).unwrap_or(whole)
    }
}

/// `text` in the attributes of the character of `string` at `index`.
fn like(string: &NSAttributedString, index: usize, text: &str) -> Retained<NSAttributedString> {
    // SAFETY: `index` is inside the string; a null range pointer is allowed.
    let attributes = unsafe { string.attributesAtIndex_effectiveRange(index, ptr::null_mut()) };
    // SAFETY: the attributes come from an attributed string.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    }
}
