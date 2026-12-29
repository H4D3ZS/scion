//! `SecureStorage` on the iOS Keychain (`Security.framework`): one generic-password item per key
//! under the service `scion`, readable after the first unlock, so that a background task can read it.
//! An item says itself whether an encrypted backup takes it to another device: `set` stores one that
//! stays, `set_moving` one that goes. Installed as the process backend by the app bootstrap, so
//! `scion_platform::secure::open()` returns it.

use std::ptr::NonNull;

use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType, kCFBooleanTrue};
use scion_platform::{PlatformError, SecureStorage};

/// `OSStatus` of Security.framework calls.
type OSStatus = i32;
const ERR_SEC_SUCCESS: OSStatus = 0;
const ERR_SEC_ITEM_NOT_FOUND: OSStatus = -25300;
const ERR_SEC_DUPLICATE_ITEM: OSStatus = -25299;
/// The device was restarted and not unlocked since.
const ERR_SEC_INTERACTION_NOT_ALLOWED: OSStatus = -25308;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: &'static CFString;
    static kSecClassGenericPassword: &'static CFString;
    static kSecAttrService: &'static CFString;
    static kSecAttrAccount: &'static CFString;
    static kSecValueData: &'static CFString;
    static kSecReturnData: &'static CFString;
    static kSecMatchLimit: &'static CFString;
    static kSecMatchLimitOne: &'static CFString;
    static kSecAttrAccessible: &'static CFString;
    static kSecAttrAccessibleAfterFirstUnlock: &'static CFString;
    static kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly: &'static CFString;

    fn SecItemAdd(attributes: &Attributes, result: *mut *const CFType) -> OSStatus;
    fn SecItemCopyMatching(query: &Attributes, result: *mut *const CFType) -> OSStatus;
    fn SecItemUpdate(query: &Attributes, attributes_to_update: &Attributes) -> OSStatus;
    fn SecItemDelete(query: &Attributes) -> OSStatus;
}

/// A Security.framework attribute / query dictionary.
type Attributes = CFDictionary<CFString, CFType>;

/// The Keychain service every Scion item is filed under.
const SERVICE: &str = "scion";

/// Keychain-backed [`SecureStorage`].
#[derive(Clone, Copy, Debug, Default)]
pub struct KeychainStorage;

impl KeychainStorage {
    /// Installs the Keychain as the process's `SecureStorage` backend.
    pub(crate) fn install() {
        scion_platform::secure::install(|| Box::new(KeychainStorage));
    }
}

fn status_error(what: &str, status: OSStatus) -> PlatformError {
    if status == ERR_SEC_INTERACTION_NOT_ALLOWED {
        return PlatformError::Unavailable("the device was not unlocked since it was restarted".to_string());
    }
    PlatformError::System(format!("Keychain {what} failed: OSStatus {status}"))
}

/// A query selecting the item stored under `key`.
fn query(key: &str) -> CFRetained<Attributes> {
    let service = CFString::from_str(SERVICE);
    let account = CFString::from_str(key);
    // SAFETY: the `kSec*` constants are immutable Security.framework statics.
    unsafe {
        let keys: [&CFString; 3] = [kSecClass, kSecAttrService, kSecAttrAccount];
        let values: [&CFType; 3] = [kSecClassGenericPassword.as_ref(), service.as_ref(), account.as_ref()];
        Attributes::from_slices(&keys, &values)
    }
}

/// Stores `value` under `key`, with the accessibility class that says where it may go. An item that is there
/// takes the new class as well.
fn store(key: &str, value: &[u8], accessible: &CFString) -> Result<(), PlatformError> {
    let data = CFData::from_bytes(value);
    // SAFETY: valid dictionaries built from live CF objects; the constants are statics.
    unsafe {
        let update_keys: [&CFString; 2] = [kSecValueData, kSecAttrAccessible];
        let update_values: [&CFType; 2] = [data.as_ref(), accessible.as_ref()];
        let update = Attributes::from_slices(&update_keys, &update_values);
        match SecItemUpdate(&query(key), &update) {
            ERR_SEC_SUCCESS => return Ok(()),
            ERR_SEC_ITEM_NOT_FOUND => {}
            status => return Err(status_error("update", status)),
        }
        let service = CFString::from_str(SERVICE);
        let account = CFString::from_str(key);
        let keys: [&CFString; 5] = [kSecClass, kSecAttrService, kSecAttrAccount, kSecValueData, kSecAttrAccessible];
        let values: [&CFType; 5] = [
            kSecClassGenericPassword.as_ref(),
            service.as_ref(),
            account.as_ref(),
            data.as_ref(),
            accessible.as_ref(),
        ];
        let attributes = Attributes::from_slices(&keys, &values);
        match SecItemAdd(&attributes, std::ptr::null_mut()) {
            ERR_SEC_SUCCESS => Ok(()),
            // Another thread added the item since the update looked for it. It holds that thread's value.
            ERR_SEC_DUPLICATE_ITEM => match SecItemUpdate(&query(key), &update) {
                ERR_SEC_SUCCESS => Ok(()),
                status => Err(status_error("update", status)),
            },
            status => Err(status_error("add", status)),
        }
    }
}

impl SecureStorage for KeychainStorage {
    type Error = PlatformError;

    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        // SAFETY: an immutable Security.framework static.
        store(key, value, unsafe { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly })
    }

    fn set_moving(&mut self, key: &str, value: &[u8]) -> Option<Result<(), Self::Error>> {
        // SAFETY: as above.
        Some(store(key, value, unsafe { kSecAttrAccessibleAfterFirstUnlock }))
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        let service = CFString::from_str(SERVICE);
        let account = CFString::from_str(key);
        // SAFETY: a valid query; `SecItemCopyMatching` hands back a +1 `CFData` we take ownership of.
        unsafe {
            let yes: &CFBoolean = kCFBooleanTrue.expect("kCFBooleanTrue");
            let keys: [&CFString; 5] = [kSecClass, kSecAttrService, kSecAttrAccount, kSecReturnData, kSecMatchLimit];
            let values: [&CFType; 5] = [
                kSecClassGenericPassword.as_ref(),
                service.as_ref(),
                account.as_ref(),
                yes.as_ref(),
                kSecMatchLimitOne.as_ref(),
            ];
            let query = Attributes::from_slices(&keys, &values);
            let mut result: *const CFType = std::ptr::null();
            match SecItemCopyMatching(&query, &mut result) {
                ERR_SEC_SUCCESS => {
                    let Some(ptr) = NonNull::new(result.cast_mut()) else { return Ok(None) };
                    let value: CFRetained<CFType> = CFRetained::from_raw(ptr);
                    match value.downcast::<CFData>() {
                        Ok(data) => Ok(Some(data.to_vec())),
                        Err(_) => Err(PlatformError::System("Keychain returned a non-data item".to_string())),
                    }
                }
                ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                status => Err(status_error("read", status)),
            }
        }
    }

    fn delete(&mut self, key: &str) -> Result<(), Self::Error> {
        // SAFETY: a valid query dictionary.
        match unsafe { SecItemDelete(&query(key)) } {
            ERR_SEC_SUCCESS | ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            status => Err(status_error("delete", status)),
        }
    }
}

