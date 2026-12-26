//! What the app leaves in the user's own part of Windows: the start together with Windows, and the command line in every
//! terminal. And how the installer of a new version is started.

use domain::brand::brand;
use std::ffi::OsString;
use std::io::Result;
use std::path::{Path, PathBuf};

/// `list` with this folder in it, or without it. None: it is so already. Everything else in the list stays as it is.
fn path_list(list: &str, folder: &str, on: bool) -> Option<String> {
    let is_it = |entry: &&str| {
        entry.trim().trim_matches('"').trim_end_matches(['\\', '/']).eq_ignore_ascii_case(folder.trim_end_matches('\\'))
    };
    let there = list.split(';').any(|e| is_it(&e));
    match (on, there) {
        (true, false) if list.is_empty() => Some(folder.to_string()),
        (true, false) => Some(format!("{};{folder}", list.trim_end_matches(';'))),
        (false, true) => Some(list.split(';').filter(|e| !is_it(e)).collect::<Vec<_>>().join(";")),
        _ => None,
    }
}

/// Where the command line is when the app was installed. A developer's build has no such folder.
fn bin() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.join("bin")).filter(|b| b.is_dir())
}

/// Why a new version cannot take the place of this one. None: it can, because this copy was put here by the installer.
pub fn cannot_update() -> Option<&'static str> {
    let beside = |name: &str| std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(name).is_file()));
    (beside("uninstall.exe") != Some(true))
        .then_some("This copy was not put here by the installer. Get the new version from the website.")
}

/// Whether the command line is at work in some terminal. Windows would not let the installer replace it then.
pub fn line_is_busy() -> bool {
    let files = bin().and_then(|b| std::fs::read_dir(b).ok()).into_iter().flatten().flatten();
    files.map(|f| f.path()).any(|f| std::fs::OpenOptions::new().write(true).open(f).is_err())
}

/// Names a folder of the user's own on a command line.
fn data_word(data: &Path) -> String {
    let data = data.to_string_lossy();
    // A backslash right before the closing quote would take its meaning away.
    let end = if data.ends_with('\\') { "\\" } else { "" };
    format!("--data \"{data}{end}\"")
}

/// The options for the installer of a new version: no questions, no new shortcuts, and the app is opened afterwards. A
/// folder of the user's own goes along. It has to be the last thing, because everything after "/ARGS" is for the app.
fn update_line(data: Option<&Path>) -> String {
    let mut line = "/S /NS /UPDATE /R".to_string();
    if let Some(data) = data {
        line.push_str(&format!(" /ARGS {}", data_word(data)));
    }
    line
}

/// Starts the installer of a new version. This program has to end right after that, because its file is replaced.
pub fn install(setup: &Path, data: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let own = (data != api::app::usual_folder()).then_some(data);
    std::process::Command::new(setup).raw_arg(update_line(own)).spawn().map(drop)
}

/// Starts this program once more. The new one waits until this one has given back its data.
pub fn start_again(args: Vec<OsString>) -> Result<()> {
    std::process::Command::new(std::env::current_exe()?).args(args).spawn().map(drop)
}

/// The line with which Windows starts the app.
fn start_line(data: &Path) -> Result<String> {
    let mut line = format!("\"{}\" --background", std::env::current_exe()?.display());
    if data != api::app::usual_folder() {
        line.push_str(&format!(" {}", data_word(data)));
    }
    Ok(line)
}

/// Starts together with Windows, or no longer. An entry that belongs to another copy of the app is left alone.
pub fn autostart(on: bool, data: &Path) -> Result<()> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let list = RegKey::predef(HKEY_CURRENT_USER).create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?.0;
    let (name, line) = (&brand().name, start_line(data)?);
    let there = list.get_value::<String, _>(name).ok();
    match (on, there.as_deref() == Some(&line)) {
        (true, false) => list.set_value(name, &line),
        (false, true) => list.delete_value(name),
        _ => Ok(()),
    }
}

/// Puts the folder of the command line into the user's own PATH, or takes it out.
pub fn terminal(on: bool) -> Result<()> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, RegType};
    use winreg::{RegKey, RegValue};
    let Some(bin) = bin() else { return Ok(()) };
    let own = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)?;
    // As it is, with its %names% and its kind. Reading it as text would lose both.
    let old = match own.get_raw_value("Path") {
        Ok(value) => Some(value),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let (text, kind) = match &old {
        Some(value) if matches!(value.vtype, RegType::REG_SZ | RegType::REG_EXPAND_SZ) => {
            let units: Vec<u16> = value.bytes.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
            let text = std::ffi::OsString::from_wide(&units[..end]);
            // Something that is no text is nothing for this program to change.
            let text = text.into_string().map_err(|_| std::io::Error::other("the PATH cannot be read"))?;
            (text, value.vtype.clone())
        }
        Some(_) => return Err(std::io::Error::other("the PATH is not a text")),
        None => (String::new(), RegType::REG_EXPAND_SZ),
    };
    let Some(new) = path_list(&text, &bin.to_string_lossy(), on) else { return Ok(()) };
    let bytes = std::ffi::OsStr::new(&new).encode_wide().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    own.set_raw_value("Path", &RegValue { bytes: bytes.into(), vtype: kind })?;
    tell_everybody();
    Ok(())
}

/// The desktop and the start menu learn that the environment changed, so that a new terminal has it.
#[allow(unsafe_code)]
fn tell_everybody() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    let what: Vec<u16> = "Environment\0".encode_utf16().collect();
    // SAFETY: the text ends with a zero and outlives the call, which comes back after the time given.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            what.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            200,
            std::ptr::null_mut(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{path_list, start_line, update_line};

    #[test]
    fn the_installer_opens_the_app_with_the_same_data() {
        use std::path::Path;
        assert_eq!(update_line(None), "/S /NS /UPDATE /R");
        let own = update_line(Some(Path::new(r"D:\My chats")));
        assert_eq!(own, r#"/S /NS /UPDATE /R /ARGS --data "D:\My chats""#);
        for line in [update_line(Some(Path::new(r"D:\"))), start_line(Path::new(r"D:\")).unwrap()] {
            assert!(line.ends_with(r#" --data "D:\\""#), "{line}");
        }
    }

    #[test]
    fn only_the_own_folder_goes_into_the_path_and_out_of_it() {
        let own = r"C:\Users\A\AppData\Local\Savonius\bin";
        let others = r"%USERPROFILE%\go\bin;C:\Program Files\Git\cmd";
        let with = format!(r"{others};{own}");
        assert_eq!(path_list(others, own, true).as_deref(), Some(with.as_str()));
        assert_eq!(path_list(&format!("{others};"), own, true).as_deref(), Some(with.as_str()));
        assert_eq!(path_list(&with, own, true), None);
        assert_eq!(path_list(&with, own, false).as_deref(), Some(others));
        assert_eq!(path_list(others, own, false), None);
        // Written in another way it is the same folder.
        let loud = format!(r#"{}\;{others}"#, own.to_uppercase());
        assert_eq!(path_list(&loud, own, true), None);
        assert_eq!(path_list(&loud, own, false).as_deref(), Some(others));
        // One that only begins like it is another one.
        assert_eq!(path_list(&format!("{own}ary"), own, false), None);
        assert_eq!(path_list("", own, true).as_deref(), Some(own));
        assert_eq!(path_list(own, own, false).as_deref(), Some(""));
    }
}
