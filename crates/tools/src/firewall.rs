//! Windows' firewall, for a computer that is called by others. Windows asks the user when the app listens for the first
//! time. A "no" leaves rules behind that block the app for good, and they count more than any rule that lets it through.

use crate::path::plain;
use crate::process::Launch;
use domain::brand::brand;
use std::path::{Path, PathBuf};

/// Who may call: the network the computer is in, and the addresses that Tailscale gives to the user's own computers.
const NEAR: &str = "localsubnet,100.64.0.0/10";

/// Where Windows keeps its own programs. What a variable says about that could be somebody else's idea, and this runs
/// with administrator rights.
fn system() -> PathBuf {
    #[cfg(windows)]
    return windows::system();
    #[cfg(not(windows))]
    PathBuf::from(r"C:\Windows\System32")
}

/// What has to be run with administrator rights, one after the other, so that computers nearby reach this program. The
/// first one takes away what Windows knows about it so far, and fails when that is nothing.
pub fn let_in(program: &Path) -> [Launch; 2] {
    let program = format!("program={}", plain(program.to_path_buf()).display());
    let name = format!("name={}", brand().name);
    let near = format!("remoteip={NEAR}");
    let run = |args: &[&str]| {
        let folder = system();
        Launch::new(folder.join("netsh.exe"), &[&["advfirewall", "firewall"], args].concat(), &folder)
    };
    [
        run(&["delete", "rule", "name=all", "dir=in", &program]),
        run(&["add", "rule", &name, "dir=in", "action=allow", &program, &near, "profile=any"]),
    ]
}

#[cfg(windows)]
mod windows {
    #![allow(unsafe_code)]

    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    pub fn system() -> PathBuf {
        let mut text = [0u16; 260];
        // SAFETY: the pointer and the length describe `text`.
        let length = unsafe { GetSystemDirectoryW(text.as_mut_ptr(), text.len() as u32) } as usize;
        match text.get(..length) {
            Some(path) if length > 0 => OsString::from_wide(path).into(),
            _ => PathBuf::from(r"C:\Windows\System32"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_rules_go_and_only_computers_nearby_come_in() {
        let program = r"C:\Users\A Name\AppData\Local\App\app.exe";
        let [forget, add] = let_in(Path::new(&format!(r"\\?\{program}")));
        let words = |l: &Launch| l.args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let about = format!("program={program}");
        assert_eq!(words(&forget), ["advfirewall", "firewall", "delete", "rule", "name=all", "dir=in", &about]);
        let name = format!("name={}", brand().name);
        let rule = [&name, "dir=in", "action=allow", &about, "remoteip=localsubnet,100.64.0.0/10", "profile=any"];
        assert_eq!(words(&add), [&["advfirewall", "firewall", "add", "rule"], &rule[..]].concat());
        for l in [&forget, &add] {
            assert!(l.program.ends_with("netsh.exe") && l.program.is_absolute() == cfg!(windows), "{:?}", l.program);
        }
    }

    /// Needs administrator rights and changes the firewall, so it only runs by name. GitHub does that for every change.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "changes Windows' firewall"]
    async fn windows_does_what_the_firewall_orders_say() {
        use crate::process::{Finished, execute};
        use tokio_util::sync::CancellationToken;
        let program = PathBuf::from(r"C:\There is no such folder\pretend.exe");
        let run = async |l: &Launch| -> Finished { execute(l, &CancellationToken::new()).await.unwrap() };
        let netsh = |args: &[&str]| Launch::new(system().join("netsh.exe"), args, &system());
        let ours = async || {
            let all = run(&netsh(&["advfirewall", "firewall", "show", "rule", "name=all", "dir=in", "verbose"])).await;
            let rules = all.output.split("\r\n\r\n").map(str::to_string);
            rules.filter(|r| r.contains("There is no such folder")).collect::<Vec<_>>()
        };
        let [forget, add] = let_in(&program);
        run(&forget).await;
        // What a "no" to Windows' question leaves behind.
        let about = format!("program={}", program.display());
        let no = ["advfirewall", "firewall", "add", "rule", "name=pretend.exe", "dir=in", "action=block", &about];
        assert_eq!(run(&netsh(&no)).await.code, Some(0));
        assert!(ours().await.len() == 1 && ours().await[0].contains("Block"), "{:?}", ours().await);

        let gone = run(&forget).await;
        assert_eq!(gone.code, Some(0), "{}", gone.output);
        let added = run(&add).await;
        assert_eq!(added.code, Some(0), "{}", added.output);
        let rules = ours().await;
        assert_eq!(rules.len(), 1, "{rules:?}");
        for part in ["Allow", "LocalSubnet", "100.64.0.0/10", "Domain,Private,Public", &brand().name] {
            assert!(rules[0].contains(part), "{part}: {}", rules[0]);
        }
        run(&forget).await;
        assert_eq!(ours().await, Vec::<String>::new());
        assert_ne!(run(&forget).await.code, Some(0), "nothing is left, and it says so");
    }
}
