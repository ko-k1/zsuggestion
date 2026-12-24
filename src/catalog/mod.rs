//! Installed-command inventory with lazy, cached enrichment.
//!
//! [`CommandCatalog`] answers prefix queries for command names, options,
//! subcommands, and option values without blocking. `inventory` lists what
//! `PATH` offers; `enrichment` looks up the rest in the background and keeps it
//! in a cache.

mod enrichment;
mod inventory;

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use enrichment::{DescriptionJob, Enricher, Enrichment, Enrichments};
use inventory::Inventory;

pub use enrichment::{OptionMatch, SubcommandMatch, ValueMatch};

/// Shortest time between two looks at the `PATH` directories.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandMatch {
    pub name: String,
    pub description: String,
    pub description_pending: bool,
}

/// What is known so far, and whether a background lookup may add to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matches<T> {
    pub entries: Vec<T>,
    pub pending: bool,
}

#[derive(Debug)]
pub struct CommandCatalog {
    inventory: RwLock<Arc<Inventory>>,
    /// The `PATH` value that `inventory` was read from.
    path: Option<OsString>,
    /// When the `PATH` directories were last looked at.
    checked: Mutex<Instant>,
    enricher: Enricher,
}

impl Default for CommandCatalog {
    fn default() -> Self {
        Self {
            inventory: RwLock::default(),
            path: None,
            checked: Mutex::new(Instant::now()),
            enricher: Enricher::default(),
        }
    }
}

impl CommandCatalog {
    /// Lists the commands on this process's `PATH`.
    pub fn discover(cache_file: PathBuf) -> Self {
        Self::discover_in(cache_file, env::var_os("PATH"))
    }

