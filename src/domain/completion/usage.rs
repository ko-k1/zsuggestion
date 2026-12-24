//! How the words that can follow the typed text rank in recorded history.

use std::collections::HashMap;

use super::tiers::filesystem::current_argument_start;
use crate::persistence::HistoryCandidate;
use crate::transport::protocol::Candidate;

const MAX_WORD_BYTES: usize = 128;

/// Rank of the words that recorded command lines have at the cursor.
///
/// Commands, options, subcommands, and values are ordered by it, so a row that
/// repeats what was recorded moves up its own list instead of being listed a
/// second time as history.
#[derive(Debug, Default)]
pub(crate) struct Usage(HashMap<String, usize>);

impl Usage {
    /// Reads the word at the end of `buffer` from `recorded`, which holds
    /// lines that start with `buffer`, best first.
    pub(crate) fn at_cursor(buffer: &str, recorded: &[HistoryCandidate]) -> Self {
        let start = word_start(buffer);
        let mut ranks = HashMap::new();
        for (rank, history) in recorded.iter().enumerate() {
            let word = first_word(history.command.get(start..).unwrap_or_default());
            // `--color=auto` also is a use of `--color`.
            let option = word.split_once('=').map(|(option, _)| option);
            let option = option.filter(|option| option.starts_with('-'));
            for word in [Some(word), option].into_iter().flatten() {
                if !word.is_empty() && !ranks.contains_key(word) {
                    ranks.insert(word.to_owned(), rank);
                }
            }
        }
        Self(ranks)
    }

    /// Lower is better; words that were never used come last.
    pub(crate) fn rank(&self, word: &str) -> usize {
        self.0.get(word).copied().unwrap_or(usize::MAX)
    }

    pub(crate) fn contains(&self, word: &str) -> bool {
        self.0.contains_key(word)
    }

    /// Returns up to `limit` words, best first. Overlong words are left out:
    /// no command, option, subcommand, or value is that long.
    pub(crate) fn words(&self, limit: usize) -> Vec<String> {
        let mut words: Vec<_> = self
            .0
            .iter()
            .filter(|(word, _)| word.len() <= MAX_WORD_BYTES)
            .collect();
        words.sort_unstable_by_key(|(word, rank)| (**rank, *word));
        words
            .into_iter()
            .take(limit)
            .map(|(word, _)| word.clone())
            .collect()
    }

    /// Orders rows by an exact match of `buffer`, then by use. Rows that
    /// tie keep their provider's order.
    pub(crate) fn sort(&self, buffer: &str, candidates: &mut [Candidate]) {
        let start = word_start(buffer);
        candidates.sort_by_key(|candidate| {
            let word = candidate.display.get(start..).unwrap_or_default();
            (candidate.display != buffer, self.rank(word))
        });
    }
}

fn word_start(buffer: &str) -> usize {
    current_argument_start(buffer).unwrap_or(0)
}

fn first_word(text: &str) -> &str {
    text.split(|character: char| character.is_whitespace() || ";|&<>()".contains(character))
        .next()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded(commands: &[&str]) -> Vec<HistoryCandidate> {
        commands
            .iter()
            .map(|command| HistoryCandidate {
                command: (*command).to_owned(),
                same_cwd: false,
                uses: 1,
            })
            .collect()
    }

    #[test]
    fn ranks_words_at_the_cursor_by_their_latest_use() {
        let lines = recorded(&["git status; ls", "git log -1", "git status --short"]);
        let commands = Usage::at_cursor("g", &lines);
        assert_eq!(commands.rank("git"), 0);
        assert!(!commands.contains("gawk"));

        let subcommands = Usage::at_cursor("git ", &lines);
        assert_eq!(subcommands.rank("status"), 0);
        assert_eq!(subcommands.rank("log"), 1);
        assert!(subcommands.rank("log") < subcommands.rank("add"));
        assert_eq!(subcommands.words(8), ["status", "log"]);
        assert_eq!(subcommands.words(1), ["status"]);

        let options = Usage::at_cursor("ls --", &recorded(&["ls --color=auto", "ls --all"]));
        assert_eq!(options.words(8), ["--color", "--color=auto", "--all"]);
    }
}
