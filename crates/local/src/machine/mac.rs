//! Asks macOS. Every function here gives back what macOS says, or nothing.

#![allow(unsafe_code)]

use super::{Card, Drive, DriveKind, Maker, Memory, Processor};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::OnceLock;

/// Media that can be taken out, from macOS' sys/mount.h.
const REMOVABLE: c_int = 0x200;

/// One of macOS' own values, such as "hw.memsize".
fn value(name: &CStr) -> Vec<u8> {
    let mut length = 0usize;
    // SAFETY: the name ends in a zero. Without a buffer macOS only says how long the answer is.
    unsafe { libc::sysctlbyname(name.as_ptr(), null_mut(), &mut length, null_mut(), 0) };
    let mut bytes = vec![0u8; length];
    // SAFETY: `length` is the size of the buffer that the pointer leads to.
    let answer = unsafe { libc::sysctlbyname(name.as_ptr(), bytes.as_mut_ptr().cast(), &mut length, null_mut(), 0) };
    bytes.truncate(if answer == 0 { length } else { 0 });
    bytes
}

/// Some are numbers of four bytes, and some of eight.
fn number(name: &CStr) -> u64 {
    let bytes = value(name);
    let short = || <[u8; 4]>::try_from(bytes.as_slice()).map(|b| u32::from_ne_bytes(b).into());
    <[u8; 8]>::try_from(bytes.as_slice()).map(u64::from_ne_bytes).or_else(|_| short()).unwrap_or(0)
}

fn text(name: &CStr) -> String {
    String::from_utf8_lossy(&value(name)).trim_end_matches('\0').trim().to_string()
}

pub fn macos() -> u32 {
    text(c"kern.osproductversion").split('.').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

pub fn processor() -> Processor {
    Processor {
        name: text(c"machdep.cpu.brand_string"),
        cores: number(c"hw.physicalcpu") as u32,
        // Level 0 are the fastest ones.
        fast_cores: number(c"hw.perflevel0.physicalcpu") as u32,
        threads: number(c"hw.logicalcpu") as u32,
    }
}

/// How many pages of the memory are used for what.
fn pages() -> Option<libc::vm_statistics64> {
    // It is asked for once, because every time counts as one more right of this program.
    static COMPUTER: OnceLock<libc::mach_port_t> = OnceLock::new();
    // SAFETY: takes nothing and gives back a number.
    #[allow(deprecated)]
    let computer = *COMPUTER.get_or_init(|| unsafe { libc::mach_host_self() });
    // SAFETY: the structure is plain data, for which all zeros is a valid value.
    let mut now: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut length = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `length` is the size of the structure that the pointer leads to, in the unit that macOS asks for.
    let answer = unsafe { libc::host_statistics64(computer, libc::HOST_VM_INFO64, (&raw mut now).cast(), &mut length) };
    (answer == 0).then_some(now)
}

/// In bytes: what programs hold, and everything that is used. Files that macOS only keeps at hand are not in it.
fn used() -> Option<(u64, u64)> {
    let now = pages()?;
    // SAFETY: only reads a number.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
    let of = |count: u32| u64::from(count) * page;
    let programs = of(now.internal_page_count).saturating_sub(of(now.purgeable_count));
    Some((programs, programs + of(now.wire_count) + of(now.compressor_page_count)))
}

/// As "Memory Used" in the Activity Monitor counts.
pub fn memory() -> Memory {
    let total = number(c"hw.memsize");
    Memory { total, free: used().map_or(0, |(_, all)| total.saturating_sub(all)) }
}

/// Only Windows has a second name for a file.
pub fn short_name(_: &Path) -> Option<PathBuf> {
    None
}

/// macOS packs what programs hold and do not use to about half of its size, before anything gets slow:
/// https://appleinsider.com/articles/13/06/12/compressed-memory-in-os-x-109-mavericks-aims-to-free-ram-extend-battery-life
pub fn packs() -> u64 {
    used().map_or(0, |(programs, _)| programs / 2)
}

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    fn MTLCreateSystemDefaultDevice() -> *mut c_void;
}

#[link(name = "objc")]
unsafe extern "C" {
    fn sel_registerName(name: *const c_char) -> *const c_void;
    fn objc_msgSend();
    fn objc_release(object: *mut c_void);
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// Asks an object of Apple's libraries for one of its values.
///
/// # Safety
/// The object has to be alive and to know this question, and T has to be what it answers with.
unsafe fn ask<T>(object: *mut c_void, question: &CStr) -> T {
    // SAFETY: a method without arguments is called in just this way, as Apple's documentation of objc_msgSend asks.
    unsafe {
        let send = std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(*mut c_void, *const c_void) -> T>(
            objc_msgSend,
        );
        send(object, sel_registerName(question.as_ptr()))
    }
}

/// The graphics part of the chip. It works in the computer's own memory, and `memory` is how much of that it can use without
/// getting slower: https://developer.apple.com/documentation/metal/mtldevice/recommendedmaxworkingsetsize
pub fn cards() -> Vec<Card> {
    // SAFETY: the device is ours until it is released, and answers these questions with these kinds of values. The name lives
    // as long as the pool, and is copied before that ends.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let device = MTLCreateSystemDefaultDevice();
        let mut out = vec![];
        if !device.is_null() {
            let name: *const c_char = ask(ask(device, c"name"), c"UTF8String");
            out.push(Card {
                name: if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().into_owned() },
                maker: Maker::Apple,
                memory: ask(device, c"recommendedMaxWorkingSetSize"),
                shared: ask(device, c"hasUnifiedMemory"),
                ..Default::default()
            });
            objc_release(device);
        }
        objc_autoreleasePoolPop(pool);
        out
    }
}

