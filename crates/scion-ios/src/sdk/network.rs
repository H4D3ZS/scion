//! iOS reachability via `NWPathMonitor` (Network.framework C API). A single process-lifetime
//! monitor runs on a background dispatch queue, updating a shared status cache and invoking every
//! registered callback on each path change; `status()` reads the cache. Subscriptions gate
//! callback delivery (the shared OS monitor itself is app-scoped, like Expo/React Native).

use std::ffi::c_void;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use block2::RcBlock;
use scion_platform::sdk::network::{ConnectionKind, NetworkProvider, NetworkStatus};

type NwObject = *mut c_void;

/// A shared network-change subscriber callback.
type Callback = Arc<dyn Fn(NetworkStatus) + Send + Sync>;

// Network.framework / libdispatch C entry points.
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> NwObject;
    fn nw_path_monitor_set_queue(monitor: NwObject, queue: NwObject);
    fn nw_path_monitor_set_update_handler(
        monitor: NwObject,
        handler: &block2::DynBlock<dyn Fn(NwObject)>,
    );
    fn nw_path_monitor_start(monitor: NwObject);
    fn nw_path_get_status(path: NwObject) -> i32;
    fn nw_path_uses_interface_type(path: NwObject, interface_type: i32) -> bool;
    fn nw_path_is_expensive(path: NwObject) -> bool;
    fn nw_path_is_constrained(path: NwObject) -> bool;
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: NwObject) -> NwObject;
}

// `nw_path_status_t`: invalid = 0, satisfied = 1, unsatisfied = 2, satisfiable = 3.
const STATUS_SATISFIED: i32 = 1;
// `nw_interface_type_t`: other = 0, wifi = 1, cellular = 2, wired = 3, loopback = 4.
const IFACE_WIFI: i32 = 1;
const IFACE_CELLULAR: i32 = 2;
const IFACE_WIRED: i32 = 3;

struct Shared {
    cache: NetworkStatus,
    subscribers: Vec<(u64, Callback)>,
    next_token: u64,
}

fn shared() -> &'static Mutex<Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| {
        Mutex::new(Shared {
            cache: NetworkStatus {
                is_connected: false,
                kind: ConnectionKind::None,
                is_expensive: false,
                is_constrained: false,
            },
            subscribers: Vec::new(),
            next_token: 1,
        })
    })
}

/// Keeps the monitor and its update block alive for the process lifetime. The raw pointers are
/// only created at install and handed to the OS; the block runs on the dispatch queue.
struct Monitor {
    _monitor: NwObject,
    _handler: RcBlock<dyn Fn(NwObject)>,
}
// SAFETY: the monitor and block are set once at install and never mutated from Rust afterwards;
// the OS owns execution on its own queue.
unsafe impl Send for Monitor {}
unsafe impl Sync for Monitor {}

static MONITOR: OnceLock<Monitor> = OnceLock::new();

fn status_from_path(path: NwObject) -> NetworkStatus {
    if path.is_null() {
        return NetworkStatus {
            is_connected: false,
            kind: ConnectionKind::None,
            is_expensive: false,
            is_constrained: false,
        };
    }
    // SAFETY: `path` is the non-null `nw_path_t` the monitor passed to its update handler.
    unsafe {
        let connected = nw_path_get_status(path) == STATUS_SATISFIED;
        let kind = if nw_path_uses_interface_type(path, IFACE_WIFI) {
            ConnectionKind::Wifi
        } else if nw_path_uses_interface_type(path, IFACE_CELLULAR) {
            ConnectionKind::Cellular
        } else if nw_path_uses_interface_type(path, IFACE_WIRED) {
            ConnectionKind::Ethernet
        } else if connected {
            ConnectionKind::Other
        } else {
            ConnectionKind::None
        };
        NetworkStatus {
            is_connected: connected,
            kind,
            is_expensive: nw_path_is_expensive(path),
            is_constrained: nw_path_is_constrained(path),
        }
    }
}

fn on_path_update(path: NwObject) {
    let status = status_from_path(path);
    let subscribers = {
        let mut guard = shared().lock().unwrap_or_else(PoisonError::into_inner);
        guard.cache = status;
        guard.subscribers.iter().map(|(_, cb)| Arc::clone(cb)).collect::<Vec<_>>()
    };
    for cb in subscribers {
        cb(status);
    }
}

/// The iOS network backend.
pub struct IosNetwork;

impl NetworkProvider for IosNetwork {
    fn status(&self) -> NetworkStatus {
        shared().lock().unwrap_or_else(PoisonError::into_inner).cache
    }

    fn start(&self, callback: Box<dyn Fn(NetworkStatus) + Send + Sync>) -> u64 {
        let mut guard = shared().lock().unwrap_or_else(PoisonError::into_inner);
        let token = guard.next_token;
        guard.next_token += 1;
        let status = guard.cache;
        guard.subscribers.push((token, Arc::from(callback)));
        let latest = guard.subscribers.last().map(|(_, cb)| Arc::clone(cb));
        drop(guard);
        // Deliver the current status immediately to the new subscriber.
        if let Some(cb) = latest {
            cb(status);
        }
        token
    }

    fn stop(&self, token: u64) {
        shared()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .subscribers
            .retain(|(t, _)| *t != token);
    }
}

/// Creates and starts the process-lifetime path monitor, then installs the provider.
pub fn install() {
    let started = MONITOR
        .get_or_init(|| {
            let handler = RcBlock::new(on_path_update);
            // SAFETY: standard Network.framework setup — create a monitor, give it a serial
            // dispatch queue and the update block (which libnetwork copies), and start it.
            let monitor = unsafe {
                let monitor = nw_path_monitor_create();
                let label = c"dev.scion.network".as_ptr();
                let queue = dispatch_queue_create(label, std::ptr::null_mut());
                nw_path_monitor_set_update_handler(monitor, &handler);
                nw_path_monitor_set_queue(monitor, queue);
                nw_path_monitor_start(monitor);
                monitor
            };
            Monitor { _monitor: monitor, _handler: handler }
        })
        ._monitor;
    let _ = started;
    scion_platform::sdk::network::install(IosNetwork);
}
