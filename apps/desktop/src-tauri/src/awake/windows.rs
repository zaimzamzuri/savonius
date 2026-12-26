//! Windows puts a computer to sleep that nobody touches, also in the middle of work: by its own documentation it does not
//! notice what the processor and the disks do. A program can ask it not to, and `powercfg /requests` lists who does and why.

#![allow(unsafe_code)]

use domain::brand::brand;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
};
use windows_sys::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows_sys::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};

/// As long as this lives, the computer does not fall asleep by itself. The screen may still go dark, and whoever closes the
/// lid or chooses sleep in the menu gets it.
pub struct Awake(OwnedHandle);

impl Awake {
    pub fn new() -> io::Result<Self> {
        let mut why: Vec<u16> = format!("{} is at work", brand().name).encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: why.as_mut_ptr() },
        };
        // SAFETY: the context and the text it points to live until the call is over.
        let handle = unsafe { PowerCreateRequest(&context) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was made just now, and nothing else closes it.
        let me = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
        // SAFETY: the handle is open.
        match unsafe { PowerSetRequest(me.0.as_raw_handle(), PowerRequestSystemRequired) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(me),
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: the handle is closed only after this.
        unsafe { PowerClearRequest(self.0.as_raw_handle(), PowerRequestSystemRequired) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows only tells administrators who keeps it awake, so this runs by name. GitHub does that for every change.
    #[test]
    #[ignore = "needs administrator rights"]
    fn windows_knows_who_keeps_it_awake_and_why() {
        let listed = || {
            let out = std::process::Command::new("powercfg").arg("/requests").output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            String::from_utf8_lossy(&out.stdout).contains(&format!("{} is at work", brand().name))
        };
        assert!(!listed());
        let awake = Awake::new().unwrap();
        assert!(listed());
        drop(awake);
        assert!(!listed());
    }
}
