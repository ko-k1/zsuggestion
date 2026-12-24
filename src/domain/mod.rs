//! Domain layer: tiered completion orchestration.
//!
//! [`complete`] queries providers in strict confidence order — aliases and
//! installed commands, structured help contexts, filesystem, history — and
//! lists their results in that order. Each tier has its own candidate budget,
//! so a full higher tier never hides every lower-tier result. Each provider
//! abstains rather than guess, so an empty response is a valid answer.

mod candidate;
mod completion;
mod fuzzy;

use anyhow::{Result, bail};

use crate::catalog::{CommandCatalog, is_name_byte};
use crate::config::Settings;
use crate::persistence::Store;

pub use candidate::{
    Alias, Candidate, CandidateKind, CandidateSource, CompletionResponse, FuzzyScope,
};
pub use fuzzy::fuzzy;

use completion::tiers::{aliases, filesystem, paths};
use completion::usage::Usage;
use completion::{command_tier, history_tier, structured_tier};

// Shared with the shell frontend so both sides agree on path duplicates.
pub(crate) use completion::tiers::paths::path_operand_commands;
// Exposed so shell tests can check the Zsh port against the daemon rule.
#[cfg(test)]
pub(crate) use completion::words::has_unquoted_syntax;

const MAX_BUFFER_BYTES: usize = 64 * 1024;
/// Recorded lines considered for one completion, best first. Most of them may
/// be rejected (missing paths, duplicates) before the history list is full.
const HISTORY_WINDOW: usize = 1024;
/// Used words sent with one completion.
const USED_WORD_LIMIT: usize = 64;

/// What the user is completing.
#[derive(Debug, Clone, Copy)]
pub struct CompletionQuery<'a> {
    pub buffer: &'a str,
    pub cursor_byte: usize,
    pub cwd: &'a str,
    /// Rows per tier, up to `completion.max_candidates`, which is the default.
    pub limit: Option<usize>,
    pub aliases: &'a [Alias],
}

impl<'a> CompletionQuery<'a> {
    /// Asks for the usual number of rows at the end of `buffer`.
    pub fn at_end(buffer: &'a str, cwd: &'a str) -> Self {
        Self {
            buffer,
            cursor_byte: buffer.len(),
            cwd,
            limit: None,
            aliases: &[],
        }
    }
}

pub fn complete(
    store: &Store,
    commands: &CommandCatalog,
    query: CompletionQuery,
    settings: &Settings,
) -> Result<CompletionResponse> {
    let CompletionQuery {
        buffer,
        cursor_byte,
        cwd,
        limit,
        aliases,
    } = query;
    if buffer.len() > MAX_BUFFER_BYTES {
        bail!("completion buffer exceeds {MAX_BUFFER_BYTES} bytes");
    }
    aliases::validate_aliases(aliases)?;
    if cursor_byte > buffer.len() || !buffer.is_char_boundary(cursor_byte) {
        bail!("cursor is not a valid UTF-8 byte offset");
    }

    // Mid-line replacement requires shell-aware token ranges. Abstain until that
    // parser exists rather than risking corruption of the user's command.
    if cursor_byte != buffer.len() || buffer.is_empty() {
        return Ok(CompletionResponse::empty(cursor_byte));
    }

    // The budget applies to each tier, so the merged response may contain up
    // to four times this many candidates.
    let limit = limit
        .unwrap_or(settings.completion.max_candidates)
        .min(settings.completion.max_candidates);

    // Command-first ordering, mirroring ghost-complete: installed commands are
    // offered first, then structured option, subcommand, and value
    // completions, then filesystem matches, and recorded history always sinks
    // to the bottom of the menu. Each tier gets its own `limit` budget so a
    // full higher tier never hides every directory, file, or history entry;
    // the frontend menu scrolls.
    let mut response = CompletionResponse::empty(cursor_byte);
    let recorded = store.history_candidates(
        buffer,
        cwd,
        HISTORY_WINDOW,
        settings.history.successful_first,
    )?;
    let usage = Usage::at_cursor(buffer, &recorded);
    response.used_words = usage.words(USED_WORD_LIMIT);

    // Tier 1: shell aliases and installed commands — highest confidence.
    let commands_found = command_tier(buffer, aliases, commands, &usage, limit);

    // Tier 2: structured completions (options, subcommands, values) for the
    // current command context. A leading alias is expanded first so `g c`
    // resolves against `git`, while displays and insertions stay relative to
    // the buffer the user typed.
    let (structured, pending) = structured_tier(buffer, aliases, commands, &usage, limit);
    response.enrichment_pending = pending;

    // Tier 3: bounded filesystem matches.
    let paths = filesystem::filesystem_candidates(buffer, cursor_byte, cwd, aliases, limit)?;

    // Tier 4: recorded history, always last. A history row that duplicates a
    // regular suggestion is dropped so the regular row overrides it.
    let expanded = aliases::expand_leading_alias(buffer, aliases);
    let path_operands = paths::classification_command(expanded.as_deref().unwrap_or(buffer))
        .is_some_and(paths::takes_path_operands);

    // Regular rows keep provider order and drop only exact duplicates. A
    // history row is dropped when it matches a regular row or an earlier
    // history row of any kind (command, option, subcommand, value, file, or
    // directory), ignoring trailing whitespace and, for commands whose
    // operands are paths, a trailing slash (`ls docs` equals the directory
    // row `ls docs/`). Other commands can name branches or refs, so `src` and
    // `src/` stay distinct there.
    let history_key = |display: &str| {
        let key = display.trim_end();
        if path_operands {
            key.trim_end_matches('/').to_owned()
        } else {
            key.to_owned()
        }
    };
    let mut seen = std::collections::HashSet::new();
    let mut history_keys = std::collections::HashSet::new();
    for candidate in commands_found.into_iter().chain(structured).chain(paths) {
        if seen.insert(candidate.display.clone()) {
            history_keys.insert(history_key(&candidate.display));
            response.candidates.push(candidate);
        }
    }
    response.candidates.extend(
        history_tier(&recorded, buffer, cwd, settings)
            .filter(|candidate| history_keys.insert(history_key(&candidate.display)))
            .take(limit),
    );

    Ok(response)
}

/// Accepts the start of a command name. Names may contain dots (`python3.14`,
/// `mkfs.ext4`), but a leading dot starts a path or the `.` builtin.
pub(crate) fn valid_command_prefix(buffer: &str) -> bool {
    !buffer.is_empty() && !buffer.starts_with('.') && buffer.bytes().all(is_name_byte)
}

#[cfg(test)]
mod tests;
