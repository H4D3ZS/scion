//! Arena snapshots and per-node inspection for the `DevTools` tree and tap-to-inspect.

use crate::id::{NodeId, node_id_from_u64, node_id_to_u64};
use crate::mutation::WidgetKind;
use crate::node::Frame;
use crate::runtime::Runtime;

use super::json::string;

/// A `NodeId` as the stable integer the protocol uses (the same `u64` the Android mounter keys
/// its views by).
#[must_use]
pub fn node_key(id: NodeId) -> u64 {
    node_id_to_u64(id)
}

/// The `NodeId` for a protocol integer.
#[must_use]
pub fn node_from_key(key: u64) -> NodeId {
    node_id_from_u64(key)
}

/// `id`'s frame in screen coordinates (layout stores absolute, DPI-snapped frames; scroll
/// offsets are not applied, native hit-testing resolves those).
#[must_use]
pub fn absolute_frame(rt: &Runtime, id: NodeId) -> Option<Frame> {
    rt.get_node(id)?.frame
}

/// `id`'s frame relative to its parent's.
#[must_use]
pub fn relative_frame(rt: &Runtime, id: NodeId) -> Option<Frame> {
    let node = rt.get_node(id)?;
    let mut frame = node.frame?;
    if let Some(parent) = node.parent.and_then(|p| rt.get_node(p)).and_then(|p| p.frame) {
        frame.x -= parent.x;
        frame.y -= parent.y;
    }
    Some(frame)
}

fn frame_json(f: Option<Frame>) -> String {
    f.map_or_else(|| "null".to_string(), |f| format!("[{:.1},{:.1},{:.1},{:.1}]", f.x, f.y, f.width, f.height))
}

fn kind_name(kind: WidgetKind) -> String {
    format!("{kind:?}")
}

/// Full detail for one node: layout boxes, safe area, backing native class and bound signals.
#[must_use]
pub fn node_json(rt: &Runtime, id: NodeId, native_class: &str) -> Option<String> {
    let node = rt.get_node(id)?;
    let vp = rt.viewport();
    let pad = node.layout.padding;
    let margin = node.layout.margin;
    let insets = |i: crate::Insets| format!("[{:.1},{:.1},{:.1},{:.1}]", i.top, i.right, i.bottom, i.left);
    let owns_safe_area = node.kind == WidgetKind::Screen
        || node.tag.as_deref().is_some_and(|t| t.starts_with("scion:safe"));
    let signals: Vec<String> = rt.node_signals(id).iter().map(|s| string(&format!("{s:?}"))).collect();
    let mut path = Vec::new();
    let mut cursor = Some(id);
    while let Some(c) = cursor {
        let Some(n) = rt.get_node(c) else { break };
        path.push(string(&match &n.tag {
            Some(tag) => format!("{:?}#{tag}", n.kind),
            None => kind_name(n.kind),
        }));
        cursor = n.parent;
    }
    path.reverse();
    Some(format!(
        concat!(
            "{{\"type\":\"node\",\"id\":{},\"kind\":{},\"tag\":{},\"native_class\":{},\"frame\":{},\"screen_frame\":{},",
            "\"padding\":{},\"margin\":{},\"safe_area\":{},\"owns_safe_area\":{},\"signals\":[{}],\"text\":{},",
            "\"a11y_label\":{},\"hidden\":{},\"children\":{},\"path\":[{}]}}"
        ),
        node_key(id),
        string(&kind_name(node.kind)),
        node.tag.as_deref().map_or_else(|| "null".to_string(), string),
        string(native_class),
        frame_json(relative_frame(rt, id)),
        frame_json(absolute_frame(rt, id)),
        insets(pad),
        insets(margin),
        insets(vp.safe_insets),
        owns_safe_area,
        signals.join(","),
        node.shown_text().map_or_else(|| "null".to_string(), string),
        node.a11y_label.as_deref().map_or_else(|| "null".to_string(), string),
        node.visibility.hidden,
        node.children.len(),
        path.join(","),
    ))
}

