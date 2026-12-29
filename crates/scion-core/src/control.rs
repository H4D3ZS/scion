//! What a native slider, switch or spinner shows, and the state assistive technology announces.

use std::ops::RangeInclusive;

/// The state of a [`crate::WidgetKind::Slider`], [`crate::WidgetKind::Switch`] or
/// [`crate::WidgetKind::Spinner`], sent whole as [`crate::MutationOp::SetControl`].
///
/// A color of `0` leaves the platform's own.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ControlStyle {
    /// Where a slider's thumb is, between [`Self::min`] and [`Self::max`]; `1.0` for a switch that
    /// is on.
    pub value: f32,
    /// The value at a slider's start.
    pub min: f32,
    /// The value at a slider's end.
    pub max: f32,
    /// The gap between the values a slider can take; `0.0` for any value.
    pub step: f32,
    /// Whether it can be used. A disabled control is dimmed by the platform.
    pub enabled: bool,
    /// The filled part of a slider, a switch that is on, or a spinner, as `0xRRGGBBAA`.
    pub active_rgba: u32,
    /// The rest of a slider, or a switch that is off, as `0xRRGGBBAA`.
    pub track_rgba: u32,
    /// The thumb, as `0xRRGGBBAA`.
    pub thumb_rgba: u32,
}

impl Default for ControlStyle {
    fn default() -> Self {
        Self {
            value: 0.0,
            min: 0.0,
            max: 1.0,
            step: 0.0,
            enabled: true,
            active_rgba: 0,
            track_rgba: 0,
            thumb_rgba: 0,
        }
    }
}

impl ControlStyle {
    /// A slider over `range`, at its start. A range that is reversed or not finite is `0..=1`.
    #[must_use]
    pub fn slider(range: RangeInclusive<f32>) -> Self {
        let (min, max) = (*range.start(), *range.end());
        if min.is_finite() && max.is_finite() && min < max {
            Self { value: min, min, max, ..Self::default() }
        } else {
            Self::default()
        }
    }

    /// `value` moved to the nearest one this control can take.
    #[must_use]
    pub fn snap(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.min;
        }
        let value = value.clamp(self.min, self.max);
        if self.step > 0.0 {
            // As in HTML, an end the steps do not land on is out of reach.
            let last = ((self.max - self.min) / self.step + 1e-3).floor();
            let steps = ((value - self.min) / self.step).round().min(last);
            (self.min + steps * self.step).min(self.max)
        } else {
            value
        }
    }

    /// Whether a switch in this state is on.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.value >= 0.5
    }
}

/// What VoiceOver and `TalkBack` say about a node besides its name: checked, selected, open, or a
/// value of its own. Sent as [`crate::MutationOp::SetA11yState`]; `None` says nothing.
///
/// Native sliders and switches announce their own; this is for controls an app draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct A11yState {
    /// Whether a checkbox, radio button or drawn switch is on.
    pub checked: Option<bool>,
    /// Whether a tab, chip or segment is the current one.
    pub selected: Option<bool>,
    /// Whether what this node opens (a menu, a section) is open.
    pub expanded: Option<bool>,
    /// A value read after the name ("3 of 5", "40 percent").
    pub value: Option<String>,
}

impl A11yState {
    /// A control that is on or off.
    #[must_use]
    pub fn checked(on: bool) -> Self {
        Self { checked: Some(on), ..Self::default() }
    }

    /// One of several, of which one is current.
    #[must_use]
    pub fn selected(selected: bool) -> Self {
        Self { selected: Some(selected), ..Self::default() }
    }

    /// A control that opens and closes something.
    #[must_use]
    pub fn expanded(open: bool) -> Self {
        Self { expanded: Some(open), ..Self::default() }
    }

    /// A control with a value of its own.
    #[must_use]
    pub fn value(value: impl Into<String>) -> Self {
        Self { value: Some(value.into()), ..Self::default() }
    }

    /// The three flags as two bits each, `checked` lowest: 0 unsaid, 1 no, 2 yes. The form every
    /// host's wire uses.
    #[must_use]
    pub fn flags(&self) -> u8 {
        let bits = |flag: Option<bool>| flag.map_or(0, |on| 1 + u8::from(on));
        bits(self.checked) | bits(self.selected) << 2 | bits(self.expanded) << 4
    }

    /// The state behind [`Self::flags`] and a value.
    #[must_use]
    pub fn from_flags(flags: u8, value: Option<String>) -> Self {
        let flag = |shift: u8| match (flags >> shift) & 3 {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        };
        Self { checked: flag(0), selected: flag(2), expanded: flag(4), value }
    }
}

/// How assistive technology navigates a node and its children.
///
/// Sent as [`crate::MutationOp::SetA11yTree`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum A11yTree {
    /// Platform default: leaves and atomic controls are spoken, while containers let assistive
    /// technology visit their children.
    #[default]
    Auto,
    /// This node and its descendants form a single item (such as a settings row with title,
    /// subtitle and chevron). When no `.a11y_label(..)` is set, visible non-hidden descendant
    /// text is joined in tree order.
    Group,
    /// Modal container (sheet, dialog, popover): traps assistive technology inside while visible,
    /// hides siblings behind it, and keeps its children navigable.
    Modal,
    /// Decorative: silent to assistive technology along with all descendants.
    Hidden,
}

impl A11yTree {
    /// Wire discriminant shared by every host.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::Group => 1,
            Self::Modal => 2,
            Self::Hidden => 3,
        }
    }

    /// Decodes a wire discriminant, falling back to [`Self::Auto`] for unknown values.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Group,
            2 => Self::Modal,
            3 => Self::Hidden,
            _ => Self::Auto,
        }
    }
}
