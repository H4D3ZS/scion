// iOS half of the `live-activities` plugin. `scion plugin add live-activities` writes it, and every Scion build of the
// app compiles it. What it starts is drawn by an extension of the app: `scion open ios --new-extension ride --kind
// live-activity`, in a build with Xcode. Without that extension iOS starts the activity and shows nothing.
//
// `state` is the JSON of the Rust struct that the extension shows. Times are seconds since 1970. iOS takes 4 KB of
// state, keeps an activity for 8 hours, and leaves it on the Lock Screen for 4 more.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import ActivityKit
import Foundation

@objc(ScionPluginLiveActivities)
public final class ScionPluginLiveActivities: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "start call kind:text state:json stale:float? from_server:bool -> id:text": live {
            if #available(iOS 16.1, *) { Activities.start($0) }
        },
        "update call id:text state:json stale:float? -> nothing": live {
            if #available(iOS 16.1, *) { Activities.change($0, over: false) }
        },
        "end call id:text state:json? dismiss:float? -> nothing": live {
            if #available(iOS 16.1, *) { Activities.change($0, over: true) }
        },
        "running call -> allowed:bool ids:text[]": live {
            if #available(iOS 16.1, *) { Activities.running($0) }
        },
        "tokens stream id:text -> token:text": live {
            if #available(iOS 16.1, *) { Activities.tokens($0) }
        },
    ]

    /// Live Activities came with iOS 16.1.
    private static func live(_ work: @escaping (ScionCall) -> Void) -> Work<ScionCall> {
        #if targetEnvironment(macCatalyst)
        return .missing("a Mac shows no Live Activities")
        #else
        if #available(iOS 16.1, *) { return .does(work) }
        return .missing("needs iOS 16.1")
        #endif
    }

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]
}

#if targetEnvironment(macCatalyst)
/// Apple has not brought ActivityKit to the Mac. Nothing leads here on one: see `live`.
private enum Activities {
    static func start(_: ScionCall) {}
    static func change(_: ScionCall, over _: Bool) {}
    static func running(_: ScionCall) {}
    static func tokens(_: ScionCall) {}
}
#else
@available(iOS 16.1, *)
private enum Activities {
    static func state(_ call: ScionCall) -> ScionActivity.ContentState? {
        guard let json = call.args["state"], !(json is NSNull),
              let data = try? JSONSerialization.data(withJSONObject: json, options: .fragmentsAllowed)
        else { return nil }
        return try? JSONDecoder().decode(ScionActivity.ContentState.self, from: data)
    }

    static func date(_ call: ScionCall, _ name: String) -> Date? {
        call.double(name).map(Date.init(timeIntervalSince1970:))
    }

    static func find(_ call: ScionCall) -> Activity<ScionActivity>? {
        let id = call.text("id")
        let found = Activity<ScionActivity>.activities.first { $0.id == id }
        if found == nil { call.fail("no_activity", "this activity is over, or was never started") }
        return found
    }

    static func running(_ call: ScionCall) {
        let ids = Activity<ScionActivity>.activities.map(\.id)
        call.pass(["allowed": ActivityAuthorizationInfo().areActivitiesEnabled, "ids": ids])
    }

    static func start(_ call: ScionCall) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else {
            return call.blocked("not_allowed", "the user has turned Live Activities off for this app")
        }
        guard let state = state(call) else { return call.fail("state", "the state is no JSON object") }
        let attributes = ScionActivity(kind: call.text("kind") ?? "")
        let push: PushType? = call.bool("from_server") == true ? .token : nil
        do {
            let activity: Activity<ScionActivity>
            if #available(iOS 16.2, *) {
                let content = ActivityContent(state: state, staleDate: date(call, "stale"))
                activity = try Activity.request(attributes: attributes, content: content, pushType: push)
            } else {
                activity = try Activity.request(attributes: attributes, contentState: state, pushType: push)
            }
            call.pass(["id": activity.id])
        } catch {
            call.fail("start", error.localizedDescription)
        }
    }

    static func change(_ call: ScionCall, over: Bool) {
        guard let activity = find(call) else { return }
        let state = state(call)
        if !over, state == nil { return call.fail("state", "the state is no JSON object") }
        Task {
            if #available(iOS 16.2, *) {
                let content = state.map { ActivityContent(state: $0, staleDate: over ? nil : date(call, "stale")) }
                if over {
                    await activity.end(content, dismissalPolicy: date(call, "dismiss").map { .after($0) } ?? .default)
                } else if let content {
                    await activity.update(content)
                }
            } else if over {
                await activity.end(using: state, dismissalPolicy: date(call, "dismiss").map { .after($0) } ?? .default)
            } else if let state {
                await activity.update(using: state)
            }
            call.pass()
        }
    }

    /// Where a server reaches this activity. It changes while the activity runs.
    static func tokens(_ call: ScionCall) {
        guard let activity = find(call) else { return }
        let listening = Task {
            for await token in activity.pushTokenUpdates {
                call.event(["token": token.map { String(format: "%02x", $0) }.joined()])
            }
            call.pass()
        }
        call.onStop {
            listening.cancel()
            call.pass()
        }
    }
}

// What the app and the extension agree on: ActivityKit finds the drawing by the name of this type, so both have it.
@available(iOS 16.1, *)
struct ScionActivity: ActivityAttributes {
    /// The state as the app or a server sends it: the JSON of one Rust struct.
    struct ContentState: Codable, Hashable {
        let json: ScionJSON

        init(_ json: ScionJSON) { self.json = json }
        init(from decoder: Decoder) throws { json = try ScionJSON(from: decoder) }
        func encode(to encoder: Encoder) throws { try json.encode(to: encoder) }

        func read<State: Decodable>(_ type: State.Type) -> State? {
            guard let data = try? JSONEncoder().encode(json) else { return nil }
            return try? JSONDecoder().decode(type, from: data)
        }
    }

    /// The name of the activity in scion.toml.
    let kind: String
}
#endif

indirect enum ScionJSON: Codable, Hashable {
    case null
    case bool(Bool)
    case int(Int64)
    case double(Double)
    case text(String)
    case list([ScionJSON])
    case object([String: ScionJSON])

    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() {
            self = .null
        } else if let read = try? value.decode(Bool.self) {
            self = .bool(read)
        } else if let read = try? value.decode(Int64.self) {
            self = .int(read)
        } else if let read = try? value.decode(Double.self) {
            self = .double(read)
        } else if let read = try? value.decode(String.self) {
            self = .text(read)
        } else if let read = try? value.decode([ScionJSON].self) {
            self = .list(read)
        } else {
            self = .object(try value.decode([String: ScionJSON].self))
        }
    }

    func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        switch self {
        case .null: try value.encodeNil()
        case let .bool(it): try value.encode(it)
        case let .int(it): try value.encode(it)
        case let .double(it): try value.encode(it)
        case let .text(it): try value.encode(it)
        case let .list(it): try value.encode(it)
        case let .object(it): try value.encode(it)
        }
    }
}
