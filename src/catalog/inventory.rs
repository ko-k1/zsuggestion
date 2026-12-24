//! Command inventory discovery.
//!
//! Scans `PATH`, adds shell builtins, and fingerprints each program so that
//! enrichment can tell when it is replaced.

use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use super::enrichment::{DescriptionJob, ExecutableFingerprint, Jobs, known};
use super::{CommandEntry, is_name_byte};
use crate::clock::now_secs;

/// The commands found by one look at `PATH`.
#[derive(Debug, Default)]
pub(super) struct Inventory {
    pub(super) entries: Vec<CommandEntry>,
    pub(super) jobs: Jobs,
    pub(super) directories: Vec<Option<DirectoryStamp>>,
    /// Whether `directories` can prove that nothing changed since the scan.
    pub(super) settled: bool,
}

/// Identity and modification time of a directory. The time changes whenever an
/// entry is added, removed, or replaced.
pub(super) type DirectoryStamp = (u64, u64, i64, i64);

impl Inventory {
    pub(super) fn scan(path: Option<&OsStr>) -> Self {
        // Taken first, so a change during the scan is noticed next time.
        let directories = directory_stamps(path);
        // Modification times advance in steps of some milliseconds, so another
        // change right after a recent one may leave them as they are.
        let now = now_secs() as i64;
        let settled = directories
            .iter()
            .flatten()
            .all(|(_, _, modified_secs, _)| now.abs_diff(*modified_secs) > 1);
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        let mut jobs = HashMap::new();

        for (name, description) in known::SHELL_BUILTINS {
            seen.insert((*name).to_owned());
            entries.push(CommandEntry {
                name: (*name).to_owned(),
                description: (*description).to_owned(),
            });
        }

        for directory in path.into_iter().flat_map(env::split_paths) {
            let Ok(children) = fs::read_dir(&directory) else {
                continue;
            };
            for child in children.flatten() {
                let Some(name) = child.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !valid_name(&name) || jobs.contains_key(&name) {
                    continue;
                }
                let path = child.path();
                let Ok(metadata) = fs::metadata(&path) else {
                    continue;
                };
                if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
                    continue;
                }
                let authored = known::description(&name);
                let authored_description = !seen.insert(name.clone()) || authored.is_some();
                if !authored_description || authored.is_some() {
                    entries.push(CommandEntry {
                        description: authored
                            .map(str::to_owned)
                            .unwrap_or_else(|| known::fallback(&path)),
                        name: name.clone(),
                    });
                }
                let job = DescriptionJob {
                    name: name.clone(),
                    fingerprint: ExecutableFingerprint::new(&path, &metadata),
                    path,
                    authored_description,
                };
                jobs.insert(name, job);
            }
        }

        entries.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        Self {
            entries,
            jobs,
            directories,
            settled,
        }
    }

    /// Returns whether another scan of `path` would certainly find the same.
    pub(super) fn is_current(&self, path: Option<&OsStr>) -> bool {
        self.settled && directory_stamps(path) == self.directories
    }
}

fn directory_stamps(path: Option<&OsStr>) -> Vec<Option<DirectoryStamp>> {
    path.into_iter()
        .flat_map(env::split_paths)
        .map(|directory| {
            let metadata = fs::metadata(directory).ok()?;
            Some((
                metadata.dev(),
                metadata.ino(),
                metadata.mtime(),
                metadata.mtime_nsec(),
            ))
        })
        .collect()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(is_name_byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_shell_metacharacters_in_names() {
        assert!(valid_name("aws-vault"));
        assert!(!valid_name("bad command"));
        assert!(!valid_name("bad;command"));
    }
}
