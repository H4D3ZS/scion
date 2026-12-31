//! Native image pipeline for `ImageSource::Url` / `ImageSource::Bytes`.
//!
//! - **Off the main thread**: remote bytes arrive on `NSURLSession`'s delegate queue, `file://`
//!   and in-memory bytes on a user-initiated global queue. Decoding *and* downsampling happen
//!   there with `UIImage.imageByPreparingThumbnailOfSize:`, sized to the node's exact taffy frame
//!   times the screen scale (cover → fill, contain → fit, never upscaled), so a 4K photo in a 64pt
//!   avatar costs 192×192 pixels, not 33MB.
//! - **Caches**: a main-thread LRU of decoded images keyed by source + pixel size (48MB budget),
//!   and a disk cache of encoded HTTP bytes under `Library/Caches/scion-images` (128MB, oldest
//!   files pruned first, once per launch).
//! - **Correctness under recycling**: every request carries a per-view token; a completion for a
//!   view that has since been rebound to another image (a recycled list cell) is dropped. The
//!   view is cleared while loading, so a recycled cell never flashes the previous item's image. The
//!   same picture in another size is not another image: it stands in, enlarged, until the sharp one is
//!   there (`picture_cache.rs`).
//! - **Ahead of time**: a finger on something that answers to touch has its pictures decoded in the
//!   size of a page, because that is where a tap leads.
//! - **Placeholder**: `.placeholder_color(..)` fills the view while it has no image (loading or
//!   failed), in place of the node's own background.
//! - **Fade**: network/disk loads cross-dissolve in over 220ms; memory-cache hits appear instantly.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak};
use objc2_core_foundation::{CGFloat, CGSize};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSString, NSURL, NSURLResponse,
};
use objc2_ui_kit::{UIColor, UIImage, UIImageView, UIView, UIViewAnimationOptions};
use scion_core::{ContentMode, Failure, ImageSource};

use crate::image_requests::ImageRequests;
use crate::picture_cache::{Decoded, Kept, Place, PictureCache};

/// Decoded-image memory budget.
const MEMORY_BUDGET_BYTES: usize = 48 * 1024 * 1024;
/// Encoded-bytes disk budget.
const DISK_BUDGET_BYTES: u64 = 128 * 1024 * 1024;
/// The most pictures one touch has decoded in advance. A card has one, and a whole grid that takes a tap is not a card.
const MOST_PREPARED: usize = 2;
/// Cross-dissolve duration for images that were not already in memory.
const FADE_SECONDS: f64 = 0.22;

/// A decoded image crossing from a worker queue to the main queue.
struct SendImage(Retained<UIImage>);
// SAFETY: a `UIImage` is immutable once created and UIKit documents it as safe to create and
// pass between threads; it is only attached to views on the main thread.
unsafe impl Send for SendImage {}

