//! `ScionTextView`: the native view behind `Text` nodes, with text rendered off the main thread.
//!
//! A `UILabel` re-lays out and redraws its text on the main thread for every `setFont`,
//! `setTextColor` and `setFrame`. On an A12 a theme switch that restyles 20-50 labels spent
//! 16-23 ms of a 16.7 ms frame in those setters and the frame updates alone. Here a style or size
//! change only records the new values; the text is laid out and rasterized at screen scale on a
//! background queue with the same UIKit text stack `UILabel` draws with (`NSAttributedString`
//! drawing on CoreText, word wrapping, natural alignment, vertically centered in the bounds, as
//! `UILabel` does), and the image becomes `layer.contents` back on the main thread.
//!
//! - **Correct text first.** A change of the *text* renders synchronously in the same frame, so a
//!   recycled list row never shows the previous item. Style- and size-only changes (a theme
//!   switch, a relayout) render in the background and keep the previous, still correct, image on
//!   screen meanwhile (one or two frames). Every request carries a generation, so an older render
//!   finishing late is dropped.
//! - **Accessibility.** The view is a static-text accessibility element whose label is its text,
//!   unless the node sets one explicitly, as with `UILabel`.
//! - **Rich text** (`scion_layout::rich`: spans and links) keeps a real `UILabel`, hosted inside
//!   the view and filling it, so attributed rendering and link hit-testing are unchanged.
//! - **Button titles** (`ScionButton`) are a title-mode view filling the button: one line, centered
//!   and middle-truncated as `UIButton` places its `titleLabel`, and not an accessibility element
//!   (the button reads its title).
//!
//! 100% public UIKit API; one `CALayer` per text node, as with `UILabel`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, Message, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CFAttributedString, CFIndex, CFRange, CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGContext, CGPath};
use objc2_core_text::{CTFramesetter, CTLine, CTLineTruncationType};
use objc2_foundation::{NSAttributedString, NSDictionary, NSString};
use objc2_ui_kit::{
    NSAttributedStringNSExtendedStringDrawing, NSFontAttributeName, NSForegroundColorAttributeName,
    NSLineBreakMode, NSMutableParagraphStyle, NSObjectUIAccessibility,
    NSParagraphStyleAttributeName, NSStringDrawingOptions, NSTextAlignment, UIAccessibilityTraitStaticText,
    UIAccessibilityTraits,
    UIFont, UIGraphicsImageRenderer, UIGraphicsImageRendererContext, UIGraphicsImageRendererFormat,
    UIImage, UILabel, UIView, UIViewAutoresizing,
};
use scion_core::NodeId;

use super::uicolor_from_rgba;

#[derive(Default)]
pub(crate) struct TextIvars {
    /// Plain text, the fallback accessibility label.
    text: RefCell<String>,
    rich: Cell<bool>,
}

define_class!(
    /// A `Text` node's view: plain text drawn into `layer.contents`, or a hosted rich `UILabel`.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionTextView"]
    #[ivars = TextIvars]
    pub(crate) struct ScionTextView;

    unsafe impl NSObjectProtocol for ScionTextView {}

    impl ScionTextView {
        /// Like `UILabel`: an element only while it has something to read.
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> Bool {
            // SAFETY: forwards to `NSObject(UIAccessibility)`'s stored properties.
            let (base, explicit): (Bool, Option<Retained<NSString>>) =
                unsafe { (msg_send![super(self), isAccessibilityElement], msg_send![super(self), accessibilityLabel]) };
            Bool::new(base.as_bool() && (explicit.is_some() || !self.ivars().text.borrow().is_empty()))
        }

        /// Static text plus whatever the node adds (a header role), as VoiceOver reads a `UILabel`.
        #[unsafe(method(accessibilityTraits))]
        fn accessibility_traits(&self) -> UIAccessibilityTraits {
            // SAFETY: forwards to `NSObject(UIAccessibility)`'s stored property; a trait constant.
            unsafe {
                let traits: UIAccessibilityTraits = msg_send![super(self), accessibilityTraits];
                traits | UIAccessibilityTraitStaticText
            }
        }

        /// The explicit label (`.a11y_label`) if the node has one, else the text, like `UILabel`.
        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            // SAFETY: forwards to `NSObject(UIAccessibility)`'s stored property.
            let explicit: Option<Retained<NSString>> = unsafe { msg_send![super(self), accessibilityLabel] };
            explicit.or_else(|| {
                let text = self.ivars().text.borrow();
                (!text.is_empty()).then(|| NSString::from_str(&text))
            })
        }
    }
);

