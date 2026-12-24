//! Command inventory discovery.
//!
//! Scans `PATH`, loads shell builtins, and seeds the enrichment catalog with
//! fingerprinted jobs for background help/man probing. The scan is repeated
//! when a `PATH` directory changes.

use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use super::enrichment::cache::{
    cache_is_fresh, fingerprint, fingerprint_matches, load_cache, save_cache,
};
use super::enrichment::known;
use super::enrichment::probe::discover_enrichment;
use super::{CommandCatalog, CommandEntry, DescriptionJob, EnrichmentState};
use crate::clock::now_secs;

const QUEUE_CAPACITY: usize = 64;
const WORKER_COUNT: usize = 2;

/// Shortest time between two looks at the `PATH` directories.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);

/// The commands found by one look at `PATH`.
#[derive(Debug, Default)]
pub(super) struct Inventory {
    pub(super) entries: Vec<CommandEntry>,
    pub(super) jobs: HashMap<String, DescriptionJob>,
    pub(super) directories: Vec<Option<DirectoryStamp>>,
    /// Whether `directories` can prove that nothing changed since the scan.
    pub(super) settled: bool,
}

/// Identity and modification time of a directory. The time changes whenever an
/// entry is added, removed, or replaced.
pub(super) type DirectoryStamp = (u64, u64, i64, i64);

