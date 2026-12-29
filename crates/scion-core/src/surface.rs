//! What lies under and over a node's fill: a shadow, a gradient, and which corners are rounded.
//!
//! [`crate::BackgroundStyle`] carries the plain part every box has (fill, radius, border). A node
//! that wants more boxes a [`SurfaceStyle`], sent as [`crate::MutationOp::SetSurface`], so boxes
//! without one pay nothing. Sizes and angles mean the same on iOS, Android and the web.

/// A drop shadow cast by a node's rounded box.
///
/// A node with a shadow does not clip its children (the shadow lies outside its box): round an
/// image inside a shadowed card with its own [`Corners`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Shadow {
    /// Packed `0xRRGGBBAA`; the alpha is the shadow's strength.
    pub color_rgba: u32,
    /// Horizontal offset in points.
    pub x: f32,
    /// Vertical offset in points.
    pub y: f32,
    /// Blur in points, as in CSS and design tools: twice the standard deviation.
    pub blur: f32,
    /// How far the shadow grows (or, below zero, shrinks) on every side before it is blurred.
    pub spread: f32,
}

impl Shadow {
    /// No shadow.
    pub const NONE: Self = Self { color_rgba: 0, x: 0.0, y: 0.0, blur: 0.0, spread: 0.0 };

    /// A shadow falling `y` points down, blurred by `blur`.
    #[must_use]
    pub const fn new(color_rgba: u32, y: f32, blur: f32) -> Self {
        Self { color_rgba, x: 0.0, y, blur, spread: 0.0 }
    }

    /// Grows (or shrinks) the shadow before it is blurred.
    #[must_use]
    pub const fn spread(mut self, spread: f32) -> Self {
        self.spread = spread;
        self
    }

    /// Whether anything of it shows.
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.color_rgba & 0xFF != 0
    }
}

/// Which corners take the node's corner radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Corners(u8);

impl Corners {
    /// The top left corner.
    pub const TOP_LEFT: Self = Self(1);
    /// The top right corner.
    pub const TOP_RIGHT: Self = Self(2);
    /// The bottom left corner.
    pub const BOTTOM_LEFT: Self = Self(4);
    /// The bottom right corner.
    pub const BOTTOM_RIGHT: Self = Self(8);
    /// Both top corners (a sheet, an image at the head of a card).
    pub const TOP: Self = Self(3);
    /// Both bottom corners.
    pub const BOTTOM: Self = Self(12);
    /// Both left corners.
    pub const LEFT: Self = Self(5);
    /// Both right corners.
    pub const RIGHT: Self = Self(10);
    /// Every corner.
    pub const ALL: Self = Self(15);
    /// No corner.
    pub const NONE: Self = Self(0);

    /// These corners and `other`'s.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// These corners but not `other`'s (a chat bubble: `ALL.without(BOTTOM_RIGHT)`).
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether every corner of `other` is among these.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Top left 1, top right 2, bottom left 4, bottom right 8 (the bits of `CACornerMask`).
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The corners in the low four bits of `bits`.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 15)
    }
}

impl Default for Corners {
    fn default() -> Self {
        Self::ALL
    }
}

/// The line or centre a [`Gradient`] runs from.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum GradientShape {
    /// Along a line: `0` runs left to right, `90` top to bottom. It is long enough for the first
    /// and last colour to reach the corners, whatever the box's proportions.
    Linear {
        /// Direction in degrees, clockwise.
        angle_deg: f32,
    },
    /// Outwards from a centre, stretched to the box's proportions.
    Radial {
        /// Centre, as a fraction of the width.
        x: f32,
        /// Centre, as a fraction of the height.
        y: f32,
        /// Reach of the last colour, as a fraction of the width and of the height.
        radius: f32,
    },
}

