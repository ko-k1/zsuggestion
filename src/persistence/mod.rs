use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

const MAX_COMMAND_BYTES: usize = 64 * 1024;
const MAX_HISTORY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_HISTORY_ENTRIES: usize = 250_000;
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug)]
pub struct Store {
    connection: Connection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportResult {
    pub imported: usize,
    pub skipped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCandidate {
    pub command: String,
    pub same_cwd: bool,
    pub uses: usize,
}

/// How often a command ran. Zsh also writes the lines zsuggestion records to
/// its history file, so an imported line and a recorded one can be the same
/// run. Only recorded lines have an exit code.
const USES: &str = "MAX(COUNT(exit_code), COUNT(*) - COUNT(exit_code))";

/// Rejects commands that only ever failed as not found (127) or not executable
/// (126). Imported lines have no exit code, so they are trusted only when the
/// command was never recorded; otherwise an import would bring typos back.
const WAS_FOUND: &str = "(COUNT(exit_code) = 0
    OR SUM(CASE WHEN exit_code NOT IN (126, 127) THEN 1 ELSE 0 END) > 0)";

/// Recognizes a line that failed the only time it ran, which is often a typo
/// (`git stats`). An exit code above 128 means a signal such as Ctrl-C, the
/// usual way to end a server, so it does not count as a failure.
const FAILED_ONCE: &str = "(COUNT(*) - COUNT(exit_code) <= 1 AND COUNT(exit_code) = 1
    AND MAX(exit_code) BETWEEN 1 AND 128)";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)
            .with_context(|| format!("failed to open database {}", path.display()))?;
        Self::from_connection(connection)
    }

    pub fn in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> Result<Self> {
        connection.busy_timeout(std::time::Duration::from_secs(2))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "case_sensitive_like", "ON")?;
        let schema_version: i64 =
            connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if schema_version > SCHEMA_VERSION {
            bail!(
                "database schema {schema_version} is newer than supported schema {SCHEMA_VERSION}"
            );
        }
        if schema_version == 0 {
            connection.execute_batch(
                "
            CREATE TABLE IF NOT EXISTS command_events (
                id              INTEGER PRIMARY KEY,
                command         TEXT NOT NULL,
                cwd             TEXT NOT NULL,
                observed_at_ms  INTEGER NOT NULL,
                exit_code       INTEGER,
                source          TEXT NOT NULL,
                source_key      TEXT,
                UNIQUE(source, source_key)
            );
            CREATE INDEX IF NOT EXISTS command_events_command_idx
                ON command_events(command);
            CREATE INDEX IF NOT EXISTS command_events_cwd_idx
                ON command_events(cwd);

            CREATE TABLE IF NOT EXISTS history_imports (
                path            TEXT PRIMARY KEY,
                size_bytes      INTEGER NOT NULL,
                modified_ns     INTEGER NOT NULL
            );
            PRAGMA user_version = 1;
            ",
            )?;
        }
        Ok(Self { connection })
    }

    pub fn record(
        &self,
        command: &str,
        cwd: &str,
        exit_code: i32,
        observed_at_ms: i64,
        session_id: &str,
        ignore_leading_space: bool,
    ) -> Result<bool> {
        if !eligible_command(command, ignore_leading_space) {
            return Ok(false);
        }
        self.connection.execute(
            "INSERT INTO command_events
                (command, cwd, observed_at_ms, exit_code, source, source_key)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![
                command,
                cwd,
                observed_at_ms,
                exit_code,
                format!("session:{session_id}")
            ],
        )?;
        Ok(true)
    }

    /// Returns the lines that start with `prefix` for the completion menu:
    /// lines used in `cwd` first, most recent first within each group. With
    /// `successful_first`, lines that failed the only time they ran end their
    /// group.
    pub fn history_candidates(
        &self,
        prefix: &str,
        cwd: &str,
        limit: usize,
        successful_first: bool,
    ) -> Result<Vec<HistoryCandidate>> {
        let pattern = format!("{}%", escape_like(prefix));
        let mut statement = self.connection.prepare(&format!(
            "SELECT
                command,
                MAX(CASE WHEN cwd = ?2 THEN 1 ELSE 0 END) AS same_cwd,
                {USES} AS uses,
                MAX(observed_at_ms) AS latest
             FROM command_events
             WHERE command LIKE ?1 ESCAPE '\\' AND command <> ?3
             GROUP BY command
             HAVING {WAS_FOUND}
             ORDER BY
                same_cwd DESC,
                CASE WHEN ?5 AND {FAILED_ONCE} THEN 1 ELSE 0 END,
                latest DESC,
                uses DESC,
                command
             LIMIT ?4",
        ))?;
        let rows = statement.query_map(
            params![pattern, cwd, prefix, limit as i64, successful_first],
            history_candidate,
        )?;
        rows.collect::<rusqlite::Result<_>>()
            .context("failed to read history candidates")
    }

    /// Returns the lines that search considers, most recent first.
    pub fn history_inventory(&self, cwd: &str, limit: usize) -> Result<Vec<HistoryCandidate>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT
                command,
                MAX(CASE WHEN cwd = ?1 THEN 1 ELSE 0 END) AS same_cwd,
                {USES} AS uses,
                MAX(observed_at_ms) AS latest
             FROM command_events
             GROUP BY command
             HAVING {WAS_FOUND}
             ORDER BY latest DESC, uses DESC, command
             LIMIT ?2",
        ))?;
        let rows = statement.query_map(params![cwd, limit as i64], history_candidate)?;
        rows.collect::<rusqlite::Result<_>>()
            .context("failed to read fuzzy history inventory")
    }

    pub fn import_zsh_history(
        &mut self,
        path: &Path,
        ignore_leading_space: bool,
    ) -> Result<ImportResult> {
        let canonical = path
            .canonicalize()
            .with_context(|| format!("failed to resolve history file {}", path.display()))?;
        let metadata = fs::metadata(&canonical)
            .with_context(|| format!("failed to inspect history file {}", canonical.display()))?;
        if !metadata.is_file() {
            bail!(
                "history path is not a regular file: {}",
                canonical.display()
            );
        }
        if metadata.len() > MAX_HISTORY_BYTES {
            bail!(
                "history file exceeds {} MiB: {}",
                MAX_HISTORY_BYTES / (1024 * 1024),
                canonical.display()
            );
        }
        let modified_ns = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .min(i64::MAX as u128) as i64;
        let size_bytes = metadata.len().min(i64::MAX as u64) as i64;
        let source = format!("zsh:{}", canonical.display());

        let previous: Option<(i64, i64)> = self
            .connection
            .query_row(
                "SELECT size_bytes, modified_ns FROM history_imports WHERE path = ?1",
                params![canonical.to_string_lossy()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if previous == Some((size_bytes, modified_ns)) {
            return Ok(ImportResult {
                imported: 0,
                skipped: true,
            });
        }

        let mut content = Vec::new();
        fs::File::open(&canonical)
            .with_context(|| format!("failed to open history file {}", canonical.display()))?
            .take(MAX_HISTORY_BYTES + 1)
            .read_to_end(&mut content)
            .with_context(|| format!("failed to read history file {}", canonical.display()))?;
        if content.len() as u64 > MAX_HISTORY_BYTES {
            bail!("history file grew beyond the import limit while reading");
        }
        let content = decode_zsh_history(&content);
        let entries = parse_zsh_history(&content, ignore_leading_space)?;

        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM command_events WHERE source = ?1",
            params![source],
        )?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO command_events
                    (command, cwd, observed_at_ms, exit_code, source, source_key)
                 VALUES (?1, '', ?2, NULL, ?3, ?4)",
            )?;
            for (index, entry) in entries.iter().enumerate() {
                insert.execute(params![
                    entry.command,
                    entry.observed_at_ms,
                    source,
                    index.to_string()
                ])?;
            }
        }
        transaction.execute(
            "INSERT INTO history_imports (path, size_bytes, modified_ns)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET
                size_bytes = excluded.size_bytes,
                modified_ns = excluded.modified_ns",
            params![canonical.to_string_lossy(), size_bytes, modified_ns],
        )?;
        transaction.commit()?;

        Ok(ImportResult {
            imported: entries.len(),
            skipped: false,
        })
    }
}

