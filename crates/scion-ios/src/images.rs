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
//!   view is cleared while loading, so a recycled cell never flashes the previous item's image.
//! - **Placeholder**: `.placeholder_color(..)` fills the view while it has no image (loading or
//!   failed), in place of the node's own background.
//! - **Fade**: network/disk loads cross-dissolve in over 220ms; memory-cache hits appear instantly.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak};
use objc2_core_foundation::{CGFloat, CGSize};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSString, NSURL, NSURLResponse, NSURLSession,
};
use objc2_ui_kit::{UIColor, UIImage, UIImageView, UIView, UIViewAnimationOptions};
use scion_core::{ContentMode, ImageSource};

use crate::image_requests::ImageRequests;

/// Decoded-image memory budget.
const MEMORY_BUDGET_BYTES: usize = 48 * 1024 * 1024;
/// Encoded-bytes disk budget.
const DISK_BUDGET_BYTES: u64 = 128 * 1024 * 1024;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    width: u32,
    height: u32,
    mode: ContentMode,
}

struct Pending {
    token: u64,
    view: Weak<UIImageView>,
}

/// The `.placeholder_color(..)` of a node.
struct Placeholder {
    color: Retained<UIColor>,
    /// The node's own background, shown again once the view has an image.
    background: Option<Retained<UIColor>>,
}

#[derive(Default)]
struct Pipeline {
    /// Viewport scale factor (pixels per point), published by the mounter every frame.
    screen_scale: CGFloat,
    wanted: ImageRequests,
    memory: HashMap<String, (Retained<UIImage>, usize)>,
    order: VecDeque<String>,
    memory_bytes: usize,
    pending: HashMap<u64, Pending>,
    placeholders: HashMap<u64, Placeholder>,
    next_token: u64,
    pruned_disk: bool,
}

impl Pipeline {
    fn hit(&mut self, key: &str) -> Option<Retained<UIImage>> {
        let image = self.memory.get(key)?.0.clone();
        if let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
        Some(image)
    }

    fn insert(&mut self, key: String, image: Retained<UIImage>) {
        // SAFETY: reading geometry of a valid, immutable image.
        let (size, scale) = unsafe { (image.size(), image.scale()) };
        let cost = (size.width * scale * size.height * scale * 4.0).max(1.0) as usize;
        if let Some((_, old)) = self.memory.insert(key.clone(), (image, cost)) {
            self.memory_bytes -= old;
            self.order.retain(|k| k != &key);
        }
        self.order.push_back(key);
        self.memory_bytes += cost;
        while self.memory_bytes > MEMORY_BUDGET_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((_, c)) = self.memory.remove(&oldest) {
                self.memory_bytes -= c;
            }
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

fn disk_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Caches/scion-images"))
}

fn disk_path(url: &str) -> Option<PathBuf> {
    Some(disk_dir()?.join(format!("{:016x}", fnv(url.as_bytes()))))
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
fn fitted(natural: (f64, f64), target: Target) -> (f64, f64) {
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
fn decode(bytes: &[u8], target: Target) -> Option<SendImage> {
    let data = NSData::with_bytes(bytes);
    let image = UIImage::imageWithData(&data)?;
    // SAFETY: reading geometry of a valid, immutable image.
    let (size, scale) = unsafe { (image.size(), image.scale()) };
    let (w, h) = fitted((size.width * scale, size.height * scale), target);
    // Data-backed images have scale 1, so the requested size is in pixels.
    let thumb = image.imageByPreparingThumbnailOfSize(CGSize::new(w / scale, h / scale))?;
    Some(SendImage(thumb))
}

fn deliver(node: u64, token: u64, key: String, image: Option<SendImage>) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        let Some(SendImage(image)) = image else {
            if pipeline.pending.get(&node).is_some_and(|p| p.token == token) {
                pipeline.pending.remove(&node);
            }
            return;
        };
        pipeline.insert(key, image.clone());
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

fn work(origin: Origin, target: Target, node: u64, token: u64, key: String, prune: bool) {
    let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated));
    queue.exec_async(move || {
        if prune {
            prune_disk();
        }
        let main = move |image: Option<SendImage>| {
            let key = key.clone();
            DispatchQueue::main().exec_async(move || deliver(node, token, key, image));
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
                fetch(url, move |bytes| main(bytes.and_then(|b| decode(&b, target))));
            }
        }
    });
}

