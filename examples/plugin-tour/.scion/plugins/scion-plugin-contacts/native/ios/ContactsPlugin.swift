// iOS half of the `contacts` plugin. `scion plugin add contacts` writes it, and every Scion build of the app compiles it.
//
// A contact has `id`, `given`, `family`, and the lists `phones` and `emails`. The picker needs no permission: the
// system shows it, and the app gets the one person that was chosen.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Contacts
import ContactsUI
import Foundation
import UIKit

@objc(ScionPluginContacts)
public final class ScionPluginContacts: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "list_contacts call limit:int -> contacts:json[]": .does { call in fetch(call, call.int("limit") ?? 0) { _ in } },
        "search_contacts call name:text -> contacts:json[]": .does { call in
            fetch(call, .max) { $0.predicate = CNContact.predicateForContacts(matchingName: call.text("name") ?? "") }
        },
        "create_contact call given:text family:text phone:text? email:text? -> id:text": .does(create),
        "delete_contact call id:text -> nothing": .does(delete),
        "pick_contact call -> contact:json": .does { call in DispatchQueue.main.async { pick(call) } },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [
        "contacts": (
            status: .does { call in call.pass(["status": status()]) },
            request: .does { call in
                CNContactStore().requestAccess(for: .contacts) { _, _ in call.pass(["status": status()]) }
            }
        ),
    ]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]

    private static let keys = [CNContactIdentifierKey, CNContactGivenNameKey, CNContactFamilyNameKey, CNContactPhoneNumbersKey, CNContactEmailAddressesKey] as [CNKeyDescriptor]

    private static func status() -> String {
        let status = CNContactStore.authorizationStatus(for: .contacts)
        if #available(iOS 18.0, *), status == .limited { return "limited" }
        switch status {
        case .authorized: return "granted"
        case .restricted: return "restricted"
        case .notDetermined: return "not_asked"
        default: return "denied"
        }
    }

    /// Whether the app may, or the end of the call.
    private static func mayUse(_ call: ScionCall) -> Bool {
        let status = status()
        if status == "granted" || status == "limited" { return true }
        call.blocked("permission", "the app may not use the contacts: \(status)")
        return false
    }

    private static func json(_ contact: CNContact) -> [String: Any] {
        [
            "id": contact.identifier, "given": contact.givenName, "family": contact.familyName,
            "phones": contact.phoneNumbers.map(\.value.stringValue), "emails": contact.emailAddresses.map { $0.value as String },
        ]
    }

    private static func fetch(_ call: ScionCall, _ limit: Int, _ narrow: (CNContactFetchRequest) -> Void) {
        guard mayUse(call) else { return }
        let request = CNContactFetchRequest(keysToFetch: keys)
        request.sortOrder = .userDefault
        narrow(request)
        var found: [[String: Any]] = []
        do {
            if limit > 0 {
                try CNContactStore().enumerateContacts(with: request) { contact, stop in
                    found.append(json(contact))
                    if found.count >= limit { stop.pointee = true }
                }
            }
            call.pass(["contacts": found])
        } catch {
            call.fail("contacts", error.localizedDescription)
        }
    }

    private static func create(_ call: ScionCall) {
        guard mayUse(call) else { return }
        let contact = CNMutableContact()
        contact.givenName = call.text("given") ?? ""
        contact.familyName = call.text("family") ?? ""
        if let phone = call.text("phone") { contact.phoneNumbers = [CNLabeledValue(label: CNLabelPhoneNumberMain, value: CNPhoneNumber(stringValue: phone))] }
        if let email = call.text("email") { contact.emailAddresses = [CNLabeledValue(label: CNLabelHome, value: email as NSString)] }
        let request = CNSaveRequest()
        request.add(contact, toContainerWithIdentifier: nil)
        do {
            try CNContactStore().execute(request)
            call.pass(["id": contact.identifier])
        } catch {
            call.fail("contacts", error.localizedDescription)
        }
    }

    private static func delete(_ call: ScionCall) {
        guard mayUse(call) else { return }
        do {
            // iOS shows the cards of one person from several accounts as one, and whoever deletes that deletes all of them. Only the
            // card of this id goes: one that was made here can be linked to somebody who was there before.
            let id = call.text("id") ?? ""
            let one = CNContactFetchRequest(keysToFetch: [CNContactIdentifierKey as CNKeyDescriptor])
            one.predicate = CNContact.predicateForContacts(withIdentifiers: [id])
            one.unifyResults = false
            var card: CNMutableContact?
            try CNContactStore().enumerateContacts(with: one) { contact, _ in
                if contact.identifier == id { card = contact.mutableCopy() as? CNMutableContact }
            }
            guard let card else { return call.fail("not_found", "there is no such contact") }
            let request = CNSaveRequest()
            request.delete(card)
            try CNContactStore().execute(request)
            call.pass()
        } catch let error as CNError where error.code == .recordDoesNotExist {
            call.fail("not_found", "there is no such contact")
        } catch {
            call.fail("contacts", error.localizedDescription)
        }
    }

    private static func pick(_ call: ScionCall) {
        guard let top = ScionCall.topViewController() else { return call.blocked("no_window", "there is no window to show the picker over") }
        let picker = CNContactPickerViewController()
        let answer = Picked(call)
        picker.delegate = answer
        call.onStop { DispatchQueue.main.async { picker.dismiss(animated: true) } }
        top.present(picker, animated: true)
    }

    private final class Picked: NSObject, CNContactPickerDelegate {
        private let call: ScionCall
        /// The picker does not keep its delegate.
        private var kept: Picked?

        init(_ call: ScionCall) {
            self.call = call
            super.init()
            kept = self
        }

        func contactPicker(_: CNContactPickerViewController, didSelect contact: CNContact) {
            call.pass(["contact": json(contact)])
            kept = nil
        }

        func contactPickerDidCancel(_: CNContactPickerViewController) {
            call.notExecuted("cancelled", "nobody was chosen")
            kept = nil
        }
    }
}