/// Where the encoded bytes come from.
#[derive(Clone)]
enum Origin {
    Remote(String),
    File(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

struct Pending {
    token: u64,
    view: Weak<UIImageView>,
    /// What the worker looks at before it decodes.
    is_wanted: Arc<AtomicBool>,
}

/// Whatever ends the waiting: another picture for the cell, a view that is gone, the picture itself.
impl Drop for Pending {
    fn drop(&mut self) {
        self.is_wanted.store(false, Ordering::Relaxed);
    }
}

/// The `.placeholder_color(..)` of a node.
struct Placeholder {
    color: Retained<UIColor>,
    /// The node's own background, shown again once the view has an image.
    background: Option<Retained<UIColor>>,
}

struct Pipeline {
    /// Viewport scale factor (pixels per point), published by the mounter every frame.
    screen_scale: CGFloat,
    wanted: ImageRequests,
    /// The view of every node that wants a picture.
    views: HashMap<u64, Weak<UIImageView>>,
    memory: PictureCache<Retained<UIImage>>,
    pending: HashMap<u64, Pending>,
    /// The sources that are being decoded before anybody asked for them.
    prepared: HashSet<String>,
    placeholders: HashMap<u64, Placeholder>,
    next_token: u64,
    pruned_disk: bool,
}

impl Default for Pipeline {
    fn default() -> Self {
        Self {
            screen_scale: 0.0,
            wanted: ImageRequests::default(),
            views: HashMap::new(),
            memory: PictureCache::new(MEMORY_BUDGET_BYTES),
            pending: HashMap::new(),
            prepared: HashSet::new(),
            placeholders: HashMap::new(),
            next_token: 0,
            pruned_disk: false,
        }
    }
}

thread_local! {
    static PIPELINE: RefCell<Pipeline> = RefCell::new(Pipeline::default());
}

/// 64-bit FNV-1a, for cache keys and disk file names.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// [`fnv`] by eight bytes at a time, for the bytes of a picture: it runs on the main thread each time a cell shows one.
fn digest(bytes: &[u8]) -> u64 {
    let words = bytes.chunks(8).map(|chunk| chunk.iter().rev().fold(0u64, |word, byte| (word << 8) | u64::from(*byte)));
    words.fold(bytes.len() as u64, |hash, word| (hash.rotate_left(23) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// The file of the package that is called `name`. A symbol has none, and neither has a picture of an asset catalog, which only
/// UIKit can find.
fn bundled(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.starts_with("sf:") {
        return None;
    }
    let directory = objc2_foundation::NSBundle::mainBundle().resourcePath()?;
    let file = PathBuf::from(directory.to_string()).join(name);
    file.is_file().then_some(file)
}

/// The cache of the app.
pub(crate) fn caches() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches"))
}

fn disk_dir() -> Option<PathBuf> {
    Some(caches()?.join("scion-images"))
}

fn disk_path(url: &str) -> Option<PathBuf> {
    Some(disk_dir()?.join(format!("{:016x}", fnv(url.as_bytes()))))
}

/// Counts the sign-outs. A picture that was asked for before the last one is not kept.
static PEOPLE: AtomicU64 = AtomicU64::new(0);

/// Has a sign-out delete the pictures that were loaded, in memory and on the disk.
pub(crate) fn install() {
    scion_core::forgets("the pictures that were loaded", || {
        PEOPLE.fetch_add(1, Ordering::SeqCst);
        PIPELINE.with(|cell| cell.borrow_mut().memory.clear());
        let Some(dir) = disk_dir() else { return Ok(()) };
        match std::fs::remove_dir_all(dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Failure::Failed(e.to_string())),
            _ => Ok(()),
        }
    });
}

/// Deletes the oldest cached files until the directory fits [`DISK_BUDGET_BYTES`].
fn prune_disk() {
    let Some(dir) = disk_dir() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= DISK_BUDGET_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// Pixel size to decode `natural` (pixels) into for a `target` frame (pixels).
fn fitted(natural: (f64, f64), target: Place) -> (f64, f64) {
    let (iw, ih) = (natural.0.max(1.0), natural.1.max(1.0));
    let (tw, th) = (f64::from(target.width.max(1)), f64::from(target.height.max(1)));
    let scale = match target.mode {
        ContentMode::Cover => (tw / iw).max(th / ih),
        ContentMode::Contain => (tw / iw).min(th / ih),
        ContentMode::Fill => return (tw.min(iw), th.min(ih)),
    }
    .min(1.0);
    ((iw * scale).round().max(1.0), (ih * scale).round().max(1.0))
}

/// Decodes and downsamples on the calling (worker) thread.
fn decode(bytes: &[u8], target: Place) -> Option<Decoded<SendImage>> {
    let data = NSData::with_bytes(bytes);
    let image = UIImage::imageWithData(&data)?;
    // SAFETY: reading geometry of a valid, immutable image.
    let (size, scale) = unsafe { (image.size(), image.scale()) };
    let natural = (size.width * scale, size.height * scale);
    let (w, h) = fitted(natural, target);
    // Data-backed images have scale 1, so the requested size is in pixels.
    let thumb = image.imageByPreparingThumbnailOfSize(CGSize::new(w / scale, h / scale))?;
    Some(Decoded { picture: SendImage(thumb), width: w, height: h, is_whole: (w, h) == (natural.0.round(), natural.1.round()) })
}

/// What a picture is decoded for.
#[derive(Clone)]
struct Job {
    /// The view that waits for it; `None` when it is made before one asks.
    waits: Option<(u64, u64)>,
    /// Whether that view still does. A list that is thrown asks for many pictures that nobody comes to see.
    is_wanted: Option<Arc<AtomicBool>>,
    /// The source, as the cache knows it.
    id: String,
    place: Place,
}

impl Job {
    fn is_wanted(&self) -> bool {
        self.is_wanted.as_ref().is_none_or(|wanted| wanted.load(Ordering::Relaxed))
    }
}

fn deliver(job: Job, image: Option<Decoded<SendImage>>) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        let Job { waits, id, place, .. } = job;
        if waits.is_none() {
            pipeline.prepared.remove(&id);
        }
        let image = image.map(|decoded| {
            let Decoded { picture: SendImage(picture), width, height, is_whole } = decoded;
            pipeline.memory.keep(id, place.mode, Decoded { picture: picture.clone(), width, height, is_whole });
            picture
        });
        let Some((node, token)) = waits else { return };
        let Some(image) = image else {
            if pipeline.pending.get(&node).is_some_and(|p| p.token == token) {
                pipeline.pending.remove(&node);
            }
            return;
        };
        if !pipeline.pending.get(&node).is_some_and(|p| p.token == token) {
            return;
        }
        let Some(view) = pipeline.pending.remove(&node).and_then(|p| p.view.load()) else {
            return;
        };
        drop(pipeline);
        let target = view.clone();
        let set = RcBlock::new(move || {
            target.setImage(Some(&image));
            refresh_placeholder(&target, node);
        });
        UIView::transitionWithView_duration_options_animations_completion(
            &view,
            FADE_SECONDS,
            UIViewAnimationOptions::TransitionCrossDissolve | UIViewAnimationOptions::AllowUserInteraction,
            Some(&set),
            None,
        );
    });
}

fn work(origin: Origin, job: Job, prune: bool) {
    let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated));
    queue.exec_async(move || {
        if prune {
            prune_disk();
        }
        if !job.is_wanted() {
            return;
        }
        let target = job.place;
        let still = job.clone();
        let main = move |image: Option<Decoded<SendImage>>| {
            let job = job.clone();
            DispatchQueue::main().exec_async(move || deliver(job, image));
        };
        match origin {
            Origin::Bytes(bytes) => main(decode(&bytes, target)),
            Origin::File(path) => main(std::fs::read(path).ok().and_then(|b| decode(&b, target))),
            Origin::Remote(url) => {
                let cached = disk_path(&url).filter(|p| p.exists());
                if let Some(bytes) = cached.as_ref().and_then(|p| std::fs::read(p).ok()) {
                    // Touch so pruning keeps recently used files.
                    if let Some(p) = cached
                        && let Ok(f) = std::fs::File::options().append(true).open(p)
                    {
                        let _ = f.set_modified(std::time::SystemTime::now());
                    }
                    return main(decode(&bytes, target));
                }
                fetch(url, move |bytes| main(bytes.filter(|_| still.is_wanted()).and_then(|b| decode(&b, target))));
            }
        }
    });
}

