//! `use_state` / `use_derived` / `use_effect`: dependency tracking, root safety and disposal.

use scion_core::{HOOK_TAG, Runtime};

#[test]
fn top_level_effect_never_becomes_the_root() {
    let mut rt = Runtime::new();
    let screen = rt.build(|cx| {
        cx.use_effect(|| {});
        cx.screen(|_| {}).id()
    });
    assert_eq!(rt.root(), Some(screen));
}

#[test]
fn derived_chains_recompute_and_skip_equal_values() {
    let mut rt = Runtime::new();
    let (items, label, renders) = rt.build(|cx| {
        let items = cx.use_state(vec![1, 2, 3]);
        let count = cx.use_derived(move || items.with(Vec::len));
        let label = cx.use_derived(move || format!("{} items", count.get()));
        let renders = cx.use_state(0);
        cx.screen(|cx| {
            cx.use_effect(move || {
                let _ = label.get();
                renders.update(|n| *n += 1);
            });
        });
        (items, label, renders)
    });
    assert_eq!(renders.get_untracked(), 1);
    items.update(|v| v.push(4));
    rt.flush_mutations();
    assert_eq!(label.get_untracked(), "4 items");
    assert_eq!(renders.get_untracked(), 2);
    // Same length: `count` is unchanged, so neither `label` nor the effect re-runs.
    items.set(vec![9, 9, 9, 9]);
    rt.flush_mutations();
    assert_eq!(renders.get_untracked(), 2);
}

#[test]
fn hooks_are_hidden_and_disposed_with_their_parent() {
    let mut rt = Runtime::new();
    let (section, source, runs) = rt.build(|cx| {
        let source = cx.use_state(0);
        let runs = cx.use_state(0);
        let mut section = None;
        cx.screen(|cx| {
            section = Some(
                cx.vstack(|cx| {
                    cx.use_effect(move || {
                        let _ = source.get();
                        runs.update(|n| *n += 1);
                    });
                })
                .id(),
            );
        });
        (section.expect("section"), source, runs)
    });
    let hook = rt
        .nodes()
        .find(|(_, n)| n.tag.as_deref() == Some(HOOK_TAG))
        .map(|(id, n)| (id, n.visibility.hidden))
        .expect("hook node");
    assert!(hook.1, "hook nodes never render");
    rt.remove_node(section);
    rt.flush_mutations();
    source.set(1);
    rt.flush_mutations();
    assert_eq!(runs.get_untracked(), 1, "a disposed effect stops running");
}
