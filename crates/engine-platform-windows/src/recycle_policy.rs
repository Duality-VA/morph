//! The per-volume Recycle Bin policy: the two settings that make Windows
//! delete an entry permanently while reporting success (design §8.3, task
//! 11.5).
//!
//! `IFileOperation` — the API behind `trash::delete` — answers a disabled bin
//! and an oversized entry with a **successful** `HRESULT` either way, because
//! a permanent delete *is* a successful delete as far as the shell is
//! concerned. Nothing in the result says the entry was not recycled, so the
//! policy has to be read **before** the call rather than detected after it.
//! Both settings live under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{GUID}`,
//! one subkey per volume:
//!
//! - `NukeOnDelete != 0` — Explorer's "Don't move files to the Recycle Bin.
//!   Remove files immediately when deleted", per volume. The entry is deleted.
//! - `MaxCapacity` — the volume's bin size, in **megabytes**. An entry that
//!   does not fit is deleted. An absent value means no explicit limit, and an
//!   absent `NukeOnDelete` means zero.
//!
//! The volume GUID of the drive holding the path comes from
//! `GetVolumePathNameW` + `GetVolumeNameForVolumeMountPointW`, so the read is
//! for the item's own volume, not every volume.
//!
//! # What this cannot promise
//!
//! `MaxCapacity` is the *total* bin size, not a per-file limit: a bin already
//! full of other entries can still silently delete a small file. And a
//! directory's tree size is not known at `trash` time, so only a file's own
//! size is checked. Closing the two observed paths is the minimum a shell API
//! can detect; a hard guarantee would need a signal `IFileOperation` does not
//! expose.
//!
//! When the policy cannot be read at all — the volume has no `BitBucket`
//! subkey, the registry refuses, the path has no volume mapping — this module
//! reports no refusal and the shell is asked anyway, which is the behaviour
//! the engine had before the pre-check existed.
//!
//! The registry and volume calls have no `std` equivalent, so this file joins
//! [`crate::ffi_ops`] and [`crate::volumes`] on the approved-`unsafe` list
//! (`crates/engine-core/tests/unsafe_policy.rs`). The pure parts — the
//! capacity comparison and the GUID and subkey spellings — compile on every
//! target so they are unit-tested off Windows, like `crate::trash_error`.

#![allow(unsafe_code)]

#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
use crate::path::wide_nul;
#[cfg(windows)]
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

/// Why the Recycle Bin would not keep an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// `NukeOnDelete != 0`: the bin is disabled for this volume, so the shell
    /// would delete the entry immediately.
    Disabled,
    /// A file larger than the bin's total capacity, `MaxCapacity`, in
    /// megabytes.
    TooLarge {
        /// The file's own size in bytes.
        size: u64,
        /// The configured `MaxCapacity`.
        capacity_mb: u32,
    },
}

/// Reads the per-volume Recycle Bin policy that would make the shell delete
/// `path` permanently while reporting success, or `None` when the volume's
/// bin would keep the entry — or when the policy cannot be read, which leaves
/// the shell to decide, as before the pre-check existed.
///
/// `file_size` is the entry's own size in bytes when it is a file, and `None`
/// for anything else: a directory's tree size is not known at `trash` time,
/// and a link's size says nothing about what the shell would keep.
#[cfg(windows)]
pub(crate) fn refusal_for(path: &Path, file_size: Option<u64>) -> Option<Refusal> {
    let subkey = volume_subkey_of(path)?;

    if reg_dword(&subkey, "NukeOnDelete").is_some_and(|nuke| nuke != 0) {
        return Some(Refusal::Disabled);
    }
    if let Some(too_large) =
        reg_dword(&subkey, "MaxCapacity").and_then(|capacity_mb| exceeds(file_size, capacity_mb))
    {
        return Some(too_large);
    }
    None
}

/// Whether `file_size` cannot fit `capacity_mb` megabytes.
///
/// Pure, so the unit pinning the megabyte reading of `MaxCapacity` runs on
/// every target.
fn exceeds(file_size: Option<u64>, capacity_mb: u32) -> Option<Refusal> {
    let size = file_size?;
    let capacity = u64::from(capacity_mb) * 1024 * 1024;
    (size > capacity).then_some(Refusal::TooLarge { size, capacity_mb })
}

/// The `BitBucket\Volume` subkey text of one volume GUID.
///
/// Pure, and the same spelling for every volume, so it is tested directly.
fn volume_subkey(guid: &str) -> String {
    format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\BitBucket\\Volume\\{{{guid}}}")
}

