//! `scion::sdk::network` — reachability and connection-type monitoring (iOS `NWPathMonitor`,
//! Android `ConnectivityManager`). `status()` reads the current path; `on_change` registers a
//! callback and returns a [`Subscription`] that unregisters on drop.
//!
//! Where the platform does not say, `status()` answers with [`NetworkStatus::UNREPORTED`]: a connected
//! link. An app that is told "offline" does not even try, and a request that fails says more. To tell
//! the two apart, call [`try_status`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::PlatformError;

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

impl NetworkStatus {
    /// What is assumed where the platform does not say.
    pub const UNREPORTED: Self =
        Self { is_connected: true, kind: ConnectionKind::Other, is_expensive: false, is_constrained: false };
}

/// The native reachability backend.
pub trait NetworkProvider: Send + Sync {
    /// The current path snapshot.
    fn status(&self) -> NetworkStatus;
    /// The current path snapshot, or why the platform gives none.
    fn try_status(&self) -> Result<NetworkStatus, PlatformError> {
        Ok(self.status())
    }
    /// Starts monitoring, invoking `callback` on every change. Returns a token the subscription
    /// passes back to [`NetworkProvider::stop`] when dropped.
    fn start(&self, callback: Box<dyn Fn(NetworkStatus) + Send + Sync>) -> u64;
    /// Stops the monitor identified by `token`.
    fn stop(&self, token: u64);
}

type Provider = Arc<dyn NetworkProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// The installed backend. The lock is released before it is called, because a backend may run a
/// callback at once and that callback may use this module again.
fn backend() -> Option<Provider> {
    registry()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Installs the native network backend (host only).
pub fn install(provider: impl NetworkProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(provider));
}

/// The current network status, or [`NetworkStatus::UNREPORTED`] where there is none to be had.
#[must_use]
pub fn status() -> NetworkStatus {
    backend().map_or(NetworkStatus::UNREPORTED, |p| p.status())
}

/// The current network status, or why it cannot be had.
///
/// # Errors
/// [`PlatformError::PermissionDenied`] when the Android manifest does not declare
/// `ACCESS_NETWORK_STATE`, which the `network` module of `scion.toml` does.
/// [`PlatformError::Unavailable`] without a backend.
pub fn try_status() -> Result<NetworkStatus, PlatformError> {
    backend().map_or_else(
        || Err(PlatformError::Unavailable("this build has no network backend".to_owned())),
        |p| p.try_status(),
    )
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
            if let Some(p) = backend() {
                p.stop(self.token);
            }
        }
    }
}

static HOST_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Registers `callback` for network changes and returns a [`Subscription`]. With a native backend
/// the OS monitor drives it; without one (host), the callback fires once with the current status.
pub fn on_change(callback: impl Fn(NetworkStatus) + Send + Sync + 'static) -> Subscription {
    if let Some(p) = backend() {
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
        assert!(matches!(try_status(), Err(PlatformError::Unavailable(_))), "assumed, and not reported");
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
