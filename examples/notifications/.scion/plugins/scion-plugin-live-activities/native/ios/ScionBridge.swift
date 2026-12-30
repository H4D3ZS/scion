// The bridge between Scion and the adapter beside it, the same in every plugin. There is nothing to change
// here: `scion plugin add --force` writes it again.

import Foundation
import UIKit

/// `value` as JSON has it: a field that is absent is `null`.
func orNull(_ value: Any?) -> Any { value ?? NSNull() }

enum Work<Input> {
    case does((Input) -> Void)
    /// With the reason that the app is told, such as "needs iOS 17".
    case missing(String)

    var why: String? {
        if case .missing(let why) = self { return why }
        return nil
    }
}

struct ScionView {
    var make: ((String) -> UIView)?
    var update: (UIView, String) -> Void = { _, _ in }
    var remove: (UIView) -> Void = { _ in }
}

/// One call from Rust. The first end counts, and later ones are dropped.
final class ScionCall {
    let args: [String: Any]
    private let id: UInt64
    private let reply: (UInt64, String) -> Void
    private let lock = NSLock()
    private var open = true
    private var stop: (() -> Void)?

    init(_ id: UInt64, _ args: String, _ reply: @escaping (UInt64, String) -> Void) {
        self.id = id
        self.args = (try? JSONSerialization.jsonObject(with: Data(args.utf8))) as? [String: Any] ?? [:]
        self.reply = reply
    }

    func text(_ name: String) -> String? { args[name] as? String }
    func int(_ name: String) -> Int? { (args[name] as? NSNumber)?.intValue }
    func double(_ name: String) -> Double? { (args[name] as? NSNumber)?.doubleValue }
    func bool(_ name: String) -> Bool? { (args[name] as? NSNumber)?.boolValue }
    /// A file, named by its path or by its `file://` address.
    func file(_ name: String) -> URL? {
        guard let text = text(name), !text.isEmpty else { return nil }
        return text.hasPrefix("file://") ? URL(string: text) : URL(fileURLWithPath: text)
    }

    func pass(_ value: Any = NSNull()) { end("passed", value) }
    /// It ran, and the answer was no.
    func fail(_ code: String, _ message: String) { end("failed", ["code": code, "message": message]) }
    /// This device or system cannot do it.
    func unsupported(_ code: String, _ message: String) { end("unsupported", ["code": code, "message": message]) }
    /// It was never started, or the user declined.
    func notExecuted(_ code: String, _ message: String) { end("not_executed", ["code": code, "message": message]) }
    /// Something is missing first: a permission, an entitlement, an account.
    func blocked(_ code: String, _ message: String) { end("blocked", ["code": code, "message": message]) }
    /// It was sent, and nobody knows how it ended.
    func inconclusive(_ code: String, _ message: String) { end("inconclusive", ["code": code, "message": message]) }

