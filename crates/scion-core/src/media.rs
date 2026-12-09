//! Async remote image loading: a bounded in-memory LRU [`ImageCache`], an injectable
//! [`ImageFetcher`] (with a deterministic [`MockImageFetcher`] for host tests and `scion verify`),
//! and an [`ImageLoader`] coordinator that deduplicates concurrent in-flight requests, cancels
//! completions for unmounted nodes, and delivers decoded bytes onto the UI thread.
//!
//! All code here is executor-agnostic and 100% Safe Rust; fetchers deliver results into a
//! thread-safe completion queue and wake the UI thread via [`MainThreadWaker`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use crate::id::NodeId;
use crate::store::MainThreadWaker;

/// Default [`ImageCache`] byte budget (32 MiB).
pub const DEFAULT_IMAGE_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Packed `0xRRGGBBAA` color used by `.placeholder_color(...)`, interchangeable with a raw `u32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rgba(pub u32);

impl Rgba {
    /// Wraps a packed `0xRRGGBBAA` value.
    #[inline]
    pub const fn from_u32(value: u32) -> Self {
        Self(value)
    }

    /// Returns the packed `0xRRGGBBAA` value.
    #[inline]
    pub const fn to_u32(self) -> u32 {
        self.0
    }

    /// Builds an opaque color from 8-bit red, green, and blue channels.
    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF)
    }
}

impl From<u32> for Rgba {
    #[inline]
    fn from(value: u32) -> Self {
        Self(value)
    }
}

/// Loading lifecycle state of a remote [`crate::ImageSource::Url`] image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageLoadState {
    /// No load requested yet.
    #[default]
    Idle,
    /// A network fetch is in flight.
    Loading,
    /// Decoded bytes are available in the cache.
    Ready,
    /// The fetch failed; a fallback asset or placeholder is shown.
    Failed,
}

/// Bounded in-memory LRU cache of decoded image bytes keyed by URL.
///
/// Evicts least-recently-used entries once the total retained byte size would exceed the
/// configured budget. A single entry larger than the whole budget is rejected rather than
/// evicting everything.
pub struct ImageCache {
    budget_bytes: usize,
    used_bytes: usize,
    entries: HashMap<String, Arc<Vec<u8>>>,
    lru: VecDeque<String>,
}

impl ImageCache {
    /// Creates a cache with an explicit byte budget.
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes,
            used_bytes: 0,
            entries: HashMap::new(),
            lru: VecDeque::new(),
        }
    }

    /// Creates a cache with the [`DEFAULT_IMAGE_CACHE_BYTES`] budget.
    pub fn with_default_budget() -> Self {
        Self::new(DEFAULT_IMAGE_CACHE_BYTES)
    }

    /// Returns the configured byte budget.
    #[inline]
    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    /// Returns the total retained byte size of all cached entries.
    #[inline]
    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    /// Returns the number of cached entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the cache holds no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns `true` when `url` is currently cached (without touching LRU order).
    #[inline]
    pub fn contains(&self, url: &str) -> bool {
        self.entries.contains_key(url)
    }

    /// Fetches cached bytes for `url`, marking it most-recently-used.
    pub fn get(&mut self, url: &str) -> Option<Arc<Vec<u8>>> {
        let bytes = self.entries.get(url).cloned()?;
        self.touch(url);
        Some(bytes)
    }

    /// Inserts decoded `bytes` for `url`, evicting least-recently-used entries to stay within
    /// budget. An entry larger than the entire budget is not stored.
    pub fn insert(&mut self, url: impl Into<String>, bytes: Arc<Vec<u8>>) {
        let url = url.into();
        let size = bytes.len();
        if size > self.budget_bytes {
            return;
        }
        if let Some(previous) = self.entries.remove(&url) {
            self.used_bytes -= previous.len();
            self.lru.retain(|u| u != &url);
        }
        self.evict_until_fits(size);
        self.used_bytes += size;
        self.entries.insert(url.clone(), bytes);
        self.lru.push_back(url);
    }

    fn touch(&mut self, url: &str) {
        if let Some(pos) = self.lru.iter().position(|u| u == url)
            && let Some(key) = self.lru.remove(pos)
        {
            self.lru.push_back(key);
        }
    }

    fn evict_until_fits(&mut self, incoming: usize) {
        while self.used_bytes + incoming > self.budget_bytes {
            let Some(oldest) = self.lru.pop_front() else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.used_bytes -= evicted.len();
            }
        }
    }
}

/// Shared, thread-safe queue of `(url, fetch result)` completions (aliased to satisfy
/// `clippy::type_complexity`).
type CompletionQueue = Arc<Mutex<Vec<(String, Result<Vec<u8>, String>)>>>;

/// Thread-safe sink handed to an [`ImageFetcher`] implementation; calling [`Self::complete`]
/// queues the result for the UI thread and wakes it via the registered [`MainThreadWaker`].
#[derive(Clone)]
pub struct ImageCompletionSink {
    url: String,
    queue: CompletionQueue,
    waker: Option<Arc<dyn MainThreadWaker>>,
}

impl ImageCompletionSink {
    /// Delivers a fetch result (decoded bytes or an error) for this request's URL.
    pub fn complete(self, result: Result<Vec<u8>, String>) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push((self.url, result));
        }
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }
}

/// Injectable remote image fetcher so tests and `scion verify` never touch the live network.
///
/// Implementations must call [`ImageCompletionSink::complete`] exactly once per request (on any
/// thread). Deterministic host testing uses [`MockImageFetcher`].
pub trait ImageFetcher: Send + Sync + 'static {
    /// Begins fetching `url`, delivering the decoded bytes (or an error) through `sink`.
    fn fetch(&self, url: &str, sink: ImageCompletionSink);
}

/// Deterministic [`ImageFetcher`] backed by a preloaded `url -> result` map, completing each
/// request synchronously and recording per-URL fetch counts (to assert in-flight deduplication).
pub struct MockImageFetcher {
    responses: Mutex<HashMap<String, Result<Vec<u8>, String>>>,
    fetch_counts: Mutex<HashMap<String, usize>>,
}

impl Default for MockImageFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl MockImageFetcher {
    /// Creates an empty mock fetcher (every URL fails until a response is registered).
    pub fn new() -> Self {
        Self {
            responses: Mutex::new(HashMap::new()),
            fetch_counts: Mutex::new(HashMap::new()),
        }
    }

    /// Registers decoded `bytes` to be returned for `url`.
    pub fn with_response(self, url: impl Into<String>, bytes: Vec<u8>) -> Self {
        if let Ok(mut map) = self.responses.lock() {
            map.insert(url.into(), Ok(bytes));
        }
        self
    }

    /// Registers a failure `error` to be returned for `url`.
    pub fn with_failure(self, url: impl Into<String>, error: impl Into<String>) -> Self {
        if let Ok(mut map) = self.responses.lock() {
            map.insert(url.into(), Err(error.into()));
        }
        self
    }

    /// Returns how many times `url` has been fetched (should be `1` under in-flight dedup).
    pub fn fetch_count(&self, url: &str) -> usize {
        self.fetch_counts
            .lock()
            .map(|c| c.get(url).copied().unwrap_or(0))
            .unwrap_or(0)
    }
}

impl ImageFetcher for MockImageFetcher {
    fn fetch(&self, url: &str, sink: ImageCompletionSink) {
        if let Ok(mut counts) = self.fetch_counts.lock() {
            *counts.entry(url.to_string()).or_insert(0) += 1;
        }
        let result = self
            .responses
            .lock()
            .ok()
            .and_then(|map| map.get(url).cloned())
            .unwrap_or_else(|| Err(format!("no mock response registered for {url}")));
        sink.complete(result);
    }
}

/// Coordinator tying an [`ImageCache`] to an [`ImageFetcher`], deduplicating concurrent in-flight
/// requests for the same URL, tracking per-[`NodeId`] load state, and cancelling (ignoring)
/// completions for nodes that have since unmounted or changed URL.
pub struct ImageLoader {
    cache: ImageCache,
    fetcher: Arc<dyn ImageFetcher>,
    completions: CompletionQueue,
    waker: Option<Arc<dyn MainThreadWaker>>,
    in_flight: HashMap<String, HashSet<NodeId>>,
    node_url: HashMap<NodeId, String>,
    states: HashMap<NodeId, ImageLoadState>,
}

/// Decoded result delivered by [`ImageLoader::poll_ready`] for a still-mounted node.
pub type ImageDelivery = (NodeId, Result<Arc<Vec<u8>>, String>);

impl ImageLoader {
    /// Creates a loader with the default cache budget and the given fetcher.
    pub fn new(fetcher: Arc<dyn ImageFetcher>) -> Self {
        Self::with_budget(fetcher, DEFAULT_IMAGE_CACHE_BYTES)
    }

    /// Creates a loader with an explicit cache byte budget.
    pub fn with_budget(fetcher: Arc<dyn ImageFetcher>, budget_bytes: usize) -> Self {
        Self {
            cache: ImageCache::new(budget_bytes),
            fetcher,
            completions: Arc::new(Mutex::new(Vec::new())),
            waker: None,
            in_flight: HashMap::new(),
            node_url: HashMap::new(),
            states: HashMap::new(),
        }
    }

    /// Drops every cached image, for when the OS asks the app to release memory. Images already
    /// shown stay on screen.
    pub fn clear_cache(&mut self) {
        self.cache = ImageCache::new(self.cache.budget_bytes());
    }

    /// Registers the [`MainThreadWaker`] used to flush completed fetches onto the UI thread.
    pub fn set_waker(&mut self, waker: Arc<dyn MainThreadWaker>) {
        self.waker = Some(waker);
    }

    /// Borrows the underlying [`ImageCache`].
    #[inline]
    pub fn cache(&self) -> &ImageCache {
        &self.cache
    }

    /// Returns the current [`ImageLoadState`] tracked for `node`.
    pub fn state_of(&self, node: NodeId) -> ImageLoadState {
        self.states.get(&node).copied().unwrap_or(ImageLoadState::Idle)
    }

    /// Requests a load of `url` for `node`, returning the resulting [`ImageLoadState`].
    ///
    /// Returns [`ImageLoadState::Ready`] immediately on a cache hit. Concurrent requests for a URL
    /// already in flight attach to the existing fetch rather than issuing a duplicate network call.
    pub fn request(&mut self, node: NodeId, url: &str) -> ImageLoadState {
        self.node_url.insert(node, url.to_string());
        if self.cache.contains(url) {
            self.states.insert(node, ImageLoadState::Ready);
            return ImageLoadState::Ready;
        }
        self.states.insert(node, ImageLoadState::Loading);
        let waiters = self.in_flight.entry(url.to_string()).or_default();
        let already_in_flight = !waiters.is_empty();
        waiters.insert(node);
        if !already_in_flight {
            let sink = ImageCompletionSink {
                url: url.to_string(),
                queue: Arc::clone(&self.completions),
                waker: self.waker.clone(),
            };
            self.fetcher.fetch(url, sink);
        }
        ImageLoadState::Loading
    }

    /// Stops tracking `node` so any outstanding fetch completion for it is ignored (cancelled).
    pub fn unmount(&mut self, node: NodeId) {
        if let Some(url) = self.node_url.remove(&node)
            && let Some(waiters) = self.in_flight.get_mut(&url)
        {
            waiters.remove(&node);
            if waiters.is_empty() {
                self.in_flight.remove(&url);
            }
        }
        self.states.remove(&node);
    }

    /// Returns the number of queued completions not yet applied by [`Self::poll_ready`].
    pub fn pending_completions(&self) -> usize {
        self.completions.lock().map(|q| q.len()).unwrap_or(0)
    }

    /// Applies all queued fetch completions, caching successful bytes and returning per-node
    /// deliveries for nodes that are still mounted and still want that URL. Completions for
    /// unmounted or re-pointed nodes are silently dropped.
    pub fn poll_ready(&mut self) -> Vec<ImageDelivery> {
        let batch: Vec<(String, Result<Vec<u8>, String>)> = match self.completions.lock() {
            Ok(mut queue) => queue.drain(..).collect(),
            Err(_) => return Vec::new(),
        };
        let mut deliveries = Vec::new();
        for (url, result) in batch {
            let waiters = self.in_flight.remove(&url).unwrap_or_default();
            match result {
                Ok(bytes) => {
                    let shared = Arc::new(bytes);
                    self.cache.insert(url.clone(), Arc::clone(&shared));
                    for node in waiters {
                        if self.node_url.get(&node).map(String::as_str) == Some(url.as_str()) {
                            self.states.insert(node, ImageLoadState::Ready);
                            deliveries.push((node, Ok(Arc::clone(&shared))));
                        }
                    }
                }
                Err(error) => {
                    for node in waiters {
                        if self.node_url.get(&node).map(String::as_str) == Some(url.as_str()) {
                            self.states.insert(node, ImageLoadState::Failed);
                            deliveries.push((node, Err(error.clone())));
                        }
                    }
                }
            }
        }
        deliveries
    }
}
