//! Behind the window there are a few more that nobody sees: the libraries for the window and for the icon beside the clock
//! get their messages there. Somebody who closes this program from outside, such as `taskkill`, closes all of them, or the
//! first one they find. Without them the app would go on without a window, and nothing could open or end it any more.

#[cfg(windows)]
pub use here::protect;

/// How Windows knows the app's own window from the others.
#[cfg(windows)]
pub const OWN: &str = "The app's window";

#[cfg(not(windows))]
pub fn protect() {}

#[cfg(windows)]
#[allow(unsafe_code)]
mod here {
    use super::OWN;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW, PostMessageW, WM_CLOSE};
    use windows_sys::core::BOOL;

    /// Somebody wanted to close the app before it had a window.
    static EARLY: AtomicBool = AtomicBool::new(false);

    /// From now on, whoever closes one of them closes the app's window instead, as if they had clicked on its cross. This
    /// is about the windows that this thread has now, so it is called again when there are more. If somebody could not
    /// wait for the app's window, that one closes now.
    pub fn protect() {
        let (own, others): (Vec<HWND>, Vec<HWND>) = all().into_iter().partition(|w| is_own(*w));
        for window in others {
            // SAFETY: the window belongs to this thread, and `instead` needs nothing that could be gone one day.
            unsafe { SetWindowSubclass(window, Some(instead), 1, 0) };
        }
        if EARLY.swap(false, Ordering::Relaxed) {
            close(own);
        }
    }

    fn close(own: Vec<HWND>) {
        for window in own {
            // SAFETY: a message without anything in it. If the window is gone by now, nothing happens.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
    }

    unsafe extern "system" fn instead(
        window: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _which: usize,
        _data: usize,
    ) -> LRESULT {
        if message != WM_CLOSE {
            // SAFETY: Windows called this with these very values.
            return unsafe { DefSubclassProc(window, message, w, l) };
        }
        let own: Vec<HWND> = all().into_iter().filter(|w| is_own(*w)).collect();
        EARLY.store(own.is_empty(), Ordering::Relaxed);
        close(own);
        0
    }

    fn all() -> Vec<HWND> {
        unsafe extern "system" fn one(window: HWND, list: LPARAM) -> BOOL {
            // SAFETY: `list` is the one below, which nobody else uses before all windows were named.
            unsafe { &mut *(list as *mut Vec<HWND>) }.push(window);
            1
        }
        let mut list: Vec<HWND> = Vec::new();
        // SAFETY: Windows is done with `one` and with the list when this comes back.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(one), &raw mut list as LPARAM) };
        list
    }

    fn is_own(window: HWND) -> bool {
        let mut name = [0u16; 64];
        // SAFETY: there is room for as many letters as it says.
        let long = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..usize::try_from(long).unwrap_or(0)]) == OWN
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, IsWindow, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SendMessageW,
            WNDCLASSW, WS_POPUP,
        };

        #[test]
        fn closing_what_is_behind_the_window_closes_the_window() {
            let text = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let own = text(OWN);
            // SAFETY: both windows are made and used by this thread alone, every text ends with a zero, and zeros are a
            // valid beginning for both structures.
            unsafe {
                let mut kind: WNDCLASSW = std::mem::zeroed();
                kind.lpszClassName = own.as_ptr();
                kind.lpfnWndProc = Some(DefWindowProcW);
                assert_ne!(RegisterClassW(&kind), 0);
                let make = |class: &[u16]| {
                    let (class, none) = (class.as_ptr(), null_mut());
                    CreateWindowExW(0, class, null(), WS_POPUP, 0, 0, 0, 0, none, none, none, null())
                };
                let helper = make(&text("STATIC"));
                protect();
                SendMessageW(helper, WM_CLOSE, 0, 0);
                let own = make(&own);
                let mut message: MSG = std::mem::zeroed();
                let mut heard = || PeekMessageW(&mut message, own, WM_CLOSE, WM_CLOSE, PM_REMOVE) != 0;
                protect();
                assert!(heard() && !heard(), "somebody could not wait for the window");
                protect();
                assert!(!heard(), "that was once");
                SendMessageW(helper, WM_CLOSE, 0, 0);
                assert_ne!(IsWindow(helper), 0, "the helper is gone");
                assert!(heard() && !heard(), "the window has to hear it once");
                SendMessageW(own, WM_CLOSE, 0, 0);
                assert_eq!(IsWindow(own), 0, "the window itself closes as ever");
            }
        }
    }
}
