//! Persistent, owner-private JSON cache of command enrichment, keyed by an
//! executable fingerprint so upgrades and replacements invalidate entries.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::model::{
    MAX_OPTION_COUNT, MAX_SUBCOMMAND_COUNT, MAX_VALUE_COUNT, valid_option_spelling,
    valid_subcommand_name, valid_value,
};
use super::parse::sanitize_description;
use super::{Enrichment, ExecutableFingerprint, TEMP_SEQUENCE};

const CACHE_VERSION: u32 = 4;
const CACHE_MAX_BYTES: u64 = 2 * 1024 * 1024;
const SUCCESS_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const MISS_TTL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct DescriptionCache {
    version: u32,
    pub(super) entries: BTreeMap<String, CachedDescription>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct CachedDescription {
    pub(super) fingerprint: ExecutableFingerprint,
    pub(super) checked_at_secs: u64,
    #[serde(flatten)]
    pub(super) enrichment: Enrichment,
}

impl Default for DescriptionCache {
    fn default() -> Self {
        Self {
            version: CACHE_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

impl DescriptionCache {
    /// Reads the cache file. One that is missing, damaged, or from another
    /// version counts as empty.
    pub(super) fn load(path: &Path) -> Self {
        let Ok(metadata) = fs::metadata(path) else {
            return Self::default();
        };
        if metadata.len() > CACHE_MAX_BYTES {
            return Self::default();
        }
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let Ok(mut cache) = serde_json::from_slice::<Self>(&bytes) else {
            return Self::default();
        };
        if cache.version != CACHE_VERSION {
            return Self::default();
        }
        for cached in cache.entries.values_mut() {
            cached.enrichment.sanitize();
        }
        cache
    }

    /// Replaces the cache file, without the oldest entries if it would become
    /// too large.
    pub(super) fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut bounded = self.clone();
        let bytes = loop {
            let bytes = serde_json::to_vec(&bounded)?;
            if bytes.len() as u64 <= CACHE_MAX_BYTES || bounded.entries.is_empty() {
                break bytes;
            }
            let Some(oldest) = bounded
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.checked_at_secs)
                .map(|(name, _)| name.clone())
            else {
                break bytes;
            };
            bounded.entries.remove(&oldest);
        };
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

impl CachedDescription {
    pub(super) fn is_fresh(&self, now: u64) -> bool {
        let ttl = if self.enrichment.has_structure() {
            SUCCESS_TTL
        } else {
            MISS_TTL
        };
        now >= self.checked_at_secs && now - self.checked_at_secs <= ttl.as_secs()
    }
}

impl Enrichment {
    /// Drops everything the parsers would not have produced, because the file
    /// may have been edited.
    fn sanitize(&mut self) {
        let mut seen = HashSet::new();
        self.options.retain_mut(|option| {
            if !valid_option_spelling(&option.spelling) || !seen.insert(option.spelling.clone()) {
                return false;
            }
            option.description = sanitize_description(&option.description).unwrap_or_default();
            true
        });
        self.options.truncate(MAX_OPTION_COUNT);

        seen.clear();
        self.subcommands.retain_mut(|subcommand| {
            if !valid_subcommand_name(&subcommand.name) || !seen.insert(subcommand.name.clone()) {
                return false;
            }
            subcommand.description =
                sanitize_description(&subcommand.description).unwrap_or_default();
            true
        });
        self.subcommands.truncate(MAX_SUBCOMMAND_COUNT);

        seen.clear();
        self.option_values.retain_mut(|option_values| {
            if !valid_option_spelling(&option_values.option)
                || !seen.insert(option_values.option.clone())
            {
                return false;
            }
            let mut seen_values = HashSet::new();
            option_values.values.retain_mut(|value| {
                if !valid_value(&value.value) || !seen_values.insert(value.value.clone()) {
                    return false;
                }
                value.description = sanitize_description(&value.description).unwrap_or_default();
                true
            });
            option_values.values.truncate(MAX_VALUE_COUNT);
            !option_values.values.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{OptionMatch, OptionValues, SubcommandMatch, ValueMatch};
    use super::*;
    use tempfile::tempdir;

    /// A cache file as version 4 has always written it.
    const FILE: &str = concat!(
        r#"{"version":4,"entries":{"tool":{"fingerprint":{"path":"/usr/bin/tool","size":42,"#,
        r#""device":1,"inode":2,"mode":33261,"modified_secs":3,"modified_nanos":4,"#,
        r#""changed_secs":5,"changed_nanos":6},"checked_at_secs":7,"#,
        r#""description":"Inspect a tool","#,
        r#""options":[{"spelling":"--verbose","description":"Show more detail"}],"#,
        r#""subcommands":[{"name":"inspect","description":"Inspect a project"}],"#,
        r#""option_values":[{"option":"--color","values":[{"value":"always","description":""}]}]"#,
        "}}}\n"
    );

    #[test]
    fn description_cache_round_trips() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("descriptions.json");
        fs::write(&path, FILE).unwrap();

        let loaded = DescriptionCache::load(&path);
        assert_eq!(loaded.entries["tool"].checked_at_secs, 7);
        assert_eq!(
            loaded.entries["tool"].enrichment,
            Enrichment {
                description: Some("Inspect a tool".to_owned()),
                options: vec![OptionMatch {
                    spelling: "--verbose".to_owned(),
                    description: "Show more detail".to_owned(),
                }],
                subcommands: vec![SubcommandMatch {
                    name: "inspect".to_owned(),
                    description: "Inspect a project".to_owned(),
                }],
                option_values: vec![OptionValues {
                    option: "--color".to_owned(),
                    values: vec![ValueMatch {
                        value: "always".to_owned(),
                        description: String::new(),
                    }],
                }],
            }
        );

        fs::remove_file(&path).unwrap();
        loaded.save(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), FILE);
    }
}