/// Fetches `url` with the shared `NSURLSession`; `done` runs on the session's delegate queue
/// (a background thread) with the body of a 2xx response, which is also written to disk.
fn fetch(url: String, done: impl Fn(Option<Vec<u8>>) + 'static) {
    let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(&url)) else {
        return done(None);
    };
    let handler = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
        // SAFETY: NSURLSession passes either null or valid objects that outlive this callback.
        let (data, response) = unsafe { (data.as_ref(), response.as_ref()) };
        let ok_status = response
            .and_then(|r| r.downcast_ref::<NSHTTPURLResponse>())
            .is_none_or(|http| (200..300).contains(&http.statusCode()));
        let body = data.filter(|_| error.is_null() && ok_status).map(|d| d.to_vec());
        if let (Some(bytes), Some(path)) = (&body, disk_path(&url)) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, bytes);
        }
        done(body);
    });
    let session = NSURLSession::sharedSession();
    // SAFETY: the completion block is copied by NSURLSession and only touches Send data.
    let task = unsafe { session.dataTaskWithURL_completionHandler(&ns_url, &handler) };
    task.resume();
}

/// Starts (or satisfies from memory) a load of `source` into `view` for a frame of
/// `width` x `height` points at `scale`. Returns `false` for sources this pipeline does not
/// handle (bundled assets and SF Symbols load synchronously in the mounter).
fn load(
    view: &UIImageView,
    node: u64,
    source: &ImageSource,
    mode: ContentMode,
    (width, height, scale): (CGFloat, CGFloat, CGFloat),
) -> bool {
    let target = Target {
        width: (width * scale).round().max(1.0) as u32,
        height: (height * scale).round().max(1.0) as u32,
        mode,
    };
    let (origin, id) = match source {
        ImageSource::Url(url) => match url.strip_prefix("file://") {
            Some(path) => (Origin::File(PathBuf::from(path)), url.clone()),
            None => (Origin::Remote(url.clone()), url.clone()),
        },
        ImageSource::Bytes(bytes) => (Origin::Bytes(Arc::new(bytes.clone())), format!("b{:016x}", fnv(bytes))),
        ImageSource::Asset(_) => return false,
    };
    let key = format!("{id}|{}x{}|{:?}", target.width, target.height, target.mode);
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        if let Some(image) = pipeline.hit(&key) {
            pipeline.pending.remove(&node);
            drop(pipeline);
            view.setImage(Some(&image));
            refresh_placeholder(view, node);
            return;
        }
        pipeline.next_token += 1;
        let token = pipeline.next_token;
        pipeline.pending.insert(node, Pending { token, view: Weak::from(view) });
        let prune = !std::mem::replace(&mut pipeline.pruned_disk, true);
        drop(pipeline);
        // Clear while loading: a recycled cell must not show its previous item's image.
        view.setImage(None);
        refresh_placeholder(view, node);
        work(origin, target, node, token, key, prune);
    });
    true
}

/// Records that `view` (node `node`) should show `source`. Returns `false` for sources loaded
/// synchronously by the mounter (bundled assets, SF Symbols). The load itself starts once the
/// node has a laid-out frame (see [`frame_changed`]), because decoding targets that exact size.
pub(crate) fn want(view: &UIImageView, node: u64, source: &ImageSource, mode: ContentMode) -> bool {
    if matches!(source, ImageSource::Asset(_)) {
        PIPELINE.with(|cell| {
            let mut pipeline = cell.borrow_mut();
            pipeline.pending.remove(&node);
            pipeline.wanted.forget(node);
        });
        return false;
    }
    if PIPELINE.with(|cell| cell.borrow_mut().wanted.want(node, source, mode)) {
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
        pipeline.placeholders.remove(&node);
    });
}

/// Whether a picture is still on its way.
#[cfg(scion_capture)]
pub(crate) fn is_loading() -> bool {
    PIPELINE.with(|pipeline| !pipeline.borrow().pending.is_empty())
}

/// Forgets every node, before another tree is mounted that uses their numbers again. The pictures stay.
pub(crate) fn forget_all() {
    PIPELINE.with(|cell| {
        let mut pipeline = cell.borrow_mut();
        pipeline.pending.clear();
        pipeline.wanted = ImageRequests::default();
        pipeline.placeholders.clear();
    });
}
