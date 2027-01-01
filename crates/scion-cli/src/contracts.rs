//! What the tools say of a component, from its row in `scion_ui::contracts`.
//!
//! The example is written there. The rest is measured here, by running it: what it announces, how high the lowest thing that takes taps
//! is, and which platforms draw it themselves, which [`crate::context_native`] reads from the hosts' code.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use scion_core::{A11yRole, EventKind, Runtime, Viewport};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_ui::contracts::{self, Contract};
use scion_ui::theme::Theme;

use crate::api_index::ApiItem;

/// The row that `item` is about: a component function, a builder, or a member of one.
#[must_use]
pub fn of(item: &ApiItem) -> Option<&'static Contract> {
    // `kit::accordion` is a file of its own, and has the name of what is in it.
    if item.kind == "module" || !item.file.starts_with("crates/scion-ui/") {
        return None;
    }
    contracts::of(item.name()).or_else(|| contracts::of(item.short_name().split("::").next()?))
}

/// The example of `row` in a window of `viewport`, laid out.
pub(crate) fn run(row: &Contract, viewport: Viewport) -> (Runtime, LayoutEngine, MockTextMeasurer) {
    let theme = Theme::for_mode(viewport.dark_mode);
    let mut runtime = Runtime::with_viewport(viewport);
    runtime.build(|cx| {
        scion_ui::responsive::PageScaffold::new(theme).mount(cx, |cx| (row.shows)(cx, theme));
    });
    for _ in 0..4 {
        if runtime.flush_mutations().is_empty() {
            break;
        }
    }
    let (mut layout, mut measurer) = (LayoutEngine::new(), MockTextMeasurer::new());
    let _ = layout.compute(&mut runtime, &mut measurer);
    (runtime, layout, measurer)
}

/// What running its example says about a component, in a line.
#[must_use]
pub fn measured(row: &Contract) -> String {
    let viewport = Viewport { width: 393.0, height: 852.0, ..Viewport::default() };
    let (runtime, layout, _) = run(row, viewport);
    let mut roles = BTreeSet::new();
    let mut lowest: Option<f32> = None;
    for (id, node) in runtime.nodes().filter(|(id, _)| !crate::verify::hidden_in_tree(&runtime, *id, &viewport)) {
        if node.a11y_role != A11yRole::None {
            roles.insert(format!("{:?}", node.a11y_role).to_lowercase());
        }
        if node.control.is_some() || node.event_handlers.contains_key(&EventKind::Tap) || node.event_handlers.contains_key(&EventKind::TextChanged) {
            let height = layout.frame(id).map_or(0.0, |frame| frame.height);
            lowest = Some(lowest.map_or(height, |known| known.min(height)));
        }
    }
    let mut out = String::new();
    if !roles.is_empty() {
        let _ = write!(out, "announces {}; ", roles.into_iter().collect::<Vec<_>>().join(", "));
    }
    if let Some(lowest) = lowest {
        let _ = write!(out, "what takes touches is {lowest:.0} pt high or more; ");
    }
    out + &drawn_by(row.name)
}

