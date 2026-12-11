//! `scion::sdk::network` — reachability and connection-type monitoring (iOS `NWPathMonitor`,
//! Android `ConnectivityManager`). `status()` reads the current path; `on_change` registers a
//! callback and returns a [`Subscription`] that unregisters on drop.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// The transport carrying the default network path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionKind {
    /// Wi-Fi.
    Wifi,
    /// Cellular.
    Cellular,
    /// Wired Ethernet.
    Ethernet,
    /// Another interface (loopback, VPN, ...).
    Other,
    /// No connectivity.
    None,
}

/// A snapshot of the default network path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkStatus {
    /// Whether the device can currently reach the network.
    pub is_connected: bool,
    /// The connection transport.
    pub kind: ConnectionKind,
    /// Whether the link is metered / expensive (cellular, hotspot).
    pub is_expensive: bool,
    /// Whether the link is constrained (iOS Low Data Mode, Android Data Saver).
    pub is_constrained: bool,
}

/// The native reachability backend.
pub trait NetworkProvider: Send + Sync {
    /// The current path snapshot.
    fn status(&self) -> NetworkStatus;
    /// Starts monitoring, invoking `callback` on every change. Returns a token the subscription
    /// passes back to [`NetworkProvider::stop`] when dropped.
    fn start(&self, callback: Box<dyn Fn(NetworkStatus) + Send + Sync>) -> u64;
    /// Stops the monitor identified by `token`.
    fn stop(&self, token: u64);
}

type Provider = Box<dyn NetworkProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native network backend (host only).
pub fn install(provider: impl NetworkProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// The current network status. Without a backend, reports a connected `Other` link (desktop host).
#[must_use]
pub fn status() -> NetworkStatus {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.status(),
        None => NetworkStatus {
            is_connected: true,
            kind: ConnectionKind::Other,
            is_expensive: false,
            is_constrained: false,
        },
    }
}

/// A live network-change subscription; dropping it stops the underlying monitor.
#[must_use = "dropping the Subscription immediately stops monitoring"]
pub struct Subscription {
    token: u64,
    active: Arc<Mutex<bool>>,
}

impl Subscription {
    /// Stops monitoring now (also done on drop).
    pub fn cancel(self) {
        drop(self);
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if *active {
            *active = false;
            if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                p.stop(self.token);
            }
        }
    }
}

static HOST_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Registers `callback` for network changes and returns a [`Subscription`]. With a native backend
/// the OS monitor drives it; without one (host), the callback fires once with the current status.
pub fn on_change(callback: impl Fn(NetworkStatus) + Send + Sync + 'static) -> Subscription {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        let token = p.start(Box::new(callback));
        return Subscription { token, active: Arc::new(Mutex::new(true)) };
    }
    // Host fallback: deliver the current status once; nothing to monitor.
    callback(status());
    Subscription {
        token: HOST_TOKEN.fetch_add(1, Ordering::Relaxed),
        active: Arc::new(Mutex::new(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn host_status_is_connected_other() {
        let s = status();
        assert!(s.is_connected);
        assert_eq!(s.kind, ConnectionKind::Other);
    }

    #[test]
    fn host_on_change_fires_once_and_drops_clean() {
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        let sub = on_change(move |_| {
            h.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        sub.cancel();
    }
}