/// Fetches `url` with the session of `scion::net`; `done` runs on the session's delegate queue
/// (a background thread) with the body of a 2xx response, which is also written to disk.
fn fetch(url: String, done: impl Fn(Option<Vec<u8>>) + 'static) {
    let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(&url)) else {
        return done(None);
    };
    let person = PEOPLE.load(Ordering::SeqCst);
    let handler = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
        // SAFETY: NSURLSession passes either null or valid objects that outlive this callback.
        let (data, response) = unsafe { (data.as_ref(), response.as_ref()) };
        let ok_status = response
            .and_then(|r| r.downcast_ref::<NSHTTPURLResponse>())
            .is_none_or(|http| (200..300).contains(&http.statusCode()));
        let body = data.filter(|_| error.is_null() && ok_status).map(|d| d.to_vec());
        let is_theirs = || PEOPLE.load(Ordering::SeqCst) == person;
        if let (Some(bytes), Some(path)) = (&body, disk_path(&url).filter(|_| is_theirs())) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, bytes);
            // Somebody signed out while it was written.
            if !is_theirs() {
                let _ = std::fs::remove_file(path);
            }
        }
        done(body);
    });
    let session = crate::net::session();
    // SAFETY: the completion block is copied by NSURLSession and only touches Send data.
    let task = unsafe { session.dataTaskWithURL_completionHandler(&ns_url, &handler) };
    task.resume();
}

