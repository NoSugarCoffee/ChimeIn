use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::*;
use std::ptr::{null, null_mut, NonNull};

enum Action<'a> {
    Get,
    Set(&'a str),
}
fn item(account: &str, action: Action<'_>, keychain: Option<&CFType>) -> Option<String> {
    if account.is_empty() {
        return None;
    }
    let service = CFString::from_str("com.chimein.macos.byok");
    let name = CFString::from_str(account);
    let mut keys = unsafe { vec![kSecClass, kSecAttrService, kSecAttrAccount] };
    let mut values: Vec<&CFType> = vec![unsafe { kSecClassGenericPassword }, &service, &name];
    let list = keychain.map(|chain| objc2_core_foundation::CFArray::from_objects(&[chain]));
    if let Some(list) = &list {
        keys.push(unsafe { kSecMatchSearchList });
        values.push(list);
    }
    match action {
        Action::Get => {
            keys.extend(unsafe { [kSecReturnData, kSecMatchLimit] });
            values.extend([&**CFBoolean::new(true), unsafe { kSecMatchLimitOne }]);
            let query = CFDictionary::from_slices(&keys, &values);
            let mut raw = null();
            if unsafe { SecItemCopyMatching(query.as_opaque(), &mut raw) } != 0 {
                return None;
            }
            let result = unsafe { CFRetained::from_raw(NonNull::new(raw.cast_mut())?) };
            return String::from_utf8(result.downcast_ref::<CFData>()?.to_vec()).ok();
        }
        Action::Set(secret) => {
            let data = CFData::from_bytes(secret.as_bytes());
            let existing = CFDictionary::from_slices(&keys, &values);
            let update = CFDictionary::from_slices(&[unsafe { kSecValueData }], &[&*data]);
            let status = unsafe { SecItemUpdate(existing.as_opaque(), update.as_opaque()) };
            if status == errSecItemNotFound {
                if let Some(chain) = keychain {
                    keys.pop();
                    values.pop();
                    keys.push(unsafe { kSecUseKeychain });
                    values.push(chain);
                }
                keys.extend(unsafe { [kSecValueData, kSecAttrAccessible] });
                values.push(&data);
                values.push(unsafe { kSecAttrAccessibleWhenUnlocked });
                let add = CFDictionary::from_slices(&keys, &values);
                if unsafe { SecItemAdd(add.as_opaque(), null_mut()) } != 0 {
                    return None;
                }
            } else if status != 0 {
                return None;
            }
        }
    }
    Some(String::new())
}

fn delete_item(account: &str, keychain: Option<&CFType>) -> Result<(), i32> {
    if account.is_empty() {
        return Err(errSecParam);
    }
    let service = CFString::from_str("com.chimein.macos.byok");
    let name = CFString::from_str(account);
    let mut keys = unsafe { vec![kSecClass, kSecAttrService, kSecAttrAccount] };
    let mut values: Vec<&CFType> = vec![unsafe { kSecClassGenericPassword }, &service, &name];
    let list = keychain.map(|chain| objc2_core_foundation::CFArray::from_objects(&[chain]));
    if let Some(list) = &list {
        keys.push(unsafe { kSecMatchSearchList });
        values.push(list);
    }
    let query = CFDictionary::from_slices(&keys, &values);
    let status = unsafe { SecItemDelete(query.as_opaque()) };
    if status == 0 || status == errSecItemNotFound {
        Ok(())
    } else {
        Err(status)
    }
}

pub fn get(account: &str) -> Option<String> {
    item(account, Action::Get, None)
}
pub fn set(account: &str, secret: &str) -> bool {
    item(account, Action::Set(secret), None).is_some()
}
pub fn delete(account: &str) -> Result<(), i32> {
    delete_item(account, None)
}

#[test]
#[allow(deprecated)]
fn isolated_keychain_roundtrip() {
    use std::ffi::CString;
    struct Temporary(CFRetained<SecKeychain>);
    impl Drop for Temporary {
        fn drop(&mut self) {
            unsafe {
                SecKeychainDelete(Some(&self.0));
            }
        }
    }
    // Empty account must return a real Keychain error instead of silently succeeding
    assert_eq!(delete_item("", None), Err(errSecParam));

    let id = objc2_foundation::NSUUID::UUID().UUIDString().to_string();
    let path = std::env::temp_dir().join(format!("chimein-{id}.keychain"));
    let path = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    let mut raw = null_mut();
    let result = unsafe {
        SecKeychain::create(
            NonNull::new(path.as_ptr().cast_mut()).unwrap(),
            id.len() as _,
            id.as_ptr().cast(),
            false,
            None,
            NonNull::from(&mut raw),
        )
    };
    assert_eq!(result, 0);
    let temp = Temporary(unsafe { CFRetained::from_raw(NonNull::new(raw).unwrap()) });
    let chain = Some(&**temp.0);
    for secret in ["isolated-test", "second-test"] {
        assert!(item(&id, Action::Set(secret), chain).is_some());
        assert_eq!(item(&id, Action::Get, chain).as_deref(), Some(secret));
    }
    assert_eq!(delete_item(&id, chain), Ok(()));
    assert_eq!(item(&id, Action::Get, chain), None);
    // Deleting an already-absent item (errSecItemNotFound) is idempotent Ok(())
    assert_eq!(delete_item(&id, chain), Ok(()));
}
