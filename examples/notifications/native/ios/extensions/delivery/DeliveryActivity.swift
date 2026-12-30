import ActivityKit
import SwiftUI
import WidgetKit

/// The Live Activity `delivery`. The app starts it with the plugin `live-activities`, and `Delivery` is the Rust struct
/// of that name. All four places are Apple's to choose, so all four are here.
@main
struct DeliveryActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: ScionActivity.self) { context in
            DeliveryCard(state: context.state.read(Delivery.self)).padding()
        } dynamicIsland: { context in
            let state = context.state.read(Delivery.self)
            return DynamicIsland {
                // Below the camera, and clear of the island's round corners.
                DynamicIslandExpandedRegion(.bottom) { DeliveryCard(state: state).padding(.horizontal, 12) }
            } compactLeading: {
                Image(systemName: "bell.fill")
            } compactTrailing: {
                DeliveryShort(state: state)
            } minimal: {
                Image(systemName: "bell.fill")
            }
        }
    }
}

/// The Lock Screen, and the Dynamic Island when it is held.
struct DeliveryCard: View {
    let state: Delivery?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let state {
                Text(verbatim: state.title).font(.headline)
                Text(verbatim: state.detail).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Beside the camera, where one short word fits.
struct DeliveryShort: View {
    let state: Delivery?

    var body: some View {
        if let state {
            Text(verbatim: "\(state.title)").font(.caption2).lineLimit(1)
        }
    }
}
