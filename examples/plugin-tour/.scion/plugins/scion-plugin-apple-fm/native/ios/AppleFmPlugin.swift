// iOS half of the `apple-fm` plugin. `scion plugin add apple-fm` writes it, and every Scion build of the app compiles it.
//
// The model is the one that the system brings, and nothing leaves the device. `reason` says why it is not
// available: `device_not_eligible`, `not_enabled`, `not_ready` while it is downloaded, or `unknown`.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
#if canImport(FoundationModels)
import FoundationModels
#endif

@objc(ScionPluginAppleFm)
public final class ScionPluginAppleFm: NSObject {
    static let methods: [String: Work<ScionCall>] = {
        var availability = Work<ScionCall>.missing("needs iOS 26")
        var respond = Work<ScionCall>.missing("needs iOS 26")
        var stream = Work<ScionCall>.missing("needs iOS 26")
        #if canImport(FoundationModels)
        if #available(iOS 26.0, macCatalyst 26.0, *) {
            availability = .does { call in
                let why = Model.unavailable()
                call.pass(["available": why == nil, "reason": orNull(why)])
            }
            respond = .does(Model.respond)
            stream = .does(Model.stream)
        }
        #endif
        return [
            "availability call -> available:bool reason:text?": availability,
            "respond call prompt:text instructions:text? -> text:text": respond,
            "stream_response stream prompt:text instructions:text? -> text:text": stream,
        ]
    }()

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]
}

#if canImport(FoundationModels)
@available(iOS 26.0, macCatalyst 26.0, *)
private enum Model {
    static func unavailable() -> String? {
        switch SystemLanguageModel.default.availability {
        case .available: return nil
        case .unavailable(.deviceNotEligible): return "device_not_eligible"
        case .unavailable(.appleIntelligenceNotEnabled): return "not_enabled"
        case .unavailable(.modelNotReady): return "not_ready"
        case .unavailable: return "unknown"
        }
    }

    static func respond(_ call: ScionCall) {
        run(call) { session, prompt in
            let answer = try await session.respond(to: prompt)
            call.pass(["text": answer.content])
        }
    }

    /// Each event has the whole text so far.
    static func stream(_ call: ScionCall) {
        run(call) { session, prompt in
            for try await part in session.streamResponse(to: prompt) { call.event(["text": part.content]) }
            call.pass()
        }
    }

    private static func run(_ call: ScionCall, _ body: @escaping (LanguageModelSession, String) async throws -> Void) {
        if let why = unavailable() { return call.blocked(why, "the system's model is not available: \(why)") }
        let task = Task {
            do {
                try await body(LanguageModelSession(instructions: call.text("instructions")), call.text("prompt") ?? "")
            } catch let error as LanguageModelSession.GenerationError {
                if case .guardrailViolation = error { return call.notExecuted("refused", error.localizedDescription) }
                call.fail("model", error.localizedDescription)
            } catch {
                call.fail("model", error.localizedDescription)
            }
        }
        call.onStop { task.cancel() }
    }
}
#endif
