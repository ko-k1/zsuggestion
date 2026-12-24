//! Tiered completion providers.
//!
//! Each tier builds `Candidate` vectors for [`super::super::complete`] to
//! merge in strict confidence order.

pub(super) mod context;
pub(super) mod segments;
pub(super) mod tiers;
pub(super) mod usage;

use crate::catalog::CommandCatalog;
use crate::config::{AcceptMode, Settings};
use crate::persistence::HistoryCandidate;
use crate::transport::protocol::{Alias, Candidate, CandidateKind, CandidateSource};

use self::context::{option_context, subcommand_context, value_context};
use self::segments::next_segment;
use self::tiers::{aliases, history};
use self::usage::Usage;
use super::valid_command_prefix;

/// Tier 1: shell aliases and installed commands, in the order history lists
/// their latest use.
///
/// Unused aliases precede unused commands, and an alias replaces the
/// executable of the same name because it shadows it when the shell runs the
/// line.
pub(crate) fn command_tier(
    buffer: &str,
    aliases: &[Alias],
    commands: &CommandCatalog,
    usage: &Usage,
    limit: usize,
) -> Vec<Candidate> {
    if !valid_command_prefix(buffer) {
        return Vec::new();
    }
    let mut candidates = aliases::alias_candidates(buffer, aliases);
    let command_candidates: Vec<_> = commands
        .matching(buffer, limit, |name| usage.rank(name))
        .into_iter()
        .filter(|entry| {
            !candidates
                .iter()
                .any(|candidate| candidate.display == entry.name)
        })
        .map(|entry| {
            let suffix = entry.name.strip_prefix(buffer).unwrap_or_default();
            let insertion = if suffix.is_empty() { " " } else { suffix };
            Candidate {
                display: entry.name.clone(),
                description: entry.description.clone(),
                description_pending: entry.description_pending,
                kind: CandidateKind::Command,
                insert_text: insertion.to_owned(),
                accept_text: insertion.to_owned(),
                source: CandidateSource::Command,
            }
        })
        .collect();
    candidates.extend(command_candidates);
    usage.sort(buffer, &mut candidates);
    candidates.truncate(limit);
    candidates
}

/// Tier 2: structured completions (options, subcommands, values): used ones in
/// history order, then the rest in documented order.
///
/// A leading alias is expanded first so `g c` resolves against `git`, while
/// displays and insertions stay relative to the buffer the user typed.
pub(crate) fn structured_tier(
    buffer: &str,
    aliases: &[Alias],
    commands: &CommandCatalog,
    usage: &Usage,
    limit: usize,
) -> (Vec<Candidate>, bool) {
    let mut enrichment_pending = false;
    let expanded = aliases::expand_leading_alias(buffer, aliases);
    let context = expanded.as_deref().unwrap_or(buffer);
    let mut candidates: Vec<Candidate> =
        if let Some((command, option, prefix)) = value_context(context) {
            let values = commands.matching_values(command, option, prefix);
            enrichment_pending = values.pending;
            values
                .entries
                .into_iter()
                .filter_map(|value| {
                    let description = if value.description.is_empty() {
                        format!("Value for {option}")
                    } else {
                        value.description
                    };
                    structured_candidate(
                        buffer,
                        prefix,
                        &value.value,
                        description,
                        CandidateKind::Value,
                        true,
                    )
                })
                .collect()
        } else if let Some((command, prefix)) = option_context(context) {
            let options = commands.matching_options(command, prefix);
            enrichment_pending = options.pending;
            options
                .entries
                .into_iter()
                .filter_map(|option| {
                    structured_candidate(
                        buffer,
                        prefix,
                        &option.spelling,
                        option.description,
                        CandidateKind::Option,
                        false,
                    )
                })
                .collect()
        } else if let Some((command, prefix)) = subcommand_context(context) {
            let subcommands = commands.matching_subcommands(command, prefix);
            enrichment_pending = subcommands.pending;
            subcommands
                .entries
                .into_iter()
                .filter_map(|subcommand| {
                    structured_candidate(
                        buffer,
                        prefix,
                        &subcommand.name,
                        subcommand.description,
                        CandidateKind::Subcommand,
                        true,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
    // Rank before the limit applies, so a used row is never cut off.
    usage.sort(buffer, &mut candidates);
    candidates.truncate(limit);

    (candidates, enrichment_pending)
}

/// Builds a candidate that appends the untyped suffix of `value` to `buffer`.
///
/// Exact matches either insert a trailing space (values and subcommands) or
/// are suppressed (options, where the full spelling is already on screen).
fn structured_candidate(
    buffer: &str,
    prefix: &str,
    value: &str,
    description: String,
    kind: CandidateKind,
    exact_inserts_space: bool,
) -> Option<Candidate> {
    let suffix = value.strip_prefix(prefix)?;
    if suffix.is_empty() && !exact_inserts_space {
        return None;
    }
    let insertion = if suffix.is_empty() { " " } else { suffix };
    Some(Candidate {
        display: if suffix.is_empty() {
            buffer.to_owned()
        } else {
            format!("{buffer}{suffix}")
        },
        description,
        description_pending: false,
        kind,
        insert_text: insertion.to_owned(),
        accept_text: insertion.to_owned(),
        source: CandidateSource::Help,
    })
}

/// Tier 4: recorded history, always last. Rows are produced on demand, so the
/// caller can drop duplicates without running out of history.
pub(crate) fn history_tier<'a>(
    recorded: &'a [HistoryCandidate],
    buffer: &'a str,
    cwd: &'a str,
    settings: &'a Settings,
) -> impl Iterator<Item = Candidate> + 'a {
    history::candidates(recorded, buffer, cwd).map(|mut entry| {
        if settings.completion.accept == AcceptMode::Segment {
            entry.accept_text = next_segment(&entry.insert_text);
        }
        entry
    })
}