/// Where the bytes of `source` come from, and what the cache calls it. `None` for a symbol and for a picture that only UIKit finds.
fn origin(source: &ImageSource) -> Option<(Origin, String)> {
    let (origin, name) = match source {
        ImageSource::Url(url) => match url.strip_prefix("file://") {
            Some(path) => (Origin::File(PathBuf::from(path)), url.clone()),
            None => (Origin::Remote(url.clone()), url.clone()),
        },
        ImageSource::Bytes(bytes) => (Origin::Bytes(Arc::new(bytes.clone())), format!("b{:x}-{:016x}", bytes.len(), digest(bytes))),
        ImageSource::Asset(name) => (Origin::File(bundled(name)?), name.clone()),
    };
    // One that is still on its way when somebody signs out is not found again.
    Some((origin, format!("{}|{name}", PEOPLE.load(Ordering::SeqCst))))
}

/// Decodes the pictures in `root` in the size of a page, because a finger has just been put on it and the next screen may show
/// one of them large. Does nothing for those that are there in that size.
pub(crate) fn prepare_in(root: &UIView) {
    let Some(width) = root.window().map(|window| window.bounds().size.width) else { return };
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        let across = (width * pipeline.screen_scale.max(1.0)).round().max(1.0) as u32;
        let place = Place { width: across, height: across * 3 / 4, mode: ContentMode::Cover };
        let inside = |view: &Weak<UIImageView>| view.load().is_some_and(|view| view.isDescendantOfView(root));
        let nodes: Vec<u64> = pipeline.views.iter().filter(|(_, view)| inside(view)).map(|(node, _)| *node).collect();
        let sources: Vec<ImageSource> = nodes.iter().filter_map(|node| pipeline.wanted.source(*node).cloned()).collect();
        let mut jobs = Vec::new();
        for source in sources.iter().take(MOST_PREPARED) {
            let Some((origin, id)) = origin(source) else { continue };
            let is_there = matches!(pipeline.memory.find(&id, place), Some(Kept::Sharp(_)));
            if !is_there && pipeline.prepared.insert(id.clone()) {
                jobs.push((origin, Job { waits: None, is_wanted: None, id, place }));
            }
        }
        drop(pipeline);
        for (origin, job) in jobs {
            work(origin, job, false);
        }
    });
}

/// Starts (or satisfies from memory) a load of `source` into `view` for a frame of
/// `width` x `height` points at `scale`. Returns `false` for sources this pipeline does not
/// handle (SF Symbols and the pictures of an asset catalog load synchronously in the mounter).
fn load(
    view: &UIImageView,
    node: u64,
    source: &ImageSource,
    mode: ContentMode,
    (width, height, scale): (CGFloat, CGFloat, CGFloat),
) -> bool {
    let target = Place {
        width: (width * scale).round().max(1.0) as u32,
        height: (height * scale).round().max(1.0) as u32,
        mode,
    };
    let Some((origin, id)) = origin(source) else { return false };
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        // The same picture in another size stays until the sharp one is there. A cell that is used again must not go on showing
        // the picture it had, so with nothing of this one it is empty meanwhile.
        let (shown, is_sharp) = match pipeline.memory.find(&id, target) {
            Some(Kept::Sharp(image)) => (Some(image), true),
            Some(Kept::StandIn(image)) => (Some(image), false),
            None => (None, false),
        };
        let waits = if is_sharp {
            pipeline.pending.remove(&node);
            None
        } else {
            pipeline.next_token += 1;
            let token = pipeline.next_token;
            let is_wanted = Arc::new(AtomicBool::new(true));
            pipeline.pending.insert(node, Pending { token, view: Weak::from(view), is_wanted: Arc::clone(&is_wanted) });
            Some((node, token, is_wanted))
        };
        let prune = waits.is_some() && !std::mem::replace(&mut pipeline.pruned_disk, true);
        drop(pipeline);
        view.setImage(shown.as_deref());
        refresh_placeholder(view, node);
        if let Some((node, token, is_wanted)) = waits {
            work(origin, Job { waits: Some((node, token)), is_wanted: Some(is_wanted), id, place: target }, prune);
        }
    });
    true
}

