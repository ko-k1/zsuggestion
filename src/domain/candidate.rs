//! What a completion consists of. The daemon protocol and the output formats
//! carry these types; their serde names are part of the wire format.

use serde::{Deserialize, Serialize};

/// Candidate pools searched by [`fuzzy`](super::fuzzy).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FuzzyScope {
    /// Shared history followed by installed commands (`Space Space`).
    #[default]
    All,
    /// Shared history only (`Ctrl-R`).
    History,
}

/// A shell alias that the frontend sends along with a request.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Alias {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompletionResponse {
    pub replace_start_byte: usize,
    pub replace_end_byte: usize,
    pub candidates: Vec<Candidate>,
    pub enrichment_pending: bool,
    /// Words that recorded lines have at the cursor, best first. The frontend
    /// ranks rows by them that only the shell's own completion knows.
    pub used_words: Vec<String>,
}

impl CompletionResponse {
    pub fn empty(cursor_byte: usize) -> Self {
        Self {
            replace_start_byte: cursor_byte,
            replace_end_byte: cursor_byte,
            candidates: Vec::new(),
            enrichment_pending: false,
            used_words: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Candidate {
    pub display: String,
    pub description: String,
    pub description_pending: bool,
    pub kind: CandidateKind,
    pub insert_text: String,
    pub accept_text: String,
    pub source: CandidateSource,
}

impl Candidate {
    /// A command name that completes `typed`, which it starts with.
    pub(super) fn command(name: &str, typed: &str, description: String) -> Self {
        let insertion = suffix_or_space(name.strip_prefix(typed).unwrap_or_default());
        Self {
            display: name.to_owned(),
            description,
            description_pending: false,
            kind: CandidateKind::Command,
            insert_text: insertion.to_owned(),
            accept_text: insertion.to_owned(),
            source: CandidateSource::Command,
        }
    }
}

/// What accepting a word inserts: the part not typed yet or, when nothing is
/// missing, the space that ends the word.
pub(super) fn suffix_or_space(suffix: &str) -> &str {
    if suffix.is_empty() { " " } else { suffix }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CandidateKind {
    History,
    Command,
    File,
    Directory,
    Option,
    Subcommand,
    Value,
}

impl CandidateKind {
    /// The stable wire name, identical to the serde representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Command => "command",
            Self::File => "file",
            Self::Directory => "directory",
            Self::Option => "option",
            Self::Subcommand => "subcommand",
            Self::Value => "value",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CandidateSource {
    History,
    Command,
    Filesystem,
    Help,
}

impl CandidateSource {
    /// The stable wire name, identical to the serde representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Command => "command",
            Self::Filesystem => "filesystem",
            Self::Help => "help",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_match_serde() {
        for kind in [
            CandidateKind::History,
            CandidateKind::Command,
            CandidateKind::File,
            CandidateKind::Directory,
            CandidateKind::Option,
            CandidateKind::Subcommand,
            CandidateKind::Value,
        ] {
            assert_eq!(
                serde_json::to_string(&kind).unwrap(),
                format!("\"{}\"", kind.as_str())
            );
        }
        for source in [
            CandidateSource::History,
            CandidateSource::Command,
            CandidateSource::Filesystem,
            CandidateSource::Help,
        ] {
            assert_eq!(
                serde_json::to_string(&source).unwrap(),
                format!("\"{}\"", source.as_str())
            );
        }
    }
}