pub fn nvidia_tool() -> Option<PathBuf> {
    None
}

/// Free and all bytes of the drive a folder is on.
pub fn room(folder: &Path) -> Option<(u64, u64)> {
    let name = CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: the structure is plain data, for which all zeros is a valid value.
    let mut now: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the name ends in a zero, and the answer goes where the pointer leads.
    (unsafe { libc::statfs(name.as_ptr(), &mut now) } == 0).then(|| sizes(&now))
}

fn sizes(of: &libc::statfs) -> (u64, u64) {
    let block = u64::from(of.f_bsize);
    (of.f_bavail.saturating_mul(block), of.f_blocks.saturating_mul(block))
}

/// The one inside, which every folder is on that is on no other. So it comes last.
pub fn drives() -> Vec<Drive> {
    let mut out: Vec<Drive> = mounted().iter().filter_map(plugged_in).collect();
    if let Some((free, total)) = room(Path::new("/")) {
        // No Mac with a chip by Apple has a turning disk inside.
        out.push(Drive { name: "The drive inside".into(), path: "/".into(), total, free, kind: DriveKind::Ssd });
    }
    out
}

fn mounted() -> Vec<libc::statfs> {
    // SAFETY: without a buffer macOS only says how many there are.
    let count = unsafe { libc::getfsstat(null_mut(), 0, libc::MNT_NOWAIT) }.max(0) as usize;
    // SAFETY: the structure is plain data, for which all zeros is a valid value.
    let mut all = vec![unsafe { std::mem::zeroed::<libc::statfs>() }; count];
    let bytes = (count * size_of::<libc::statfs>()) as c_int;
    // SAFETY: `bytes` is the size of the buffer that the pointer leads to.
    let filled = unsafe { libc::getfsstat(all.as_mut_ptr(), bytes, libc::MNT_NOWAIT) }.max(0) as usize;
    all.truncate(filled);
    all
}

/// A drive that somebody has plugged in. Not one on the network, and none that cannot be written to, such as the picture of a
/// disk that an app came on.
fn plugged_in(one: &libc::statfs) -> Option<Drive> {
    let flags = one.f_flags as c_int;
    if flags & libc::MNT_LOCAL == 0 || flags & (libc::MNT_RDONLY | libc::MNT_DONTBROWSE | REMOVABLE) != 0 {
        return None;
    }
    // SAFETY: macOS ends the name with a zero, within the size of its field.
    let path = unsafe { CStr::from_ptr(one.f_mntonname.as_ptr()) }.to_str().ok()?;
    let name = path.strip_prefix("/Volumes/")?.to_string();
    let (free, total) = sizes(one);
    Some(Drive { name, path: path.into(), total, free, kind: DriveKind::Unknown })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_that_was_plugged_in() {
        // SAFETY: the structure is plain data, for which all zeros is a valid value.
        let mut one: libc::statfs = unsafe { std::mem::zeroed() };
        for (to, from) in one.f_mntonname.iter_mut().zip(b"/Volumes/Big one") {
            *to = *from as c_char;
        }
        (one.f_bsize, one.f_bavail, one.f_blocks) = (4_096, 10, 20);
        let with = |flags: c_int| plugged_in(&libc::statfs { f_flags: flags as u32, ..one });
        let there = with(libc::MNT_LOCAL).unwrap();
        assert_eq!((there.name.as_str(), there.path.as_str()), ("Big one", "/Volumes/Big one"));
        assert_eq!((there.free, there.total), (40_960, 81_920));
        assert!(with(0).is_none(), "it is on the network");
        for not in [libc::MNT_RDONLY, libc::MNT_DONTBROWSE, REMOVABLE] {
            assert!(with(libc::MNT_LOCAL | not).is_none(), "{not:x}");
        }
        one.f_mntonname[1] = b'v' as c_char;
        assert!(plugged_in(&libc::statfs { f_flags: libc::MNT_LOCAL as u32, ..one }).is_none(), "macOS' own");
    }

    #[test]
    fn values_of_both_sizes() {
        assert!(number(c"hw.memsize") > 1 << 32, "eight bytes");
        assert!((1..1_000).contains(&number(c"hw.physicalcpu")), "four bytes");
        assert_eq!((number(c"hw.nothing_of_this_name"), text(c"hw.nothing_of_this_name")), (0, String::new()));
    }
}
