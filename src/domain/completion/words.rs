//! Splits typed lines into words, as far as completion needs to understand Zsh.
//! Everything else counts as unknown syntax, and callers abstain.

/// Returns where the word at the end of `buffer` starts, or nothing while the
/// first word is still being typed.
pub(crate) fn current_argument_start(buffer: &str) -> Option<usize> {
    let mut start = None;
    let mut escaped = false;
    for (index, character) in buffer.char_indices() {
        if escaped {
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character.is_whitespace() {
            start = Some(index + character.len_utf8());
        }
    }
    start
}

/// Splits `command` into backslash-unescaped words with their byte offsets,
/// stopping at the first word containing shell syntax that is not modelled.
pub(super) fn shell_words(command: &str) -> Vec<(usize, String)> {
    let mut words = Vec::new();
    let mut start = None;
    let mut escaped = false;
    let mut boundaries = Vec::new();
    for (index, character) in command.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            start.get_or_insert(index);
        } else if character.is_whitespace() {
            if let Some(word_start) = start.take() {
                boundaries.push((word_start, index));
            }
        } else {
            start.get_or_insert(index);
        }
    }
    if let Some(word_start) = start {
        boundaries.push((word_start, command.len()));
    }
    for (word_start, word_end) in boundaries {
        match unescape_path_token(&command[word_start..word_end]) {
            Some(word) => words.push((word_start, word)),
            None => break,
        }
    }
    words
}

/// Removes backslash escapes. Returns nothing for text that means more to the
/// shell than a plain word.
pub(crate) fn unescape_path_token(value: &str) -> Option<String> {
    let mut unescaped = String::new();
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            unescaped.push(character);
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character.is_control() || "'\";&|><$`(){}[]!*?".contains(character) {
            return None;
        } else {
            unescaped.push(character);
        }
    }
    (!escaped).then_some(unescaped)
}

/// Escapes a part of a file name so that it can follow unquoted text.
pub(super) fn escape_path_suffix(value: &str) -> String {
    let mut escaped = String::new();
    for character in value.chars() {
        if character.is_ascii()
            && !(character.is_ascii_alphanumeric() || "_-+.@%,".contains(character))
        {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// Returns whether `command` contains unquoted shell syntax the path
/// classifier does not model. Such commands are accepted conservatively
/// instead of being judged by their first word.
pub(crate) fn has_unquoted_syntax(command: &str) -> bool {
    let mut quote = None;
    let mut escaped = false;
    for character in command.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        match quote {
            Some(quoting) => {
                if character == quoting {
                    quote = None;
                }
            }
            None => {
                if character == '\'' || character == '"' {
                    quote = Some(character);
                } else if (character.is_control() && character != '\t')
                    || ";&|<>(){}#".contains(character)
                {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_syntax_inside_quotes_and_after_escapes() {
        assert!(!has_unquoted_syntax("cat 'a;b' \"c|d\""));
        assert!(!has_unquoted_syntax("cat file\\;name"));
        assert!(has_unquoted_syntax("cat file # reviewed"));
        assert!(has_unquoted_syntax("cd .. && ls"));
        assert!(has_unquoted_syntax("cd foo\nbar"));
    }
}
