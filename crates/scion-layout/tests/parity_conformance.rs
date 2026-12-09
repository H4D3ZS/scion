use std::collections::HashMap;

use scion_core::{Align, Dimension, Insets, Justify, NodeId, Runtime, Viewport};
use scion_layout::{
    AvailableSpace, HitShape, LayoutEngine, ScrollSnapAlign, ScrollSnapTarget, TaffySize,
    TextMeasurer, compute_scroll_snap, hit_test_shape,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct HitCase {
    name: String,
    w: f32,
    h: f32,
    slop: f32,
    shape: String,
    radius: Option<f32>,
    x: f32,
    y: f32,
    inside: bool,
}

#[test]
fn conformance_hit_cases() {
    let raw = include_str!("../../../conformance/hit-cases.json");
    let cases: Vec<HitCase> = serde_json::from_str(raw).expect("valid hit-cases.json");
    assert_eq!(cases.len(), 12);

    for case in cases {
        let shape = match case.shape.as_str() {
            "rect" => HitShape::Rect,
            "circle" => HitShape::Circle,
            "capsule" => HitShape::Capsule,
            "roundedRect" => HitShape::RoundedRect {
                radius: case.radius.unwrap_or(0.0),
            },
            other => panic!("unexpected shape {other} in case {}", case.name),
        };

        let got = hit_test_shape(case.w, case.h, case.slop, shape, case.x, case.y);
        assert_eq!(
            got, case.inside,
            "hit-cases.json mismatch for '{}': expected {}, got {}",
            case.name, case.inside, got
        );
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapCase {
    name: String,
    interval: Option<f32>,
    align: Option<String>,
    offsets: Option<Vec<f32>>,
    viewport: f32,
    max: f32,
    current: f32,
    projected: f32,
    direction: i32,
    next_only: Option<bool>,
    snap_to_start: Option<bool>,
    snap_to_end: Option<bool>,
    expect: f32,
}

#[test]
fn conformance_snap_cases() {
    let raw = include_str!("../../../conformance/snap-cases.json");
    let cases: Vec<SnapCase> = serde_json::from_str(raw).expect("valid snap-cases.json");
    assert_eq!(cases.len(), 12);

    for case in cases {
        let target = if let Some(interval) = case.interval {
            let align = match case.align.as_deref().unwrap_or("start") {
                "start" => ScrollSnapAlign::Start,
                "center" => ScrollSnapAlign::Center,
                "end" => ScrollSnapAlign::End,
                other => panic!("unexpected align {other} in case {}", case.name),
            };
            ScrollSnapTarget::Interval {
                interval,
                align,
                next_only: case.next_only.unwrap_or(false),
            }
        } else {
            ScrollSnapTarget::Offsets {
                offsets: case.offsets.unwrap_or_default(),
                snap_to_start: case.snap_to_start.unwrap_or(true),
                snap_to_end: case.snap_to_end.unwrap_or(true),
            }
        };

        let got = compute_scroll_snap(
            &target,
            case.viewport,
            case.max,
            case.current,
            case.projected,
            case.direction,
        );
        assert!(
            (got - case.expect).abs() < 1e-3,
            "snap-cases.json mismatch for '{}': expected {}, got {}",
            case.name,
            case.expect,
            got
        );
    }
}

#[derive(Debug, Deserialize)]
struct FlexStyle {
    direction: String,
    gap: Option<f32>,
    justify: Option<String>,
    align: Option<String>,
    wrap: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlexChild {
    w: Option<f32>,
    h: Option<f32>,
    grow: Option<f32>,
    fixed: Option<bool>,
    align_self: Option<String>,
    text: Option<usize>,
    #[serde(rename = "charW")]
    char_w: Option<f32>,
    #[serde(rename = "lineH")]
    line_h: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct FlexExpect {
    size: [f32; 2],
    frames: Vec<[f32; 4]>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlexCase {
    name: String,
    style: FlexStyle,
    width: Option<f32>,
    height: Option<f32>,
    exact_width: Option<f32>,
    exact_height: Option<f32>,
    children: Vec<FlexChild>,
    expect: FlexExpect,
}

enum FixtureMeasureSpec {
    Box { w: f32, h: f32 },
    Text { chars: usize, char_w: f32, line_h: f32 },
}

struct FixtureMeasurer {
    specs: HashMap<String, FixtureMeasureSpec>,
}

impl TextMeasurer for FixtureMeasurer {
    fn measure(
        &mut self,
        text: &str,
        _font_size: f32,
        _weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        match self.specs.get(text) {
            Some(FixtureMeasureSpec::Box { w, h }) => (*w, *h),
            Some(FixtureMeasureSpec::Text {
                chars,
                char_w,
                line_h,
            }) => {
                let natural_w = *chars as f32 * *char_w;
                match max_width {
                    Some(limit) if limit.is_finite() && *char_w > 0.0 && natural_w > limit => {
                        let per_line = (limit / *char_w).floor().max(1.0) as usize;
                        let lines = chars.div_ceil(per_line);
                        (limit.min(per_line as f32 * *char_w), lines as f32 * *line_h)
                    }
                    _ => (natural_w, *line_h),
                }
            }
            None => (0.0, 0.0),
        }
    }
}

fn parse_align(raw: Option<&str>, is_row: bool) -> Align {
    let default = if is_row { "start" } else { "stretch" };
    match raw.unwrap_or(default) {
        "stretch" => Align::Stretch,
        "start" => Align::Start,
        "center" => Align::Center,
        "end" => Align::End,
        other => panic!("unexpected align: {other}"),
    }
}

fn parse_justify(raw: Option<&str>) -> Justify {
    match raw.unwrap_or("start") {
        "start" => Justify::Start,
        "center" => Justify::Center,
        "end" => Justify::End,
        "space-between" => Justify::SpaceBetween,
        "space-around" => Justify::SpaceAround,
        "space-evenly" => Justify::SpaceEvenly,
        other => panic!("unexpected justify: {other}"),
    }
}

#[test]
fn conformance_flex_cases() {
    let raw = include_str!("../../../conformance/flex-cases.json");
    let cases: Vec<FlexCase> = serde_json::from_str(raw).expect("valid flex-cases.json");
    assert_eq!(cases.len(), 18);

    for case in cases {
        let vp = Viewport {
            width: case.exact_width.or(case.width).unwrap_or(1000.0),
            height: case.exact_height.or(case.height).unwrap_or(1000.0),
            scale_factor: 1.0,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets::ZERO,
            keyboard_height: 0.0,
            ..Viewport::default()
        };
        let mut rt = Runtime::with_viewport(vp);
        let mut engine = LayoutEngine::new();
        let mut specs = HashMap::new();

        let is_row = case.style.direction == "row";
        let any_grow = case.children.iter().any(|c| c.grow.unwrap_or(0.0) > 0.0);
        let align = parse_align(case.style.align.as_deref(), is_row);
        let justify = parse_justify(case.style.justify.as_deref());
        let gap = case.style.gap.unwrap_or(0.0);
        let wrap = case.style.wrap.unwrap_or(false);

        let mut root_id = NodeId::default();
        let mut child_ids = Vec::with_capacity(case.children.len());

        rt.build(|cx| {
            let build_children = |cx: &mut scion_core::UiContext<'_>| {
                for (idx, ch) in case.children.iter().enumerate() {
                    let key = format!("child_{idx}");
                    let fixed = ch.fixed.unwrap_or(false);
                    let grow = ch.grow.unwrap_or(0.0);

                    if let Some(chars) = ch.text {
                        specs.insert(
                            key.clone(),
                            FixtureMeasureSpec::Text {
                                chars,
                                char_w: ch.char_w.unwrap_or(10.0),
                                line_h: ch.line_h.unwrap_or(12.0),
                            },
                        );
                        let mut b = cx.text(key).flex_grow(grow);
                        if let Some(ref s) = ch.align_self {
                            b = b.align_self(parse_align(Some(s.as_str()), is_row));
                        }
                        child_ids.push(b.id());
                    } else {
                        let w = ch.w.unwrap_or(0.0);
                        let h = ch.h.unwrap_or(0.0);
                        if fixed {
                            let mut b = cx
                                .view(|_| {})
                                .width(Dimension::Px(w))
                                .height(Dimension::Px(h))
                                .flex_grow(grow);
                            if let Some(ref s) = ch.align_self {
                                b = b.align_self(parse_align(Some(s.as_str()), is_row));
                            }
                            child_ids.push(b.id());
                        } else {
                            // Intrinsic non-fixed leaf measured via TextMeasurer so CSS
                            // `align-items: stretch` / `align-self: stretch` can stretch it
                            // along the cross axis while preserving intrinsic size otherwise.
                            specs.insert(key.clone(), FixtureMeasureSpec::Box { w, h });
                            let mut b = cx.text(key).flex_grow(grow);
                            if let Some(ref s) = ch.align_self {
                                b = b.align_self(parse_align(Some(s.as_str()), is_row));
                            }
                            child_ids.push(b.id());
                        }
                    }
                }
            };

            let mut root = if is_row {
                cx.hstack(build_children)
            } else {
                cx.vstack(build_children)
            };

            root = root
                .gap(gap)
                .align_items(align)
                .justify_content(justify)
                .flex_wrap(wrap);

            if let Some(ew) = case.exact_width {
                root = root.width(Dimension::Px(ew));
            } else if let Some(mw) = case.width {
                if is_row && any_grow {
                    root = root.width(Dimension::Px(mw));
                } else {
                    root = root.max_width(Dimension::Px(mw));
                }
            }

            if let Some(eh) = case.exact_height {
                root = root.height(Dimension::Px(eh));
            } else if let Some(mh) = case.height {
                if !is_row && any_grow {
                    root = root.height(Dimension::Px(mh));
                } else {
                    root = root.max_height(Dimension::Px(mh));
                }
            }

            root_id = root.id();
        });

        let available = TaffySize {
            width: match case.exact_width.or(case.width) {
                Some(w) => AvailableSpace::Definite(w),
                None => AvailableSpace::MaxContent,
            },
            height: match case.exact_height.or(case.height) {
                Some(h) => AvailableSpace::Definite(h),
                None => AvailableSpace::MaxContent,
            },
        };

        let mut measurer = FixtureMeasurer { specs };
        let _ = engine.compute_with_available_space(&mut rt, &mut measurer, available);

        let root_frame = engine.frame(root_id).expect("root frame");
        let content_width = if wrap && case.exact_width.is_none() {
            // CSS Flexbox (taffy) expands a wrapping `width: auto` container to the
            // available main-axis width (100), while its children's bounding box is
            // the tight wrapped line width (90). Verify both the CSS height and the
            // tight wrapped child bounding width.
            child_ids
                .iter()
                .filter_map(|&cid| engine.frame(cid))
                .map(|f| f.x + f.width)
                .fold(0.0f32, f32::max)
        } else {
            root_frame.width
        };
        assert!(
            (content_width - case.expect.size[0]).abs() < 0.5
                && (root_frame.height - case.expect.size[1]).abs() < 0.5,
            "flex-cases.json '{}' root size mismatch: expected {:?}, got [{}, {}] (taffy outer: [{}, {}])",
            case.name,
            case.expect.size,
            content_width,
            root_frame.height,
            root_frame.width,
            root_frame.height
        );

        assert_eq!(child_ids.len(), case.expect.frames.len());
        for (idx, (&cid, expect_frame)) in child_ids.iter().zip(&case.expect.frames).enumerate() {
            let f = engine.frame(cid).expect("child frame");
            let got = [f.x, f.y, f.width, f.height];
            for axis in 0..4 {
                assert!(
                    (got[axis] - expect_frame[axis]).abs() < 0.5,
                    "flex-cases.json '{}' child[{idx}] frame mismatch: expected {:?}, got {:?}",
                    case.name,
                    expect_frame,
                    got
                );
            }
        }
    }
}
