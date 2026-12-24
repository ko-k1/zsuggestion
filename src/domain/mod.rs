//! Domain layer: tiered completion orchestration.
//!
//! [`complete`] queries providers in strict confidence order — aliases and
//! installed commands, structured help contexts, filesystem, history — and
//! lists their results in that order. Each tier has its own candidate budget,
//! so a full higher tier never hides every lower-tier result. Each provider
//! abstains rather than guess, so an empty response is a valid answer.

mod completion;
mod fuzzy;

use anyhow::{Result, bail};

use crate::catalog::CommandCatalog;
use crate::config::Settings;
use crate::persistence::Store;
use crate::transport::protocol::{Alias, CompletionResponse};

pub use fuzzy::fuzzy;

use completion::tiers::{aliases, filesystem, paths};
use completion::usage::Usage;
use completion::{command_tier, history_tier, structured_tier};

// Shared with the shell frontend so both sides agree on path duplicates.
pub(crate) use completion::tiers::paths::path_operand_commands;
// Exposed so shell tests can check the Zsh port against the daemon rule.
#[cfg(test)]
pub(crate) use completion::tiers::paths::has_unquoted_syntax;

const MAX_BUFFER_BYTES: usize = 64 * 1024;
/// Recorded lines considered for one completion, best first. Most of them may
/// be rejected (missing paths, duplicates) before the history list is full.
const HISTORY_WINDOW: usize = 1024;
/// Used words sent with one completion.
const USED_WORD_LIMIT: usize = 64;

