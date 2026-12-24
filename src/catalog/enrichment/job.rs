//! One program to look up, identified by its executable file.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct DescriptionJob {
    pub name: String,
    pub path: PathBuf,
    pub fingerprint: ExecutableFingerprint,
    /// Whether the catalog has reviewed wording that parsed text never replaces.
    pub authored_description: bool,
}

impl DescriptionJob {
    /// Returns whether the program is still the one the job was created for.
    pub(super) fn is_current(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|metadata| {
            ExecutableFingerprint::new(&self.path, &metadata) == self.fingerprint
        })
    }
}

/// Identity of an executable file, which changes when it is upgraded or
/// replaced.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExecutableFingerprint {
    path: PathBuf,
    size: u64,
    device: u64,
    inode: u64,
    mode: u32,
    modified_secs: i64,
    modified_nanos: i64,
    changed_secs: i64,
    changed_nanos: i64,
}

impl ExecutableFingerprint {
    pub fn new(path: &Path, metadata: &fs::Metadata) -> Self {
        Self {
            path: path.to_path_buf(),
            size: metadata.len(),
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode(),
            modified_secs: metadata.mtime(),
            modified_nanos: metadata.mtime_nsec(),
            changed_secs: metadata.ctime(),
            changed_nanos: metadata.ctime_nsec(),
        }
    }
}
