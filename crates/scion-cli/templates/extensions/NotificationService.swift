import UserNotifications

/// iOS starts this for a push that has an alert and `"mutable-content": 1`, also while the app is closed, and shows what
/// it hands over. It has about 30 seconds and much less memory than an app. If it fails, the push is shown as it was
/// sent, so that text has to be fit to be seen.
///
/// It adds the picture that the payload names beside `aps`: `"image": "https://..."`.
final class NotificationService: UNNotificationServiceExtension {
    private let lock = NSLock()
    private var deliver: ((UNNotificationContent) -> Void)?
    private var original: UNNotificationContent?
    private var download: URLSessionDownloadTask?

    override func didReceive(
        _ request: UNNotificationRequest,
        withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        deliver = contentHandler
        original = request.content
        guard let content = request.content.mutableCopy() as? UNMutableNotificationContent,
              let text = content.userInfo["image"] as? String, let url = URL(string: text), url.scheme == "https"
        else { return finish(with: request.content) }
        // Decrypt the text here if the server sends it encrypted.
        download = URLSession.shared.downloadTask(with: url) { [weak self] file, response, _ in
            if let file, let picture = Self.picture(file, response) {
                content.attachments = [picture]
            }
            self?.finish(with: content)
        }
        download?.resume()
    }

    /// iOS tells the kind of a picture by the end of its name, and takes the file away.
    private static func picture(_ file: URL, _ response: URLResponse?) -> UNNotificationAttachment? {
        let kinds = ["image/jpeg": "jpg", "image/png": "png", "image/gif": "gif", "image/heic": "heic"]
        guard let kind = response?.mimeType.flatMap({ kinds[$0] }) else { return nil }
        let named = file.deletingPathExtension().appendingPathExtension(kind)
        try? FileManager.default.moveItem(at: file, to: named)
        return try? UNNotificationAttachment(identifier: "image", url: named)
    }

    /// The time is up: the push goes out as it came.
    override func serviceExtensionTimeWillExpire() {
        download?.cancel()
        if let original {
            finish(with: original)
        }
    }

    private func finish(with content: UNNotificationContent) {
        lock.lock()
        let deliver = deliver
        self.deliver = nil
        lock.unlock()
        deliver?(content)
    }
}
