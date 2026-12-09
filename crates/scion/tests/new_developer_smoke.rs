//! The app a new developer writes on day one with only `scion` as a dependency: social, commerce,
//! chat and dashboard blocks with a shader, glass and springs, laid out at phone and tablet sizes.

mod app {
    include!("fixtures/smoke_app.rs");
}

use scion::prelude::*;

#[test]
fn day_one_app_mounts_and_lays_out_on_phone_and_tablet() {
    for (width, height) in [(375.0, 812.0), (834.0, 1194.0)] {
        let mut rt = Runtime::with_viewport(Viewport {
            width,
            height,
            scale_factor: 2.0,
            ..Viewport::default()
        });
        app::build_app(&mut rt);
        rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        layout.compute(&mut rt, &mut MockTextMeasurer::new());
        assert!(rt.node_count() > 100, "{width}pt: {} nodes", rt.node_count());
        for label in ["Pegasus 41", "Revenue", "See you at 6?", "Jules Laurent"] {
            assert!(
                rt.nodes().any(|(_, n)| n.text.as_deref() == Some(label) || n.a11y_label.as_deref().is_some_and(|a| a.contains(label))),
                "{width}pt: `{label}` mounted"
            );
        }
    }
}