impl ScionTextView {
    /// The plain text drawn (a button reads its title from here).
    pub(crate) fn text(&self) -> String {
        self.ivars().text.borrow().clone()
    }

    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TextIvars::default());
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };
        // Like `UILabel`: not a touch target, a static-text accessibility element.
        view.setUserInteractionEnabled(false);
        view.setIsAccessibilityElement(true, mtm);
        // The image is drawn for the bounds; while a resize renders, keep the old one unstretched.
        // `kCAGravityCenter`.
        view.layer().setContentsGravity(&NSString::from_str("center"));
        view
    }
}

/// Everything a render needs, owned, so it can run on any thread.
#[derive(Clone)]
struct Job {
    text: String,
    font: SendFont,
    color: u32,
    size: CGSize,
    scale: CGFloat,
    /// A button title: one centered line.
    title: bool,
}

/// A `UIFont` crossing to a worker queue.
#[derive(Clone)]
struct SendFont(Retained<UIFont>);
// SAFETY: `UIFont` is immutable and documented as thread-safe; it is only read by the drawing.
unsafe impl Send for SendFont {}

/// A rendered image crossing back to the main queue.
struct SendImage(Retained<UIImage>);
// SAFETY: a `UIImage` is immutable once created and safe to pass between threads; it is only
// attached to layers on the main thread.
unsafe impl Send for SendImage {}

/// What the image on screen was drawn from: a render is skipped when nothing in it changed.
#[derive(Clone, PartialEq)]
struct Key {
    text: String,
    /// `UIFont` instances are cached and immutable: one font, one pointer.
    font: usize,
    color: u32,
    size: (u64, u64),
    scale: u64,
}

fn key(job: &Job) -> Key {
    Key {
        text: job.text.clone(),
        font: Retained::as_ptr(&job.font.0) as usize,
        color: job.color,
        size: (job.size.width.to_bits(), job.size.height.to_bits()),
        scale: job.scale.to_bits(),
    }
}

