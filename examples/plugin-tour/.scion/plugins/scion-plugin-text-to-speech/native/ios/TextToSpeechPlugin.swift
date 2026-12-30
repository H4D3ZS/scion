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
            speaker.engine.stopSpeaking(at: .immediate)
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

/// The app's one voice. What it is told while it speaks waits its turn.
private final class Speaker: NSObject, AVSpeechSynthesizerDelegate, @unchecked Sendable {
    let engine = AVSpeechSynthesizer()
    private var speaking: [ObjectIdentifier: ScionCall] = [:]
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
        speaking[ObjectIdentifier(utterance)] = call
        call.onStop { [engine] in DispatchQueue.main.async { engine.stopSpeaking(at: .immediate) } }
        engine.speak(utterance)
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

    private func end(_ utterance: AVSpeechUtterance, _ finished: Bool) {
        tell(finished ? "finished" : "stopped")
        speaking.removeValue(forKey: ObjectIdentifier(utterance))?.pass(["finished": finished])
    }

    func speechSynthesizer(_: AVSpeechSynthesizer, didStart _: AVSpeechUtterance) { tell("started") }
    func speechSynthesizer(_: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) { end(utterance, true) }
    func speechSynthesizer(_: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) { end(utterance, false) }
    func speechSynthesizer(_: AVSpeechSynthesizer, willSpeakRangeOfSpeechString range: NSRange, utterance _: AVSpeechUtterance) { tell("word", range) }
}
