//! Holds a program and everything it starts, so that Stop really stops all of it.

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;
    use std::os::windows::io::RawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PRIORITY_CLASS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread,
        THREAD_SUSPEND_RESUME,
    };

    /// Started asleep, so that it is in the job before it can start anything itself.
    pub const FLAGS: u32 = CREATE_SUSPENDED | CREATE_NO_WINDOW;
    const MOST_PROCESSES: u32 = 512;

    pub struct Job(HANDLE);

    // SAFETY: a job handle may be used from any thread; Windows does its own locking.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// Takes over a program that was started with FLAGS and lets it run.
        pub fn hold(process: Option<RawHandle>, pid: Option<u32>) -> io::Result<Self> {
            let (Some(process), Some(pid)) = (process, pid) else {
                return Err(io::Error::other("the program has already ended"));
            };
            // SAFETY: no pointers are given, and the handle is checked before use.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(job);
            // SAFETY: the structure is plain data, for which all zeros is a valid value.
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
                | JOB_OBJECT_LIMIT_PRIORITY_CLASS;
            limits.BasicLimitInformation.ActiveProcessLimit = MOST_PROCESSES;
            limits.BasicLimitInformation.PriorityClass = BELOW_NORMAL_PRIORITY_CLASS;
            // SAFETY: the pointer and size describe `limits`, which lives until after the call; both handles are open.
            let ok = unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) != 0
                    && AssignProcessToJobObject(job.0, process as HANDLE) != 0
            };
            if !ok {
                return Err(io::Error::last_os_error());
            }
            wake(pid)?;
            Ok(job)
        }

        pub fn kill(&self) {
            // SAFETY: the handle stays open as long as self.
            unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closed exactly once. Whatever still runs in the job ends with it.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn wake(pid: u32) -> io::Result<()> {
        // SAFETY: the snapshot handle is checked and closed; `entry` is plain data with its size filled in as Windows asks.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut woken = false;
            let mut more = Thread32First(snapshot, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == pid {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if !thread.is_null() {
                        woken |= ResumeThread(thread) != u32::MAX;
                        CloseHandle(thread);
                    }
                }
                more = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            if woken { Ok(()) } else { Err(io::Error::other("the program could not be started")) }
        }
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
mod imp {
    use std::io::{self, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;

    /// On these systems the program leads a process group of its own.
    pub struct Job(pub(super) u32);

    impl Job {
        pub fn hold(pid: Option<u32>) -> io::Result<Self> {
            let group = pid.ok_or_else(|| io::Error::other("the program has already ended"))?;
            tell_guard(|groups| groups.push(group));
            Ok(Self(group))
        }

        pub fn kill(&self) {
            // SAFETY: takes two numbers. A group that is not there any more is no problem.
            unsafe { libc::killpg(self.0 as libc::pid_t, libc::SIGKILL) };
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            self.kill();
            tell_guard(|groups| groups.retain(|g| *g != self.0));
        }
    }

    /// Ends what is still running when this app is gone without having done that itself, after a fault of its own or because
    /// the system needed its memory. Windows sees to that by itself. Here a shell waits for the end of a pipe, which comes
    /// in any case. Every line before that is the whole list.
    const GUARD: &str = r#"while read -r next; do all=$next; done
for group in $all; do kill -KILL -- "-$group"; done"#;

    /// The groups that are running, and the shell that knows them.
    pub(super) static GUARDED: Mutex<(Vec<u32>, Option<Child>)> = Mutex::new((Vec::new(), None));

    fn tell_guard(change: impl FnOnce(&mut Vec<u32>)) {
        let mut now = GUARDED.lock().unwrap_or_else(|e| e.into_inner());
        let (groups, guard) = &mut *now;
        change(groups);
        let line = groups.iter().map(u32::to_string).collect::<Vec<_>>().join(" ") + "\n";
        if guard.as_mut().is_some_and(|shell| tell(shell, &line)) {
            return;
        }
        // It is the first time, or somebody has ended it.
        if let Some(mut gone) = guard.take() {
            let _ = gone.wait();
        }
        // In a group of its own, so that Ctrl+C in a terminal does not reach it.
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", GUARD]).env_clear().current_dir("/").process_group(0);
        *guard = shell.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
        guard.as_mut().map(|shell| tell(shell, &line));
    }

    fn tell(shell: &mut Child, line: &str) -> bool {
        shell.stdin.as_mut().is_some_and(|pipe| pipe.write_all(line.as_bytes()).is_ok())
    }
}

pub use imp::*;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// A program that starts another one, and both would go on for a while.
    fn start() -> Job {
        let mut two = Command::new("/bin/sh");
        Job::hold(Some(two.args(["-c", "sleep 60 & sleep 60"]).process_group(0).spawn().unwrap().id())).unwrap()
    }

    fn all_gone(groups: &[String]) -> bool {
        let there = Command::new("/bin/ps").args(["-axo", "pgid=,stat="]).output().unwrap().stdout;
        let there = String::from_utf8_lossy(&there).into_owned();
        // What has ended, and only waits for somebody who asks how, does not count.
        let mut alive =
            there.lines().filter_map(|l| l.trim().split_once(' ')).filter(|(_, s)| !s.trim().starts_with('Z'));
        !alive.any(|(group, _)| groups.iter().any(|g| g == group))
    }

    #[test]
    fn what_the_app_has_started_ends_with_it_even_when_it_is_killed() {
        let mut app = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "job::tests::an_app_at_work", "--nocapture"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let said = BufReader::new(app.stdout.take().unwrap()).lines().map_while(Result::ok);
        let groups: Vec<String> = said.filter_map(|l| Some(l.split_once("group ")?.1.to_string())).take(2).collect();
        assert!(groups.len() == 2 && !all_gone(&groups[..1]) && !all_gone(&groups[1..]), "{groups:?}");
        app.kill().unwrap();
        app.wait().unwrap();
        for _ in 0..200 {
            if all_gone(&groups) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("something is still running: {groups:?}");
    }

    #[test]
    #[ignore = "started by the test above, which kills it"]
    fn an_app_at_work() {
        let first = start();
        let ended = start();
        let gone = ended.0;
        drop(ended);
        // Somebody ends the guard as well.
        {
            let mut now = GUARDED.lock().unwrap();
            assert_eq!(now.0, [first.0], "{gone} has ended, and its number may belong to somebody else soon");
            let guard = now.1.as_mut().unwrap();
            guard.kill().unwrap();
            while guard.try_wait().unwrap().is_none() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let second = start();
        println!("\ngroup {}\ngroup {}", first.0, second.0);
        std::thread::sleep(Duration::from_secs(50));
    }
}