/// Draws `job.text` the way `UILabel` (`numberOfLines = 0`, word wrapping, natural alignment)
/// draws it into bounds of `job.size`. Safe on any thread.
fn render(job: &Job) -> Option<Retained<UIImage>> {
    if job.text.is_empty() || job.size.width < 0.5 || job.size.height < 0.5 {
        return None;
    }
    if job.title {
        return render_title(job);
    }
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    paragraph.setAlignment(NSTextAlignment::Natural);
    let color = uicolor_from_rgba(job.color);
    // SAFETY: UIKit attribute-name constants with values of the documented types.
    let string = unsafe {
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName],
            &[job.font.0.as_ref(), color.as_ref(), paragraph.as_ref()],
        );
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(&job.text),
            Some(&attributes),
        )
    };
    let options = NSStringDrawingOptions::UsesLineFragmentOrigin;
    // String measurement and CoreText are thread-safe (UIKit string drawing since iOS 6).
    let used = string.boundingRectWithSize_options_context(CGSize::new(job.size.width, CGFloat::MAX), options, None);
    // `UILabel` centers its text block vertically in its bounds (rounded to the pixel grid) and
    // puts *every* line's baseline on the pixel grid; checked pixel for pixel against `UILabel`
    // on @3x. CoreText lays the lines out; each is drawn at its rounded baseline.
    let s = job.scale;
    let top = ((((job.size.height - used.size.height) / 2.0) * s).round() / s).max(0.0);
    // SAFETY: `NSAttributedString` is toll-free bridged to `CFAttributedString`.
    let cf_string = unsafe { &*Retained::as_ptr(&string).cast::<CFAttributedString>() };
    // SAFETY: a valid attributed string with font, color and paragraph attributes.
    let framesetter = unsafe { CTFramesetter::with_attributed_string(cf_string) };
    // An unbounded column of the label's width: every line, as with `numberOfLines = 0`.
    const COLUMN: CGFloat = 1.0e6;
    // SAFETY: a null transform is allowed; an empty range lays out the whole string.
    let frame = unsafe {
        let path = CGPath::with_rect(CGRect::new(CGPoint::ZERO, CGSize::new(job.size.width, COLUMN)), std::ptr::null());
        framesetter.frame(CFRange { location: 0, length: 0 }, &path, None)
    };
    // SAFETY: `CTFrameGetLines` returns the frame's own array of `CTLine`s.
    let lines = unsafe { frame.lines() };
    let count = usize::try_from(lines.count()).unwrap_or(0);
    let mut origins = vec![CGPoint::ZERO; count];
    if let Some(buffer) = std::ptr::NonNull::new(origins.as_mut_ptr()) {
        // SAFETY: `origins` has room for one origin per line.
        unsafe { frame.line_origins(CFRange { location: 0, length: 0 }, buffer) };
    }
    // The first baseline sits one ascender below the centered top; later lines follow
    // CoreText's line spacing (origins are bottom-up). Each baseline is rounded on its own.
    // SAFETY: reading the ascender of a valid font.
    let ascender = unsafe { job.font.0.ascender() };
    let first = origins.first().map_or(0.0, |o| o.y);
    let placed: Vec<(CFIndex, CGFloat, CGFloat)> = (0..count)
        .map(|i| (i as CFIndex, origins[i].x, ((top + ascender + first - origins[i].y) * s).round() / s))
        .collect();
    let format = UIGraphicsImageRendererFormat::new();
    format.setScale(job.scale);
    format.setOpaque(false);
    let renderer = UIGraphicsImageRenderer::initWithSize_format(UIGraphicsImageRenderer::alloc(), job.size, &format);
    let draw = RcBlock::new(move |context: std::ptr::NonNull<UIGraphicsImageRendererContext>| {
        // SAFETY: the renderer passes a live context for the duration of the block.
        let cg = unsafe { context.as_ref() }.CGContext();
        // The renderer's context is flipped (y down): flip glyphs back upright.
        CGContext::set_text_matrix(Some(&cg), CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: -1.0, tx: 0.0, ty: 0.0 });
        // SAFETY: the frame owns its lines and is alive for the whole block.
        let lines = unsafe { frame.lines() };
        for (index, x, baseline) in &placed {
            // SAFETY: index in bounds; the array holds `CTLine`s.
            let Some(line) = (unsafe { lines.value_at_index(*index).cast::<CTLine>().as_ref() }) else { continue };
            CGContext::set_text_position(Some(&cg), *x, *baseline);
            // SAFETY: drawing a valid line into the current context.
            unsafe { line.draw(&cg) };
        }
    });
    // SAFETY: the block runs synchronously and only draws.
    Some(unsafe { renderer.imageWithActions(RcBlock::as_ptr(&draw)) })
}

