//! Accessibility semantics: the role/label/hint/state a node exposes to VoiceOver and TalkBack.

use crate::mutation::{A11yRole, EventKind, WidgetKind};
use crate::node::UiNode;

/// Accessibility role announced for a [`SemanticsNode`].
///
/// Mapped to `UIAccessibilityTraits` on iOS and `AccessibilityNodeInfo` on Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SemanticsRole {
    /// Activatable control.
    Button,
    /// Editable text field.
    TextInput,
    /// Section or screen heading.
    Heading,
    /// Informational image.
    Image,
    /// Scrollable collection.
    List,
    /// Important message announced as soon as it appears.
    Alert,
    /// On/off switch.
    Switch,
    /// Checkbox.
    Checkbox,
    /// One of a group of radio buttons.
    Radio,
    /// Slider.
    Slider,
}

impl SemanticsRole {
    /// The role implied by a widget kind when the app sets none.
    pub const fn implied_by(kind: WidgetKind) -> Option<Self> {
        kind.component().role
    }

    /// Converts a wire-level [`A11yRole`], returning `None` for roles with no semantic equivalent.
    pub const fn from_a11y(role: A11yRole) -> Option<Self> {
        match role {
            A11yRole::Button | A11yRole::Link | A11yRole::Tab => Some(Self::Button),
            A11yRole::Input => Some(Self::TextInput),
            A11yRole::Header => Some(Self::Heading),
            A11yRole::Image => Some(Self::Image),
            A11yRole::List => Some(Self::List),
            A11yRole::Alert => Some(Self::Alert),
            A11yRole::Switch => Some(Self::Switch),
            A11yRole::Checkbox => Some(Self::Checkbox),
            A11yRole::Radio => Some(Self::Radio),
            A11yRole::Slider => Some(Self::Slider),
            A11yRole::None | A11yRole::Text => None,
        }
    }
}

impl From<SemanticsRole> for A11yRole {
    fn from(role: SemanticsRole) -> Self {
        match role {
            SemanticsRole::Button => Self::Button,
            SemanticsRole::TextInput => Self::Input,
            SemanticsRole::Heading => Self::Header,
            SemanticsRole::Image => Self::Image,
            SemanticsRole::List => Self::List,
            SemanticsRole::Alert => Self::Alert,
            SemanticsRole::Switch => Self::Switch,
            SemanticsRole::Checkbox => Self::Checkbox,
            SemanticsRole::Radio => Self::Radio,
            SemanticsRole::Slider => Self::Slider,
        }
    }
}

/// A reason a [`SemanticsNode`] is unusable with a screen reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticsIssue {
    /// An interactive node has no text a screen reader can announce.
    MissingLabel,
    /// The hint repeats the label, so a screen reader reads the same text twice.
    HintRepeatsLabel,
}

/// Accessibility metadata attached to a node with [`crate::NodeBuilder::semantics`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SemanticsNode {
    /// Announced role.
    pub role: Option<SemanticsRole>,
    /// Announced name.
    pub label: Option<String>,
    /// Announced after the label, describing what activating the node does.
    pub hint: Option<String>,
    /// Whether the node is announced as unavailable.
    pub disabled: bool,
}

impl SemanticsNode {
    /// Creates semantics with `role`.
    pub fn new(role: SemanticsRole) -> Self {
        Self {
            role: Some(role),
            ..Self::default()
        }
    }

    /// Sets the announced name.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the announced hint.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Announces the node as unavailable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Returns the first problem a screen-reader user would hit, if any.
    pub fn validate(&self, interactive: bool) -> Result<(), SemanticsIssue> {
        let label = self.label.as_deref().map(str::trim).unwrap_or_default();
        if interactive && label.is_empty() {
            return Err(SemanticsIssue::MissingLabel);
        }
        let hint = self.hint.as_deref().map(str::trim).unwrap_or_default();
        if !hint.is_empty() && hint == label {
            return Err(SemanticsIssue::HintRepeatsLabel);
        }
        Ok(())
    }
}

impl UiNode {
    /// The semantics this node exposes: explicit metadata first, then what its widget kind and
    /// text imply.
    pub fn semantics(&self) -> SemanticsNode {
        let own_text = match self.kind {
            WidgetKind::Text | WidgetKind::Button => self.text.clone(),
            _ => None,
        };
        SemanticsNode {
            role: SemanticsRole::from_a11y(self.a11y_role)
                .or_else(|| SemanticsRole::implied_by(self.kind)),
            label: self.a11y_label.clone().or(own_text),
            hint: self.a11y_hint.clone(),
            disabled: self.a11y_disabled,
        }
    }

    /// Returns `true` when a user can act on this node, so a screen reader must be able to name it.
    ///
    /// Overlay backdrops are excluded: their tap handler only dismisses what is above them.
    pub fn is_interactive(&self) -> bool {
        self.kind.component().interactive
            || (!self.is_overlay
            && [EventKind::Tap, EventKind::LongPress]
                .iter()
                .any(|event| self.event_handlers.contains_key(event)))
    }
}