fn history_candidate(row: &rusqlite::Row) -> rusqlite::Result<HistoryCandidate> {
    Ok(HistoryCandidate {
        command: row.get("command")?,
        same_cwd: row.get("same_cwd")?,
        uses: row.get::<_, i64>("uses")?.max(0) as usize,
    })
}

/// Zsh writes `$HISTFILE` metafied: bytes 0x83..=0xa2 (and NUL) become 0x83
/// followed by the byte XOR 0x20. Most UTF-8 continuation bytes fall in that
/// range, so any non-ASCII command makes the raw file invalid UTF-8.
/// Lines that still do not decode are dropped rather than failing the import.
fn decode_zsh_history(raw: &[u8]) -> String {
    const META: u8 = 0x83;
    let mut bytes = Vec::with_capacity(raw.len());
    let mut iter = raw.iter();
    while let Some(&byte) = iter.next() {
        if byte == META
            && let Some(&next) = iter.next()
        {
            bytes.push(next ^ 0x20);
        } else {
            bytes.push(byte);
        }
    }
    bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, PartialEq, Eq)]
struct HistoryEntry {
    command: String,
    observed_at_ms: i64,
}

fn parse_zsh_history(content: &str, ignore_leading_space: bool) -> Result<Vec<HistoryEntry>> {
    let mut entries = Vec::new();
    let mut lines = content.lines().enumerate();
    while let Some((index, line)) = lines.next() {
        if line.ends_with('\\') {
            let mut continued = true;
            while continued {
                let Some((_, continuation)) = lines.next() else {
                    break;
                };
                continued = continuation.ends_with('\\');
            }
            continue;
        }

        let (command, observed_at_ms) = parse_zsh_history_line(line, index as i64);
        if eligible_command(command, ignore_leading_space) {
            entries.push(HistoryEntry {
                command: command.to_owned(),
                observed_at_ms,
            });
            if entries.len() > MAX_HISTORY_ENTRIES {
                bail!("history file exceeds {MAX_HISTORY_ENTRIES} entries");
            }
        }
    }
    Ok(entries)
}

