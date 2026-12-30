// iOS half of the `text-to-speech` plugin. `scion plugin add text-to-speech` writes it, and every Scion build of the app compiles it.
//
// `voice` is a voice's identifier, or a language such as `en-US` for its default voice. `rate` and `pitch` are
// multiples of the voice's own, so 1 is normal. `start` and `length` count UTF-16 units of the spoken text.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import AVFoundation
import Foundation

@objc(ScionPluginTextToSpeech)
public final class ScionPluginTextToSpeech: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "speak call text:text voice:text? rate:float? pitch:float? -> finished:bool": .does(speaker.speak),
        "stop call -> nothing": .does { call in
            speaker.stop()
            call.pass()
        },
        "voices call language:text? -> voices:json[]": .does(voices),
        "watch_speech stream -> event:text start:int? length:int?": .does(speaker.watch),
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static let speaker = Speaker()

    private static func voices(_ call: ScionCall) {
        let wanted = call.text("language")?.lowercased() ?? ""
        let voices = AVSpeechSynthesisVoice.speechVoices().filter { $0.language.lowercased().hasPrefix(wanted) }
        call.pass(["voices": voices.map { ["id": $0.identifier, "name": $0.name, "language": $0.language, "is_enhanced": $0.quality != .default] }])
    }
}

/// The app's one voice. What it is told while it speaks waits its turn here and not in the synthesizer, which can
/// only be stopped as a whole. All of it is on the main thread.
private final class Speaker: NSObject, AVSpeechSynthesizerDelegate, @unchecked Sendable {
    private typealias Turn = (utterance: AVSpeechUtterance, call: ScionCall)
    private let engine = AVSpeechSynthesizer()
    private var waiting: [Turn] = []
    private var now: Turn?
    private var isCut = false
    private var watchers: [UUID: ScionCall] = [:]

    override init() {
        super.init()
        engine.delegate = self
    }

    func speak(_ call: ScionCall) {
        let utterance = AVSpeechUtterance(string: call.text("text") ?? "")
        if let name = call.text("voice") {
            guard let voice = AVSpeechSynthesisVoice(identifier: name) ?? AVSpeechSynthesisVoice(language: name) else {
                return call.fail("no_voice", "this device has no voice \(name)")
            }
            utterance.voice = voice
        }
        let rate = AVSpeechUtteranceDefaultSpeechRate * Float(call.double("rate") ?? 1)
        utterance.rate = min(max(rate, AVSpeechUtteranceMinimumSpeechRate), AVSpeechUtteranceMaximumSpeechRate)
        utterance.pitchMultiplier = Float(min(max(call.double("pitch") ?? 1, 0.5), 2))
        waiting.append((utterance, call))
        call.onStop { [self] in
            DispatchQueue.main.async { [self] in
                waiting.removeAll { $0.utterance === utterance }
                if now?.utterance === utterance { cut() }
            }
        }
        next()
    }

    func stop() {
        let left = waiting
        waiting = []
        left.forEach { $0.call.pass(["finished": false]) }
        cut()
    }

    private func next() {
        guard now == nil, !waiting.isEmpty else { return }
        let turn = waiting.removeFirst()
        (now, isCut) = (turn, false)
        engine.speak(turn.utterance)
    }

    /// The synthesizer says yes to a stop that comes before it has begun, and speaks all the same. So it is told
    /// again when it begins.
    private func cut() {
        isCut = now != nil
        engine.stopSpeaking(at: .immediate)
    }

    func watch(_ call: ScionCall) {
        let id = UUID()
        watchers[id] = call
        call.onStop { [weak self] in
            DispatchQueue.main.async { self?.watchers[id] = nil }
            call.pass()
        }
    }

    private func tell(_ event: String, _ range: NSRange? = nil) {
        watchers.values.forEach { $0.event(["event": event, "start": orNull(range?.location), "length": orNull(range?.length)]) }
    }

    /// The system calls one that was stopped finished, too.
    private func end(_ utterance: AVSpeechUtterance, _ finished: Bool) {
        guard let turn = now, turn.utterance === utterance else { return }
        let finished = finished && !isCut
        tell(finished ? "finished" : "stopped")
        now = nil
        turn.call.pass(["finished": finished])
        next()
    }

    func speechSynthesizer(_: AVSpeechSynthesizer, didStart _: AVSpeechUtterance) {
        tell("started")
        if isCut { engine.stopSpeaking(at: .immediate) }
    }

    func speechSynthesizer(_: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) { end(utterance, true) }
    func speechSynthesizer(_: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) { end(utterance, false) }
    func speechSynthesizer(_: AVSpeechSynthesizer, willSpeakRangeOfSpeechString range: NSRange, utterance _: AVSpeechUtterance) { tell("word", range) }
}