/// Draws `job.text` the way `UIButton` draws its title: a one-line `UILabel` sized to fit (whole
/// points), centered in the button and middle-truncated when it does not fit. Safe on any thread.
fn render_title(job: &Job) -> Option<Retained<UIImage>> {
    let color = uicolor_from_rgba(job.color);
    // SAFETY: UIKit attribute-name constants with values of the documented types.
    let attributes = unsafe {
        NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[job.font.0.as_ref(), color.as_ref()],
        )
    };
    // SAFETY: the attributes hold a font and a color under their documented keys.
    let attributed = |text: &str| unsafe {
        NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(text), Some(&attributes))
    };
    let string = attributed(&job.text);
    // SAFETY: `NSAttributedString` is toll-free bridged to `CFAttributedString`.
    let line = unsafe { CTLine::with_attributed_string(&*Retained::as_ptr(&string).cast::<CFAttributedString>()) };
    let s = job.scale;
    let round = |v: CGFloat| (v * s).round() / s;
    // SAFETY: null out-pointers are allowed.
    let width = unsafe { line.typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    // The label is sized to fit in whole points, and centered with its origin rounded to the
    // pixel grid (`UIButton.titleLabel` frames, checked on @3x).
    let (line, label_width) = if width.ceil() > job.size.width {
        let ellipsis = attributed("\u{2026}");
        // SAFETY: as above; the token is a line in the same attributes.
        let truncated = unsafe {
            let token = CTLine::with_attributed_string(&*Retained::as_ptr(&ellipsis).cast::<CFAttributedString>());
            line.truncated_line(job.size.width, CTLineTruncationType::Middle, Some(&token))
        };
        (truncated.unwrap_or(line), job.size.width)
    } else {
        (line, width.ceil())
    };
    // SAFETY: reading metrics of a valid font.
    let (ascender, line_height) = unsafe { (job.font.0.ascender(), job.font.0.lineHeight()) };
    let label_height = line_height.ceil();
    let x = round((job.size.width - label_width) / 2.0);
    let label_top = round((job.size.height - label_height) / 2.0);
    // Inside the label, the line is centered and its baseline rounded, as in `render`.
    let baseline = round(label_top + round((label_height - line_height) / 2.0) + ascender);
    let format = UIGraphicsImageRendererFormat::new();
    format.setScale(job.scale);
    format.setOpaque(false);
    // Exactly the view's pixels: a frame width like 115.33333588 must not grow the image a pixel
    // (and shift it half a pixel under the centered `contentsGravity`).
    let size = CGSize::new(round(job.size.width), round(job.size.height));
    let renderer = UIGraphicsImageRenderer::initWithSize_format(UIGraphicsImageRenderer::alloc(), size, &format);
    let draw = RcBlock::new(move |context: std::ptr::NonNull<UIGraphicsImageRendererContext>| {
        // SAFETY: the renderer passes a live context for the duration of the block.
        let cg = unsafe { context.as_ref() }.CGContext();
        CGContext::set_text_matrix(Some(&cg), CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: -1.0, tx: 0.0, ty: 0.0 });
        CGContext::set_text_position(Some(&cg), x, baseline);
        // SAFETY: drawing a valid line into the current context.
        unsafe { line.draw(&cg) };
    });
    // SAFETY: the block runs synchronously and only draws.
    Some(unsafe { renderer.imageWithActions(RcBlock::as_ptr(&draw)) })
}

struct Entry {
    view: Retained<ScionTextView>,
    title: bool,
    text: String,
    font: Option<SendFont>,
    color: u32,
    size: CGSize,
    /// Latest request; a background render for an older one is dropped.
    generation: u64,
    /// What the image on screen (or the render in flight) was drawn from.
    drawn: Option<Key>,
    /// Hosted label while the node shows rich text.
    rich_label: Option<Retained<UILabel>>,
}

/// The mounter's text views and the renders they wait for.
#[derive(Default)]
pub(crate) struct TextViews {
    entries: HashMap<NodeId, Entry>,
    /// Render in this frame (the text changed, or nothing is on screen yet).
    sync: HashSet<NodeId>,
    /// Render in the background (style or size changed).
    background: HashSet<NodeId>,
    scale: CGFloat,
}

thread_local! {
    /// Lets a background render reach its view again on the main queue.
    static LIVE: RefCell<HashMap<NodeId, (Weak<ScionTextView>, u64)>> = RefCell::new(HashMap::new());
}

impl TextViews {
    pub(crate) fn create(&mut self, id: NodeId, mtm: MainThreadMarker) -> Retained<UIView> {
        let view = ScionTextView::new(mtm);
        self.entries.insert(
            id,
            Entry {
                view: view.clone(),
                title: false,
                text: String::new(),
                font: None,
                color: 0x0000_00FF,
                size: CGSize::ZERO,
                generation: 0,
                drawn: None,
                rich_label: None,
            },
        );
        view.into_super()
    }