    fn discover_in(cache_file: PathBuf, path: Option<OsString>) -> Self {
        let inventory = Inventory::scan(path.as_deref());
        let enricher = Enricher::start(cache_file, &inventory.jobs);
        Self {
            inventory: RwLock::new(Arc::new(inventory)),
            path,
            checked: Mutex::new(Instant::now()),
            enricher,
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

    fn rescan_if_changed(&self) {
        let previous = self.current();
        if previous.is_current(self.path.as_deref()) {
            return;
        }
        let inventory = Inventory::scan(self.path.as_deref());
        self.enricher.update(&previous.jobs, &inventory.jobs);
        *self.inventory.write().expect("inventory lock poisoned") = Arc::new(inventory);
    }

    fn current(&self) -> Arc<Inventory> {
        Arc::clone(&self.inventory.read().expect("inventory lock poisoned"))
    }

    /// Returns the commands whose names start with `prefix`: an exact match
    /// first, then by `rank` (lower is better), then by name.
    ///
    /// Ranking happens before `limit` applies, and only returned commands are
    /// queued for enrichment.
    pub fn matching(
        &self,
        prefix: &str,
        limit: usize,
        rank: impl Fn(&str) -> usize,
    ) -> Vec<CommandMatch> {
        let inventory = self.current();
        let mut matches: Vec<_> = inventory
            .entries
            .iter()
            .filter(|entry| entry.name.starts_with(prefix))
            .collect();
        matches.sort_by_cached_key(|entry| (entry.name != prefix, rank(&entry.name)));

        let mut enrichments = self.enricher.lock();
        matches
            .into_iter()
            .take(limit)
            .map(|entry| {
                let job = inventory.jobs.get(&entry.name);
                let pending = job.is_some_and(|job| enrichments.request(job));
                CommandMatch {
                    name: entry.name.clone(),
                    description: describe(entry, job, &enrichments),
                    description_pending: pending && !has_authored_description(job),
                }
            })
            .collect()
    }

    pub fn matching_options(&self, command: &str, prefix: &str) -> Matches<OptionMatch> {
        self.matching_enrichment(command, |known| {
            known
                .options
                .iter()
                .filter(|option| option.spelling.starts_with(prefix))
                .cloned()
                .collect()
        })
    }

    pub fn matching_subcommands(&self, command: &str, prefix: &str) -> Matches<SubcommandMatch> {
        self.matching_enrichment(command, |known| {
            known
                .subcommands
                .iter()
                .filter(|subcommand| subcommand.name.starts_with(prefix))
                .cloned()
                .collect()
        })
    }

    pub fn matching_values(
        &self,
        command: &str,
        option: &str,
        prefix: &str,
    ) -> Matches<ValueMatch> {
        self.matching_enrichment(command, |known| {
            known
                .option_values
                .iter()
                .find(|values| values.option == option)
                .into_iter()
                .flat_map(|values| &values.values)
                .filter(|value| value.value.starts_with(prefix))
                .cloned()
                .collect()
        })
    }

    /// Selects from what is known about `command`, which is queued for a lookup
    /// if that has not happened yet.
    fn matching_enrichment<T>(
        &self,
        command: &str,
        select: impl FnOnce(&Enrichment) -> Vec<T>,
    ) -> Matches<T> {
        let inventory = self.current();
        let Some(job) = inventory.jobs.get(command) else {
            return Matches {
                entries: Vec::new(),
                pending: false,
            };
        };
        let mut enrichments = self.enricher.lock();
        let pending = enrichments.request(job);
        let entries = enrichments.get(command).map(select).unwrap_or_default();
        Matches { entries, pending }
    }

    /// Returns every command by name, without queueing any for enrichment.
    pub fn inventory(&self) -> Vec<CommandMatch> {
        let inventory = self.current();
        let enrichments = self.enricher.lock();
        inventory
            .entries
            .iter()
            .map(|entry| CommandMatch {
                name: entry.name.clone(),
                description: describe(entry, inventory.jobs.get(&entry.name), &enrichments),
                description_pending: false,
            })
            .collect()
    }

    #[cfg(test)]
    pub fn from_entries(entries: impl IntoIterator<Item = CommandEntry>) -> Self {
        let mut entries: Vec<_> = entries.into_iter().collect();
        entries.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        Self {
            inventory: RwLock::new(Arc::new(Inventory {
                entries,
                ..Inventory::default()
            })),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub fn from_options(command: &str, options: Vec<OptionMatch>) -> Self {
        Self::from_structured(command, options, Vec::new(), Vec::new())
    }

    #[cfg(test)]
    pub fn from_structured(
        command: &str,
        options: Vec<OptionMatch>,
        subcommands: Vec<SubcommandMatch>,
        option_values: Vec<(String, Vec<ValueMatch>)>,
    ) -> Self {
        let entry = CommandEntry {
            name: command.to_owned(),
            description: "Test command".to_owned(),
        };
        let job = DescriptionJob {
            name: command.to_owned(),
            path: PathBuf::from(command),
            fingerprint: Default::default(),
            authored_description: true,
        };
        let enrichment = Enrichment {
            description: None,
            options,
            subcommands,
            option_values: option_values
                .into_iter()
                .map(|(option, values)| enrichment::OptionValues { option, values })
                .collect(),
        };
        Self {
            inventory: RwLock::new(Arc::new(Inventory {
                entries: vec![entry],
                jobs: [(command.to_owned(), job)].into(),
                ..Inventory::default()
            })),
            enricher: Enricher::knowing(command, enrichment),
            ..Self::default()
        }
    }
}

/// Reviewed wording wins over parsed text, which wins over a generic fallback.
fn describe(
    entry: &CommandEntry,
    job: Option<&DescriptionJob>,
    enrichments: &Enrichments,
) -> String {
    let parsed = if has_authored_description(job) {
        None
    } else {
        enrichments
            .get(&entry.name)
            .and_then(|known| known.description.as_ref())
    };
    parsed.unwrap_or(&entry.description).clone()
}

fn has_authored_description(job: Option<&DescriptionJob>) -> bool {
    job.is_some_and(|job| job.authored_description)
}

/// Bytes that names of commands and subcommands consist of.
pub(crate) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;
    use tempfile::tempdir;

    #[test]
    fn matches_sorted_prefixes() {
        let catalog = CommandCatalog::from_entries([
            CommandEntry {
                name: "atlas".to_owned(),
                description: "MongoDB Atlas".to_owned(),
            },
            CommandEntry {
                name: "arch".to_owned(),
                description: "Architecture".to_owned(),
            },
        ]);

        let names: Vec<_> = catalog
            .matching("a", 10, |_| 0)
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["arch", "atlas"]);
    }

    fn only_job(job: DescriptionJob) -> RwLock<Arc<Inventory>> {
        RwLock::new(Arc::new(Inventory {
            jobs: [(job.name.clone(), job)].into(),
            ..Inventory::default()
        }))
    }

    #[test]
    fn notices_installed_replaced_and_removed_programs() {
        let directory = tempdir().unwrap();
        let bin = directory.path().join("bin");
        let install = |name: &str, body: &str| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir_all(&bin).unwrap();
            // Replaced through a rename, as package managers do.
            let temporary = bin.join(".new");
            std::fs::write(&temporary, body).unwrap();
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&temporary, bin.join(name)).unwrap();
        };
        let catalog = CommandCatalog::discover_in(
            directory.path().join("cache.json"),
            Some(bin.clone().into_os_string()),
        );
        let listed = || -> Vec<_> {
            catalog.rescan_if_changed();
            catalog
                .matching("zsg-", 8, |_| 0)
                .into_iter()
                .map(|command| command.name)
                .collect()
        };
        // The directory itself may appear later, too.
        assert!(listed().is_empty());
        install("zsg-one", "1");
        assert_eq!(listed(), ["zsg-one"]);
        install("zsg-two", "2");
        assert_eq!(listed(), ["zsg-one", "zsg-two"]);

        let remember = |name: &str| {
            let mut state = catalog.enricher.state.lock().unwrap();
            state.known.insert(name.to_owned(), described("old"));
            state.settled.insert(name.to_owned());
        };
        remember("zsg-one");
        remember("zsg-two");
        install("zsg-two", "a newer version");
        catalog.rescan_if_changed();
        {
            let state = catalog.enricher.state.lock().unwrap();
            assert!(state.settled.contains("zsg-one"));
            assert!(!state.settled.contains("zsg-two"));
            assert!(!state.known.contains_key("zsg-two"));
        }
        std::fs::remove_file(bin.join("zsg-one")).unwrap();
        assert_eq!(listed(), ["zsg-two"]);
    }

