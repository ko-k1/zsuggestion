//! Versioned request and response envelopes.
//!
//! What a completion consists of belongs to [`crate::domain`]; this module only
//! defines how it travels between the shell clients and the daemon.

use serde::{Deserialize, Serialize};

use crate::domain::{Alias, CompletionResponse, FuzzyScope};

pub const PROTOCOL_VERSION: u32 = 11;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RequestEnvelope {
    pub version: u32,
    #[serde(flatten)]
    pub request: Request,
}

impl RequestEnvelope {
    pub fn new(request: Request) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Ping,
    Shutdown,
    Record {
        command: String,
        cwd: String,
        exit_code: i32,
        observed_at_ms: i64,
        session_id: String,
    },
    Complete {
        buffer: String,
        cursor_byte: usize,
        cwd: String,
        /// Per-tier candidate budget. Defaults to `completion.max_candidates`.
        limit: Option<usize>,
        /// Shell aliases relevant to this buffer. The frontend sends only
        /// aliases whose names extend the command word, or the alias chain of
        /// the first word, so the shared daemon never stores shell state.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        aliases: Vec<Alias>,
    },
    Fuzzy {
        query: String,
        cwd: String,
        /// Total candidate budget. Defaults to `completion.max_candidates`,
        /// or to the history-search budget for [`FuzzyScope::History`].
        limit: Option<usize>,
        /// Which candidate pools to search.
        #[serde(default)]
        scope: FuzzyScope,
    },
    ImportHistory {
        path: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Pong { version: String },
    Recorded,
    ShuttingDown,
    Completion(CompletionResponse),
    Imported { imported: usize, skipped: bool },
    Error { message: String },
}