    /// The title of the button `button` (node `id`): a title-mode view filling the button.
    pub(crate) fn create_title(&mut self, id: NodeId, button: &UIView, mtm: MainThreadMarker) -> Retained<ScionTextView> {
        let view = ScionTextView::new(mtm);
        // The button is the accessibility element and reads the title.
        view.setIsAccessibilityElement(false, mtm);
        view.setFrame(button.bounds());
        view.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
        button.addSubview(&view);
        self.entries.insert(
            id,
            Entry {
                view: view.clone(),
                title: true,
                text: String::new(),
                font: None,
                color: 0x0000_00FF,
                size: CGSize::ZERO,
                generation: 0,
                drawn: None,
                rich_label: None,
            },
        );
        view
    }

    /// Whether `id` is a `Text` node's view (not a button title).
    pub(crate) fn contains(&self, id: NodeId) -> bool {
        self.entries.get(&id).is_some_and(|e| !e.title)
    }

    /// A `Text` node's plain text.
    pub(crate) fn text(&self, id: NodeId) -> Option<String> {
        self.entries.get(&id).filter(|e| !e.title).map(|e| e.text.clone())
    }

    /// New plain text: rendered in this frame.
    pub(crate) fn set_text(&mut self, id: NodeId, text: &str) {
        let Some(entry) = self.entries.get_mut(&id) else { return };
        if entry.text == text {
            return;
        }
        entry.text = text.to_string();
        *entry.view.ivars().text.borrow_mut() = entry.text.clone();
        self.sync.insert(id);
    }

    /// New font or color: rendered in the background once something is on screen.
    pub(crate) fn set_style(&mut self, id: NodeId, font: &UIFont, color: u32) {
        let Some(entry) = self.entries.get_mut(&id) else { return };
        entry.font = Some(SendFont(font.retain()));
        entry.color = color;
        self.background.insert(id);
    }

    /// Laid out into a `width` x `height` box (the final size of an animated frame).
    pub(crate) fn frame_changed(&mut self, id: NodeId, width: f32, height: f32) {
        let Some(entry) = self.entries.get_mut(&id) else { return };
        let size = CGSize::new(CGFloat::from(width), CGFloat::from(height));
        if entry.size != size {
            entry.size = size;
            self.background.insert(id);
        }
    }

    /// Switches `id` between plain text (drawn here) and rich text (a hosted `UILabel`), returning
    /// the label while rich.
    pub(crate) fn set_rich(&mut self, id: NodeId, rich: bool, mtm: MainThreadMarker) -> Option<Retained<UILabel>> {
        let entry = self.entries.get_mut(&id)?;
        entry.view.ivars().rich.set(rich);
        if !rich {
            if let Some(label) = entry.rich_label.take() {
                label.removeFromSuperview();
                entry.view.setUserInteractionEnabled(false);
                entry.drawn = None;
                self.sync.insert(id);
            }
            return None;
        }
        let view = entry.view.clone();
        let label = entry
            .rich_label
            .get_or_insert_with(|| {
                let label = UILabel::initWithFrame(mtm.alloc(), view.bounds());
                label.setNumberOfLines(0);
                label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
                // Fills the view as it resizes.
                label.setAutoresizingMask(
                    objc2_ui_kit::UIViewAutoresizing::FlexibleWidth | objc2_ui_kit::UIViewAutoresizing::FlexibleHeight,
                );
                view.addSubview(&label);
                // The view stays the one accessibility element (reading the plain text); the
                // hosted label only draws and takes link taps.
                label.setIsAccessibilityElement(false, mtm);
                label.setAccessibilityElementsHidden(true, mtm);
                view.setUserInteractionEnabled(true);
                label
            })
            .clone();
        // SAFETY: clearing the plain image; a nil `contents` is valid.
        unsafe { view.layer().setContents(None) };
        entry.drawn = None;
        entry.generation += 1;
        LIVE.with(|live| live.borrow_mut().remove(&id));
        self.sync.remove(&id);
        self.background.remove(&id);
        Some(label)
    }

    /// The plain text VoiceOver reads for rich text (its spans without markup).
    pub(crate) fn set_rich_plain(&mut self, id: NodeId, plain: String) {
        if let Some(entry) = self.entries.get_mut(&id) {
            *entry.view.ivars().text.borrow_mut() = plain;
        }
    }

