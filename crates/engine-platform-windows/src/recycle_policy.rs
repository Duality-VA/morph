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
//!   does not fit is deleted. `0` is a **literal zero**, not "use the global
//!   default": a Windows 11 26200 laptop permanently deleted both a 1 KiB
//!   file and a directory under `MaxCapacity = 0` and reported success. An
//!   absent value means no explicit limit, and an absent `NukeOnDelete` means
//!   zero.
//!
//! The volume GUID of the drive holding the path comes from
//! `GetVolumePathNameW` + `GetVolumeNameForVolumeMountPointW`, so the read is
//! for the item's own volume, not every volume.
//!
//! # Directories and the delete-confirmation dialog
//!
//! A directory is checked by its **tree size**, summed with a walk that stops
//! as soon as the running total crosses the capacity — the cost is bounded by
//! `MaxCapacity`, not by the tree. Links and junctions are counted as
//! themselves, never followed, matching what the shell recycles. A tree that
//! cannot be fully read is refused ([`Refusal::TreeUnreadable`]): an
//! unmeasurable tree must not be handed to a shell that might destroy it.
//!
//! Whether the shell *asks* before an oversized delete depends on the user's
//! "display delete confirmation dialog" setting: with it on, a laptop dialog
//! blocks the call until a human answers (observed on 26200); with it off —
//! the VM, and many dev machines — the identical call deletes silently and
//! reports success. A background engine cannot rely on that dialog, which is
//! why the policy is checked here rather than left to the shell.
//!
//! # What this cannot promise
//!
//! `MaxCapacity` is the *total* bin size, not a per-entry limit: a bin already
//! full of other entries can still silently delete a small file. Closing the
//! observed paths is the minimum a shell API can detect; a hard guarantee
//! would need a signal `IFileOperation` does not expose.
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

use std::path::Path;

#[cfg(windows)]
use std::ffi::OsStr;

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
    /// An entry — a file, or a directory's whole tree — larger than the bin's
    /// total capacity, `MaxCapacity`, in megabytes. A capacity of `0` refuses
    /// every entry: the shell treats it as a literal zero and deletes.
    TooLarge {
        /// The entry's size in bytes: a file's own length, or the summed tree
        /// size of a directory (possibly partial — the walk stops once the
        /// capacity is crossed).
        size: u64,
        /// The configured `MaxCapacity`.
        capacity_mb: u32,
    },
    /// A directory whose tree could not be fully read, so its size cannot be
    /// proven to fit. Refusing is the fail-safe direction: the shell's
    /// "success" for an oversized delete is silent.
    TreeUnreadable,
}

/// Reads the per-volume Recycle Bin policy that would make the shell delete
/// `path` permanently while reporting success, or `None` when the volume's
/// bin would keep the entry — or when the policy cannot be read, which leaves
/// the shell to decide, as before the pre-check existed.
///
/// `meta` is the entry's own `symlink_metadata`: a file is checked by its
/// length, a directory by its tree size (bounded walk, links never followed),
/// and a link as itself.
#[cfg(windows)]
pub(crate) fn refusal_for(path: &Path, meta: &std::fs::Metadata) -> Option<Refusal> {
    let subkey = volume_subkey_of(path)?;

    if reg_dword(&subkey, "NukeOnDelete").is_some_and(|nuke| nuke != 0) {
        return Some(Refusal::Disabled);
    }
    let capacity_mb = reg_dword(&subkey, "MaxCapacity")?;
    let size = if meta.file_type().is_dir() {
        match tree_size_up_to(path, capacity_bytes(capacity_mb)) {
            Ok(size) => size,
            Err(()) => return Some(Refusal::TreeUnreadable),
        }
    } else {
        meta.len()
    };
    exceeds(size, capacity_mb)
}

/// `capacity_mb` megabytes in bytes.
fn capacity_bytes(capacity_mb: u32) -> u64 {
    u64::from(capacity_mb) * 1024 * 1024
}

/// Whether `size` cannot fit `capacity_mb` megabytes. A capacity of `0` is a
/// literal zero — the shell deletes every entry under it — so it refuses any
/// size, including an empty directory.
///
/// Pure, so the unit pinning the megabyte reading of `MaxCapacity` runs on
/// every target.
fn exceeds(size: u64, capacity_mb: u32) -> Option<Refusal> {
    (capacity_mb == 0 || size > capacity_bytes(capacity_mb))
        .then_some(Refusal::TooLarge { size, capacity_mb })
}

/// The summed size of every file under `root`, stopping as soon as the total
/// crosses `limit` — the answer only needs to distinguish "fits" from "does
/// not fit", so the walk's cost is bounded by the capacity, not the tree.
///
/// Links and junctions are counted as themselves (`symlink_metadata`, never
/// followed), matching what the shell recycles. Any entry that cannot be read
/// is an error: an unmeasurable tree must not be passed to the shell.
///
/// Pure `std`, so it is unit-tested on every target.
fn tree_size_up_to(root: &Path, limit: u64) -> Result<u64, ()> {
    let mut total = 0u64;
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|_| ())?;
        for entry in entries {
            let entry = entry.map_err(|_| ())?;
            let meta = entry.metadata().map_err(|_| ())?;
            if meta.file_type().is_dir() {
                pending.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
                if total > limit {
                    return Ok(total);
                }
            }
        }
    }
    Ok(total)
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
        assert_eq!(exceeds(64 * 1024, 1), None);
        assert_eq!(
            exceeds(2 * 1024 * 1024, 1),
            Some(Refusal::TooLarge {
                size: 2 * 1024 * 1024,
                capacity_mb: 1
            })
        );
    }

    #[test]
    fn a_capacity_of_zero_refuses_every_entry_including_an_empty_one() {
        // Observed on a Windows 11 26200 laptop: under `MaxCapacity = 0` the
        // shell permanently deleted a 1 KiB file and a directory, reporting
        // success. Zero is a literal limit, not "the global default".
        assert!(exceeds(0, 0).is_some());
        assert!(exceeds(1, 0).is_some());
    }

    #[test]
    fn a_tree_that_fits_is_summed_exactly() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("a.bin"), vec![0u8; 100]).unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("b.bin"), vec![0u8; 250]).unwrap();
        assert_eq!(tree_size_up_to(dir.path(), 1024), Ok(350));
    }

    #[test]
    fn a_tree_over_the_limit_stops_early() {
        let dir = tempfile::tempdir().expect("temp dir");
        for i in 0..4 {
            std::fs::write(dir.path().join(format!("{i}.bin")), vec![0u8; 100]).unwrap();
        }
        // The total crosses 150 after the second file; the answer only needs
        // to say "over", so the walk must not sum the whole tree.
        let size = tree_size_up_to(dir.path(), 150).expect("readable tree");
        assert!(size > 150);
    }

    #[test]
    fn an_empty_tree_is_zero() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(tree_size_up_to(dir.path(), 0), Ok(0));
    }

    #[test]
    fn an_unreadable_tree_is_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(tree_size_up_to(&dir.path().join("gone"), 1024), Err(()));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_counted_as_itself_never_followed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("big.bin"), vec![0u8; 4096]).unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink(&target, root.join("link")).unwrap();
        // Following the link would count 4096; counting it as itself does not.
        let size = tree_size_up_to(&root, 1024).expect("readable tree");
        assert!(size < 4096, "the link's target must not be summed: {size}");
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
