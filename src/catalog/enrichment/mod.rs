//! Lazy, cached command enrichment.
//!
//! Unknown commands are queued for background workers (`worker`) that probe
//! `man`/`--help` (`probe`), parse the output (`parse`), and persist results in
//! a fingerprinted JSON cache (`cache`). Authored descriptions come from
//! `known`.

mod cache;
mod job;
pub(super) mod known;
mod model;
mod parse;
mod probe;
mod worker;

use std::sync::atomic::AtomicU64;

pub(super) use job::{DescriptionJob, ExecutableFingerprint};
pub(super) use model::Enrichment;
#[cfg(test)]
pub(super) use model::OptionValues;
pub use model::{OptionMatch, SubcommandMatch, ValueMatch};
pub(super) use worker::{Enricher, Enrichments, Jobs};

/// Shared counter for unique temporary-file names in probe and cache writes.
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