    /// The hosted rich-text label, if the node shows rich text.
    pub(crate) fn rich_label(&self, id: NodeId) -> Option<Retained<UILabel>> {
        self.entries.get(&id).and_then(|e| e.rich_label.clone())
    }

    pub(crate) fn remove(&mut self, id: NodeId) {
        self.entries.remove(&id);
        self.sync.remove(&id);
        self.background.remove(&id);
        LIVE.with(|live| live.borrow_mut().remove(&id));
    }

    /// Renders what changed in this batch of ops: text changes now, style / size changes in the
    /// background. `scale` is the display scale.
    pub(crate) fn flush(&mut self, scale: f32) {
        let scale = CGFloat::from(scale).max(1.0);
        if self.scale != scale {
            self.scale = scale;
            self.background.extend(self.entries.keys().copied());
        }
        let sync: Vec<NodeId> = self.sync.drain().collect();
        let background: Vec<NodeId> = self.background.drain().collect();
        for id in sync {
            self.render_now(id);
        }
        for id in background {
            // A view that has nothing on screen yet renders now rather than appear late.
            if self.entries.get(&id).is_some_and(|e| e.drawn.is_none()) {
                self.render_now(id);
            } else {
                self.render_later(id);
            }
        }
    }

    fn job(&self, id: NodeId) -> Option<Job> {
        let entry = self.entries.get(&id)?;
        if entry.rich_label.is_some() {
            return None;
        }
        Some(Job {
            text: entry.text.clone(),
            font: entry.font.clone()?,
            color: entry.color,
            size: entry.size,
            scale: self.scale,
            title: entry.title,
        })
    }

    fn render_now(&mut self, id: NodeId) {
        let Some(job) = self.job(id) else { return };
        let key = key(&job);
        let Some(entry) = self.entries.get_mut(&id) else { return };
        // Supersedes any background render still in flight.
        entry.generation += 1;
        LIVE.with(|live| live.borrow_mut().remove(&id));
        if entry.drawn.as_ref() == Some(&key) {
            return;
        }
        let image = objc2::rc::autoreleasepool(|_| render(&job));
        set_contents(&entry.view, image.as_deref(), job.scale);
        entry.drawn = Some(key);
    }

    fn render_later(&mut self, id: NodeId) {
        let Some(job) = self.job(id) else { return };
        let key = key(&job);
        let Some(entry) = self.entries.get_mut(&id) else { return };
        if entry.drawn.as_ref() == Some(&key) {
            return;
        }
        entry.generation += 1;
        entry.drawn = Some(key);
        let generation = entry.generation;
        LIVE.with(|live| live.borrow_mut().insert(id, (Weak::from_retained(&entry.view), generation)));
        let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInteractive));
        queue.exec_async(move || {
            let image = objc2::rc::autoreleasepool(|_| render(&job)).map(SendImage);
            let scale = job.scale;
            DispatchQueue::main().exec_async(move || deliver(id, generation, image, scale));
        });
    }
}

/// Main queue: shows a background render unless a newer request superseded it.
fn deliver(id: NodeId, generation: u64, image: Option<SendImage>, scale: CGFloat) {
    let view = LIVE.with(|live| {
        let mut live = live.borrow_mut();
        match live.get(&id) {
            Some((view, current)) if *current == generation => {
                let view = view.load();
                live.remove(&id);
                view
            }
            _ => None,
        }
    });
    if let Some(view) = view {
        set_contents(&view, image.as_ref().map(|i| &*i.0), scale);
    }
}

fn set_contents(view: &ScionTextView, image: Option<&UIImage>, scale: CGFloat) {
    let layer = view.layer();
    layer.setContentsScale(scale);
    // SAFETY: reading the backing `CGImage` of a valid `UIImage`.
    let cg = image.and_then(|image| unsafe { image.CGImage() });
    // SAFETY: a `CGImage` is a valid `contents` value (CF types bridge to `id`); nil clears.
    unsafe {
        layer.setContents(cg.as_deref().map(|cg| &*(cg as *const _ as *const AnyObject)));
    }
}
