//! What is known about each program, and the background workers that look up
//! the rest.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use super::cache::{CachedDescription, DescriptionCache};
use super::probe::discover_enrichment;
use super::{DescriptionJob, Enrichment};
use crate::clock::now_secs;

const QUEUE_CAPACITY: usize = 64;
const WORKER_COUNT: usize = 2;

/// The programs that can be looked up, by command name.
pub type Jobs = HashMap<String, DescriptionJob>;

#[derive(Debug, Default)]
pub struct EnrichmentState {
    pub(in crate::catalog) known: HashMap<String, Enrichment>,
    /// Programs that need no lookup, whether or not it found anything.
    pub(in crate::catalog) settled: HashSet<String>,
    pending: HashSet<String>,
}

impl EnrichmentState {
    /// Takes over what the cache knows about `job`, unless it is outdated.
    fn restore(&mut self, job: &DescriptionJob, cache: &DescriptionCache, now: u64) {
        let Some(cached) = cache.entries.get(&job.name) else {
            return;
        };
        if cached.fingerprint != job.fingerprint || !cached.is_fresh(now) {
            return;
        }
        self.settled.insert(job.name.clone());
        self.store(&job.name, cached.enrichment.clone());
    }

    fn store(&mut self, name: &str, mut found: Enrichment) {
        if let Some(previous) = self.known.remove(name) {
            found.fill_gaps(previous);
        }
        self.known.insert(name.to_owned(), found);
    }

    fn forget(&mut self, name: &str) {
        self.known.remove(name);
        self.settled.remove(name);
        self.pending.remove(name);
    }
}

/// Answers from memory and queues what is missing. Nothing here waits for a
/// lookup.
#[derive(Debug, Default)]
pub struct Enricher {
    pub(in crate::catalog) state: Arc<Mutex<EnrichmentState>>,
    cache: Arc<Mutex<DescriptionCache>>,
    pub(in crate::catalog) queue: Option<SyncSender<DescriptionJob>>,
}

impl Enricher {
    /// Loads the cache for `jobs` and starts the workers.
    pub fn start(cache_file: PathBuf, jobs: &Jobs) -> Self {
        let cache = DescriptionCache::load(&cache_file);
        let mut state = EnrichmentState::default();
        let now = now_secs();
        for job in jobs.values() {
            state.restore(job, &cache, now);
        }
        let state = Arc::new(Mutex::new(state));
        let cache = Arc::new(Mutex::new(cache));
        let queue = start_workers(&state, &cache_file, &cache);
        Self {
            state,
            cache,
            queue,
        }
    }

    /// Forgets programs that were replaced or removed between two scans, and
    /// restores what the cache knows about new ones.
    pub fn update(&self, previous: &Jobs, current: &Jobs) {
        let cache = self.cache.lock().expect("description cache lock poisoned");
        let mut state = self.state.lock().expect("command state lock poisoned");
        let unchanged = |job: &DescriptionJob, others: &Jobs| {
            others
                .get(&job.name)
                .is_some_and(|other| other.fingerprint == job.fingerprint)
        };
        for job in previous.values() {
            if !unchanged(job, current) {
                state.forget(&job.name);
            }
        }
        let now = now_secs();
        for job in current.values() {
            if !unchanged(job, previous) {
                state.restore(job, &cache, now);
            }
        }
    }

    /// Knows one program and never looks up another.
    #[cfg(test)]
    pub fn knowing(name: &str, enrichment: Enrichment) -> Self {
        let state = EnrichmentState {
            known: HashMap::from([(name.to_owned(), enrichment)]),
            settled: HashSet::from([name.to_owned()]),
            ..EnrichmentState::default()
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            ..Self::default()
        }
    }

    pub fn lock(&self) -> Enrichments<'_> {
        Enrichments {
            state: self.state.lock().expect("command state lock poisoned"),
            queue: self.queue.as_ref(),
        }
    }
}

/// Exclusive access to what is known, for the length of one query.
pub struct Enrichments<'a> {
    state: MutexGuard<'a, EnrichmentState>,
    queue: Option<&'a SyncSender<DescriptionJob>>,
}

impl Enrichments<'_> {
    pub fn get(&self, name: &str) -> Option<&Enrichment> {
        self.state.known.get(name)
    }

    /// Queues `job` unless that already happened. Returns whether its result is
    /// still to come.
    pub fn request(&mut self, job: &DescriptionJob) -> bool {
        let Some(queue) = self.queue else {
            return false;
        };
        let state = &mut *self.state;
        if state.settled.contains(&job.name) {
            return false;
        }
        if state.pending.insert(job.name.clone()) {
            match queue.try_send(job.clone()) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    state.pending.remove(&job.name);
                }
                Err(TrySendError::Disconnected(_)) => {
                    state.pending.remove(&job.name);
                    state.settled.insert(job.name.clone());
                    return false;
                }
            }
        }
        true
    }
}

fn start_workers(
    state: &Arc<Mutex<EnrichmentState>>,
    cache_file: &Path,
    cache: &Arc<Mutex<DescriptionCache>>,
) -> Option<SyncSender<DescriptionJob>> {
    let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
    let receiver = Arc::new(Mutex::new(receiver));
    let mut started = 0;

    for index in 0..WORKER_COUNT {
        let state = Arc::clone(state);
        let receiver = Arc::clone(&receiver);
        let cache = Arc::clone(cache);
        let cache_file = cache_file.to_owned();
        let worker = thread::Builder::new()
            .name(format!("zsuggestion-description-{index}"))
            .spawn(move || run_worker(&receiver, &state, &cache_file, &cache));
        if worker.is_ok() {
            started += 1;
        }
    }

    (started > 0).then_some(sender)
}

fn run_worker(
    receiver: &Mutex<Receiver<DescriptionJob>>,
    state: &Mutex<EnrichmentState>,
    cache_file: &Path,
    cache: &Mutex<DescriptionCache>,
) {
    loop {
        let job = {
            let receiver = receiver.lock().expect("description queue lock poisoned");
            receiver.recv()
        };
        let Ok(job) = job else {
            return;
        };

        let unchanged_before = job.is_current();
        let enrichment = if unchanged_before {
            discover_enrichment(&job, cache_file.parent().unwrap_or(Path::new("/tmp")))
        } else {
            Enrichment::default()
        };
        let cacheable = unchanged_before && job.is_current();
        {
            let mut state = state.lock().expect("command state lock poisoned");
            // The program may have been replaced or removed meanwhile.
            if state.pending.remove(&job.name) {
                state.settled.insert(job.name.clone());
            }
            if cacheable {
                state.store(&job.name, enrichment.clone());
            }
        }

        if cacheable {
            let mut cache = cache.lock().expect("description cache lock poisoned");
            cache.entries.insert(
                job.name,
                CachedDescription {
                    fingerprint: job.fingerprint,
                    checked_at_secs: now_secs(),
                    enrichment,
                },
            );
            let _ = cache.save(cache_file);
        }
    }
}
