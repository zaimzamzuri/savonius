//! The part of Windows in it: its question to the user, the pipe between the two programs, and who has which rights.

#![allow(unsafe_code)]

use super::{Helper, PATIENCE, WORD, serve};
use crate::path::plain;
use crate::{Failure, Result};
use domain::brand::brand;
use domain::ids::new_secret;
use std::ffi::OsStr;
use std::io::Error;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, ServerOptions};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_PIPE_BUSY, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessId, OpenProcessToken, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_HIDE};

/// Pipes of this computer.
const PLACE: &str = r"\\.\pipe\";
const BLINK: Duration = Duration::from_millis(100);

pub fn has_rights() -> bool {
    static KNOWN: OnceLock<bool> = OnceLock::new();
    *KNOWN.get_or_init(|| {
        let mut token: HANDLE = std::ptr::null_mut();
        let mut found = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut length = 0;
        // SAFETY: the token is only used when it was given, and closed once. The pointer and size describe `found`.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let size = size_of::<TOKEN_ELEVATION>() as u32;
            let ok = GetTokenInformation(token, TokenElevation, (&raw mut found).cast(), size, &mut length) != 0;
            CloseHandle(token);
            ok && found.TokenIsElevated != 0
        }
    })
}

/// A program that was started, whoever it belongs to.
struct Process(HANDLE);

// SAFETY: the handle of a process may be used from any thread.
unsafe impl Send for Process {}
unsafe impl Sync for Process {}

impl Process {
    /// 0: Windows does not say.
    fn id(&self) -> u32 {
        // SAFETY: the handle stays open as long as self.
        unsafe { GetProcessId(self.0) }
    }
    /// Waits for its end, but no longer than this.
    fn has_ended(&self, most: Duration) -> bool {
        // SAFETY: as above.
        unsafe { WaitForSingleObject(self.0, most.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Starts this program once more. With `ask` Windows asks the user for the rights, and this comes back with the answer.
fn launch(program: &Path, line: &str, ask: bool) -> Result<Process> {
    let wide = |text: &OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let verb = wide(if ask { "runas" } else { "open" }.as_ref());
    let (file, args) = (wide(program.as_os_str()), wide(line.as_ref()));
    // Its own folder, so that it takes no part of itself out of whatever folder the app was started in.
    let folder = wide(program.parent().unwrap_or(program).as_os_str());
    // SAFETY: all texts end with a zero and live until after the call. The structure is plain data for which zeros are
    // valid, with its size filled in as Windows asks. COM is given back only when it was taken.
    let (process, error) = unsafe {
        let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        // The user just said yes in this window. Without it the question would only blink in the task bar.
        info.hwnd = GetForegroundWindow();
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = args.as_ptr();
        info.lpDirectory = folder.as_ptr();
        info.nShow = SW_HIDE;
        let ok = ShellExecuteExW(&mut info) != 0;
        let error = Error::last_os_error();
        if com >= 0 {
            CoUninitialize();
        }
        (if ok { info.hProcess } else { std::ptr::null_mut() }, error)
    };
    if !process.is_null() {
        return Ok(Process(process));
    }
    Err(if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
        Failure::refused("Windows asked for administrator rights and got no yes.")
    } else {
        Failure::failed(format!("Windows gave no administrator rights: {error}."))
    })
}

/// `other`: this program instead of the own one, and without the rights. Only for tests.
pub async fn start(other: Option<PathBuf>) -> Result<Helper> {
    let why = |e: Error| Failure::failed(format!("The helper with administrator rights could not be started: {e}"));
    let name = format!("{PLACE}{}-{}", brand().slug, new_secret(""));
    // Only one can come in, and only if nobody has taken this name before.
    let pipe = ServerOptions::new().first_pipe_instance(true).max_instances(1).create(&name).map_err(why)?;
    let ask = other.is_none();
    let program = plain(other.map_or_else(std::env::current_exe, Ok).map_err(why)?);
    let line = format!("{WORD} {name} {}", std::process::id());
    let started = tokio::task::spawn_blocking(move || launch(&program, &line, ask)).await;
    let process = started.map_err(|e| Failure::failed(format!("The app made a mistake: {e}")))??;
    let id = process.id();
    let comes = async {
        loop {
            pipe.connect().await?;
            let mut guest = 0;
            // SAFETY: the pipe is open, and the pointer is valid during the call.
            let known = unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut guest) != 0 };
            // Nobody else gets to hear an order.
            if known && id != 0 && guest == id {
                return Ok(());
            }
            pipe.disconnect()?;
        }
    };
    let goes = async {
        while !process.has_ended(Duration::ZERO) {
            tokio::time::sleep(BLINK).await;
        }
    };
    tokio::select! {
        done = comes => done.map_err(why)?,
        _ = goes => return Err(why(Error::other("it ended at once"))),
        _ = tokio::time::sleep(PATIENCE) => return Err(why(Error::other("it did not answer"))),
    }
    Helper::meet(pipe, Some(Box::new(move |most| process.has_ended(most))), ask).await
}

/// The way back to the app.
async fn reach(name: &str) -> Option<NamedPipeClient> {
    // Never a pipe of another computer: it would get to know the user, and could give orders.
    let word = name.strip_prefix(PLACE)?;
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let mut tries = PATIENCE.as_millis() / BLINK.as_millis();
    loop {
        // The app learns who came, and cannot act in this program's name: tokio opens it with "identification" only.
        match ClientOptions::new().open(name) {
            Ok(pipe) => return Some(pipe),
            // Somebody else tries to get in, and the app sends them away.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries > 0 => tries -= 1,
            Err(_) => return None,
        }
        tokio::time::sleep(BLINK).await;
    }
}

/// All the helper does. `app`: the number of the process that started it, which is the only one it listens to.
pub fn help(name: &OsStr, app: &OsStr) -> u8 {
    let app = app.to_str().and_then(|a| a.parse::<u32>().ok()).filter(|a| *a != 0);
    let (Some(name), Some(app)) = (name.to_str(), app) else { return 2 };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return 1 };
    runtime.block_on(async {
        let Some(pipe) = reach(name).await else { return 1 };
        let mut host = 0;
        // SAFETY: the pipe is open, and the pointer is valid during the call.
        let known = unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut host) != 0 };
        if !known || host != app {
            return 1;
        }
        serve(pipe, has_rights()).await;
        0
    })
}