    #[test]
    fn ranks_matches_before_applying_the_limit() {
        let catalog =
            CommandCatalog::from_entries(["g", "g++", "gawk", "git"].map(|name| CommandEntry {
                name: name.to_owned(),
                description: String::new(),
            }));

        let names: Vec<_> = catalog
            .matching("g", 2, |name| usize::from(name != "git"))
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["g", "git"]);
    }

    fn described(description: &str) -> Enrichment {
        Enrichment {
            description: Some(description.to_owned()),
            ..Enrichment::default()
        }
    }

    #[test]
    fn authored_descriptions_remain_preferred_during_enrichment() {
        let job = test_job("cargo", true);
        let catalog = CommandCatalog {
            inventory: RwLock::new(Arc::new(Inventory {
                entries: vec![CommandEntry {
                    name: "cargo".to_owned(),
                    description: "Rust package manager and build tool".to_owned(),
                }],
                jobs: [("cargo".to_owned(), job)].into(),
                ..Inventory::default()
            })),
            enricher: Enricher::knowing("cargo", described("Parsed description")),
            ..CommandCatalog::default()
        };

        assert_eq!(
            catalog.matching("cargo", 1, |_| 0)[0].description,
            "Rust package manager and build tool"
        );
    }

    #[test]
    fn matches_cached_options_by_prefix_for_an_exact_command() {
        let options = vec![
            OptionMatch {
                spelling: "--all".to_owned(),
                description: "Include all".to_owned(),
            },
            OptionMatch {
                spelling: "--color".to_owned(),
                description: "Control color".to_owned(),
            },
            OptionMatch {
                spelling: "-v".to_owned(),
                description: "Verbose".to_owned(),
            },
        ];
        let catalog = CommandCatalog {
            inventory: only_job(test_job("tool", false)),
            enricher: Enricher::knowing(
                "tool",
                Enrichment {
                    options,
                    ..Enrichment::default()
                },
            ),
            ..CommandCatalog::default()
        };

        let matches = catalog.matching_options("tool", "--");
        assert_eq!(matches.entries[0].spelling, "--all");
        assert!(!matches.pending);
        assert!(catalog.matching_options("unknown", "-").entries.is_empty());
        assert!(!catalog.matching_options("unknown", "-").pending);
    }

    #[test]
    fn unsettled_options_report_pending_without_blocking_on_a_full_queue() {
        let (sender, _receiver) = sync_channel(1);
        sender.try_send(test_job("queued", false)).unwrap();
        let mut enricher = Enricher::default();
        enricher.queue = Some(sender);
        let catalog = CommandCatalog {
            inventory: only_job(test_job("tool", false)),
            enricher,
            ..CommandCatalog::default()
        };
        let started = Instant::now();

        let matches = catalog.matching_options("tool", "--");

        assert!(matches.entries.is_empty());
        assert!(matches.pending);
        assert!(started.elapsed() < Duration::from_millis(100));
    }

    fn test_job(name: &str, authored_description: bool) -> DescriptionJob {
        DescriptionJob {
            name: name.to_owned(),
            path: PathBuf::from(format!("/usr/bin/{name}")),
            fingerprint: Default::default(),
            authored_description,
        }
    }
}
