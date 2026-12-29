### Find a node and tell whether it is visible in a test

What a test reads from a node: `text` is `Option<String>`, `frame` is `Option<Frame>` (`None` until
the layout pass; `x` and `y` are screen coordinates, so do not add up the parents), and `visibility.hidden` is the hidden flag. A hidden parent hides its children without
setting theirs, so walk up. `text(..)` and `test_id(..)` take `impl Into<String>`: inside
`for name in &names`, where `names` holds `&str`, pass `*name`.

```rust
use scion::prelude::*;

/// The node with this `test_id`, or `None`.
fn find<'a>(rt: &'a Runtime, test_id: &str) -> Option<(NodeId, &'a UiNode)> {
    rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(test_id))
}

/// Whether the node and every parent are shown.
fn visible(rt: &Runtime, id: NodeId) -> bool {
    let mut at = Some(id);
    while let Some(node) = at.and_then(|id| rt.get_node(id)) {
        if node.visibility.hidden {
            return false;
        }
        at = node.parent;
    }
    true
}

fn main() {
    let mut rt = Runtime::new();
    rt.build(|cx| {
        cx.text("Saved").test_id("note");
        cx.vstack(|cx| {
            cx.text("Failed").test_id("problem");
        })
        .hidden(true);
    });
    let shown = |test_id| find(&rt, test_id).is_some_and(|(id, _)| visible(&rt, id));
    assert!(shown("note"));
    assert!(!shown("problem"));
}
```
