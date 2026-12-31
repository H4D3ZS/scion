import UIKit
import UniformTypeIdentifiers

/// The app in the share sheet of others. It keeps what was shared in the App Group and says so; the app finds it with
/// `app_group::received()` when it is opened next. Apple lets a share extension open no app.
///
/// It gets much less memory than an app, so files are copied and never read.
@objc(ShareViewController)
final class ShareViewController: UIViewController {
    private struct Item: Encodable {
        var text: String?
        var url: String?
        var files: [String] = []
    }

    private let said = UILabel()

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        said.text = NSLocalizedString("Saving…", comment: "")
        said.font = .preferredFont(forTextStyle: .headline)
        said.adjustsFontForContentSizeCategory = true
        said.textAlignment = .center
        said.numberOfLines = 0
        said.frame = view.bounds.insetBy(dx: 24, dy: 24)
        said.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(said)
        Task { await save() }
    }

    @MainActor private func save() async {
        do {
            try await keep()
            said.text = NSLocalizedString("Saved. Open the app to go on.", comment: "")
        } catch {
            said.text = NSLocalizedString("This could not be saved.", comment: "")
        }
        UIAccessibility.post(notification: .announcement, argument: said.text)
        try? await Task.sleep(nanoseconds: 900_000_000)
        extensionContext?.completeRequest(returningItems: nil)
    }

    private func keep() async throws {
        guard let shared = ScionShared.directory else { throw CocoaError(.fileNoSuchFile) }
        let name = UUID().uuidString
        let inbox = shared.appendingPathComponent("received", isDirectory: true)
        // Under another name until it is whole: the app may look at any moment.
        let fresh = inbox.appendingPathComponent(".\(name)", isDirectory: true)
        try FileManager.default.createDirectory(at: fresh, withIntermediateDirectories: true)
        // Not once it is whole: then it has another name.
        defer { try? FileManager.default.removeItem(at: fresh) }
        var item = Item()
        let shareds = (extensionContext?.inputItems as? [NSExtensionItem] ?? []).flatMap { $0.attachments ?? [] }
        for (number, provider) in shareds.enumerated() {
            if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
               !provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier),
               let url = try await provider.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL {
                item.url = url.absoluteString
            } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                      let text = try await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier) as? String {
                item.text = text
            } else if let type = provider.registeredTypeIdentifiers.first {
                item.files.append(try await copy(provider, type, into: fresh, number))
            }
        }
        try JSONEncoder().encode(item).write(to: fresh.appendingPathComponent("item.json"))
        try FileManager.default.moveItem(at: fresh, to: inbox.appendingPathComponent(name, isDirectory: true))
    }

    private func copy(_ provider: NSItemProvider, _ type: String, into folder: URL, _ number: Int) async throws -> String {
        try await withCheckedThrowingContinuation { done in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type) { file, error in
                do {
                    guard let file else { throw error ?? CocoaError(.fileReadUnknown) }
                    // The file is gone when this returns.
                    let name = "\(number)-\(file.lastPathComponent)"
                    try FileManager.default.copyItem(at: file, to: folder.appendingPathComponent(name))
                    done.resume(returning: name)
                } catch {
                    done.resume(throwing: error)
                }
            }
        }
    }
}
