//! Asks Windows. Every function here gives back what Windows says, or nothing.

#![allow(unsafe_code)]

use super::{Card, Drive, DriveKind, Memory, Processor, driver_number, maker_of};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_DRIVER, CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_Registry_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    GetShortPathNameW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
    StorageDeviceSeekPenaltyProperty,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_ANY, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationProcessorCore,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};

/// Windows' name for the class of graphics cards.
const CARDS: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
/// A drive that is built in, from winbase.h.
const FIXED: u32 = 3;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end]).trim().to_string()
}

/// The bytes of a value below HKEY_LOCAL_MACHINE.
fn registry(key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(name));
    let mut bytes = vec![0u8; 1024];
    let mut length = bytes.len() as u32;
    // SAFETY: both names end in a zero, and `length` is the size of the buffer that the pointer leads to.
    let answer = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_ANY,
            null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut length,
        )
    };
    if answer != 0 {
        return None;
    }
    bytes.truncate(length as usize);
    Some(bytes)
}

fn registry_text(key: &str, name: &str) -> String {
    let bytes = registry(key, name).unwrap_or_default();
    let wide: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    text(&wide)
}

pub fn processor() -> Processor {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let name = registry_text("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", "ProcessorNameString");
    let classes = cores();
    let best = classes.iter().max().copied().unwrap_or(0);
    let fast = classes.iter().filter(|c| **c == best).count() as u32;
    Processor { name, cores: classes.len() as u32, fast_cores: fast, threads }
}

/// The class of every core. The faster a core, the higher its class.
fn cores() -> Vec<u8> {
    let mut length = 0u32;
    // SAFETY: with no buffer and a length of zero, Windows only says how much it would write.
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut length) };
    // Eight bytes each, because the entries must lie at such addresses.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    if buffer.is_empty() {
        return vec![];
    }
    let start = buffer.as_mut_ptr().cast::<u8>();
    // SAFETY: the buffer has at least `length` bytes.
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, start.cast(), &mut length) } == 0 {
        return vec![];
    }
    let mut out = Vec::new();
    let mut at = 0usize;
    let least = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous) + 2;
    while at + least <= length as usize {
        // SAFETY: `at` lies inside of what Windows has written, and it has given each entry its size to get to the next.
        // Only the first bytes of the entry are read, never the whole structure, which may be longer than the entry.
        let (size, class) = unsafe {
            let entry = start.add(at).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
            ((&raw const (*entry).Size).read(), (&raw const (*entry).Anonymous.Processor.EfficiencyClass).read())
        };
        if size == 0 {
            break;
        }
        out.push(class);
        at += size as usize;
    }
    out
}

pub fn memory() -> Memory {
    // SAFETY: the structure is plain data, for which all zeros is a valid value.
    let mut now: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    now.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: the pointer leads to a structure whose size is filled in as Windows asks.
    if unsafe { GlobalMemoryStatusEx(&mut now) } == 0 {
        return Memory::default();
    }
    Memory { total: now.ullTotalPhys, free: now.ullAvailPhys }
}

pub fn packs() -> u64 {
    0
}

pub fn macos() -> u32 {
    0
}

