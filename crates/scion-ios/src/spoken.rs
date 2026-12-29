//! What VoiceOver is told about a view, decided without UIKit: what the app says of it, less what the
//! view says by itself. `mounter/control.rs` writes it.

use scion_core::component::Binding;
use scion_core::{A11yRole, A11yState, WidgetKind};

use crate::common::{IosA11yContainer, IosA11yNode, SpokenState};

/// Whether UIKit names a `kind`, its state and its value in the user's language, and keeps them true
/// while a finger moves it: a control that shares a number or a switch with a signal, which the
/// contract knows for every kind. Telling VoiceOver the same again would freeze it at what it was.
#[must_use]
pub fn announces_itself(kind: WidgetKind) -> bool {
    matches!(kind.component().binds, Some(Binding::Number | Binding::Toggle))
}

/// What to say of one view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Announced<'a> {
    /// The role to give it a trait for; `None` keeps what the view is.
    pub role: A11yRole,
    /// Whether it is switched on and off.
    pub toggle: bool,
    /// Whether it is the current one of several.
    pub selected: bool,
    /// What is read after its name; `None` leaves that to the view.
    pub value: Option<&'a str>,
}

impl<'a> Announced<'a> {
    /// What the app's `role` and `state` add to a `kind`.
    #[must_use]
    pub fn of(kind: WidgetKind, role: A11yRole, state: &'a A11yState) -> Self {
        let said = SpokenState::new(role, state);
        if announces_itself(kind) {
            // Only words of the app's own take the place of the control's.
            Self { role: A11yRole::None, toggle: false, selected: said.selected, value: state.value.as_deref() }
        } else {
            Self { role, toggle: said.toggle, selected: said.selected, value: said.value }
        }
    }
}

/// `node`, unless it would shut VoiceOver out of a view that holds elements of its own: a web page, or a
/// map the app embeds. UIKit hides everything inside an accessibility element, so one with a name is a
/// group of that name.
#[must_use]
pub fn opened(kind: WidgetKind, node: IosA11yNode, has_label: bool) -> IosA11yNode {
    let holds_elements = matches!(kind, WidgetKind::WebView | WidgetKind::PlatformView);
    if !holds_elements || !node.is_element {
        return node;
    }
    let container = if has_label { IosA11yContainer::SemanticGroup } else { IosA11yContainer::None };
    IosA11yNode { is_element: false, container, ..node }
}