#[allow(clippy::too_many_arguments)]
pub fn complete(
    store: &Store,
    commands: &CommandCatalog,
    buffer: &str,
    cursor_byte: usize,
    cwd: &str,
    requested_limit: Option<usize>,
    aliases: &[Alias],
    settings: &Settings,
) -> Result<CompletionResponse> {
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
    let limit = requested_limit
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
    !buffer.is_empty()
        && !buffer.starts_with('.')
        && buffer
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{CommandCatalog, CommandEntry, OptionMatch, SubcommandMatch, ValueMatch};
    use crate::config::{AcceptMode, Settings};
    use crate::domain::completion::tiers::history::description as history_description;
    use crate::persistence::Store;
    use crate::transport::protocol::{CandidateKind, CandidateSource};

    #[test]
    fn completes_cached_root_command_options() {
        let store = Store::in_memory().unwrap();
        let commands = CommandCatalog::from_options(
            "tool",
            vec![
                OptionMatch {
                    spelling: "--verbose".to_owned(),
                    description: "Show verbose output".to_owned(),
                },
                OptionMatch {
                    spelling: "--version".to_owned(),
                    description: "Print version".to_owned(),
                },
            ],
        );
        let completion = complete(
            &store,
            &commands,
            "tool --ver",
            "tool --ver".len(),
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        assert_eq!(completion.candidates.len(), 2);
        assert_eq!(completion.candidates[0].display, "tool --verbose");
        assert_eq!(completion.candidates[0].kind, CandidateKind::Option);
        assert_eq!(completion.candidates[0].source, CandidateSource::Help);
        assert_eq!(completion.candidates[1].display, "tool --version");
    }

    #[test]
    fn completes_command_names_with_dots() {
        let store = Store::in_memory().unwrap();
        let commands =
            CommandCatalog::from_entries(["mkfs", "mkfs.ext4", "mkfs.xfs"].map(|name| {
                CommandEntry {
                    name: name.to_owned(),
                    description: String::new(),
                }
            }));
        let displays = |buffer: &str| -> Vec<_> {
            complete(
                &store,
                &commands,
                buffer,
                buffer.len(),
                "/",
                None,
                &[],
                &Settings::default(),
            )
            .unwrap()
            .candidates
            .into_iter()
            .map(|candidate| candidate.display)
            .collect()
        };
        assert_eq!(displays("mkfs."), ["mkfs.ext4", "mkfs.xfs"]);
        assert_eq!(displays("mkfs.x"), ["mkfs.xfs"]);
        assert!(displays(".").is_empty());

        let commands = CommandCatalog::from_options(
            "mkfs.ext4",
            vec![OptionMatch {
                spelling: "-L".to_owned(),
                description: "Set the label".to_owned(),
            }],
        );
        let buffer = "mkfs.ext4 -";
        let completion = complete(
            &store,
            &commands,
            buffer,
            buffer.len(),
            "/",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        assert_eq!(completion.candidates[0].display, "mkfs.ext4 -L");
    }

    #[test]
    fn completes_cached_subcommands_and_documented_values() {
        let store = Store::in_memory().unwrap();
        let commands = CommandCatalog::from_structured(
            "tool",
            Vec::new(),
            vec![
                SubcommandMatch {
                    name: "build".to_owned(),
                    description: "Build the project".to_owned(),
                },
                SubcommandMatch {
                    name: "inspect".to_owned(),
                    description: "Inspect project state".to_owned(),
                },
            ],
            vec![(
                "--color".to_owned(),
                vec![
                    ValueMatch {
                        value: "auto".to_owned(),
                        description: String::new(),
                    },
                    ValueMatch {
                        value: "always".to_owned(),
                        description: "Always use color".to_owned(),
                    },
                ],
            )],
        );

        let completion = complete(
            &store,
            &commands,
            "tool bu",
            "tool bu".len(),
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        assert_eq!(completion.candidates.len(), 1);
        assert_eq!(completion.candidates[0].display, "tool build");
        assert_eq!(completion.candidates[0].insert_text, "ild");
        assert_eq!(completion.candidates[0].kind, CandidateKind::Subcommand);

        let completion = complete(
            &store,
            &commands,
            "tool --color=a",
            "tool --color=a".len(),
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        assert_eq!(completion.candidates.len(), 2);
        assert_eq!(completion.candidates[0].display, "tool --color=auto");
        assert_eq!(completion.candidates[0].description, "Value for --color");
        assert_eq!(completion.candidates[0].kind, CandidateKind::Value);
        assert_eq!(completion.candidates[1].display, "tool --color=always");
        assert_eq!(completion.candidates[1].description, "Always use color");

        let completion = complete(
            &store,
            &commands,
            "tool --color auto",
            "tool --color auto".len(),
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        assert_eq!(completion.candidates[0].display, "tool --color auto");
        assert_eq!(completion.candidates[0].insert_text, " ");
    }

    #[test]
    fn describes_history_usage_and_directory() {
        assert_eq!(history_description(1, true), "used here");
        assert_eq!(history_description(3, true), "used 3x, here");
        assert_eq!(history_description(2, false), "used 2x");
    }

    #[test]
    fn completes_history_with_a_single_segment() {
        let store = Store::in_memory().unwrap();
        let mut settings = Settings::default();
        settings.completion.accept = AcceptMode::Segment;
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(directory.path().join("dev/gitrepos/zsuggestion")).unwrap();
        let cwd = directory.path().to_str().unwrap();
        store
            .record("cd dev/gitrepos/zsuggestion", cwd, 0, 100, "test", true)
            .unwrap();
        let history = |settings: &Settings| {
            complete(
                &store,
                &CommandCatalog::default(),
                "cd d",
                "cd d".len(),
                cwd,
                None,
                &[],
                settings,
            )
            .unwrap()
            .candidates
            .into_iter()
            .filter(|candidate| candidate.source == CandidateSource::History)
            .collect::<Vec<_>>()
        };

        let candidates = history(&settings);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].insert_text, "ev/gitrepos/zsuggestion");
        assert_eq!(candidates[0].accept_text, "ev/");
        assert_eq!(candidates[0].description, "used here");

        let candidates = history(&Settings::default());
        assert_eq!(candidates[0].accept_text, "ev/gitrepos/zsuggestion");
    }

    #[test]
    fn abstains_from_mid_line_completion() {
        let store = Store::in_memory().unwrap();
        let completion = complete(
            &store,
            &CommandCatalog::default(),
            "git status",
            3,
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        assert!(completion.candidates.is_empty());
    }

    #[test]
    fn discovers_commands_when_history_abstains() {
        let store = Store::in_memory().unwrap();
        let commands = CommandCatalog::from_entries([CommandEntry {
            name: "atlas".to_owned(),
            description: "CLI tool to manage MongoDB Atlas".to_owned(),
        }]);

        let completion = complete(
            &store,
            &commands,
            "atl",
            3,
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        assert_eq!(completion.candidates[0].display, "atlas");
        assert_eq!(completion.candidates[0].accept_text, "as");
        assert_eq!(completion.candidates[0].kind, CandidateKind::Command);
    }

    #[test]
    fn filesystem_directory_replaces_duplicate_history_without_slash() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        std::fs::create_dir(directory.path().join("src")).unwrap();
        std::fs::write(directory.path().join("src/main.rs"), "").unwrap();
        store.record("cd src/", cwd, 0, 90, "test", true).unwrap();
        store.record("cd src", cwd, 0, 100, "test", true).unwrap();

        let completion = complete(
            &store,
            &CommandCatalog::default(),
            "cd s",
            "cd s".len(),
            cwd,
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        let displays: Vec<_> = completion
            .candidates
            .iter()
            .map(|candidate| candidate.display.as_str())
            .collect();
        assert_eq!(displays, ["cd src/"]);
    }

    #[test]
    fn history_directory_is_kept_for_non_path_commands() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        std::fs::create_dir(directory.path().join("src")).unwrap();
        store
            .record("git checkout src", cwd, 0, 100, "test", true)
            .unwrap();

        let completion = complete(
            &store,
            &CommandCatalog::default(),
            "git checkout s",
            "git checkout s".len(),
            cwd,
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        let displays: Vec<_> = completion
            .candidates
            .iter()
            .map(|candidate| candidate.display.as_str())
            .collect();
        assert!(displays.contains(&"git checkout src/"));
        assert!(
            displays.contains(&"git checkout src"),
            "a branch-like history entry was treated as a duplicate path: {displays:?}"
        );
    }

    #[test]
    fn completes_filesystem_paths_after_structured_candidates() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("alpha-file"), "file").unwrap();
        let buffer = "tool ";

        let completion = complete(
            &store,
            &CommandCatalog::default(),
            buffer,
            buffer.len(),
            directory.path().to_str().unwrap(),
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        assert!(completion.candidates.iter().any(|candidate| {
            candidate.display == "tool alpha-file" && candidate.kind == CandidateKind::File
        }));
    }

    #[test]
    fn full_structured_tier_does_not_hide_files_or_history() {
        let store = Store::in_memory().unwrap();
        store
            .record("tool sub-0 --flag", "/elsewhere", 0, 100, "test", true)
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("sub-file"), "file").unwrap();
        let subcommands = (0..20)
            .map(|index| SubcommandMatch {
                name: format!("sub-{index}"),
                description: String::new(),
            })
            .collect();
        let commands = CommandCatalog::from_structured("tool", Vec::new(), subcommands, Vec::new());

        let completion = complete(
            &store,
            &commands,
            "tool sub",
            "tool sub".len(),
            directory.path().to_str().unwrap(),
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        let kinds: Vec<_> = completion.candidates.iter().map(|c| c.kind).collect();
        let limit = Settings::default().completion.max_candidates;
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == CandidateKind::Subcommand)
                .count(),
            limit
        );
        assert!(
            completion
                .candidates
                .iter()
                .any(|c| c.display == "tool sub-file")
        );
        assert_eq!(
            completion.candidates.last().unwrap().display,
            "tool sub-0 --flag"
        );
    }

    #[test]
    fn command_inventory_precedes_history() {
        let store = Store::in_memory().unwrap();
        store
            .record("git status", "/repo", 0, 100, "test", true)
            .unwrap();
        let commands = CommandCatalog::from_entries([CommandEntry {
            name: "git-town".to_owned(),
            description: "Git workflow automation".to_owned(),
        }]);

        let completion = complete(
            &store,
            &commands,
            "git",
            3,
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        assert_eq!(completion.candidates[0].source, CandidateSource::Command);
        assert_eq!(completion.candidates[1].source, CandidateSource::History);
    }

    #[test]
    fn command_inventory_deduplicates_history() {
        let store = Store::in_memory().unwrap();
        store
            .record("atlas", "/repo", 0, 100, "test", true)
            .unwrap();
        let commands = CommandCatalog::from_entries([
            CommandEntry {
                name: "atlas".to_owned(),
                description: "CLI tool to manage MongoDB Atlas".to_owned(),
            },
            CommandEntry {
                name: "atlantis".to_owned(),
                description: "Terraform pull request automation".to_owned(),
            },
        ]);

        let completion = complete(
            &store,
            &commands,
            "atl",
            3,
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        // The recorded command moves its own row up instead of adding one.
        assert_eq!(completion.candidates.len(), 2);
        assert_eq!(completion.candidates[0].display, "atlas");
        assert_eq!(completion.candidates[0].source, CandidateSource::Command);
        assert_eq!(completion.candidates[1].display, "atlantis");
        assert_eq!(completion.candidates[1].source, CandidateSource::Command);
    }

    /// Completes `buffer` with a budget of `limit` rows per tier.
    fn rows(
        store: &Store,
        commands: &CommandCatalog,
        buffer: &str,
        cwd: &str,
        limit: usize,
        aliases: &[Alias],
    ) -> Vec<(String, CandidateKind)> {
        complete(
            store,
            commands,
            buffer,
            buffer.len(),
            cwd,
            Some(limit),
            aliases,
            &Settings::default(),
        )
        .unwrap()
        .candidates
        .into_iter()
        .map(|candidate| (candidate.display, candidate.kind))
        .collect()
    }

    fn row(display: &str, kind: CandidateKind) -> (String, CandidateKind) {
        (display.to_owned(), kind)
    }

    #[test]
    fn used_commands_precede_unused_ones_and_never_repeat_as_history() {
        let store = Store::in_memory().unwrap();
        for (at, command) in [
            (1, "gh pr list"),
            (2, "git"),
            (3, "git status"),
            (4, "gitk"),
        ] {
            store.record(command, "/repo", 0, at, "test", true).unwrap();
        }
        let commands =
            CommandCatalog::from_entries(["g++", "gawk", "gcc", "gh", "git", "gitk"].map(|name| {
                CommandEntry {
                    name: name.to_owned(),
                    description: String::new(),
                }
            }));
        use CandidateKind::{Command, History};

        // `gh` does not fit, but it is still no history row.
        assert_eq!(
            rows(&store, &commands, "g", "/repo", 2, &[]),
            [
                row("gitk", Command),
                row("git", Command),
                row("git status", History),
                row("gh pr list", History),
            ]
        );
        // What was typed in full stays first, and unused aliases do not hide
        // the commands in use.
        assert_eq!(
            rows(&store, &commands, "git", "/repo", 1, &[])[0],
            row("git", Command)
        );
        let aliases = ["ga", "gb", "gc"].map(|name| Alias {
            name: name.to_owned(),
            value: "true".to_owned(),
        });
        assert_eq!(
            rows(&store, &commands, "g", "/repo", 4, &aliases)[..4],
            [
                row("gitk", Command),
                row("git", Command),
                row("gh", Command),
                row("ga", Command),
            ]
        );
    }

    #[test]
    fn used_subcommands_and_options_precede_unused_ones() {
        let store = Store::in_memory().unwrap();
        for (at, command) in [
            (1, "tool status"),
            (2, "tool push --now"),
            (3, "tool --quiet x"),
        ] {
            store.record(command, "/repo", 0, at, "test", true).unwrap();
        }
        let commands = CommandCatalog::from_structured(
            "tool",
            ["--all", "--force", "--quiet"]
                .map(|spelling| OptionMatch {
                    spelling: spelling.to_owned(),
                    description: String::new(),
                })
                .to_vec(),
            ["add", "branch", "push", "status"]
                .map(|name| SubcommandMatch {
                    name: name.to_owned(),
                    description: String::new(),
                })
                .to_vec(),
            Vec::new(),
        );
        use CandidateKind::{History, Option, Subcommand};

        assert_eq!(
            rows(&store, &commands, "tool ", "/missing", 3, &[]),
            [
                row("tool push", Subcommand),
                row("tool status", Subcommand),
                row("tool add", Subcommand),
                row("tool --quiet x", History),
                row("tool push --now", History),
            ]
        );
        assert_eq!(
            rows(&store, &commands, "tool -", "/missing", 2, &[]),
            [
                row("tool --quiet", Option),
                row("tool --all", Option),
                row("tool --quiet x", History),
            ]
        );
    }

    #[test]
    fn rejected_history_does_not_hide_older_history() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        std::fs::write(directory.path().join("notes.md"), "").unwrap();
        store
            .record("cat notes.md -n", cwd, 0, 1, "test", true)
            .unwrap();
        for index in 0..100 {
            store
                .record(
                    &format!("cat gone-{index}"),
                    cwd,
                    0,
                    10 + index,
                    "test",
                    true,
                )
                .unwrap();
        }

        assert_eq!(
            rows(&store, &CommandCatalog::default(), "cat ", cwd, 2, &[]),
            [
                row("cat notes.md", CandidateKind::File),
                row("cat notes.md -n", CandidateKind::History),
            ]
        );
    }

    #[test]
    fn command_inventory_deduplicates_history_with_trailing_whitespace() {
        let store = Store::in_memory().unwrap();
        store.record("cd ", "/repo", 0, 100, "test", true).unwrap();
        let commands = CommandCatalog::from_entries([CommandEntry {
            name: "cd".to_owned(),
            description: "Change the current working directory".to_owned(),
        }]);

        let completion = complete(
            &store,
            &commands,
            "cd",
            2,
            "/repo",
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        assert_eq!(completion.candidates.len(), 1);
        assert_eq!(completion.candidates[0].display, "cd");
        assert_eq!(completion.candidates[0].source, CandidateSource::Command);
    }

    #[test]
    fn history_directories_stay_below_filesystem_directories() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        for index in 0..12 {
            std::fs::create_dir(directory.path().join(format!("dir-{index:02}"))).unwrap();
        }
        // `dir-11` exists but falls outside the bounded filesystem list.
        store
            .record("cd dir-11", cwd, 0, 100, "test", true)
            .unwrap();
        // `dir-00` duplicates a filesystem row and must yield to it.
        store
            .record("cd dir-00", cwd, 0, 100, "test", true)
            .unwrap();

        let completion = complete(
            &store,
            &CommandCatalog::default(),
            "cd ",
            "cd ".len(),
            cwd,
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();

        let sources: Vec<_> = completion.candidates.iter().map(|c| c.source).collect();
        let first_history = sources
            .iter()
            .position(|source| *source == CandidateSource::History)
            .expect("history row");
        assert!(
            sources[first_history..]
                .iter()
                .all(|source| *source == CandidateSource::History),
            "history must be the bottom tier: {sources:?}"
        );
        let history: Vec<_> = completion.candidates[first_history..]
            .iter()
            .map(|c| c.display.as_str())
            .collect();
        assert_eq!(history, ["cd dir-11"]);
        assert_eq!(completion.candidates[0].display, "cd dir-00/");
        assert_eq!(completion.candidates[0].source, CandidateSource::Filesystem);
    }

    #[test]
    fn history_keeps_trailing_slash_variants_for_non_directory_commands() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        std::fs::create_dir(directory.path().join("feature")).unwrap();
        // A branch named `feature` and the `feature/` directory are different
        // operands for a command whose operands are not always paths.
        store
            .record("git checkout feature", cwd, 0, 90, "test", true)
            .unwrap();
        store
            .record("git checkout feature/", cwd, 0, 100, "test", true)
            .unwrap();

        let completion = complete(
            &store,
            &CommandCatalog::default(),
            "git checkout f",
            "git checkout f".len(),
            cwd,
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        let displays: Vec<_> = completion
            .candidates
            .iter()
            .map(|c| (c.display.as_str(), c.source))
            .collect();
        assert_eq!(
            displays,
            [
                ("git checkout feature/", CandidateSource::Filesystem),
                ("git checkout feature", CandidateSource::History),
            ]
        );
    }

    #[test]
    fn regular_rows_override_duplicate_history_of_every_kind() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        std::fs::create_dir(directory.path().join("src")).unwrap();
        std::fs::write(directory.path().join("notes.txt"), "").unwrap();
        for command in [
            "tool --verbose",
            "tool build ",
            "tool --color=auto",
            "ls src",
            "cat notes.txt",
        ] {
            store.record(command, cwd, 0, 100, "test", true).unwrap();
        }
        let commands = CommandCatalog::from_structured(
            "tool",
            vec![OptionMatch {
                spelling: "--verbose".to_owned(),
                description: String::new(),
            }],
            vec![SubcommandMatch {
                name: "build".to_owned(),
                description: String::new(),
            }],
            vec![(
                "--color".to_owned(),
                vec![ValueMatch {
                    value: "auto".to_owned(),
                    description: String::new(),
                }],
            )],
        );

        for (buffer, regular, kind) in [
            ("tool --ver", "tool --verbose", CandidateKind::Option),
            ("tool bu", "tool build", CandidateKind::Subcommand),
            ("tool --color=a", "tool --color=auto", CandidateKind::Value),
            ("ls s", "ls src/", CandidateKind::Directory),
            ("cat no", "cat notes.txt", CandidateKind::File),
        ] {
            let completion = complete(
                &store,
                &commands,
                buffer,
                buffer.len(),
                cwd,
                None,
                &[],
                &Settings::default(),
            )
            .unwrap();
            let rows: Vec<_> = completion
                .candidates
                .iter()
                .map(|c| (c.display.as_str(), c.kind))
                .collect();
            assert_eq!(rows, [(regular, kind)], "buffer {buffer:?}");
        }
    }

    #[test]
    fn script_arguments_keep_trailing_slash_variants() {
        let store = Store::in_memory().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        std::fs::write(directory.path().join("tool.py"), "").unwrap();
        std::fs::create_dir(directory.path().join("build")).unwrap();
        // `build` is the script's own argument, not the `build/` directory.
        store
            .record("python tool.py build", cwd, 0, 100, "test", true)
            .unwrap();

        let buffer = "python tool.py b";
        let completion = complete(
            &store,
            &CommandCatalog::default(),
            buffer,
            buffer.len(),
            cwd,
            None,
            &[],
            &Settings::default(),
        )
        .unwrap();
        let rows: Vec<_> = completion
            .candidates
            .iter()
            .map(|c| (c.display.as_str(), c.source))
            .collect();
        assert_eq!(
            rows,
            [
                ("python tool.py build/", CandidateSource::Filesystem),
                ("python tool.py build", CandidateSource::History),
            ]
        );
    }
}
