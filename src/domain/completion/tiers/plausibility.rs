//! Decides whether the paths of a recorded command line still make sense.
//!
//! History is recorded across directories and never expires, so a line may name
//! paths that do not exist from the current one. The option tables say which
//! words are no paths in the first place.

use std::path::Path;

use super::super::words::{current_argument_start, has_unquoted_syntax, shell_words};
use super::paths;

/// Returns whether every word of `command` past the typed `prefix` that is a
/// path argument resolves from `cwd`.
///
/// Words already typed are the user's own and are not judged. Commands
/// containing unquoted shell syntax the tokenizer does not model (comments,
/// expansions, separators) are accepted conservatively.
pub(super) fn paths_plausible(prefix: &str, command: &str, cwd: &str) -> bool {
    if has_unquoted_syntax(command) {
        return true;
    }
    let first_checked = current_argument_start(prefix).unwrap_or(0);
    let words = shell_words(command);
    let Some((_, first_word)) = words.first() else {
        return true;
    };

    // A wrapper's target is a command name, not one of the wrapper's
    // arguments. Skip wrapper words so they are never judged as paths.
    let wrapper = matches!(first_word.as_str(), "sudo" | "command" | "exec" | "nohup");
    let command_index = if wrapper {
        words
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(index, (_, word))| (!word.starts_with('-')).then_some(index))
            .unwrap_or(0)
    } else {
        0
    };
    let command_word = &words[command_index].1;
    let force_remove = command_word == "rm"
        && words
            .iter()
            .any(|(_, word)| option_matches(&["-f", "--force"], word) || short_flag(word, 'f'));
    let directories_only = paths::takes_directories_only(command_word);
    let may_not_exist = paths::paths_may_not_exist(command_word);
    if force_remove || (may_not_exist && !directories_only) {
        return true;
    }
    let path_command = paths::is_path_command(command_word);
    let script_command = paths::is_script_command(command_word);
    let leading_non_paths = leading_non_paths(command_word);

    let mut positional = 0usize;
    let mut skip_value = false;
    for (index, (start, word)) in words.iter().enumerate() {
        if index < command_index {
            continue;
        }
        if index == command_index {
            if *start >= first_checked && !word_plausible(word, true, path_command, cwd) {
                return false;
            }
            continue;
        }
        if skip_value {
            skip_value = false;
            continue;
        }
        if word.starts_with('-') {
            if option_ends_path_check(command_word, word) {
                return true;
            }
            skip_value = option_takes_value(command_word, word);
            continue;
        }
        positional += 1;
        if positional <= leading_non_paths {
            // chmod's mode and chown's owner are positional but not paths.
            continue;
        }
        if script_command && positional > 1 {
            // Interpreter arguments after the script are the script's own,
            // not paths that must exist.
            continue;
        }
        if *start >= first_checked {
            if !may_not_exist && !word_plausible(word, false, path_command, cwd) {
                return false;
            }
            if directories_only && !directory_plausible(word, cwd) {
                return false;
            }
        }
    }
    true
}

fn word_plausible(word: &str, command_position: bool, path_command: bool, cwd: &str) -> bool {
    if !judged_as_path(word) {
        return true;
    }
    let explicit = word == "~" || word == "." || word == ".." || paths::explicit_path_token(word);
    let path = paths::resolve_path(word, cwd);
    if path.exists() {
        return true;
    }
    if explicit {
        return false;
    }
    if command_position {
        // Plain command names are resolved through PATH, not the filesystem.
        return true;
    }
    if path_command {
        return false;
    }
    if !word.contains('/') {
        return true;
    }
    let parent_exists = path
        .parent()
        .is_some_and(|parent| parent != Path::new(cwd) && parent.is_dir());
    if parent_exists {
        return false;
    }
    // Neither the path nor its parent exists. A word shaped like a file path
    // is almost certainly relative to another directory (or stale);
    // slash-separated names such as branches stay acceptable.
    let file_shaped = word.ends_with('/')
        || word
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(stem, extension)| {
                !stem.is_empty()
                    && (1..=8).contains(&extension.len())
                    && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
                    && extension.bytes().any(|byte| byte.is_ascii_alphabetic())
            });
    !file_shaped
}

/// Returns whether `word` can be checked against the filesystem at all.
fn judged_as_path(word: &str) -> bool {
    // `~user` and named directories are not resolved here.
    let named_directory = word.starts_with('~') && word != "~" && !word.starts_with("~/");
    !(word.is_empty() || word.starts_with(['-', '+']) || word.contains(['=', '@', ':']))
        && !named_directory
}

/// Rejects an existing path that cannot be a directory for a directory-only
/// command (`cd README.md`, `rmdir src/main.rs`). Missing paths are already
/// handled by [`word_plausible`], so they stay accepted here.
fn directory_plausible(word: &str, cwd: &str) -> bool {
    if !judged_as_path(word) {
        return true;
    }
    let path = paths::resolve_path(word, cwd);
    !path.exists() || path.is_dir()
}

/// Leading positional arguments that are not paths.
fn leading_non_paths(command: &str) -> usize {
    match command {
        "chmod" | "chown" => 1,
        _ => 0,
    }
}

