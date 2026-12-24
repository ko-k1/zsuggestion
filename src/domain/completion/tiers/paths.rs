//! Which commands take paths, and where those paths are: shared by the
//! filesystem and history tiers.

use std::path::{Path, PathBuf};

use super::super::words::has_unquoted_syntax;

/// Commands whose positional arguments are paths.
pub(crate) const PATH_COMMANDS: &[&str] = &[
    "cd", "chdir", "pushd", "ls", "cat", "less", "more", "head", "tail", "bat", "rm", "rmdir",
    "open", "xdg-open", "file", "stat", "wc", "diff", "chmod", "chown", "tree", "du",
];

/// Commands whose first positional operand is a script and whose later
/// operands are the script's own arguments, not paths that must exist.
pub(crate) const SCRIPT_COMMANDS: &[&str] = &[
    "bash", "sh", "zsh", "python", "python3", "node", "ruby", "perl", "source", ".",
];

/// Commands that may legitimately name a path they are about to create.
pub(crate) const PATHS_MAY_NOT_EXIST: &[&str] = &[
    "vi", "vim", "nvim", "nano", "emacs", "code", "mkdir", "touch", "tee",
];

/// Commands whose positional arguments must name directories.
pub(crate) const DIRECTORY_ONLY_COMMANDS: &[&str] = &["cd", "chdir", "pushd", "rmdir", "mkdir"];

/// Commands that take no filesystem path arguments at all.
pub(crate) const NO_PATH_COMMANDS: &[&str] = &["popd", "dirs"];

/// Commands that run another command from their first non-option operand.
const WRAPPER_COMMANDS: &[&str] = &["sudo", "command", "exec", "nohup", "builtin", "time", "env"];

pub(crate) fn command_word(buffer: &str) -> Option<&str> {
    buffer.split_ascii_whitespace().next()
}

/// Returns the command word only when it describes a simple command line.
/// Compound commands, assignments, wrappers, and comments make the first word
/// unreliable for classifying the command at the cursor.
pub(crate) fn classification_command(buffer: &str) -> Option<&str> {
    if has_unquoted_syntax(buffer) {
        return None;
    }
    let word = command_word(buffer)?;
    if word.contains('=') || WRAPPER_COMMANDS.contains(&word) {
        return None;
    }
    Some(word)
}

pub(crate) fn is_path_command(command: &str) -> bool {
    PATH_COMMANDS.contains(&command)
        || SCRIPT_COMMANDS.contains(&command)
        || PATHS_MAY_NOT_EXIST.contains(&command)
}

pub(crate) fn is_script_command(command: &str) -> bool {
    SCRIPT_COMMANDS.contains(&command)
}

pub(crate) fn paths_may_not_exist(command: &str) -> bool {
    PATHS_MAY_NOT_EXIST.contains(&command)
}

/// Commands whose operands name filesystem paths, so `src` and `src/` are
/// the same operand when `src` is a directory. Script commands are excluded:
/// operands after the script are its own arguments, not paths.
pub(crate) fn path_operand_commands() -> impl Iterator<Item = &'static str> {
    PATH_COMMANDS
        .iter()
        .chain(PATHS_MAY_NOT_EXIST)
        .chain(DIRECTORY_ONLY_COMMANDS)
        .copied()
}

pub(crate) fn takes_path_operands(command: &str) -> bool {
    path_operand_commands().any(|candidate| candidate == command)
}

pub(crate) fn takes_directories_only(command: &str) -> bool {
    DIRECTORY_ONLY_COMMANDS.contains(&command)
}

pub(crate) fn takes_no_paths(command: &str) -> bool {
    NO_PATH_COMMANDS.contains(&command)
}

/// Returns whether `token` is spelled as a path rather than as a plain name.
pub(crate) fn explicit_path_token(token: &str) -> bool {
    ["./", "../", "/", "~/"]
        .iter()
        .any(|prefix| token.starts_with(prefix))
}

/// Resolves the directory part of a path, up to and including its last slash.
pub(crate) fn resolve_directory(directory_text: &str, cwd: &str) -> PathBuf {
    if directory_text == "~/" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(cwd));
    }
    if let Some(relative) = directory_text.strip_prefix("~/") {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(cwd))
            .join(relative);
    }
    let directory = Path::new(directory_text);
    if directory.is_absolute() {
        directory.to_owned()
    } else {
        Path::new(cwd).join(directory)
    }
}

pub(crate) fn resolve_path(word: &str, cwd: &str) -> PathBuf {
    let trimmed = word.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    if trimmed == "~" {
        return resolve_directory("~/", cwd);
    }
    match trimmed.rfind('/') {
        Some(slash) => resolve_directory(&trimmed[..=slash], cwd).join(&trimmed[slash + 1..]),
        None => Path::new(cwd).join(trimmed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_only_simple_command_lines() {
        assert_eq!(classification_command("cd "), Some("cd"));
        assert_eq!(classification_command("cd\t"), Some("cd"));
        assert_eq!(classification_command("cd 'space dir' "), Some("cd"));
        assert_eq!(classification_command("cd foo\\#bar/ "), Some("cd"));
        assert_eq!(classification_command("FOO=1 cd "), None);
        assert_eq!(classification_command("sudo cd "), None);
        assert_eq!(classification_command("cd .. && ls "), None);
        assert_eq!(classification_command("cat notes.md # reviewed"), None);
    }

    #[test]
    fn resolves_home_directory_with_a_trailing_slash() {
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory.path().to_str().unwrap();
        assert_eq!(resolve_path("~/", cwd), resolve_directory("~/", cwd));
        assert_eq!(resolve_path("~", cwd), resolve_directory("~/", cwd));
    }
}