impl GradientShape {
    /// Start and end in unit coordinates of a `width` by `height` box, for a renderer that stretches
    /// a gradient drawn in a unit square (`CAGradientLayer`), with the angle held true to the box.
    ///
    /// A radial gradient's are its centre and its reach to the right and below.
    #[must_use]
    pub fn unit_points(self, width: f32, height: f32) -> ((f32, f32), (f32, f32)) {
        match self {
            Self::Linear { angle_deg } => {
                let (sin, cos) = angle_deg.to_radians().sin_cos();
                // Progress over the unit square is `0.5 + g . (p - 0.5)`.
                let length = (width * cos).abs() + (height * sin).abs();
                let (gx, gy) = if length > 0.0 { (width * cos / length, height * sin / length) } else { (cos, sin) };
                let square = (gx * gx + gy * gy).max(f32::EPSILON);
                let (dx, dy) = (gx / square / 2.0, gy / square / 2.0);
                ((0.5 - dx, 0.5 - dy), (0.5 + dx, 0.5 + dy))
            }
            Self::Radial { x, y, radius } => ((x, y), (x + radius.max(0.0), y + radius.max(0.0))),
        }
    }
}

/// A colour at a place along a [`Gradient`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GradientStop {
    /// Packed `0xRRGGBBAA`.
    pub color_rgba: u32,
    /// Place, `0.0` (start) to `1.0` (end).
    pub position: f32,
}

/// A gradient painted over a node's fill, under its border and children.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Gradient {
    /// Where it runs.
    pub shape: GradientShape,
    /// Its colours, in order; at least two.
    pub stops: Vec<GradientStop>,
}

impl Gradient {
    /// Most stops a gradient keeps.
    pub const MAX_STOPS: usize = 16;

    /// A linear gradient through evenly spaced `colors` (see [`GradientShape::Linear`]).
    #[must_use]
    pub fn linear(angle_deg: f32, colors: impl IntoIterator<Item = u32>) -> Self {
        Self::even(GradientShape::Linear { angle_deg }, colors)
    }

    /// A radial gradient through evenly spaced `colors`, centred on `(x, y)` (fractions of the
    /// box) and reaching `radius` of its size.
    #[must_use]
    pub fn radial(x: f32, y: f32, radius: f32, colors: impl IntoIterator<Item = u32>) -> Self {
        Self::even(GradientShape::Radial { x, y, radius }, colors)
    }

    fn even(shape: GradientShape, colors: impl IntoIterator<Item = u32>) -> Self {
        let colors: Vec<u32> = colors.into_iter().collect();
        let last = colors.len().saturating_sub(1).max(1) as f32;
        Self::with_stops(shape, colors.iter().enumerate().map(|(i, &c)| (c, i as f32 / last)))
    }

    /// A gradient through `(color, position)` stops.
    ///
    /// Positions are held in `0.0..=1.0` and in order, one colour becomes a plain fill of it, and
    /// stops past [`Self::MAX_STOPS`] are dropped.
    #[must_use]
    pub fn with_stops(shape: GradientShape, stops: impl IntoIterator<Item = (u32, f32)>) -> Self {
        let mut from = 0.0f32;
        let mut stops: Vec<GradientStop> = stops
            .into_iter()
            .take(Self::MAX_STOPS)
            .map(|(color_rgba, position)| {
                from = if position.is_finite() { position.clamp(from, 1.0) } else { from };
                GradientStop { color_rgba, position: from }
            })
            .collect();
        match stops[..] {
            [] => stops = vec![GradientStop { color_rgba: 0, position: 0.0 }, GradientStop { color_rgba: 0, position: 1.0 }],
            [only] => stops.push(GradientStop { position: 1.0, ..only }),
            _ => {}
        }
        Self { shape, stops }
    }

    /// The colour `(x, y)` points into a `width` by `height` box, as `0xRRGGBBAA`.
    #[must_use]
    pub fn color_at(&self, width: f32, height: f32, x: f32, y: f32) -> u32 {
        let ((x0, y0), (x1, y1)) = self.shape.unit_points(width, height);
        let (px, py) = (x / width.max(f32::EPSILON) - x0, y / height.max(f32::EPSILON) - y0);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let at = match self.shape {
            GradientShape::Linear { .. } => (px * dx + py * dy) / (dx * dx + dy * dy).max(f32::EPSILON),
            GradientShape::Radial { .. } => px.hypot(py) / dx.max(f32::EPSILON),
        };
        let after = self.stops.iter().position(|stop| stop.position > at);
        let (from, to) = match after {
            Some(0) => return self.stops[0].color_rgba,
            Some(i) => (self.stops[i - 1], self.stops[i]),
            None => return self.stops.last().map_or(0, |stop| stop.color_rgba),
        };
        let t = (at - from.position) / (to.position - from.position);
        let mix = |a: u8, b: u8| (f32::from(b) - f32::from(a)).mul_add(t, f32::from(a)).round() as u8;
        let (a, b) = (from.color_rgba.to_be_bytes(), to.color_rgba.to_be_bytes());
        u32::from_be_bytes(std::array::from_fn(|i| mix(a[i], b[i])))
    }
}

