// iOS half of the `passkeys` plugin. `scion plugin add passkeys` writes it, and every Scion build of the app compiles it.
//
// The options and the answers are the JSON of the WebAuthn standard (`PublicKeyCredentialCreationOptions`,
// `PublicKeyCredentialRequestOptions` and `PublicKeyCredential`, bytes as base64url), which is what servers speak and
// what Android takes. The system asks the person, and it asks only for an app that the domain names in its
// `apple-app-site-association` and that has the domain in its entitlements.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import AuthenticationServices
import Foundation
import UIKit

@objc(ScionPluginPasskeys)
public final class ScionPluginPasskeys: NSObject {
    static let methods: [String: Work<ScionCall>] = {
        var register = Work<ScionCall>.missing("needs iOS 16"), authenticate = Work<ScionCall>.missing("needs iOS 16")
        if #available(iOS 16.0, *) {
            register = .does(ScionPluginPasskeys.register)
            authenticate = .does(ScionPluginPasskeys.authenticate)
        }
        return [
            "register call options:json -> credential:json": register,
            "authenticate call options:json -> credential:json": authenticate,
        ]
    }()

    @available(iOS 16.0, *)
    private static func register(_ call: ScionCall) {
        let options = call.args["options"] as? [String: Any] ?? [:]
        let site = options["rp"] as? [String: Any], user = options["user"] as? [String: Any]
        guard let domain = site?["id"] as? String, let challenge = bytes(options["challenge"]), let id = bytes(user?["id"]), let name = user?["name"] as? String else {
            return call.fail("options", "they need rp.id, challenge, user.id and user.name")
        }
        let provider = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: domain)
        Asking.start(call, provider.createCredentialRegistrationRequest(challenge: challenge, name: name, userID: id))
    }

    @available(iOS 16.0, *)
    private static func authenticate(_ call: ScionCall) {
        let options = call.args["options"] as? [String: Any] ?? [:]
        guard let domain = options["rpId"] as? String, let challenge = bytes(options["challenge"]) else {
            return call.fail("options", "they need rpId and challenge")
        }
        let request = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: domain).createCredentialAssertionRequest(challenge: challenge)
        let allowed = options["allowCredentials"] as? [[String: Any]] ?? []
        request.allowedCredentials = allowed.compactMap { bytes($0["id"]).map(ASAuthorizationPlatformPublicKeyCredentialDescriptor.init(credentialID:)) }
        Asking.start(call, request)
    }

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static func bytes(_ value: Any?) -> Data? {
        guard var text = value as? String else { return nil }
        text = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        return Data(base64Encoded: text + String(repeating: "=", count: (4 - text.count % 4) % 4))
    }
}

private func text(_ data: Data?) -> String {
    (data ?? Data()).base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
}

/// One question to the person. It keeps itself until it is answered: the controller does not.
@available(iOS 16.0, *)
private final class Asking: NSObject, ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding {
    private let call: ScionCall
    private let window: UIWindow
    private var kept: Asking?

    static func start(_ call: ScionCall, _ request: ASAuthorizationRequest) {
        guard let window = ScionCall.topViewController()?.view.window else { return call.blocked("no_window", "there is no window to ask over") }
        let asking = Asking(call, window)
        let controller = ASAuthorizationController(authorizationRequests: [request])
        controller.delegate = asking
        controller.presentationContextProvider = asking
        call.onStop { DispatchQueue.main.async { controller.cancel() } }
        controller.performRequests()
    }

    private init(_ call: ScionCall, _ window: UIWindow) {
        self.call = call
        self.window = window
        super.init()
        kept = self
    }

    func presentationAnchor(for _: ASAuthorizationController) -> ASPresentationAnchor { window }

    func authorizationController(controller _: ASAuthorizationController, didCompleteWithAuthorization authorization: ASAuthorization) {
        defer { kept = nil }
        var response: [String: Any] = [:]
        let id: Data
        switch authorization.credential {
        case let made as ASAuthorizationPlatformPublicKeyCredentialRegistration:
            id = made.credentialID
            response = ["clientDataJSON": text(made.rawClientDataJSON), "attestationObject": text(made.rawAttestationObject)]
        case let used as ASAuthorizationPlatformPublicKeyCredentialAssertion:
            id = used.credentialID
            response = [
                "clientDataJSON": text(used.rawClientDataJSON), "authenticatorData": text(used.rawAuthenticatorData),
                "signature": text(used.signature), "userHandle": text(used.userID),
            ]
        default:
            return call.inconclusive("unknown_credential", "the system answered with something that is no passkey")
        }
        call.pass(["credential": ["id": text(id), "rawId": text(id), "type": "public-key", "authenticatorAttachment": "platform", "response": response, "clientExtensionResults": [:] as [String: Any]] as [String: Any]])
    }

    func authorizationController(controller _: ASAuthorizationController, didCompleteWithError error: Error) {
        defer { kept = nil }
        switch (error as? ASAuthorizationError)?.code {
        case .canceled: call.notExecuted("cancelled", error.localizedDescription)
        // What the system says when the app and the domain do not name each other.
        case .failed: call.blocked("not_associated", error.localizedDescription)
        case .notHandled, .notInteractive: call.notExecuted("not_handled", error.localizedDescription)
        default: call.fail("passkey", error.localizedDescription)
        }
    }
}
