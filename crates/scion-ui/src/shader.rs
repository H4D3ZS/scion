//! Live GPU shader surfaces (`scion_ui::shader`).
//!
//! [`Shaded::shader`] paints a built-in fragment shader behind any container's content: Metal on
//! iOS, an AGSL `RuntimeShader` on Android 13+, and a static two-stop wash on older Android or
//! when no GPU is available. Shaders animate on the platform display link with zero Rust work per
//! frame, clip to the node's (continuous) corner radius, pause while their node is hidden, and
//! freeze on one still frame when the OS Reduce Motion setting is on. They are decorative, so
//! they never carry accessibility semantics.
//!
//! ```ignore
//! cx.view(|cx| { /* hero content */ })
//!     .corner_radius(28.0)
//!     .shader(Shader::aurora_from(&theme));
//! ```

use scion_core::NodeBuilder;
pub use scion_layout::motion::ShaderPreset;
use scion_layout::motion::MotionKind;

use crate::motion;
use crate::theme::Theme;

/// A configured shader: a [`ShaderPreset`], a three-color palette (`0xRRGGBBAA`), a speed
/// multiplier and an intensity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shader {
    /// Which built-in shader runs.
    pub preset: ShaderPreset,
    /// Palette; see each constructor for the role of each color.
    pub colors: [u32; 3],
    /// Animation speed (`1.0` = designed pace, `0.0` = still).
    pub speed: f32,
    /// Effect strength `0.0..=1.0`.
    pub intensity: f32,
}

impl Shader {
    /// Slow flowing aurora between `a` and `b`, with `highlight` blooming through the folds.
    pub const fn aurora(a: u32, b: u32, highlight: u32) -> Self {
        Self::new(ShaderPreset::AuroraMesh, [a, b, highlight], 0.85)
    }

    /// A calm `top -> bottom` wash where every touch-down sends a soft `ring` outward.
    pub const fn touch_ripple(top: u32, bottom: u32, ring: u32) -> Self {
        Self::new(ShaderPreset::TouchRipple, [top, bottom, ring], 0.55)
    }

    /// Holographic foil: iridescent bands sweeping over a `top -> bottom` base, tinted `tint`.
    pub const fn specular_foil(top: u32, bottom: u32, tint: u32) -> Self {
        Self::new(ShaderPreset::SpecularFoil, [top, bottom, tint], 0.7)
    }

    /// Animated film grain in `ink` over a transparent base (lay it over a flat background).
    pub const fn noise_grain(ink: u32) -> Self {
        Self::new(ShaderPreset::NoiseGrain, [ink, 0, 0], 0.6)
    }

    /// Aurora in the theme's `accent -> accent_alt` with an `info` highlight.
    pub const fn aurora_from(theme: &Theme) -> Self {
        Self::aurora(theme.accent, theme.accent_alt, theme.info)
    }

    /// Ripple over the theme's `surface_elevated -> stage`, with an `accent_soft` ring.
    pub const fn touch_ripple_from(theme: &Theme) -> Self {
        Self::touch_ripple(theme.surface_elevated, theme.stage, theme.accent_soft)
    }

    /// Foil over the theme's `accent -> accent_alt`, tinted `accent_soft`.
    pub const fn specular_foil_from(theme: &Theme) -> Self {
        Self::specular_foil(theme.accent, theme.accent_alt, theme.accent_soft)
    }

    /// Grain in the theme's `ink`.
    pub const fn noise_grain_from(theme: &Theme) -> Self {
        Self::noise_grain(theme.ink)
    }

    const fn new(preset: ShaderPreset, colors: [u32; 3], intensity: f32) -> Self {
        Self { preset, colors, speed: 1.0, intensity }
    }

    /// Sets the animation speed (`0.0` holds a still frame).
    #[must_use]
    pub const fn speed(mut self, speed: f32) -> Self {
        self.speed = if speed > 0.0 { speed } else { 0.0 };
        self
    }

    /// Sets the effect strength (clamped to `0.0..=1.0`).
    #[must_use]
    pub const fn intensity(mut self, intensity: f32) -> Self {
        self.intensity = intensity.clamp(0.0, 1.0);
        self
    }

    /// The motion command that mounts this shader on a node.
    #[must_use]
    pub const fn kind(self) -> MotionKind {
        MotionKind::Shader {
            preset: self.preset,
            colors: self.colors,
            speed: self.speed,
            intensity: self.intensity,
        }
    }
}

/// Attaches a [`Shader`] to a [`NodeBuilder`].
pub trait Shaded<'a> {
    /// Paints `shader` behind this node's content (replacing any previous shader on it).
    fn shader(self, shader: Shader) -> Self;
}

impl<'a> Shaded<'a> for NodeBuilder<'a> {
    fn shader(self, shader: Shader) -> Self {
        motion::play(self.id(), shader.kind());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::Runtime;

    #[test]
    fn builders_clamp_and_queue_one_command() {
        let s = Shader::specular_foil(1, 2, 3).speed(-2.0).intensity(4.0);
        assert_eq!(s.speed, 0.0);
        assert_eq!(s.intensity, 1.0);

        let _ = scion_layout::motion::drain();
        let mut rt = Runtime::new();
        let mut id = None;
        rt.build(|cx| {
            id = Some(cx.view(|_| {}).shader(Shader::noise_grain(0x1111_11FF)).id());
        });
        let cmds = scion_layout::motion::drain();
        assert_eq!(cmds.len(), 1);
        assert_eq!(Some(cmds[0].node), id);
        assert!(matches!(
            cmds[0].kind,
            MotionKind::Shader { preset: ShaderPreset::NoiseGrain, colors: [0x1111_11FF, 0, 0], .. }
        ));
    }

    #[test]
    fn theme_palettes_use_theme_tokens() {
        let theme = Theme::light();
        assert_eq!(Shader::aurora_from(&theme).colors, [theme.accent, theme.accent_alt, theme.info]);
        assert_eq!(Shader::noise_grain_from(&theme).colors[0], theme.ink);
    }
}