    /// What a sheet of the system is shown over. Ask on the main thread.
    static func topViewController() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        var top = (scene?.windows.first(where: \.isKeyWindow) ?? scene?.windows.first)?.rootViewController
        while let next = top?.presentedViewController, !next.isBeingDismissed { top = next }
        return top
    }

    /// One event of a stream. Nothing is sent after the end.
    func event(_ value: Any) {
        lock.lock()
        let isOpen = open
        lock.unlock()
        guard isOpen else { return }
        if let text = ScionCall.json("event", value) { return reply(id, text) }
        // The app hears the end below and waits no longer, so what makes the events has to stop too.
        lock.lock()
        let stop = self.stop
        self.stop = nil
        lock.unlock()
        end("event", value)
        stop?()
    }

    /// Runs when the app no longer waits: stop the work, and say how it ended if you know. It runs at once if
    /// the app went before you set it.
    func onStop(_ stop: @escaping () -> Void) {
        lock.lock()
        let isOpen = open
        if isOpen { self.stop = stop }
        lock.unlock()
        if !isOpen { stop() }
    }

    func cancel() {
        lock.lock()
        let stop = self.stop
        self.stop = nil
        lock.unlock()
        stop?()
        inconclusive("stopped", "stopped while it ran")
    }

    private func end(_ key: String, _ value: Any) {
        lock.lock()
        let isFirst = open
        open = false
        stop = nil
        lock.unlock()
        guard isFirst else { return }
        ScionCall.running.remove(id)
        // Without text the work was done, and what it returned cannot be told.
        reply(id, ScionCall.json(key, value)
            ?? "{\"inconclusive\":{\"code\":\"unreadable_reply\",\"message\":\"the answer is no JSON\"}}")
    }

    private static func json(_ key: String, _ value: Any) -> String? {
        let message = [key: value]
        guard JSONSerialization.isValidJSONObject(message),
              let data = try? JSONSerialization.data(withJSONObject: message) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// The calls that have not ended, for `cancel`.
    final class Running {
        private let lock = NSLock()
        private var calls: [UInt64: ScionCall] = [:]
        /// Stopped before they arrived here: the app can go while a call waits for its thread.
        private var early: [UInt64] = []

        /// Whether the app still waits for the call.
        func add(_ id: UInt64, _ call: ScionCall) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            if let at = early.firstIndex(of: id) {
                early.remove(at: at)
                return false
            }
            calls[id] = call
            return true
        }

        func remove(_ id: UInt64) { lock.lock(); calls[id] = nil; lock.unlock() }

        func stop(_ id: UInt64) {
            lock.lock()
            let call = calls[id]
            // One that has just ended is here too, so the list is kept short.
            if call == nil { early = early.suffix(255) + [id] }
            lock.unlock()
            call?.cancel()
        }
    }

    static let running = Running()
}

extension ScionPluginLiveActivities {
    @objc(scionDescribe)
    public static func scionDescribe() -> String {
        var missing: [String: String] = [:]
        for (line, work) in methods { missing["method " + name(line)] = work.why }
        for (name, work) in permissions { missing["permission " + name] = work.status.why ?? work.request.why }
        for (name, work) in hooks { missing["hook " + name] = work.why }
        for (name, view) in views where view.make == nil { missing["view " + name] = "not written yet" }
        let description: [String: Any] = [
            "contract": 1,
            "plugin": "live-activities",
            "methods": methods.filter { $0.value.why == nil }.map(\.key),
            "permissions": permissions.keys.filter { missing["permission " + $0] == nil },
            "hooks": hooks.keys.filter { missing["hook " + $0] == nil },
            "views": views.keys.filter { missing["view " + $0] == nil },
            "missing": missing,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: description) else { return "" }
        return String(data: data, encoding: .utf8) ?? ""
    }

    @objc(scionInvoke:method:args:reply:)
    public static func scionInvoke(_ id: UInt64, method: String, args: String, reply: @escaping (UInt64, String) -> Void) {
        let call = ScionCall(id, args, reply)
        guard ScionCall.running.add(id, call) else { return call.notExecuted("stopped", "stopped before it began") }
        let permission = call.args["permission"] as? String ?? ""
        let work: Work<ScionCall>?
        switch method {
        case "permission.status": work = permissions[permission]?.status
        case "permission.request": work = permissions[permission]?.request
        default: work = methods.first { name($0.key) == method }?.value
        }
        switch work {
        case .does(let body): body(call)
        case .missing(let why): call.unsupported("not_implemented", why)
        case nil: call.unsupported("method_missing", "the adapter has no \(method)")
        }
    }

    @objc(scionCancel:)
    public static func scionCancel(_ id: UInt64) {
        ScionCall.running.stop(id)
    }

    @objc(scionNotify:payload:)
    public static func scionNotify(_ hook: String, payload: String) {
        let payload = (try? JSONSerialization.jsonObject(with: Data(payload.utf8))) as? [String: Any] ?? [:]
        if case .does(let body)? = hooks[hook] { body(payload) }
    }

    @objc(scionMakeView:params:)
    public static func scionMakeView(_ view: String, params: String) -> UIView? {
        views[view]?.make?(params)
    }

    @objc(scionUpdateView:named:params:)
    public static func scionUpdateView(_ mounted: UIView, named view: String, params: String) {
        views[view]?.update(mounted, params)
    }

    @objc(scionRemoveView:named:)
    public static func scionRemoveView(_ mounted: UIView, named view: String) {
        views[view]?.remove(mounted)
    }

    private static func name(_ line: String) -> String {
        String(line.prefix { $0 != " " })
    }
}