/// Option flags that consume a separate value which is not a path.
fn value_options(command: &str) -> &'static [&'static str] {
    match command {
        "ls" => &[
            "-I",
            "--ignore",
            "-T",
            "--tabsize",
            "-w",
            "--width",
            "--format",
            "--time-style",
            "--quoting-style",
            "--sort",
            "--block-size",
            "--color",
            "--hyperlink",
            "--indicator-style",
        ],
        "mkdir" => &["-m", "--mode", "-Z", "--context"],
        "less" => &[
            "-b", "-h", "-j", "-k", "-o", "-O", "-p", "-P", "-D", "-t", "-T", "-x", "-y", "-z",
            "--shift", "--tabs", "--window", "--quotes",
        ],
        "more" => &["-n", "--lines", "-p", "--prompt"],
        "head" | "tail" => &[
            "-n",
            "--lines",
            "-c",
            "--bytes",
            "-s",
            "--sleep-interval",
            "--pid",
        ],
        "bat" => &[
            "--theme",
            "--language",
            "--style",
            "--line-range",
            "--terminal-width",
            "--tabs",
            "--wrap",
            "--paging",
            "--decorations",
            "--color",
            "--italic-text",
            "--highlight-line",
            "--file-name",
            "--diff-context",
            "--map-syntax",
            "--ignored-suffix",
            "--nonprintable-notation",
            "--pager",
            "--config-file",
            "--config-path",
        ],
        "open" => &["-a", "--app", "-b", "--bundle"],
        "file" => &[
            "-f",
            "--files-from",
            "-m",
            "--magic-file",
            "-F",
            "--separator",
            "--exclude",
            "--exclude-quiet",
            "-e",
            "-P",
            "--parameter",
        ],
        "stat" => &["-c", "--format", "--printf"],
        "diff" => &[
            "-x",
            "--exclude",
            "-X",
            "--exclude-from",
            "-I",
            "--ignore-matching-lines",
            "--label",
            "--starting-file",
            "-C",
            "--context",
            "-U",
            "--unified",
            "-W",
            "--width",
            "--tabsize",
            "--horizon-lines",
            "--palette",
        ],
        "tree" => &[
            "-L",
            "--level",
            "-P",
            "--pattern",
            "-I",
            "--ignore",
            "-o",
            "--output",
            "-H",
            "--hintro",
            "--filelimit",
            "--charset",
            "--timefmt",
            "--sort",
            "--fromfile",
        ],
        "du" => &[
            "-d",
            "--max-depth",
            "-B",
            "--block-size",
            "-t",
            "--threshold",
            "--exclude",
            "--exclude-from",
            "--time-style",
            "--files0-from",
            "-X",
        ],
        "bash" | "sh" | "zsh" => &["-c", "--command", "-o", "-O", "--rcfile", "--init-file"],
        "python" | "python3" => &["-m", "-c", "-W", "-X", "-Q", "--check-hash-based-pycs"],
        "node" => &[
            "-e",
            "--eval",
            "-p",
            "--print",
            "-r",
            "--require",
            "--loader",
            "--experimental-loader",
            "--import",
            "--input-type",
            "--conditions",
            "--inspect-port",
        ],
        "ruby" => &[
            "-e",
            "--eval",
            "-r",
            "--require",
            "-I",
            "--include",
            "-C",
            "--directory",
            "-E",
            "--encoding",
            "--external-encoding",
            "--internal-encoding",
        ],
        "perl" => &["-e", "-E", "-M", "-m", "-I"],
        _ => &[],
    }
}

fn option_takes_value(command: &str, option: &str) -> bool {
    if option.contains('=') {
        return false;
    }
    option_matches(value_options(command), option)
}

/// Options after which the remaining words are command or module arguments,
/// not paths that must exist.
fn option_ends_path_check(command: &str, option: &str) -> bool {
    let options = match command {
        "bash" | "sh" | "zsh" => &["-c", "--command"][..],
        "python" | "python3" => &["-c", "-m"][..],
        "node" => &["-e", "--eval", "-p", "--print"][..],
        "ruby" => &["-e", "--eval"][..],
        "perl" => &["-e", "-E"][..],
        "open" => &["--args"][..],
        _ => &[][..],
    };
    option_matches(options, option)
}

/// Returns whether a short-option cluster contains `flag` (`-fr`, `-rf`).
fn short_flag(option: &str, flag: char) -> bool {
    option.starts_with('-')
        && !option.starts_with("--")
        && option[1..].chars().any(|character| character == flag)
}

/// Matches an option token against a spelling list, ignoring an attached value
/// after `=` and accepting a short flag in a cluster by its last character.
fn option_matches(options: &[&str], option: &str) -> bool {
    if option == "-" || option == "--" {
        return false;
    }
    if let Some(long) = option.strip_prefix("--") {
        let name = long.split('=').next().unwrap_or(long);
        return options
            .iter()
            .any(|candidate| candidate.strip_prefix("--") == Some(name));
    }
    if !option.starts_with('-') {
        return false;
    }
    let Some(last) = option.chars().last() else {
        return false;
    };
    options.iter().any(|candidate| {
        candidate.len() == 2 && candidate.starts_with('-') && candidate.chars().nth(1) == Some(last)
    })
}