fn parse_zsh_history_line(line: &str, fallback_order: i64) -> (&str, i64) {
    let Some(metadata_and_command) = line.strip_prefix(": ") else {
        return (line, fallback_order);
    };
    let Some((metadata, command)) = metadata_and_command.split_once(';') else {
        return (line, fallback_order);
    };
    let timestamp = metadata
        .split(':')
        .next()
        .and_then(|value| value.parse::<i64>().ok())
        .map(|seconds| seconds.saturating_mul(1_000))
        .unwrap_or(fallback_order);
    (command, timestamp)
}

fn eligible_command(command: &str, ignore_leading_space: bool) -> bool {
    if command.is_empty() || command.len() > MAX_COMMAND_BYTES {
        return false;
    }
    if ignore_leading_space && command.starts_with(char::is_whitespace) {
        return false;
    }
    !command.chars().any(|character| {
        character == '\0' || (character.is_control() && !matches!(character, '\t'))
    })
}

fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn ranks_the_directory_then_lines_that_worked_then_the_latest() {
        let store = Store::in_memory().unwrap();
        let mut now = 0;
        for (command, cwd, exit_code) in [
            ("git switch main", "/repo", 0),
            ("git status", "/repo", 0),
            ("git serve", "/repo", 130),
            ("git stash", "/other", 0),
            ("git stats", "/repo", 1),
        ] {
            now += 1;
            store
                .record(command, cwd, exit_code, now, "one", true)
                .unwrap();
        }
        let commands = |successful_first| -> Vec<_> {
            store
                .history_candidates("git s", "/repo", 10, successful_first)
                .unwrap()
                .into_iter()
                .map(|candidate| candidate.command)
                .collect()
        };
        assert_eq!(
            commands(true),
            [
                "git serve",
                "git status",
                "git switch main",
                "git stats",
                "git stash"
            ]
        );
        assert_eq!(commands(false)[0], "git stats");

        // A line that was run again is not a typo, whatever its exit codes.
        store
            .record("git stats", "/repo", 1, now + 1, "one", true)
            .unwrap();
        assert_eq!(commands(true)[0], "git stats");
    }

    #[test]
    fn skips_commands_that_were_never_found() {
        let store = Store::in_memory().unwrap();
        store
            .record("tpyo --x", "/repo", 127, 10, "one", true)
            .unwrap();
        store
            .record("tpyo --y", "/repo", 127, 11, "one", true)
            .unwrap();
        store
            .record("tpyo --y", "/repo", 0, 12, "one", true)
            .unwrap();
        let commands: Vec<_> = store
            .history_candidates("tpyo", "/repo", 10, true)
            .unwrap()
            .into_iter()
            .map(|candidate| candidate.command)
            .collect();
        assert_eq!(commands, ["tpyo --y"]);

        let inventory: Vec<_> = store
            .history_inventory("/repo", 10)
            .unwrap()
            .into_iter()
            .map(|candidate| candidate.command)
            .collect();
        assert_eq!(inventory, ["tpyo --y"]);
    }

    #[test]
    fn fuzzy_inventory_is_not_prefix_limited() {
        let store = Store::in_memory().unwrap();
        store
            .record("cargo test", "/repo", 0, 100, "one", true)
            .unwrap();
        store
            .record("git status", "/other", 0, 200, "one", true)
            .unwrap();

        let candidates = store.history_inventory("/repo", 10).unwrap();
        assert_eq!(candidates[0].command, "git status");
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate.command == "cargo test")
        );
    }

    #[test]
    fn parses_extended_zsh_history() {
        let entries =
            parse_zsh_history(": 1700000000:4;git status\nplain command\n", true).unwrap();
        assert_eq!(entries[0].command, "git status");
        assert_eq!(entries[0].observed_at_ms, 1_700_000_000_000);
        assert_eq!(entries[1].command, "plain command");
    }

    #[test]
    fn escapes_like_metacharacters() {
        assert_eq!(escape_like("echo 100%_done"), "echo 100\\%\\_done");
    }

    #[test]
    fn ignores_leading_space_when_configured() {
        assert!(!eligible_command(" secret command", true));
        assert!(eligible_command(" secret command", false));
    }

    #[test]
    fn imports_a_history_file_once_until_it_changes() {
        let directory = tempdir().unwrap();
        let history = directory.path().join("history");
        fs::write(
            &history,
            ": 1700000000:0;cargo test\n: 1700000001:0;cargo check\n",
        )
        .unwrap();
        let mut store = Store::in_memory().unwrap();

        let first = store.import_zsh_history(&history, true).unwrap();
        assert_eq!(first.imported, 2);
        assert!(!first.skipped);

        let second = store.import_zsh_history(&history, true).unwrap();
        assert!(second.skipped);
        assert_eq!(
            store
                .history_candidates("cargo ", "/repo", 10, true)
                .unwrap()
                .into_iter()
                .map(|candidate| candidate.command)
                .collect::<Vec<_>>(),
            vec!["cargo check", "cargo test"]
        );
    }

    #[test]
    fn imports_neither_revive_typos_nor_count_a_run_twice() {
        let directory = tempdir().unwrap();
        let history = directory.path().join("history");
        fs::write(&history, "gti status\ngit status\ngit log\ngit log\n").unwrap();
        let mut store = Store::in_memory().unwrap();
        let now = 1_700_000_000_000;
        store
            .record("gti status", "/repo", 127, now, "one", true)
            .unwrap();
        store
            .record("git status", "/repo", 0, now + 1, "one", true)
            .unwrap();
        store.import_zsh_history(&history, true).unwrap();

        let uses = |candidates: Vec<HistoryCandidate>| -> Vec<_> {
            candidates
                .into_iter()
                .map(|candidate| (candidate.command, candidate.uses))
                .collect()
        };
        let expected = [("git status".to_owned(), 1), ("git log".to_owned(), 2)];
        assert_eq!(
            uses(store.history_inventory("/repo", 10).unwrap()),
            expected
        );
        assert_eq!(
            uses(store.history_candidates("g", "/repo", 10, true).unwrap()),
            expected
        );
    }

    #[test]
    fn skips_multiline_history_entries_conservatively() {
        let entries = parse_zsh_history(
            ": 1700000000:0;echo first \\\n+continued\n: 1700000001:0;git status\n",
            true,
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].command, "git status");
    }

    #[test]
    fn skips_invalid_utf8_history_lines() {
        let directory = tempdir().unwrap();
        let history = directory.path().join("history");
        fs::write(
            &history,
            b": 1700000000:0;bad \xff\xfe\n: 1700000001:0;git status\n",
        )
        .unwrap();
        let mut store = Store::in_memory().unwrap();
        let result = store.import_zsh_history(&history, true).unwrap();
        assert_eq!(result.imported, 1);
    }

    #[test]
    fn unmetafies_zsh_history() {
        // "echo こんにちは" exactly as `fc -W` writes it.
        let raw =
            b"echo \xe3\x81\x83\xb3\xe3\x82\x83\xb3\xe3\x81\xab\xe3\x81\x83\x81\xe3\x81\xaf\n";
        assert_eq!(decode_zsh_history(raw), "echo こんにちは\n");
    }

    #[test]
    fn rejects_newer_database_schema() {
        let connection = Connection::open_in_memory().unwrap();
        connection.pragma_update(None, "user_version", 2).unwrap();
        assert!(Store::from_connection(connection).is_err());
    }
}
