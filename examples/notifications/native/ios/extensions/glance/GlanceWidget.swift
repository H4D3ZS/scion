import SwiftUI
import WidgetKit

/// The widget `glance`. The app gives it what it shows with `app_group::show("glance", &state)`, and `Glance` is
/// the Rust struct of that name.
@main
struct GlanceWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "glance", provider: ScionProvider<Glance>(name: "glance")) { entry in
            GlanceView(state: entry.state).scionBackground()
        }
        .configurationDisplayName("Glance")
        .description("Shows what is new in the app.")
        .supportedFamilies(families)
    }

    private var families: [WidgetFamily] {
        if #available(iOS 16, *) {
            return [.systemSmall, .systemMedium, .accessoryRectangular]
        }
        return [.systemSmall, .systemMedium]
    }
}

struct GlanceView: View {
    /// `nil` before the app was opened for the first time.
    let state: Glance?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let state {
                Text(verbatim: state.title).font(.headline)
                Text(verbatim: state.detail).font(.subheadline).foregroundStyle(.secondary)
            } else {
                Text("Open the app once").font(.footnote).foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        // A tap opens this link in the app's router.
        .widgetURL(state?.link.flatMap(URL.init(string:)))
    }
}
