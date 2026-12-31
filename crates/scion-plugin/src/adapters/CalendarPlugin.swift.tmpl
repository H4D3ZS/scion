// iOS half of the `calendar` plugin. `scion plugin add calendar` writes it, and every Scion build of the app compiles it.
//
// An event has `id`, `title`, `starts_ms`, `ends_ms`, `is_all_day`, `place` and `calendar`. Times are milliseconds
// since 1970, in UTC.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import EventKit
import Foundation

@objc(ScionPluginCalendar)
public final class ScionPluginCalendar: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "list_events call from_ms:int to_ms:int -> events:json[]": .does { call in
            guard mayUse(call) else { return }
            // EventKit looks at four years at most, from the start that is given.
            let found = store.events(matching: store.predicateForEvents(withStart: date(call, "from_ms"), end: date(call, "to_ms"), calendars: nil))
            call.pass(["events": found.map(json)])
        },
        "create_event call title:text starts_ms:int ends_ms:int place:text? notes:text? -> id:text": .does { call in
            guard mayUse(call) else { return }
            guard let calendar = store.defaultCalendarForNewEvents else { return call.blocked("no_calendar", "this device has no calendar to write to") }
            let event = EKEvent(eventStore: store)
            event.title = call.text("title")
            event.startDate = date(call, "starts_ms")
            event.endDate = date(call, "ends_ms")
            event.location = call.text("place")
            event.notes = call.text("notes")
            event.calendar = calendar
            attempt(call) {
                try store.save(event, span: .thisEvent, commit: true)
                call.pass(["id": event.eventIdentifier ?? ""])
            }
        },
        "delete_event call id:text -> nothing": .does { call in
            guard mayUse(call) else { return }
            guard let event = store.event(withIdentifier: call.text("id") ?? "") else { return call.fail("not_found", "there is no such event") }
            // The id is that of the whole series, and every time it happens has the same: the first would go, whichever was meant.
            // One date that was changed by itself is still a part of it.
            guard !event.hasRecurrenceRules, !event.isDetached else { return call.unsupported("repeats", "the event repeats, and its id does not say which time is meant") }
            attempt(call) {
                try store.remove(event, span: .thisEvent, commit: true)
                call.pass()
            }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [
        "calendar": (
            status: .does { call in call.pass(["status": status()]) },
            request: .does { call in
                let answered = { (_: Bool, _: Error?) in call.pass(["status": status()]) }
                if #available(iOS 17.0, *) { store.requestFullAccessToEvents(completion: answered) } else { store.requestAccess(to: .event, completion: answered) }
            }
        ),
    ]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static let store = EKEventStore()

    private static func status() -> String {
        let status = EKEventStore.authorizationStatus(for: .event)
        if #available(iOS 17.0, *) {
            if status == .fullAccess { return "granted" }
            // It may add and may not read.
            if status == .writeOnly { return "limited" }
        }
        switch status {
        case .authorized: return "granted"
        case .restricted: return "restricted"
        case .notDetermined: return "not_asked"
        default: return "denied"
        }
    }

    private static func mayUse(_ call: ScionCall) -> Bool {
        let status = status()
        if status == "granted" { return true }
        call.blocked("permission", "the app may not use the calendar: \(status)")
        return false
    }

    private static func date(_ call: ScionCall, _ name: String) -> Date {
        Date(timeIntervalSince1970: (call.double(name) ?? 0) / 1000)
    }

    private static func attempt(_ call: ScionCall, _ body: () throws -> Void) {
        do { try body() } catch { call.fail("calendar", error.localizedDescription) }
    }

    private static func json(_ event: EKEvent) -> [String: Any] {
        [
            "id": event.eventIdentifier ?? "", "title": event.title ?? "",
            "starts_ms": Int64(event.startDate.timeIntervalSince1970 * 1000), "ends_ms": Int64(event.endDate.timeIntervalSince1970 * 1000),
            "is_all_day": event.isAllDay, "place": event.location ?? "", "calendar": event.calendar?.title ?? "",
        ]
    }
}