impl Inventory {
    fn scan(path: Option<&OsStr>) -> Self {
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
                    fingerprint: fingerprint(&path, &metadata),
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

impl CommandCatalog {
    /// Lists the commands on this process's `PATH`.
    pub fn discover(cache_file: PathBuf) -> Self {
        Self::discover_in(cache_file, env::var_os("PATH"))
    }

    pub(super) fn discover_in(cache_file: PathBuf, path: Option<OsString>) -> Self {
        let inventory = Inventory::scan(path.as_deref());
        let cache = load_cache(&cache_file);
        let mut state = EnrichmentState::default();
        let now = now_secs();
        for job in inventory.jobs.values() {
            state.restore(job, &cache, now);
        }
        let state = Arc::new(Mutex::new(state));
        let cache = Arc::new(Mutex::new(cache));
        let queue = start_workers(Arc::clone(&state), cache_file, Arc::clone(&cache));
        Self {
            inventory: RwLock::new(Arc::new(inventory)),
            path,
            checked: Mutex::new(Instant::now()),
            cache,
            state,
            queue,
        }
    }

    /// Lists installed commands again when a `PATH` directory changed, so new
    /// programs appear and removed ones disappear without a restart.
    pub fn refresh(&self) {
        // While one request looks, others use what is already known.
        let Ok(mut checked) = self.checked.try_lock() else {
            return;
        };
        if checked.elapsed() >= REFRESH_INTERVAL {
            self.rescan_if_changed();
            *checked = Instant::now();
        }
    }

    pub(super) fn rescan_if_changed(&self) {
        let previous = self.current();
        if previous.settled && directory_stamps(self.path.as_deref()) == previous.directories {
            return;
        }
        let inventory = Inventory::scan(self.path.as_deref());
        {
            let cache = self.cache.lock().expect("description cache lock poisoned");
            let mut state = self.state.lock().expect("command state lock poisoned");
            let unchanged = |job: &DescriptionJob, other: &Inventory| {
                other
                    .jobs
                    .get(&job.name)
                    .is_some_and(|known| known.fingerprint == job.fingerprint)
            };
            for job in previous.jobs.values() {
                if !unchanged(job, &inventory) {
                    state.forget(&job.name);
                }
            }
            let now = now_secs();
            for job in inventory.jobs.values() {
                if !unchanged(job, &previous) {
                    state.restore(job, &cache, now);
                }
            }
        }
        *self.inventory.write().expect("inventory lock poisoned") = Arc::new(inventory);
    }
}

impl EnrichmentState {
    /// Takes over what the cache knows about `job`, unless it is outdated.
    fn restore(&mut self, job: &DescriptionJob, cache: &super::DescriptionCache, now: u64) {
        let Some(cached) = cache.entries.get(&job.name) else {
            return;
        };
        if cached.fingerprint != job.fingerprint || !cache_is_fresh(cached, now) {
            return;
        }
        self.settled.insert(job.name.clone());
        self.store(
            job,
            cached.description.as_ref(),
            &cached.options,
            &cached.subcommands,
            &cached.option_values,
        );
    }

    fn store(
        &mut self,
        job: &DescriptionJob,
        description: Option<&String>,
        options: &[super::OptionMatch],
        subcommands: &[super::SubcommandMatch],
        option_values: &[super::OptionValues],
    ) {
        let name = &job.name;
        if !job.authored_description
            && let Some(description) = description
        {
            self.descriptions.insert(name.clone(), description.clone());
        }
        if !options.is_empty() {
            self.options.insert(name.clone(), options.to_vec());
        }
        if !subcommands.is_empty() {
            self.subcommands.insert(name.clone(), subcommands.to_vec());
        }
        if !option_values.is_empty() {
            self.option_values
                .insert(name.clone(), option_values.to_vec());
        }
    }

    fn forget(&mut self, name: &str) {
        self.descriptions.remove(name);
        self.options.remove(name);
        self.subcommands.remove(name);
        self.option_values.remove(name);
        self.settled.remove(name);
        self.pending.remove(name);
    }
}

fn start_workers(
    state: Arc<Mutex<EnrichmentState>>,
    cache_file: PathBuf,
    cache: Arc<Mutex<super::DescriptionCache>>,
) -> Option<SyncSender<DescriptionJob>> {
    let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
    let receiver = Arc::new(Mutex::new(receiver));
    let mut started = 0;

    for index in 0..WORKER_COUNT {
        let state = Arc::clone(&state);
        let receiver = Arc::clone(&receiver);
        let cache = Arc::clone(&cache);
        let cache_file = cache_file.clone();
        let worker = thread::Builder::new()
            .name(format!("zsuggestion-description-{index}"))
            .spawn(move || description_worker(&receiver, &state, &cache_file, &cache));
        if worker.is_ok() {
            started += 1;
        }
    }

    (started > 0).then_some(sender)
}

fn description_worker(
    receiver: &Mutex<Receiver<DescriptionJob>>,
    state: &Mutex<EnrichmentState>,
    cache_file: &Path,
    cache: &Mutex<super::DescriptionCache>,
) {
    loop {
        let job = {
            let receiver = receiver.lock().expect("description queue lock poisoned");
            receiver.recv()
        };
        let Ok(job) = job else {
            return;
        };

        let unchanged_before = fingerprint_matches(&job);
        let enrichment = if unchanged_before {
            discover_enrichment(&job, cache_file.parent().unwrap_or(Path::new("/tmp")))
        } else {
            super::Enrichment::default()
        };
        let cacheable = unchanged_before && fingerprint_matches(&job);
        {
            let mut state = state.lock().expect("command state lock poisoned");
            // The program may have been replaced or removed meanwhile.
            if state.pending.remove(&job.name) {
                state.settled.insert(job.name.clone());
            }
            if cacheable {
                state.store(
                    &job,
                    enrichment.description.as_ref(),
                    &enrichment.options,
                    &enrichment.subcommands,
                    &enrichment.option_values,
                );
            }
        }

        if cacheable {
            let mut cache = cache.lock().expect("description cache lock poisoned");
            cache.entries.insert(
                job.name,
                super::CachedDescription {
                    fingerprint: job.fingerprint,
                    checked_at_secs: now_secs(),
                    description: enrichment.description,
                    options: enrichment.options,
                    subcommands: enrichment.subcommands,
                    option_values: enrichment.option_values,
                },
            );
            let _ = save_cache(cache_file, &cache);
        }
    }
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(char::is_control)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}
