// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Signs Mach-O binaries and app bundles for Apple platforms, on any host.
//!
//! This is the signing part of [`apple-codesign`] 0.29.0 by Gregory Szorc, with newer
//! dependencies. `README.md` lists what was removed and why. Start at [`UnifiedSigner`].
//!
//! [`apple-codesign`]: https://github.com/indygreg/apple-platform-rs

mod apple_certificates;
pub use apple_certificates::*;
mod bundle_signing;
pub use bundle_signing::*;
mod certificate;
pub use certificate::*;
mod code_directory;
pub use code_directory::*;
pub mod code_requirement;
pub use code_requirement::*;
mod code_resources;
pub use code_resources::*;
pub mod cryptography;
pub mod embedded_signature;
pub use embedded_signature::*;
pub mod embedded_signature_builder;
pub use embedded_signature_builder::*;
pub mod entitlements;
pub mod environment_constraints;
mod error;
pub use error::*;
mod macho;
pub use macho::*;
mod macho_signing;
pub use macho_signing::*;
mod macho_universal;
pub use macho_universal::UniversalMachOError;
pub mod plist_der;
mod policy;
pub use policy::*;
mod signing;
pub use signing::*;
mod signing_settings;
pub use signing_settings::*;