/// Records that `view` (node `node`) should show `source`. Returns `false` for sources loaded
/// synchronously by the mounter (bundled assets, SF Symbols). The load itself starts once the
/// node has a laid-out frame (see [`frame_changed`]), because decoding targets that exact size.
pub(crate) fn want(view: &UIImageView, node: u64, source: &ImageSource, mode: ContentMode) -> bool {
    if matches!(source, ImageSource::Asset(name) if bundled(name).is_none()) {
        PIPELINE.with(|cell| {
            let mut pipeline = cell.borrow_mut();
            pipeline.pending.remove(&node);
            pipeline.wanted.forget(node);
            pipeline.views.remove(&node);
        });
        return false;
    }
    let is_new = PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        pipeline.views.insert(node, Weak::from(view));
        pipeline.wanted.want(node, source, mode)
    });
    if is_new {
        let bounds = view.bounds().size;
        frame_changed(view, node, bounds.width, bounds.height);
    }
    true
}

/// Starts the load for `node` once it has a frame, and re-requests at a larger pixel size if the
/// frame grew by more than 10% (a shrink keeps the sharper image already shown).
pub(crate) fn frame_changed(view: &UIImageView, node: u64, width: CGFloat, height: CGFloat) {
    if width < 1.0 || height < 1.0 {
        return;
    }
    let scale = PIPELINE.with(|cell| cell.borrow().screen_scale).max(1.0);
    let px = ((width * scale).round() as u32, (height * scale).round() as u32);
    if let Some((source, mode)) = PIPELINE.with(|cell| cell.borrow_mut().wanted.start(node, px)) {
        load(view, node, &source, mode, (width, height, scale));
    }
}

/// Fills `view` with `color` while it has no image.
pub(crate) fn set_placeholder(view: &UIImageView, node: u64, color: Retained<UIColor>) {
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        let background = match pipeline.placeholders.remove(&node) {
            Some(previous) => previous.background,
            None => view.backgroundColor(),
        };
        pipeline
            .placeholders
            .insert(node, Placeholder { color, background });
    });
    refresh_placeholder(view, node);
}

/// Records that `view` was given `background` as its own, and keeps a placeholder over it.
pub(crate) fn background_changed(view: &UIImageView, node: u64, background: &Retained<UIColor>) {
    PIPELINE.with(|cell| {
        if let Some(placeholder) = cell.borrow_mut().placeholders.get_mut(&node) {
            placeholder.background = Some(background.clone());
        }
    });
    refresh_placeholder(view, node);
}

/// Shows the placeholder of `node` if `view` has no image, and its own background if it has one.
/// Does nothing for a node without a placeholder.
pub(crate) fn refresh_placeholder(view: &UIImageView, node: u64) {
    let fill = PIPELINE.with(|cell| {
        let pipeline = cell.borrow();
        let placeholder = pipeline.placeholders.get(&node)?;
        Some(if view.image().is_none() {
            Some(placeholder.color.clone())
        } else {
            placeholder.background.clone()
        })
    });
    if let Some(color) = fill {
        view.setBackgroundColor(color.as_deref());
    }
}

/// Publishes the viewport's pixels-per-point (the decode target is frame x this).
pub(crate) fn set_screen_scale(scale: f32) {
    PIPELINE.with(|cell| cell.borrow_mut().screen_scale = CGFloat::from(scale));
}

/// Forgets `node` entirely (its view was destroyed): in-flight completions for it are dropped.
pub(crate) fn forget(node: u64) {
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        pipeline.pending.remove(&node);
        pipeline.wanted.forget(node);
        pipeline.views.remove(&node);
        pipeline.placeholders.remove(&node);
    });
}

/// Whether a picture is still on its way.
#[cfg(scion_capture)]
pub(crate) fn is_loading() -> bool {
    PIPELINE.with(|pipeline| !pipeline.borrow().pending.is_empty())
}

/// Gives back the decoded pictures that are kept for later. A view keeps the one it shows, and any other is read again.
pub(crate) fn let_go() {
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        pipeline.memory.clear();
    });
}

/// Forgets every node, before another tree is mounted that uses their numbers again. The pictures stay.
pub(crate) fn forget_all() {
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        pipeline.pending.clear();
        pipeline.wanted = ImageRequests::default();
        pipeline.views.clear();
        pipeline.placeholders.clear();
    });
}