/// The GUID inside a `\\?\Volume{…}\` name, without the braces.
fn volume_guid(volume_name: &str) -> Option<&str> {
    let start = volume_name.find('{')? + '{'.len_utf8();
    let end = volume_name.rfind('}')?;
    (start < end).then(|| &volume_name[start..end])
}

/// The per-volume Recycle Bin subkey of the volume holding `path`.
#[cfg(windows)]
fn volume_subkey_of(path: &Path) -> Option<String> {
    let mount = volume_mount_point(path)?;
    let volume_name = volume_guid_name(&mount)?;
    volume_guid(&volume_name).map(volume_subkey)
}

/// The mount point (`C:\`) of the volume that holds `path`.
#[cfg(windows)]
fn volume_mount_point(path: &Path) -> Option<String> {
    let wide = wide_nul(path.as_os_str());
    let mut buffer = [0u16; 261];

    // SAFETY: `wide` is a NUL-terminated wide string that outlives the call,
    // `buffer` is a writable slice whose length is passed exactly as
    // `cchbufferlength`, and the function writes only into `buffer`.
    let ok = unsafe { GetVolumePathNameW(wide.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    if ok == 0 {
        return None;
    }
    Some(wide_string(&buffer))
}

/// The `\\?\Volume{…}\` name of the volume mounted at `mount`.
#[cfg(windows)]
fn volume_guid_name(mount: &str) -> Option<String> {
    let wide = wide_nul(OsStr::new(mount));
    let mut buffer = [0u16; 50];

    // SAFETY: `wide` is a NUL-terminated wide string that outlives the call,
    // `buffer` is a writable slice whose length is passed exactly as
    // `cchbufferlength`, and the function writes only into `buffer`.
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(wide.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32)
    };
    if ok == 0 {
        return None;
    }
    Some(wide_string(&buffer))
}

/// Reads one `REG_DWORD` value under `HKCU\…\BitBucket\Volume\{GUID}`, or
/// `None` when the key or the value is absent, has another type, or the read
/// fails. An absent policy is the documented default — an enabled bin with no
/// explicit capacity — so an unreadable one keeps the historical behaviour of
/// asking the shell.
#[cfg(windows)]
fn reg_dword(subkey: &str, value: &str) -> Option<u32> {
    let subkey = wide_nul(OsStr::new(subkey));
    let value = wide_nul(OsStr::new(value));
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;

    // SAFETY: `subkey` and `value` are NUL-terminated wide strings that outlive
    // the call; `data` is a writable `u32` and `size` its byte length, both
    // passed by pointer exactly once; no handle is retained, so nothing is
    // closed afterwards.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        )
    };
    (code == ERROR_SUCCESS).then_some(data)
}

/// The text of a wide buffer up to its terminator.
#[cfg(windows)]
fn wide_string(buffer: &[u16]) -> String {
    let len = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_megabyte_keeps_a_64_kib_file_and_deletes_a_2_mib_one() {
        // The unit of `MaxCapacity` pinned from both sides: the VM observed a
        // 64 KiB file recycled under a capacity of 1 and a 2 MiB file
        // permanently deleted, which only the megabyte reading explains.
        assert_eq!(exceeds(Some(64 * 1024), 1), None);
        assert_eq!(
            exceeds(Some(2 * 1024 * 1024), 1),
            Some(Refusal::TooLarge {
                size: 2 * 1024 * 1024,
                capacity_mb: 1
            })
        );
    }

    #[test]
    fn a_capacity_of_zero_still_refuses_every_file() {
        // `MaxCapacity = 0` means "as much as the global default allows" to
        // Explorer, but the engine cannot know that default, so a configured
        // zero is treated as the literal limit it spells.
        assert!(exceeds(Some(1), 0).is_some());
    }

    #[test]
    fn an_entry_without_a_size_is_never_too_large() {
        assert_eq!(exceeds(None, 0), None);
    }

    #[test]
    fn the_guid_is_read_from_the_volume_name() {
        assert_eq!(
            volume_guid(r"\\?\Volume{12345678-90ab-cdef-1234-567890abcdef}\"),
            Some("12345678-90ab-cdef-1234-567890abcdef")
        );
        assert_eq!(volume_guid(r"C:\"), None);
    }

    #[test]
    fn the_subkey_spells_the_per_volume_key() {
        assert_eq!(
            volume_subkey("12345678-90ab-cdef-1234-567890abcdef"),
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{12345678-90ab-cdef-1234-567890abcdef}"
        );
    }
}