/// Which platforms have the component themselves.
fn drawn_by(name: &str) -> String {
    let report = crate::context_native::report(Some(name)).unwrap_or_default();
    let rows: Vec<&serde_json::Value> = report["native"].as_array().into_iter().flatten().collect();
    let is_native = |host: &str| !rows.is_empty() && rows.iter().all(|row| row[host].as_str().is_some_and(|state| state.starts_with("yes")));
    let (own, scion): (Vec<_>, Vec<_>) = [("iOS", "ios"), ("Android", "android"), ("the web", "web")].into_iter().partition(|(_, host)| is_native(host));
    let names = |hosts: Vec<(&'static str, &str)>| hosts.into_iter().map(|(name, _)| name).collect::<Vec<_>>().join(", ");
    match (own.is_empty(), scion.is_empty()) {
        (true, _) => "built from native views by Scion, the same on every platform".to_owned(),
        (false, true) => "the platform's own on every platform".to_owned(),
        (false, false) => format!("the platform's own on {}; built by Scion on {}", names(own), names(scion)),
    }
}

/// What to write for a name that is not in the API.
#[must_use]
pub fn instead_of(wrong: &str) -> Option<String> {
    contracts::instead_of(wrong).map(|right| format!("write `{right}`"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api;

    /// Components that have no row yet. A new one is not put here: it gets a row. One that gets its row leaves the list.
    const WITHOUT: &[&str] = &[
        "AdaptiveScaffold", "Button", "Field", "Icon", "MediaCard", "Modal", "NativeAppBar", "NativeTabs", "PageScaffold", "ParallaxHeader",
        "ProductCard", "ReadableContainer", "ResponsiveGrid", "RouterHost", "TabDock", "Toast", "VirtualGrid", "activity_ledger_row", "adaptive_nav",
        "animated_counter", "app_bar", "avatar_reactive", "avatar_stack", "booking_slot_picker", "breadcrumb", "button", "calendar_picker",
        "calendar_picker_marked", "card", "chat_input_dock", "command_palette", "comment_thread", "composer_bar", "conversation_row",
        "data_list_card", "date_picker_row", "divider_labeled", "dropdown_menu", "edge_to_edge", "hero_carousel", "large_title_bar", "like_burst",
        "listing_card", "listing_card_with_detail", "media_card", "media_collage", "media_collage_with_lightbox", "media_lightbox", "message_bubble",
        "message_media_bubble", "metric_card", "native_action_sheet", "native_action_sheet_from", "native_calendar_picker", "native_tab_bar",
        "native_toolbar", "nav_rail", "navigation_bar", "order_timeline", "parallax_scroll_header", "popover", "post_card",
        "post_card_with_lightbox", "price_breakdown_card", "product_card", "product_detail", "profile_cover", "profile_header", "reaction_pill_bar",
        "reactive_rich_text", "reactive_styled_text", "reset_scroll_on", "rich_text", "row_or_column", "sale_price", "search_field",
        "search_field_submitting", "sectioned_virtual_list", "select_picker", "staggered_entrance", "stepper", "sticky_bar", "sticky_checkout_bar",
        "story_rail", "styled_text", "swatch", "swipeable_conversation_row", "tab_dock", "time_picker", "toast", "toast_host_over", "two_columns",
        "typing_indicator", "virtual_grid", "virtual_list_variable", "virtual_list_with_end_reached",
    ];

    fn components() -> BTreeSet<String> {
        let items = &api::index().items;
        let ours = |i: &&ApiItem| i.file.starts_with("crates/scion-ui/src/") && i.path.starts_with("scion::prelude::");
        let functions = items.iter().filter(ours).filter(|i| i.kind == "fn" && i.signature.contains("-> NodeBuilder")).map(|i| i.name().to_owned());
        let builders = items.iter().filter(ours).filter(|i| i.kind == "method" && matches!(i.name(), "mount" | "build") && i.signature.contains("-> NodeBuilder"));
        functions.chain(builders.filter_map(|i| i.short_name().split("::").next().map(str::to_owned))).collect()
    }

    #[test]
    fn every_component_has_a_row_or_is_known_to_lack_one() {
        let rows: BTreeSet<String> = contracts::ALL.iter().map(|row| row.name.to_owned()).collect();
        let all = components();
        assert!(all.len() > 120, "{}", all.len());
        let strangers: Vec<_> = rows.difference(&all).collect();
        assert!(strangers.is_empty(), "rows of what is no component: {strangers:?}");
        // `bottom_sheet` and `BottomSheet` are one component in two spellings.
        let plain = |name: &str| name.replace('_', "").to_lowercase();
        let named: BTreeSet<String> = rows.iter().map(|name| plain(name)).collect();
        let without: Vec<&str> = all.iter().filter(|name| !named.contains(&plain(name))).map(String::as_str).collect();
        assert_eq!(without, WITHOUT, "a component without a row gets one; one that has it leaves the list");
    }

    /// The example is what people copy, so it passes the audit that their screen has to pass.
    #[test]
    fn every_example_passes_the_audit_on_every_size() {
        let mut wrong = Vec::new();
        for row in contracts::ALL {
            for (width, dark_mode, font_scale) in [(320.0, false, 1.0), (393.0, true, 1.5), (1024.0, false, 2.0)] {
                let (runtime, layout, mut measurer) = run(row, Viewport { width, height: 852.0, dark_mode, font_scale, ..Viewport::default() });
                let found = crate::verify::audit_now(&runtime, &layout, &mut measurer);
                wrong.extend(found.iter().filter(|f| f.blocks()).map(|f| format!("{} at {width} and {font_scale}: {} {}", row.name, f.kind, f.message)));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_wrong_name_is_wrong_and_the_right_one_is_there() {
        for (wrong, right) in contracts::ALL.iter().flat_map(|row| row.not) {
            assert!(api::resolve(wrong).is_empty(), "`{wrong}` exists");
            let name = right.split(['(', ' ']).next().unwrap();
            assert!(!api::resolve(name).is_empty(), "`{right}` begins with a name that is not there");
        }
        assert!(instead_of("scion::prelude::ErrorState").unwrap().contains("empty_state("));
        assert_eq!(instead_of("empty_state"), None);
    }

    /// The tools print the example that runs, and no other.
    #[test]
    fn the_index_has_the_example_of_each_row() {
        for row in contracts::ALL {
            let item = api::resolve(row.name).into_iter().find(|i| of(i).is_some_and(|found| found.name == row.name)).unwrap_or_else(|| panic!("{}", row.name));
            assert!(item.snippet_source.ends_with("contracts.rs") && item.snippet.contains(row.name), "{}: {} {}", row.name, item.snippet_source, item.snippet);
            assert!(!item.snippet.contains("fn shows_") && !item.snippet.starts_with(' '), "{}", item.snippet);
        }
    }

    #[test]
    fn what_is_measured_is_what_the_example_does() {
        let of = |name: &str| measured(contracts::of(name).unwrap());
        assert!(of("toggle_switch").contains("announces") && of("native_date_picker").contains("the platform's own on iOS, Android"), "{}\n{}", of("toggle_switch"), of("native_date_picker"));
        assert!(of("divider").starts_with("built from native views"), "{}", of("divider"));
    }
}
