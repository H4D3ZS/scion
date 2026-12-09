//! The view tree that dual-target parity compares. `scion verify` runs the check itself.

use scion_core::{MutationOp, NodeId, Runtime, WidgetKind};
use scion_ota::ViewTree;

fn nodes() -> [NodeId; 3] {
    let mut rt = Runtime::new();
    rt.build(|cx| {
        let mut ids = [NodeId::default(); 3];
        ids[0] = cx
            .screen(|cx| {
                ids[1] = cx.text("a").id();
                ids[2] = cx.text("b").id();
            })
            .id();
        ids
    })
}

fn mount([root, a, b]: [NodeId; 3]) -> Vec<MutationOp> {
    let create = |id, kind| MutationOp::CreateView { id, kind };
    let attach = |child, index| MutationOp::AttachChild {
        parent: root,
        child,
        index,
    };
    vec![
        create(root, WidgetKind::Screen),
        create(a, WidgetKind::Text),
        attach(a, 0),
        create(b, WidgetKind::Text),
        attach(b, 1),
    ]
}

fn text(id: NodeId, text: &str) -> MutationOp {
    MutationOp::SetText {
        id,
        text: text.to_string(),
    }
}

fn tree(ids: [NodeId; 3], ops: &[MutationOp]) -> ViewTree {
    let mut tree = ViewTree::new();
    tree.apply(&mount(ids));
    tree.apply(ops);
    tree
}

#[test]
fn frames_that_end_the_same_are_equal_however_they_got_there() {
    let ids @ [_, a, b] = nodes();
    let direct = tree(ids, &[text(a, "1"), text(b, "2")]);
    let roundabout = tree(ids, &[text(b, "2"), text(a, "0"), text(a, "1")]);
    assert_eq!(direct, roundabout);
    assert!(direct.differences(&roundabout).is_empty());
    assert_eq!(direct.len(), 3);
}

#[test]
fn differences_name_what_diverged() {
    let ids @ [root, a, b] = nodes();
    let base = tree(ids, &[text(a, "1")]);
    let detach = MutationOp::DetachChild {
        parent: root,
        child: a,
    };
    let reorder = MutationOp::AttachChild {
        parent: root,
        child: b,
        index: 0,
    };
    for (ops, expected) in [
        (vec![text(a, "2")], "SetText"),
        (vec![text(a, "1"), text(b, "x")], "wasm Some(SetText"),
        (vec![text(a, "1"), detach, MutationOp::DestroyView { id: a }], "native-only"),
        (vec![text(a, "1"), reorder], "children"),
        (vec![text(a, "1"), MutationOp::PopRoute { animated: true }], "PopRoute"),
    ] {
        let differences = base.differences(&tree(ids, &ops));
        assert!(
            differences.iter().any(|d| d.contains(expected)),
            "{expected}: {differences:?}"
        );
    }
}
