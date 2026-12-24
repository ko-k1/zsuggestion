//! What the daemon answers, independent of how requests arrive.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Result, bail};

use super::protocol::{Request, Response};
use crate::VERSION;
use crate::catalog::CommandCatalog;
use crate::clock::now_ms;
use crate::config::{Paths, Settings};
use crate::domain::{self, CompletionQuery};
use crate::persistence::Store;

const MAX_PATH_BYTES: usize = 16 * 1024;
const MAX_SESSION_ID_BYTES: usize = 1024;

/// The state that all connections share.
pub(super) struct Service {
    store: Mutex<Store>,
    database_file: PathBuf,
    /// Held while recording and importing, which use separate connections.
    write_lock: Mutex<()>,
    settings: Settings,
    commands: CommandCatalog,
}

impl Service {
    pub(super) fn open(paths: &Paths, settings: Settings) -> Result<Self> {
        Ok(Self {
            store: Mutex::new(Store::open(&paths.database_file)?),
            database_file: paths.database_file.clone(),
            write_lock: Mutex::new(()),
            settings,
            commands: CommandCatalog::discover(paths.command_description_cache.clone()),
        })
    }

    pub(super) fn respond(&self, request: Request) -> Response {
        self.handle(request)
            .unwrap_or_else(|error| Response::Error {
                message: format!("{error:#}"),
            })
    }

    fn handle(&self, request: Request) -> Result<Response> {
        match request {
            Request::Ping => Ok(Response::Pong {
                version: VERSION.to_owned(),
            }),
            Request::Shutdown => Ok(Response::ShuttingDown),
            Request::Record {
                command,
                cwd,
                exit_code,
                observed_at_ms,
                session_id,
            } => {
                check_working_directory(&cwd)?;
                if session_id.len() > MAX_SESSION_ID_BYTES {
                    bail!("session ID is too long");
                }
                if observed_at_ms.abs_diff(now_ms()) > 5 * 60 * 1_000 {
                    bail!("command timestamp is outside the allowed five-minute window");
                }
                let _write_guard = self.write_lock.lock().expect("write lock poisoned");
                self.store().record(
                    &command,
                    &cwd,
                    exit_code,
                    observed_at_ms,
                    &session_id,
                    self.settings.history.ignore_leading_space,
                )?;
                Ok(Response::Recorded)
            }
            Request::Complete {
                buffer,
                cursor_byte,
                cwd,
                limit,
                aliases,
            } => {
                check_working_directory(&cwd)?;
                self.commands.refresh();
                let query = CompletionQuery {
                    buffer: &buffer,
                    cursor_byte,
                    cwd: &cwd,
                    limit,
                    aliases: &aliases,
                };
                domain::complete(&self.store(), &self.commands, query, &self.settings)
                    .map(Response::Completion)
            }
            Request::Fuzzy {
                query,
                cwd,
                limit,
                scope,
            } => {
                check_working_directory(&cwd)?;
                self.commands.refresh();
                domain::fuzzy(
                    &self.store(),
                    &self.commands,
                    &query,
                    &cwd,
                    limit,
                    scope,
                    &self.settings,
                )
                .map(Response::Completion)
            }
            Request::ImportHistory { path } => {
                if path.len() > MAX_PATH_BYTES {
                    bail!("history path is too long");
                }
                let _write_guard = self.write_lock.lock().expect("write lock poisoned");
                // A separate connection, so completions go on meanwhile.
                let result = Store::open(&self.database_file)?.import_zsh_history(
                    Path::new(&path),
                    self.settings.history.ignore_leading_space,
                )?;
                Ok(Response::Imported {
                    imported: result.imported,
                    skipped: result.skipped,
                })
            }
        }
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().expect("store lock poisoned")
    }
}

fn check_working_directory(cwd: &str) -> Result<()> {
    if cwd.len() > MAX_PATH_BYTES {
        bail!("working directory is too long");
    }
    Ok(())
}
