// iOS half of the `image-editor` plugin. `scion plugin add image-editor` writes it, and every Scion build of the app compiles it.
//
// Each call reads a picture and writes a new one into the app's cache, the way it is seen: a photo
// that a camera marked as turned is turned first. Sizes and places are in pixels, from the upper left corner. A
// picture with transparent parts becomes a PNG, another a JPEG.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import CoreImage
import Foundation
import UIKit

@objc(ScionPluginImageEditor)
public final class ScionPluginImageEditor: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "crop call path:text x:int y:int width:int height:int -> path:text width:int height:int": .does { call in
            guard let picture = open(call) else { return }
            let part = CGRect(x: call.int("x") ?? 0, y: call.int("y") ?? 0, width: call.int("width") ?? 0, height: call.int("height") ?? 0)
            guard part.width > 0, part.height > 0, CGRect(origin: .zero, size: picture.size).contains(part) else {
                return call.fail("outside", "the picture has \(Int(picture.size.width)) x \(Int(picture.size.height)) pixels, and the part is not in it")
            }
            draw(call, picture, part.size) { _ in picture.draw(at: CGPoint(x: -part.minX, y: -part.minY)) }
        },
        "resize call path:text width:int height:int -> path:text width:int height:int": .does { call in
            guard let picture = open(call) else { return }
            let size = CGSize(width: call.int("width") ?? 0, height: call.int("height") ?? 0)
            guard size.width > 0, size.height > 0, size.width * size.height <= 100_000_000 else {
                return call.fail("size", "a picture has between 1 and 100 million pixels")
            }
            draw(call, picture, size) { _ in picture.draw(in: CGRect(origin: .zero, size: size)) }
        },
        "rotate call path:text quarter_turns:int -> path:text width:int height:int": .does { call in
            guard let picture = open(call) else { return }
            let turns = ((call.int("quarter_turns") ?? 0) % 4 + 4) % 4
            let size = turns % 2 == 0 ? picture.size : CGSize(width: picture.size.height, height: picture.size.width)
            draw(call, picture, size) { context in
                context.translateBy(x: size.width / 2, y: size.height / 2)
                context.rotate(by: CGFloat(turns) * .pi / 2)
                picture.draw(at: CGPoint(x: -picture.size.width / 2, y: -picture.size.height / 2))
            }
        },
        "apply_filter call path:text filter:text amount:float -> path:text width:int height:int": .does(filter),
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    /// The picture of a call as it is seen, one point for one pixel, or the end of the call.
    private static func open(_ call: ScionCall) -> UIImage? {
        guard let file = call.file("path"), let data = try? Data(contentsOf: file), let picture = UIImage(data: data, scale: 1) else {
            call.fail("no_picture", "there is no picture at \(call.text("path") ?? "")")
            return nil
        }
        return picture
    }

    private static func draw(_ call: ScionCall, _ from: UIImage, _ size: CGSize, _ body: (CGContext) -> Void) {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = !hasAlpha(from)
        save(call, UIGraphicsImageRenderer(size: size, format: format).image { body($0.cgContext) }, opaque: format.opaque)
    }

    private static func hasAlpha(_ picture: UIImage) -> Bool {
        switch picture.cgImage?.alphaInfo {
        case .first, .last, .premultipliedFirst, .premultipliedLast: return true
        default: return false
        }
    }

    private static func save(_ call: ScionCall, _ picture: UIImage, opaque: Bool) {
        guard let data = opaque ? picture.jpegData(compressionQuality: 0.92) : picture.pngData(), !data.isEmpty else {
            return call.fail("not_written", "iOS could not write the picture")
        }
        // A sign-out deletes this folder. Elsewhere the picture would stay for whoever comes next.
        let folder = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("scion-taken")
        let file = folder.appendingPathComponent("\(UUID().uuidString).\(opaque ? "jpg" : "png")")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try data.write(to: file)
        } catch {
            return call.fail("not_written", error.localizedDescription)
        }
        // Nobody waits any more, for example after a sign-out: then it runs at once.
        call.onStop { try? FileManager.default.removeItem(at: file) }
        call.pass(["path": file.path, "width": Int(picture.size.width), "height": Int(picture.size.height)])
    }

    /// The same five on both phones. `amount` is 1 for the whole effect and for a picture that stays as it is.
    private static func filter(_ call: ScionCall) {
        guard let picture = open(call) else { return }
        let name = call.text("filter") ?? "", amount = call.double("amount") ?? 1
        // Upright first: the filter sees the pixels and not the mark.
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let upright = UIGraphicsImageRenderer(size: picture.size, format: format).image { _ in picture.draw(at: .zero) }
        guard let source = upright.cgImage.map(CIImage.init(cgImage:)) else { return call.fail("no_picture", "it cannot be read") }
        let made: CIImage
        switch name {
        case "grayscale": made = source.applyingFilter("CIColorControls", parameters: [kCIInputSaturationKey: 1 - amount])
        case "sepia": made = source.applyingFilter("CISepiaTone", parameters: [kCIInputIntensityKey: amount])
        case "invert": made = source.applyingFilter("CIColorInvert")
        case "brightness": made = source.applyingFilter("CIColorControls", parameters: [kCIInputBrightnessKey: amount - 1])
        case "contrast": made = source.applyingFilter("CIColorControls", parameters: [kCIInputContrastKey: amount])
        default: return call.unsupported("no_filter", "the filters are grayscale, sepia, invert, brightness and contrast, and not \(name)")
        }
        guard let image = CIContext().createCGImage(made, from: source.extent) else { return call.fail("not_drawn", "Core Image drew nothing") }
        save(call, UIImage(cgImage: image, scale: 1, orientation: .up), opaque: !hasAlpha(picture))
    }
}
