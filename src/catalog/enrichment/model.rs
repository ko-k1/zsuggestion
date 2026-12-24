//! What help and man pages reveal about one program, and the limits that parsed
//! and cached values have to respect.

use serde::{Deserialize, Serialize};

use crate::catalog::is_name_byte;

pub(super) const MAX_OPTION_COUNT: usize = 256;
const MAX_OPTION_SPELLING_BYTES: usize = 128;
pub(super) const MAX_SUBCOMMAND_COUNT: usize = 256;
const MAX_SUBCOMMAND_NAME_BYTES: usize = 128;
pub(super) const MAX_VALUE_COUNT: usize = 128;
const MAX_VALUE_BYTES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionMatch {
    pub spelling: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubcommandMatch {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueMatch {
    pub value: String,
    pub description: String,
}

/// The documented values of one option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionValues {
    pub option: String,
    pub values: Vec<ValueMatch>,
}

/// Everything known about one program. The field names are part of the cache
/// file format.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrichment {
    pub description: Option<String>,
    pub options: Vec<OptionMatch>,
    pub subcommands: Vec<SubcommandMatch>,
    pub option_values: Vec<OptionValues>,
}

impl Enrichment {
    /// Returns whether another source could add nothing.
    pub(super) fn is_complete(&self) -> bool {
        self.description.is_some()
            && !self.options.is_empty()
            && !self.subcommands.is_empty()
            && !self.option_values.is_empty()
    }

    /// Returns whether anything but a description is known.
    pub(super) fn has_structure(&self) -> bool {
        !self.options.is_empty() || !self.subcommands.is_empty() || !self.option_values.is_empty()
    }

    /// Takes over the kinds of information from `other` that `self` lacks.
    pub(super) fn fill_gaps(&mut self, other: Self) {
        if self.description.is_none() {
            self.description = other.description;
        }
        if self.options.is_empty() {
            self.options = other.options;
        }
        if self.subcommands.is_empty() {
            self.subcommands = other.subcommands;
        }
        if self.option_values.is_empty() {
            self.option_values = other.option_values;
        }
    }
}

pub(super) fn valid_option_spelling(spelling: &str) -> bool {
    if !spelling.is_ascii()
        || spelling.len() > MAX_OPTION_SPELLING_BYTES
        || !spelling.starts_with('-')
    {
        return false;
    }
    let bytes = spelling.as_bytes();
    if bytes.get(1) == Some(&b'-') {
        bytes.len() >= 3
            && bytes[2].is_ascii_alphanumeric()
            && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
            && bytes[2..]
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    } else {
        bytes.len() == 2 && bytes[1].is_ascii_alphanumeric()
    }
}

pub(super) fn valid_subcommand_name(name: &str) -> bool {
    name.len() <= MAX_SUBCOMMAND_NAME_BYTES
        && name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && name.bytes().all(is_name_byte)
}

pub(super) fn valid_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_VALUE_BYTES
        && value.bytes().all(|byte| is_name_byte(byte) || byte == b'/')
}
