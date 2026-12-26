//! API keys live where the operating system keeps passwords: in the Credential Manager of Windows, or in the keychain of a
//! Mac. The database only knows the entry's name.

use crate::{Error, Result};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(target_os = "macos")]
mod mac;

/// What this system calls the place.
pub const SAFE: &str = if cfg!(target_os = "macos") { "keychain" } else { "credential manager" };

pub trait SecretStore: Send + Sync {
    fn set(&self, name: &str, secret: &str) -> Result<()>;
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn delete(&self, name: &str) -> Result<()>;
}

/// For tests and the practice mode: forgotten when the program ends.
#[derive(Default)]
pub struct MemorySecrets {
    kept: Mutex<HashMap<String, String>>,
    closed: AtomicBool,
}

impl MemorySecrets {
    /// The names of everything that is kept.
    pub fn list(&self) -> Vec<String> {
        self.kept.lock().unwrap().keys().cloned().collect()
    }

    /// From now on nobody is let in, or everybody is again. A Mac does that when its user says no.
    pub fn close(&self, closed: bool) {
        self.closed.store(closed, Ordering::Relaxed);
    }

    fn open(&self) -> Result<MutexGuard<'_, HashMap<String, String>>> {
        if self.closed.load(Ordering::Relaxed) {
            return Err(Error::Secret("nobody is let in.".into()));
        }
        Ok(self.kept.lock().unwrap())
    }
}

impl SecretStore for MemorySecrets {
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        self.open()?.insert(name.into(), secret.into());
        Ok(())
    }
    fn get(&self, name: &str) -> Result<Option<String>> {
        Ok(self.open()?.get(name).cloned())
    }
    fn delete(&self, name: &str) -> Result<()> {
        self.open()?.remove(name);
        Ok(())
    }
}

/// The place for passwords of this system. `prefix` keeps the app's entries apart from everything else in it.
pub fn system_secrets(prefix: &str) -> Result<Arc<dyn SecretStore>> {
    #[cfg(windows)]
    return Ok(Arc::new(windows::Credentials { prefix: prefix.to_string() }));
    #[cfg(target_os = "macos")]
    if let Some(keychain) = keychain(prefix) {
        return Ok(Arc::new(keychain));
    }
    #[cfg(not(windows))]
    if cfg!(debug_assertions) {
        eprintln!("{prefix}: a debug build keeps keys only until it ends");
        Ok(Arc::new(MemorySecrets::default()))
    } else {
        Err(Error::Secret(format!("{prefix}: this system's place for passwords is not supported yet")))
    }
}

/// None: a debug build. Every build is another program to macOS, which would ask about the keys after each of them.
#[cfg(target_os = "macos")]
fn keychain(prefix: &str) -> Option<mac::Keychain> {
    (!cfg!(debug_assertions)).then(|| mac::Keychain::new(prefix, domain::brand::VERSION))
}

/// Whether the system will ask the user when the app reads its first key, so that the app can say why before that.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub fn system_will_ask(prefix: &str) -> bool {
    #[cfg(target_os = "macos")]
    return keychain(prefix).is_some_and(|k| k.will_ask());
    #[cfg(not(target_os = "macos"))]
    false
}

/// All keys as one text, for the version that is about to take the place of this one. None: it can read them by itself.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub fn keys_to_hand_over(prefix: &str) -> Result<Option<String>> {
    #[cfg(target_os = "macos")]
    if let Some(keychain) = keychain(prefix) {
        return Ok(Some(serde_json::to_string(&keychain.all()?)?));
    }
    Ok(None)
}

/// The other side of it: the version before this one has handed over its keys.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub fn take_over_keys(prefix: &str, text: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    if let Some(keychain) = keychain(prefix) {
        return keychain.take(&serde_json::from_str(text)?);
    }
    Ok(())
}