/// Everything about a node's box beyond its [`crate::BackgroundStyle`].
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SurfaceStyle {
    /// Its shadow.
    pub shadow: Option<Shadow>,
    /// The corners its radius applies to.
    pub corners: Corners,
    /// The gradient over its fill.
    pub gradient: Option<Gradient>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_a_set() {
        assert_eq!(Corners::TOP.and(Corners::BOTTOM), Corners::ALL);
        let bubble = Corners::ALL.without(Corners::BOTTOM_RIGHT);
        assert!(bubble.contains(Corners::TOP) && !bubble.contains(Corners::RIGHT));
        assert_eq!(Corners::from_bits(0xF3), Corners::TOP);
    }

    #[test]
    fn a_stretched_gradient_reaches_both_corners_at_its_own_angle() {
        for (angle_deg, w, h) in [(0.0, 300.0, 100.0), (90.0, 300.0, 100.0), (45.0, 300.0, 100.0), (200.0, 80.0, 500.0)] {
            let ((x0, y0), (x1, y1)) = GradientShape::Linear { angle_deg }.unit_points(w, h);
            let (dx, dy) = (x1 - x0, y1 - y0);
            // How far along the gradient a point of the box lies.
            let at = |px: f32, py: f32| ((px / w - x0) * dx + (py / h - y0) * dy) / (dx * dx + dy * dy);
            let corners = [at(0.0, 0.0), at(w, 0.0), at(0.0, h), at(w, h)];
            let (low, high) = corners.iter().fold((f32::MAX, f32::MIN), |(l, u), &c| (l.min(c), u.max(c)));
            assert!(low.abs() < 1e-3 && (high - 1.0).abs() < 1e-3, "{angle_deg}: {corners:?}");
            // Moving across the direction, in points, changes nothing.
            let (sin, cos) = angle_deg.to_radians().sin_cos();
            assert!((at(10.0, 10.0) - at(10.0 - 20.0 * sin, 10.0 + 20.0 * cos)).abs() < 1e-3);
        }
    }

    #[test]
    fn a_gradient_says_what_colour_a_point_has() {
        let down = Gradient::linear(90.0, [0x0000_00FF, 0xFFFF_FFFF]);
        assert_eq!(down.color_at(300.0, 100.0, 7.0, 0.0), 0x0000_00FF);
        assert_eq!(down.color_at(300.0, 100.0, 7.0, 50.0), 0x8080_80FF);
        assert_eq!(down.color_at(300.0, 100.0, 7.0, 100.0), 0xFFFF_FFFF);
        let glow = Gradient::radial(0.5, 0.5, 0.5, [0xFFFF_FFFF, 0x0000_00FF]);
        assert_eq!(glow.color_at(300.0, 100.0, 150.0, 50.0), 0xFFFF_FFFF);
        assert_eq!(glow.color_at(300.0, 100.0, 300.0, 50.0), 0x0000_00FF);
        assert_eq!(glow.color_at(300.0, 100.0, 0.0, 0.0), 0x0000_00FF);
    }

    #[test]
    fn a_gradient_is_always_drawable() {
        let shape = GradientShape::Linear { angle_deg: 90.0 };
        let places = |g: &Gradient| g.stops.iter().map(|s| s.position).collect::<Vec<_>>();
        assert_eq!(places(&Gradient::linear(90.0, [1, 2, 3])), [0.0, 0.5, 1.0]);
        assert_eq!(places(&Gradient::linear(90.0, [1])), [0.0, 1.0]);
        assert_eq!(places(&Gradient::linear(90.0, [])), [0.0, 1.0]);
        // Out of order, out of range and not a number.
        let g = Gradient::with_stops(shape, [(1, 0.4), (2, 0.1), (3, f32::NAN), (4, 9.0)]);
        assert_eq!(places(&g), [0.4, 0.4, 0.4, 1.0]);
        assert_eq!(Gradient::linear(0.0, 0..99).stops.len(), Gradient::MAX_STOPS);
    }
}
