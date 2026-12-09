//! Native OS-chrome treatments applied through the semantic `tag` convention the platform
//! mounters recognize, with no new `scion-core` enum variants or `MutationOp`s.
//!
//! - [`NativeChrome::glass`] marks a container to mount as a frosted-glass floating dock
//!   (`UIVisualEffectView` with `systemChromeMaterial` + a `0.5pt` hairline top border on iOS;
//!   a translucent elevated M3 surface on Android). Its children mount inside the blur.
//! - [`NativeChrome::sheet_content`] marks the subtree hosted inside a detented, drag-to-dismiss
//!   native sheet (`UISheetPresentationController`) when the router presents a sheet.

use scion_core::NodeBuilder;

/// Semantic `tag` marking a frosted-glass floating dock / translucent chrome container.
pub const GLASS_DOCK_TAG: &str = "scion:glass";

/// Material of a frosted-glass surface ([`NativeChrome::glass_blur`]).
///
/// On iOS 26 `Regular`/`Thin`/`Thick` mount Liquid Glass (`UIGlassEffect.regular`) and `Clear`
/// mounts `UIGlassEffect.clear`; earlier iOS uses the matching `UIBlurEffect` system material
/// (chrome, thin, thick, ultra-thin). Android draws the node's background as a translucent
/// elevated surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlassBlur {
    /// The system chrome material used by docks and tab bars.
    #[default]
    Regular,
    /// The most transparent material, for glass over photos and video.
    Clear,
    /// A lighter blur than `Regular`.
    Thin,
    /// A heavier blur than `Regular`, for dense text over busy content.
    Thick,
}

impl GlassBlur {
    /// The `tag` the native mounters read for this material.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Regular => GLASS_DOCK_TAG,
            Self::Clear => "scion:glass:clear",
            Self::Thin => "scion:glass:thin",
            Self::Thick => "scion:glass:thick",
        }
    }
}

/// Semantic `tag` marking the subtree hosted inside a native detented sheet.
pub const SHEET_CONTENT_TAG: &str = "scion:sheet";

/// Fluent native-chrome treatments for a [`NodeBuilder`], driven purely by the `tag` convention
/// so user code stays 100% Safe Rust with zero platform imports.
pub trait NativeChrome<'a> {
    /// Mounts this container as a frosted-glass floating dock (real OS blur), routing its children
    /// inside the blur's content view.
    fn glass(self) -> Self;

    /// Like [`NativeChrome::glass`] with an explicit [`GlassBlur`] material.
    fn glass_blur(self, material: GlassBlur) -> Self;

    /// Marks this subtree as the content hosted inside a native detented drag-to-dismiss sheet.
    fn sheet_content(self) -> Self;
}

impl<'a> NativeChrome<'a> for NodeBuilder<'a> {
    #[inline]
    fn glass(self) -> Self {
        self.tag(GLASS_DOCK_TAG)
    }

    #[inline]
    fn glass_blur(self, material: GlassBlur) -> Self {
        self.tag(material.tag())
    }

    #[inline]
    fn sheet_content(self) -> Self {
        self.tag(SHEET_CONTENT_TAG)
    }
}