/// Removes everything the app ever kept there, also what no database knows any more. Returns how many entries there were.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_variables))]
pub fn forget_system_secrets(prefix: &str) -> Result<usize> {
    #[cfg(windows)]
    return windows::forget_all(prefix);
    #[cfg(target_os = "macos")]
    if let Some(keychain) = keychain(prefix) {
        return keychain.forget();
    }
    #[cfg(not(windows))]
    Ok(0)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree, CredReadW,
        CredWriteW,
    };

    pub struct Credentials {
        pub prefix: String,
    }

    impl Credentials {
        fn target(&self, name: &str) -> Vec<u16> {
            format!("{}/{name}", self.prefix).encode_utf16().chain([0]).collect()
        }
    }

    fn failed(what: &str, code: u32) -> Error {
        Error::Secret(format!("{what} failed: {}", std::io::Error::from_raw_os_error(code as i32)))
    }

    pub fn forget_all(prefix: &str) -> Result<usize> {
        let filter: Vec<u16> = format!("{prefix}/*").encode_utf16().chain([0]).collect();
        let (mut count, mut list) = (0u32, std::ptr::null_mut::<*mut CREDENTIALW>());
        // SAFETY: `filter` ends with a zero. The list and the names in it are only read before it is given back.
        unsafe {
            if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut list) == 0 {
                let code = GetLastError();
                return if code == ERROR_NOT_FOUND { Ok(0) } else { Err(failed("Finding the keys", code)) };
            }
            let mut worst = Ok(count as usize);
            for entry in std::slice::from_raw_parts(list, count as usize) {
                if CredDeleteW((**entry).TargetName, (**entry).Type, 0) == 0 {
                    worst = Err(failed("Removing a key", GetLastError()));
                }
            }
            CredFree(list.cast());
            worst
        }
    }

    impl SecretStore for Credentials {
        fn set(&self, name: &str, secret: &str) -> Result<()> {
            let mut target = self.target(name);
            let mut user: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let mut blob = secret.as_bytes().to_vec();
            let credential = CREDENTIALW {
                Flags: 0,
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                Comment: std::ptr::null_mut(),
                LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                // Stays on this computer; it does not roam with the user's profile.
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: std::ptr::null_mut(),
                UserName: user.as_mut_ptr(),
            };
            // SAFETY: every pointer above stays valid for the length of the call, and Windows copies what it needs.
            let ok = unsafe { CredWriteW(&credential, 0) };
            let code = if ok == 0 { unsafe { GetLastError() } } else { 0 };
            blob.fill(0);
            if ok == 0 { Err(failed("Saving the key", code)) } else { Ok(()) }
        }

        fn get(&self, name: &str) -> Result<Option<String>> {
            let target = self.target(name);
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: `target` ends with a zero, and `found` is only read when the call says it worked.
            unsafe {
                if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
                    let code = GetLastError();
                    return if code == ERROR_NOT_FOUND { Ok(None) } else { Err(failed("Reading the key", code)) };
                }
                let credential = &*found;
                let bytes = if credential.CredentialBlob.is_null() {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize)
                        .to_vec()
                };
                CredFree(found.cast());
                String::from_utf8(bytes).map(Some).map_err(|_| Error::Secret("the saved key is damaged".into()))
            }
        }

        fn delete(&self, name: &str) -> Result<()> {
            let target = self.target(name);
            // SAFETY: `target` ends with a zero.
            unsafe {
                if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) == 0 {
                    let code = GetLastError();
                    if code != ERROR_NOT_FOUND {
                        return Err(failed("Removing the key", code));
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn exercise(store: &dyn SecretStore) {
        assert_eq!(store.get("k").unwrap(), None);
        store.set("k", "first").unwrap();
        store.set("k", "sécond ✓").unwrap();
        assert_eq!(store.get("k").unwrap().as_deref(), Some("sécond ✓"));
        store.delete("k").unwrap();
        store.delete("k").unwrap();
        assert_eq!(store.get("k").unwrap(), None);
    }

    #[test]
    fn memory() {
        exercise(&MemorySecrets::default());
    }

    #[cfg(windows)]
    #[test]
    fn windows_credential_manager() {
        // A name of its own, so a real key can never be touched.
        exercise(&*system_secrets(&domain::ids::new_id("SavoniusTest")).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn everything_of_the_app_is_forgotten_and_nothing_else() {
        let own = domain::ids::new_id("SavoniusTest");
        let (mine, other) = (system_secrets(&own).unwrap(), system_secrets(&format!("{own}Other")).unwrap());
        assert_eq!(forget_system_secrets(&own).unwrap(), 0);
        mine.set("account:1", "one").unwrap();
        mine.set("account:2", "two").unwrap();
        other.set("account:1", "somebody else's").unwrap();
        let gone = forget_system_secrets(&own);
        let (left, kept) = (mine.get("account:1").unwrap(), other.get("account:1").unwrap());
        other.delete("account:1").unwrap();
        assert_eq!((gone.unwrap(), left, kept.as_deref()), (2, None, Some("somebody else's")));
    }
}