/// The names of the graphics cards that are there now, as Windows' list of devices has them.
fn devices() -> Vec<String> {
    let class = wide(CARDS);
    let what = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut length = 0u32;
    // SAFETY: the class ends in a zero, and `length` is where the answer goes.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut length, class.as_ptr(), what) } != CR_SUCCESS || length == 0 {
        return vec![];
    }
    let mut list = vec![0u16; length as usize];
    // SAFETY: `length` is the size of the buffer in letters.
    if unsafe { CM_Get_Device_ID_ListW(class.as_ptr(), list.as_mut_ptr(), length, what) } != CR_SUCCESS {
        return vec![];
    }
    list.split(|c| *c == 0).filter(|name| !name.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Where the driver of a device keeps its values, as in "{4d36e968-…}\0000".
fn driver_of(device: &str) -> Option<String> {
    let device = wide(device);
    let mut node = 0u32;
    // SAFETY: the name ends in a zero, and `node` is where the answer goes.
    if unsafe { CM_Locate_DevNodeW(&mut node, device.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return None;
    }
    let mut name = vec![0u16; 256];
    let mut bytes = (name.len() * 2) as u32;
    // SAFETY: `bytes` is the size of the buffer that the pointer leads to.
    let answer = unsafe {
        CM_Get_DevNode_Registry_PropertyW(node, CM_DRP_DRIVER, null_mut(), name.as_mut_ptr().cast(), &mut bytes, 0)
    };
    (answer == CR_SUCCESS).then(|| text(&name)).filter(|n| !n.is_empty())
}

pub fn cards() -> Vec<Card> {
    let mut out = Vec::new();
    for device in devices() {
        let Some(driver) = driver_of(&device) else { continue };
        let key = format!("SYSTEM\\CurrentControlSet\\Control\\Class\\{driver}");
        // Screens that only exist in software have no such value.
        let memory = registry(&key, "HardwareInformation.qwMemorySize").and_then(|b| b.try_into().ok());
        let maker = maker_of(&device);
        out.push(Card {
            name: registry_text(&key, "DriverDesc"),
            maker,
            memory: memory.map_or(0, u64::from_le_bytes),
            driver: driver_number(maker, &registry_text(&key, "DriverVersion")),
            ..Default::default()
        });
    }
    out
}

/// It lies in the system's own folder, so nothing else can take its place.
pub fn nvidia_tool() -> Option<PathBuf> {
    let windows = PathBuf::from(std::env::var_os("SYSTEMROOT")?);
    Some(windows.join("System32").join("nvidia-smi.exe")).filter(|p| p.is_file())
}

/// None: the drive has no such names, or there is nothing at this place.
pub fn short_name(path: &Path) -> Option<PathBuf> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut out = vec![0u16; 1_024];
    // SAFETY: the name ends in a zero, and the length is that of the buffer. More than that is never written.
    let length = unsafe { GetShortPathNameW(name.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
    (1..out.len()).contains(&length).then(|| std::ffi::OsString::from_wide(&out[..length]).into())
}

/// Free and all bytes of the drive a folder is on.
pub fn room(folder: &Path) -> Option<(u64, u64)> {
    let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the name ends in a zero, and the numbers go where the pointers lead.
    let ok = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, null_mut()) } != 0;
    ok.then_some((free, total))
}

pub fn drives() -> Vec<Drive> {
    // SAFETY: takes and changes nothing.
    let there = unsafe { GetLogicalDrives() };
    let letters = (b'A'..=b'Z').enumerate().filter(|(n, _)| there & (1 << n) != 0).map(|(_, letter)| letter as char);
    let mut out = Vec::new();
    for letter in letters {
        let path = format!("{letter}:\\");
        let name = wide(&path);
        // SAFETY: the name ends in a zero.
        if unsafe { GetDriveTypeW(name.as_ptr()) } != FIXED {
            continue;
        }
        let Some((free, total)) = room(Path::new(&path)) else { continue };
        out.push(Drive { name: path.clone(), kind: kind_of(letter), path, total, free });
    }
    out
}

/// Asks the drive whether it has to move a head to get to another place.
fn kind_of(letter: char) -> DriveKind {
    let name = wide(&format!("\\\\.\\{letter}:"));
    // SAFETY: the name ends in a zero. No right to read or write is asked for, only to put a question to the drive.
    let drive = unsafe {
        CreateFileW(name.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut())
    };
    if drive == INVALID_HANDLE_VALUE {
        return DriveKind::Unknown;
    }
    let question = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR { Version: 0, Size: 0, IncursSeekPenalty: false };
    let mut written = 0u32;
    // SAFETY: the pointers and sizes describe `question` and `answer`, which live until after the call; the handle is
    // open and closed once.
    let ok = unsafe {
        let ok = DeviceIoControl(
            drive,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const question).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&raw mut answer).cast(),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut written,
            null_mut(),
        );
        CloseHandle(drive);
        ok != 0
    };
    match (ok && written as usize >= size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(), answer.IncursSeekPenalty) {
        (false, _) => DriveKind::Unknown,
        (true, false) => DriveKind::Ssd,
        (true, true) => DriveKind::Disk,
    }
}
