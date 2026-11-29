//! Where delivered files go: a private default location that is cleaned of old files, or the
//! caller's own directory, which forager never cleans.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use thiserror::Error;

use crate::cache_dir::cache_directory;
use crate::secure_fs::{create_new_private_file, ensure_private_directory};

/// How long a file stays in the default location.
const KEPT_FOR: Duration = Duration::from_hours(7 * 24);
const STEM_MAX_CHARS: usize = 80;

#[derive(Debug, Error)]
pub(crate) enum DeliveryError {
    /// The caller's directory cannot hold a new file.
    #[error("cannot write to the --out-dir {}: {source}", path.display())]
    OutDir { path: PathBuf, source: io::Error },
    #[error("cannot write the body to {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

/// The directory a delivered file goes to.
#[derive(Clone, Debug)]
pub(crate) enum Destination {
    /// forager's private directory, where files older than a week are removed whenever a file
    /// is written.
    Default(PathBuf),
    /// The caller's directory, where forager removes nothing.
    OutDir(PathBuf),
}

impl Destination {
    /// The default location: `docs` in forager's cache directory, or in the system temporary
    /// directory when there is no cache directory.
    pub(crate) fn default_location() -> Self {
        Self::Default(cache_directory().map_or_else(
            || std::env::temp_dir().join("forager-docs"),
            |cache| cache.join("docs"),
        ))
    }

    /// The caller's directory, created when missing and checked by creating and removing a file
    /// in it, so a directory that cannot be written fails before any request.
    ///
    /// # Errors
    ///
    /// The directory cannot be created or written.
    pub(crate) fn out_dir(path: PathBuf) -> Result<Self, DeliveryError> {
        let probe = fs::create_dir_all(&path).and_then(|()| {
            tempfile::Builder::new()
                .prefix(".forager-")
                .tempfile_in(&path)
        });
        match probe {
            Ok(_) => Ok(Self::OutDir(path)),
            Err(source) => Err(DeliveryError::OutDir { path, source }),
        }
    }

    /// Writes `text` to a new file named after `stem` and returns its path. A name is never
    /// reused: each file gets a fresh suffix, and a name that exists is tried again.
    pub(super) fn write(&self, stem: &str, text: &str) -> Result<PathBuf, DeliveryError> {
        let directory = match self {
            Self::Default(directory) => {
                ensure_private_directory(directory).map_err(|source| DeliveryError::Write {
                    path: directory.clone(),
                    source,
                })?;
                remove_old_files(directory, SystemTime::now());
                directory
            }
            Self::OutDir(directory) => directory,
        };
        let stem = readable(stem);
        loop {
            let path = directory.join(format!("{stem}-{:06x}.md", fastrand::u32(..0x0100_0000)));
            let created = match self {
                Self::Default(_) => create_new_private_file(&path),
                Self::OutDir(_) => OpenOptions::new().write(true).create_new(true).open(&path),
            };
            let error = match created.and_then(|mut file| file.write_all(text.as_bytes())) {
                Ok(()) => return Ok(path),
                Err(error) => error,
            };
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(match self {
                    Self::Default(_) => DeliveryError::Write {
                        path,
                        source: error,
                    },
                    Self::OutDir(directory) => DeliveryError::OutDir {
                        path: directory.clone(),
                        source: error,
                    },
                });
            }
        }
    }
}

/// A file name stem of letters, digits, `.`, `_` and `-` only.
fn readable(stem: &str) -> String {
    let mut readable = String::new();
    for character in stem.chars() {
        let character = if character.is_ascii_alphanumeric() || matches!(character, '.' | '_') {
            character
        } else {
            '-'
        };
        if !(character == '-' && (readable.is_empty() || readable.ends_with('-'))) {
            readable.push(character);
        }
    }
    let readable = readable
        .chars()
        .take(STEM_MAX_CHARS)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned();
    if readable.is_empty() {
        "document".to_owned()
    } else {
        readable
    }
}

/// Removes the files in `directory` last modified more than a week before `now`; a file that
/// cannot be read or removed stays.
fn remove_old_files(directory: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let old = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > KEPT_FOR);
        if metadata.is_file() && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}
