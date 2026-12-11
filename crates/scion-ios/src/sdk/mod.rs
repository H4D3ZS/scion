//! Native iOS backends for the Wave 1 SDK, each behind its `sdk-*` Cargo feature. Installed into
//! the `scion_platform::sdk` registries at boot by [`install_all`], so app code calls only the
//! portable `scion::sdk::*` surface.

#[cfg(any(feature = "sdk-permissions", feature = "sdk-push"))]
pub mod notif;

#[cfg(feature = "sdk-haptics")]
pub mod haptics;
#[cfg(feature = "sdk-permissions")]
pub mod permissions;
#[cfg(feature = "sdk-push")]
pub mod push;

/// Installs every enabled native SDK backend into the `scion_platform::sdk` registries. Called
/// once from `boot_state`. Each arm is compiled only when its feature is on.
pub fn install_all() {
    #[cfg(feature = "sdk-haptics")]
    scion_platform::sdk::haptics::install(haptics::IosHaptics);
    #[cfg(feature = "sdk-permissions")]
    scion_platform::sdk::permissions::install(permissions::IosPermissions);
    #[cfg(feature = "sdk-push")]
    push::install();
}
