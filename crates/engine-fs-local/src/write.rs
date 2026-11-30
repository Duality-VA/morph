//! The synchronous bodies of `Vfs::write_file`.
//!
//! The provider checks the scope, the platform's name rules and the 1 MiB
//! limit on the caller's thread, before any platform call. Everything here runs
//! on a blocking thread.
//!
//! `CreateNew` writes one file that must not already exist. `Replace` writes a
//! same-directory temporary file and publishes it with the platform's atomic
//! replacement primitive, so a reader never sees a partially written target
//! and the old bytes stay in place when anything fails before the replace.

use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use engine_core::{EngineError, Entry, ProviderId, Result, VfsPath, WriteMode};

use crate::error::to_engine;
use crate::provider::stat_blocking;
use crate::spi::{PlatformError, PlatformFs, PlatformWriter};

/// The largest byte vector [`crate::LocalFs`] accepts for one write.
pub const MAX_WRITE_BYTES: u64 = 1024 * 1024;

/// One chunk handed to a platform writer.
const CHUNK_BYTES: usize = 64 * 1024;

/// Distinguishes temporary names minted in the same process tick.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `target` in `mode`.
pub(crate) fn write_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    parent: &VfsPath,
    target: &VfsPath,
    bytes: &[u8],
    mode: WriteMode,
) -> Result<Entry> {
    match mode {
        WriteMode::CreateNew => create_new_blocking(platform, provider, parent, target, bytes),
        WriteMode::Replace => replace_blocking(platform, provider, parent, target, bytes),
    }
}

/// [`WriteMode::CreateNew`]: one create-new file, or no change at all.
fn create_new_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    parent: &VfsPath,
    target: &VfsPath,
    bytes: &[u8],
) -> Result<Entry> {
    let mut writer = match platform.create_new(target.as_path()) {
        Ok(writer) => writer,
        Err(PlatformError::AlreadyExists) => {
            return Err(EngineError::AlreadyExists {
                path: target.clone(),
            });
        }
        Err(PlatformError::NotFound) => {
            return Err(EngineError::NotFound {
                path: parent.clone(),
            });
        }
        Err(PlatformError::NotDirectory) => {
            return Err(EngineError::NotDirectory {
                path: parent.clone(),
            });
        }
        Err(other) => return Err(to_engine(other, "write_file", target)),
    };

    if let Err(err) = write_chunks(&mut *writer, bytes, target) {
        drop(writer);
        let _ = platform.remove_file(target.as_path());
        return Err(err);
    }
    if let Err(err) = writer.finish(true) {
        let _ = platform.remove_file(target.as_path());
        return Err(to_engine(err, "write_file", target));
    }

    match stat_blocking(platform, provider, target) {
        Ok(entry) => Ok(entry),
        Err(err) => {
            // The file is the one this call created; remove only it.
            let _ = platform.remove_file(target.as_path());
            Err(err)
        }
    }
}

/// [`WriteMode::Replace`]: write a sibling temporary, then publish it.
fn replace_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    parent: &VfsPath,
    target: &VfsPath,
    bytes: &[u8],
) -> Result<Entry> {
    let meta = match platform.lstat(target.as_path()) {
        Ok(meta) => meta,
        Err(PlatformError::NotFound) => {
            return Err(EngineError::NotFound {
                path: target.clone(),
            });
        }
        Err(other) => return Err(to_engine(other, "write_file", target)),
    };
    match meta.kind {
        engine_core::EntryKind::Directory => {
            return Err(EngineError::IsDirectory {
                path: target.clone(),
            });
        }
        engine_core::EntryKind::Symlink => {
            return Err(EngineError::invalid_path(
                target.display(),
                "write_file will not replace a symbolic link",
            ));
        }
        engine_core::EntryKind::File => {}
        _ => {
            return Err(EngineError::unsupported(
                "write_file: replace of a non-regular file",
            ));
        }
    }

    let (temp_name, mut writer) = create_temp(platform, parent)?;
    let temp = match parent.join(&temp_name) {
        Ok(temp) => temp,
        Err(err) => {
            drop(writer);
            let _ = platform.remove_file(&parent.as_path().join(&temp_name));
            return Err(EngineError::Internal {
                message: format!("write_file {}: {err}", target.display()),
            });
        }
    };

    if let Err(err) = write_chunks(&mut *writer, bytes, target) {
        drop(writer);
        let _ = platform.remove_file(temp.as_path());
        return Err(err);
    }
    if let Err(err) = writer.finish(true) {
        let _ = platform.remove_file(temp.as_path());
        return Err(to_engine(err, "write_file", target));
    }
    if let Err(err) = platform.replace_file(temp.as_path(), target.as_path()) {
        let _ = platform.remove_file(temp.as_path());
        return Err(to_engine(err, "write_file", target));
    }

    stat_blocking(platform, provider, target)
}

/// Writes every chunk, classifying a failure against the caller's target.
fn write_chunks(writer: &mut dyn PlatformWriter, bytes: &[u8], target: &VfsPath) -> Result<()> {
    for chunk in bytes.chunks(CHUNK_BYTES) {
        writer
            .write_chunk(chunk)
            .map_err(|err| to_engine(err, "write_file", target))?;
    }
    Ok(())
}

/// Creates an unpredictable create-new temporary file in `parent`.
fn create_temp<P: PlatformFs + ?Sized>(
    platform: &P,
    parent: &VfsPath,
) -> Result<(String, Box<dyn PlatformWriter>)> {
    for _ in 0..16 {
        let name = temp_name();
        let path: PathBuf = parent.as_path().join(&name);
        match platform.create_new(&path) {
            Ok(writer) => return Ok((name, writer)),
            Err(PlatformError::AlreadyExists) => continue,
            Err(PlatformError::NotFound) => {
                return Err(EngineError::NotFound {
                    path: parent.clone(),
                });
            }
            Err(other) => return Err(to_engine(other, "write_file", parent)),
        }
    }
    Err(EngineError::AlreadyExists {
        path: parent.clone(),
    })
}

/// An unpredictable, valid, single-component temporary name.
fn temp_name() -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0),
    );
    hasher.write_u32(std::process::id());
    hasher.write_u64(TEMP_COUNTER.fetch_add(1, Ordering::Relaxed));
    format!(".morph-write-{:016x}", hasher.finish())
}
