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

#[cfg(not(windows))]
mod imp {
    use std::io;

    /// On these systems the program leads a process group of its own.
    pub struct Job(u32);

    impl Job {
        pub fn hold(pid: Option<u32>) -> io::Result<Self> {
            pid.map(Self).ok_or_else(|| io::Error::other("the program has already ended"))
        }
        pub fn kill(&self) {
            let _ = std::process::Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{}", self.0)])
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            self.kill();
        }
    }
}

pub use imp::*;