/// A flat snapshot of the arena (pre-order from the root, then detached roots), capped at
/// `max_nodes`.
#[must_use]
pub fn tree_json(rt: &Runtime, max_nodes: usize) -> String {
    let mut out = Vec::new();
    let mut stack: Vec<(NodeId, usize)> = rt.root().map(|r| (r, 0)).into_iter().collect();
    let mut seen = std::collections::HashSet::new();
    let detached: Vec<NodeId> = rt.nodes().filter(|(id, n)| n.parent.is_none() && Some(*id) != rt.root()).map(|(id, _)| id).collect();
    stack.extend(detached.into_iter().rev().map(|d| (d, 0)));
    stack.reverse();
    while let Some((id, depth)) = stack.pop() {
        if out.len() >= max_nodes || !seen.insert(id) {
            continue;
        }
        let Some(node) = rt.get_node(id) else { continue };
        let label = node.shown_text().or(node.a11y_label.as_deref()).unwrap_or_default();
        let label: String = label.chars().take(40).collect();
        out.push(format!(
            "{{\"id\":{},\"depth\":{depth},\"kind\":{},\"tag\":{},\"frame\":{},\"label\":{},\"hidden\":{}}}",
            node_key(id),
            string(&kind_name(node.kind)),
            node.tag.as_deref().map_or_else(|| "null".to_string(), string),
            frame_json(node.frame),
            string(&label),
            node.visibility.hidden
        ));
        for &child in node.children.iter().rev() {
            stack.push((child, depth + 1));
        }
    }
    format!("{{\"type\":\"tree\",\"count\":{},\"total\":{},\"nodes\":[{}]}}", out.len(), rt.node_count(), out.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::REDACTION_PLACEHOLDER;

    /// Absolute frames as `scion-layout` stores them: screen 0,0; stack 10,20; label 14,26.
    fn set_absolute_frames(rt: &mut Runtime) {
        let ids: Vec<NodeId> = rt.nodes().map(|(id, _)| id).collect();
        let frames = [
            Frame { x: 0.0, y: 0.0, width: 100.0, height: 100.0 },
            Frame { x: 10.0, y: 20.0, width: 50.0, height: 50.0 },
            Frame { x: 14.0, y: 26.0, width: 10.0, height: 10.0 },
        ];
        for (id, frame) in ids.iter().zip(frames) {
            rt.sync_layout_frame(*id, frame);
        }
    }

    #[test]
    fn a_password_is_in_no_dump() {
        let mut rt = Runtime::new();
        let (masked, open) = rt.build(|cx| {
            let secret = cx.create_signal("hunter2".to_string());
            let name = cx.create_signal("ada".to_string());
            let mut fields = None;
            cx.screen(|cx| {
                let masked = cx.text_input(secret).font_family("scion:secure").id();
                fields = Some((masked, cx.text_input(name).id()));
            });
            fields.expect("fields")
        });
        let dumps = [tree_json(&rt, 100), node_json(&rt, masked, "UITextField").expect("node")];
        for dump in &dumps {
            assert!(!dump.contains("hunter2") && dump.contains(REDACTION_PLACEHOLDER), "{dump}");
        }
        assert!(dumps[0].contains("ada") && node_json(&rt, open, "UITextField").expect("node").contains("ada"));
    }

    /// The eye button changes what the user sees. It does not make the password a developer's.
    #[test]
    fn a_password_the_user_looks_at_is_in_no_dump_either() {
        let mut rt = Runtime::new();
        let (field, shown) = rt.build(|cx| {
            let secret = cx.create_signal("hunter2".to_string());
            let shown = cx.create_signal(false);
            let mut field = None;
            cx.screen(|cx| {
                let input = cx.text_input(secret).font_family("scion:secure").reactive(move |patch| {
                    let family = if shown.get() { None } else { Some("scion:secure".to_string()) };
                    patch.set_text_style(crate::ResolvedTextStyle { font_family: family, ..Default::default() });
                });
                field = Some(input.id());
            });
            (field.expect("field"), shown)
        });
        rt.flush_mutations();
        shown.set(true);
        rt.flush_mutations();
        assert_eq!(rt.get_node(field).expect("node").text_style.font_family, None, "the characters are visible");
        for dump in [tree_json(&rt, 100), node_json(&rt, field, "UITextField").expect("node")] {
            assert!(!dump.contains("hunter2") && dump.contains(REDACTION_PLACEHOLDER), "{dump}");
        }
    }

    #[test]
    fn snapshots_and_inspects_nodes() {
        let mut rt = Runtime::new();
        let (label, count) = rt.build(|cx| {
            let count = cx.create_signal(1);
            let mut label = None;
            cx.screen(|cx| {
                cx.vstack(|cx| {
                    label = Some(cx.reactive_text(move || format!("n={}", count.get())).tag("counter").id());
                });
            });
            (label.expect("label"), count)
        });
        let _ = count;
        let tree = tree_json(&rt, 100);
        assert!(tree.contains("\"total\":3") && tree.contains("\"depth\":2") && tree.contains("n=1"));
        set_absolute_frames(&mut rt);
        let node = node_json(&rt, label, "UILabel").expect("node");
        assert!(node.contains("\"frame\":[4.0,6.0,10.0,10.0]"), "{node}");
        assert!(node.contains("\"screen_frame\":[14.0,26.0,10.0,10.0]"), "{node}");
        assert!(node.contains("\"native_class\":\"UILabel\""));
        assert!(node.contains("\"tag\":\"counter\""));
        assert!(node.contains("\"signals\":[\"SignalId("), "{node}");
        assert!(node.contains("\"path\":[\"Screen\",\"View\",\"Text#counter\"]"), "{node}");
        assert_eq!(node_from_key(node_key(label)), label);
    }
}
