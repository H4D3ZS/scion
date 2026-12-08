use scion_core::{MutationOp, Runtime};
use scion_router::{Route, Router};

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Home,
    Feed,
    Profile(String),
    Settings,
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Feed => "feed".into(),
            Self::Profile(user) => format!("profile:{user}"),
            Self::Settings => "settings".into(),
        }
    }

    fn title(&self) -> Option<String> {
        match self {
            Self::Home => Some("Home".into()),
            Self::Feed => Some("Feed".into()),
            Self::Profile(user) => Some(format!("@{user}")),
            Self::Settings => Some("Settings".into()),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("lippie://")?;
        if rest == "settings" {
            Some(Self::Settings)
        } else if let Some(user) = rest.strip_prefix("profile/") {
            (!user.is_empty()).then(|| Self::Profile(user.to_string()))
        } else {
            None
        }
    }
}

#[test]
fn router_stack_tabs_sheets_and_native_mutation_ops() {
    let mut rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![AppRoute::Home, AppRoute::Feed]);

    // Copy handle ergonomics: passing router into closures requires zero Rc::clone.
    let copy_handle = router;
    rt.enter(|| {
        assert_eq!(router.current(), AppRoute::Home);
        assert_eq!(router.active_tab(), 0);
        assert!(!router.can_pop());

        copy_handle.push(AppRoute::Settings);
        assert_eq!(router.current(), AppRoute::Settings);
        assert_eq!(router.depth(), 2);
        assert!(router.can_pop());

        // Switching tabs preserves each tab's independent navigation stack.
        router.switch_tab(1);
        assert_eq!(router.active_tab(), 1);
        assert_eq!(router.current(), AppRoute::Feed);
        assert_eq!(router.depth(), 1);

        router.replace(AppRoute::Profile("alice".into()));
        assert_eq!(router.current(), AppRoute::Profile("alice".into()));
        assert_eq!(router.depth(), 1);

        // Switch back to tab 0 and pop.
        router.switch_tab(0);
        assert_eq!(router.current(), AppRoute::Settings);
        router.pop();
        assert_eq!(router.current(), AppRoute::Home);
        assert!(!router.can_pop());
        // Popping at root is a safe no-op.
        router.pop();
        assert_eq!(router.depth(), 1);

        // Bottom sheet presentation and dismissal.
        router.present_sheet("filters", vec![0.5, 1.0]);
        assert_eq!(
            router.active_sheet().map(|s| (s.id, s.detents)),
            Some(("filters".into(), vec![0.5, 1.0]))
        );
        router.dismiss_sheet();
        assert!(router.active_sheet().is_none());
    });

    let pushed = router.flush_to_runtime(&mut rt);
    assert_eq!(pushed, 5);

    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::PushRoute {
        route_id: "settings".into(),
        title: Some("Settings".into()),
        animated: true,
    }));
    assert!(ops.contains(&MutationOp::PopRoute { animated: true }));
    assert!(ops.contains(&MutationOp::PresentSheet {
        sheet_id: "filters".into(),
        detents: vec![0.5, 1.0],
        animated: true,
    }));
    assert!(ops.contains(&MutationOp::DismissSheet { animated: true }));
}

#[test]
fn router_deep_links_and_fine_grained_selectors() {
    let mut rt = Runtime::new();
    let router = Router::with_tabs(&rt, vec![AppRoute::Home, AppRoute::Feed]);

    let (route_sel, tab_sel, sheet_sel) = rt.enter(|| {
        (
            router.select_current(),
            router.select_tab(),
            router.select_sheet_id(),
        )
    });

    let mut route_node = None;
    let mut tab_node = None;
    let mut sheet_node = None;

    rt.build(|cx| {
        cx.screen(|cx| {
            route_node = Some(
                cx.text("")
                    .reactive(move |p| p.set_text(route_sel.get().route_id()))
                    .id(),
            );
            tab_node = Some(
                cx.text("")
                    .reactive(move |p| p.set_text(format!("tab:{}", tab_sel.get())))
                    .id(),
            );
            sheet_node = Some(
                cx.text("")
                    .reactive(move |p| p.set_text(sheet_sel.get().unwrap_or_else(|| "none".into())))
                    .id(),
            );
        });
    });
    let _ = rt.flush_mutations();

    // Valid deep link updates route_node ONLY (tab and sheet stay clean).
    rt.enter(|| {
        assert!(router.handle_deep_link("lippie://profile/hades"));
        assert!(!router.handle_deep_link("https://unknown.example/404"));
        assert_eq!(router.current(), AppRoute::Profile("hades".into()));
    });

    let dirty = rt.dirty_nodes();
    assert!(dirty.contains(&route_node.unwrap()));
    assert!(!dirty.contains(&tab_node.unwrap()));
    assert!(!dirty.contains(&sheet_node.unwrap()));

    let _ = rt.flush_mutations();

    // Presenting a sheet dirties sheet_node ONLY.
    rt.enter(|| {
        router.present_sheet("share-sheet", vec![0.4, 0.9]);
    });
    let dirty_sheet = rt.dirty_nodes();
    assert!(dirty_sheet.contains(&sheet_node.unwrap()));
    assert!(!dirty_sheet.contains(&route_node.unwrap()));
    assert!(!dirty_sheet.contains(&tab_node.unwrap()));
}
