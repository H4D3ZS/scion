// iOS half of the `vision-ocr` plugin. `scion plugin add vision-ocr` writes it, and every Scion build of the app compiles it.
//
// Everything happens on the device. A line has its `text`, a `confidence` from 0 to 1, and where it is: `x`, `y`,
// `width` and `height` as parts of the picture's size, from its upper left corner.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
import Vision

@objc(ScionPluginVisionOcr)
public final class ScionPluginVisionOcr: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "recognize_text call path:text languages:text[] -> text:text lines:json[]": .does(recognize),
        "supported_languages call -> languages:text[]": .does { call in
            do {
                call.pass(["languages": try VNRecognizeTextRequest().supportedRecognitionLanguages()])
            } catch {
                call.fail("vision", error.localizedDescription)
            }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static func recognize(_ call: ScionCall) {
        guard let file = call.file("path"), FileManager.default.isReadableFile(atPath: file.path) else {
            return call.fail("no_file", "there is no picture at \(call.text("path") ?? "")")
        }
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        if let languages = call.args["languages"] as? [String], !languages.isEmpty { request.recognitionLanguages = languages }
        call.onStop { request.cancel() }
        do {
            // It works on this thread, which is not the main one, and returns when it is done.
            try VNImageRequestHandler(url: file).perform([request])
        } catch {
            return call.fail("vision", error.localizedDescription)
        }
        let lines: [[String: Any]] = (request.results ?? []).compactMap { found in
            guard let best = found.topCandidates(1).first else { return nil }
            // Vision measures from the lower left corner.
            let box = found.boundingBox
            return [
                "text": best.string, "confidence": Double(best.confidence),
                "x": box.minX, "y": 1 - box.maxY, "width": box.width, "height": box.height,
            ]
        }
        call.pass(["text": lines.compactMap { $0["text"] as? String }.joined(separator: "\n"), "lines": lines])
    }
}
