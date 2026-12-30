// iOS half of the `pdf-kit` plugin. `scion plugin add pdf-kit` writes it, and every Scion build of the app compiles it.
//
// A page is counted from 0. The parameters of the `document` view are a JSON object with `path`, and `page` if it
// should open somewhere else than at the beginning.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
import PDFKit

@objc(ScionPluginPdfKit)
public final class ScionPluginPdfKit: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "page_count call path:text -> pages:int": .does { call in
            if let document = open(call) { call.pass(["pages": document.pageCount]) }
        },
        "page_text call path:text page:int -> text:text": .does { call in
            read(call) { page in call.pass(["text": page.string ?? ""]) }
        },
        "render_page call path:text page:int width:int -> png:bytes width:int height:int": .does { call in read(call) { page in render(call, page) } },
        "watch_document stream -> page:int pages:int": .does { call in
            let changed = NotificationCenter.default.addObserver(forName: .PDFViewPageChanged, object: nil, queue: .main) { note in
                guard let view = note.object as? PDFView, let document = view.document, let page = view.currentPage else { return }
                call.event(["page": document.index(for: page), "pages": document.pageCount])
            }
            call.onStop {
                NotificationCenter.default.removeObserver(changed)
                call.pass()
            }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [
        "document": ScionView(
            make: { params in
                let view = PDFView()
                view.autoScales = true
                show(params, in: view)
                return view
            },
            update: { view, params in (view as? PDFView).map { show(params, in: $0) } }
        ),
    ]

    private static func show(_ params: String, in view: PDFView) {
        let params = (try? JSONSerialization.jsonObject(with: Data(params.utf8))) as? [String: Any] ?? [:]
        let path = params["path"] as? String ?? ""
        let file = path.hasPrefix("file://") ? URL(string: path) : URL(fileURLWithPath: path)
        if view.document?.documentURL != file { view.document = file.flatMap(PDFDocument.init(url:)) }
        if let page = params["page"] as? Int, let page = view.document?.page(at: page) { view.go(to: page) }
    }

    /// The document of a call, or the end of the call.
    private static func open(_ call: ScionCall) -> PDFDocument? {
        guard let document = call.file("path").flatMap(PDFDocument.init(url:)) else {
            call.fail("no_document", "there is no PDF at \(call.text("path") ?? "")")
            return nil
        }
        if document.isLocked {
            call.blocked("locked", "the document has a password")
            return nil
        }
        return document
    }

    /// Runs `use` with the page of a call. The page does not keep its document, and PDFKit does not support drawing one without it.
    private static func read(_ call: ScionCall, _ use: (PDFPage) -> Void) {
        guard let document = open(call) else { return }
        let index = call.int("page") ?? 0
        guard index >= 0, index < document.pageCount, let page = document.page(at: index) else {
            return call.fail("no_page", "the document has \(document.pageCount) pages, and none at \(index)")
        }
        withExtendedLifetime(document) { use(page) }
    }

    private static func render(_ call: ScionCall, _ page: PDFPage) {
        let box = page.bounds(for: .cropBox)
        // A page on its side is drawn upright.
        let size = page.rotation % 180 == 0 ? box.size : CGSize(width: box.height, height: box.width)
        let width = min(max(call.int("width") ?? 0, 1), 8_192)
        let height = max(Int((CGFloat(width) * size.height / max(size.width, 1)).rounded()), 1)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let png = UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format).pngData { context in
            UIColor.white.setFill()
            context.fill(CGRect(x: 0, y: 0, width: width, height: height))
            context.cgContext.translateBy(x: 0, y: CGFloat(height))
            context.cgContext.scaleBy(x: CGFloat(width) / size.width, y: -CGFloat(height) / size.height)
            page.draw(with: .cropBox, to: context.cgContext)
        }
        call.pass(["png": png.base64EncodedString(), "width": width, "height": height])
    }
}
