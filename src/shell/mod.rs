//! Shell integration scripts emitted by `zsuggestion init`.
//!
//! The Zsh frontend lives in `shell/zsh/` as plain scripts, one per concern, so
//! they can be edited, highlighted, and syntax-checked (`zsh -n`) on their own.
//! They contain `__ZSUGGESTION_*__` placeholders that are substituted with
//! values from the validated [`Settings`] when the integration is rendered.

use anyhow::Result;

use crate::config::{Settings, completion_key_sequence};

/// Loads the frontend only where it can work. The shell evaluates the output of
/// `zsuggestion init zsh` in `.zshrc`, so it cannot simply return early.
const GUARD: &str = "if [[ -o interactive ]] && (( $+commands[zsuggestion] )); then";

/// The parts of the frontend. `state` comes first and `bindings`, which puts
/// everything to use, last; the others only define functions.
const PARTS: [&str; 13] = [
    include_str!("zsh/state.zsh"),
    include_str!("zsh/record.zsh"),
    include_str!("zsh/prompt.zsh"),
    include_str!("zsh/rows.zsh"),
    include_str!("zsh/request.zsh"),
    include_str!("zsh/native.zsh"),
    include_str!("zsh/preview.zsh"),
    include_str!("zsh/search.zsh"),
    include_str!("zsh/render.zsh"),
    include_str!("zsh/menu.zsh"),
    include_str!("zsh/ticker.zsh"),
    include_str!("zsh/widgets.zsh"),
    include_str!("zsh/bindings.zsh"),
];

/// Returns the whole Zsh integration for `settings`.
pub fn zsh_integration(settings: &Settings) -> Result<String> {
    let script = render(&PARTS.join("\n"), settings)?;
    Ok(format!(
        "# zsuggestion shell integration\n{GUARD}\n{script}fi\n"
    ))
}

/// Substitutes every placeholder in `template`.
fn render(template: &str, settings: &Settings) -> Result<String> {
    let completion = &settings.completion;
    let ui = &settings.ui;
    let flag = |enabled: bool| if enabled { "1" } else { "0" }.to_owned();

    let substitutions = [
        (
            "__ZSUGGESTION_COMPLETION_KEY__",
            completion_key_sequence(&completion.key)?,
        ),
        ("__ZSUGGESTION_UI_MENU_WIDTH__", ui.menu_width.to_string()),
        ("__ZSUGGESTION_UI_MAX_VISIBLE__", ui.max_visible.to_string()),
        (
            "__ZSUGGESTION_COMPLETION_MAX_CANDIDATES__",
            completion.max_candidates.to_string(),
        ),
        // Native Zsh results (subcommands, flags) are scrollable like an IDE
        // popup, so they get more room than the conservative daemon tiers.
        (
            "__ZSUGGESTION_NATIVE_LIMIT__",
            completion.max_candidates.max(64).to_string(),
        ),
        (
            "__ZSUGGESTION_PATH_OPERAND_COMMANDS__",
            crate::domain::path_operand_commands()
                .map(|command| format!("'{command}'"))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        ("__ZSUGGESTION_AUTO_COMPINIT__", flag(completion.compinit)),
        ("__ZSUGGESTION_UI_MEASURE_PROMPT__", flag(ui.measure_prompt)),
        (
            "__ZSUGGESTION_UI_PROMPT_OFFSET__",
            ui.prompt_offset.to_string(),
        ),
        ("__ZSUGGESTION_UI_ACCENT__", ui.accent.clone()),
        ("__ZSUGGESTION_UI_TEXT__", ui.text.clone()),
        ("__ZSUGGESTION_UI_MUTED__", ui.muted.clone()),
        ("__ZSUGGESTION_UI_GHOST__", ui.ghost.clone()),
        (
            "__ZSUGGESTION_UI_SELECTED_BACKGROUND__",
            ui.selected_background.clone(),
        ),
        ("__ZSUGGESTION_UI_SELECTED_TEXT__", ui.selected_text.clone()),
        (
            "__ZSUGGESTION_UI_SELECTED_SOURCE__",
            ui.selected_source.clone(),
        ),
    ];

    let mut script = template.to_owned();
    for (placeholder, value) in substitutions {
        script = script.replace(placeholder, &value);
    }
    Ok(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: &str = include_str!("zsh/rows.zsh");
    const MENU: &str = include_str!("zsh/menu.zsh");

    /// Runs `script` after loading `parts` of the frontend, outside the line
    /// editor. Returns its output, or nothing where Zsh is not installed.
    fn run_zsh(parts: &[&str], script: &str) -> Option<String> {
        let parts = render(&parts.concat(), &Settings::default()).unwrap();
        let output = match std::process::Command::new("zsh")
            .args(["-f", "-c", &format!("{parts}\n{script}")])
            .output()
        {
            Ok(output) => output,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping: zsh is unavailable");
                return None;
            }
            Err(error) => panic!("failed to run zsh: {error}"),
        };
        assert!(output.status.success(), "{output:?}");
        Some(String::from_utf8(output.stdout).unwrap())
    }

    #[test]
    fn menu_dedup_helpers_match_daemon_rules() {
        let Some(output) = run_zsh(
            &[ROWS],
            r#"alias g=git c=cd l='ls --color | less' ll='l -a'
check() {
  _zsuggestion_menu_path_operands "$1"; local -i d=$(( ! $? ))
  _zsuggestion_menu_dedup_key "$2" $d
  print -r -- "$d|$REPLY"
}
check 'cd s' 'cd src/ '
check 'c s' 'c src/'
check 'pushd s' 'pushd src//'
check 'git checkout s' 'git checkout src/'
check 'g s' 'g src/'
check 'ls; cd s' 'ls; cd src/'
check "cd 'a;b' s" "cd 'a;b' src/"
check 'ls s' 'ls src/'
check '. s' '. src/'
check 'python t.py b' 'python t.py build/'
check 'l s' 'l src/'
check 'll s' 'll src/'
"#,
        ) else {
            return;
        };
        assert_eq!(
            output,
            "1|cd src\n1|c src\n1|pushd src\n0|git checkout src/\n0|g src/\n0|ls; cd src/\n\
             1|cd 'a;b' src\n1|ls src\n0|. src/\n0|python t.py build/\n0|l src/\n0|ll src/\n"
        );
    }

    #[test]
    fn native_rows_replace_duplicate_history_rows_even_when_full() {
        let Some(output) = run_zsh(
            &[ROWS],
            r#"merge() {
  _ZSUGGESTION_MENU_REQUEST_BUFFER="$1"
  _ZSUGGESTION_MENU_ACCEPTS=(a b); _ZSUGGESTION_MENU_DESCRIPTIONS=('' '')
  _ZSUGGESTION_MENU_DISPLAYS=("$2" "$3"); _ZSUGGESTION_MENU_KINDS=(directory history)
  _ZSUGGESTION_MENU_SOURCES=(filesystem history)
  _ZSUGGESTION_NATIVE_ACCEPTS=(n m); _ZSUGGESTION_NATIVE_DESCRIPTIONS=(Dir Dir)
  _ZSUGGESTION_NATIVE_DISPLAYS=("$4" "$5"); _ZSUGGESTION_NATIVE_KINDS=(directory directory)
  _zsuggestion_menu_merge_native $6
  local i; for (( i = 1; i <= ${#_ZSUGGESTION_MENU_DISPLAYS}; i++ )); do
    print -rn -- "${_ZSUGGESTION_MENU_DISPLAYS[$i]}=${_ZSUGGESTION_MENU_SOURCES[$i]},"
  done; print
}
merge 'cd ' 'cd a/' 'cd src' 'cd src/' 'cd b/' 2
merge 'cd ' 'cd a/' 'cd src' 'cd src/' 'cd b/' 9
merge 'git checkout ' 'git checkout a/' 'git checkout src' 'git checkout src/' 'git checkout a/' 9
merge 'ls ' 'ls a/' 'ls src' 'ls src/' 'ls b' 9
merge 'git c' 'git clone' 'git commit ' 'git commit' 'git config' 9
merge 'git commit --a' 'git commit --all' 'git commit --amend' 'git commit --amend ' 'git commit --author' 9
"#,
        ) else {
            return;
        };
        assert_eq!(
            output,
            "cd a/=filesystem,cd src/=native,\n\
             cd a/=filesystem,cd src/=native,cd b/=native,\n\
             git checkout a/=filesystem,git checkout src=history,git checkout src/=native,\n\
             ls a/=filesystem,ls src/=native,ls b=native,\n\
             git clone=filesystem,git commit=native,git config=native,\n\
             git commit --all=filesystem,git commit --amend =native,git commit --author=native,\n"
        );
    }

    #[test]
    fn native_structured_rows_rank_above_filesystem_rows() {
        // `git switch ` gets files and directories from the daemon and
        // flags, branches, and subcommands only from native completion.
        let Some(output) = run_zsh(
            &[ROWS],
            r#"_ZSUGGESTION_MENU_DISPLAYS=(src/ notes.md main.rs old --create main --track cmd ghost)
_ZSUGGESTION_MENU_KINDS=(directory file file history option value option subcommand native)
_ZSUGGESTION_MENU_SOURCES=(filesystem filesystem filesystem history native native native native native)
_ZSUGGESTION_MENU_ACCEPTS=("${_ZSUGGESTION_MENU_DISPLAYS[@]}")
_ZSUGGESTION_MENU_DESCRIPTIONS=("${_ZSUGGESTION_MENU_DISPLAYS[@]}")
_zsuggestion_menu_sort
print -r -- "${(j:,:)_ZSUGGESTION_MENU_DISPLAYS}"
print -r -- "${(j:,:)_ZSUGGESTION_MENU_ACCEPTS}"
"#,
        ) else {
            return;
        };
        let order = "--create,main,--track,cmd,src/,notes.md,main.rs,ghost,old\n";
        assert_eq!(output, format!("{order}{order}"));
    }

    #[test]
    fn used_words_lead_native_rows() {
        let Some(output) = run_zsh(
            &[ROWS],
            r#"rows() {
  _ZSUGGESTION_MENU_REQUEST_BUFFER="$1"; local limit=$2; shift 2
  _ZSUGGESTION_MENU_DISPLAYS=("$_ZSUGGESTION_MENU_REQUEST_BUFFER"src/)
  _ZSUGGESTION_MENU_ACCEPTS=(src/); _ZSUGGESTION_MENU_DESCRIPTIONS=('')
  _ZSUGGESTION_MENU_KINDS=(directory); _ZSUGGESTION_MENU_SOURCES=(filesystem)
  _ZSUGGESTION_NATIVE_DISPLAYS=("$@"); _ZSUGGESTION_NATIVE_ACCEPTS=("$@")
  _ZSUGGESTION_NATIVE_DESCRIPTIONS=("$@")
  _ZSUGGESTION_NATIVE_KINDS=("${@/*/subcommand}")
  _zsuggestion_menu_merge_native $limit
  _zsuggestion_menu_sort
  print -r -- "${(j:,:)_ZSUGGESTION_MENU_DISPLAYS}"
}
_ZSUGGESTION_USED_WORDS=(push status src/)
rows 'git ' 9 'git add' 'git am' 'git push' 'git status'
rows 'git ' 2 'git add' 'git am' 'git push' 'git status'
_ZSUGGESTION_USED_WORDS=(prune push)
rows 'git p' 9 'git pull' 'git push' 'git prune' 'git p'
_ZSUGGESTION_USED_WORDS=(--stat)
rows 'git log --' 9 'git log --all' 'git log --stat='
_ZSUGGESTION_USED_WORDS=()
rows 'git ' 9 'git add' 'git am'
"#,
        ) else {
            return;
        };
        assert_eq!(
            output,
            "git push,git status,git add,git am,git src/\n\
             git push,git status,git add,git src/\n\
             git p,git prune,git push,git pull,git psrc/\n\
             git log --stat=,git log --all,git log --src/\n\
             git add,git am,git src/\n"
        );
    }

    #[test]
    fn search_results_keep_their_order() {
        let Some(output) = run_zsh(
            &[ROWS, MENU],
            r#"zle() { : }
publish() {
  _ZSUGGESTION_FUZZY_ACTIVE=$1
  _ZSUGGESTION_DAEMON_KINDS=(history command history)
  _ZSUGGESTION_DAEMON_SOURCES=(history command history)
  _ZSUGGESTION_DAEMON_DISPLAYS=('git push' git 'git log')
  _ZSUGGESTION_DAEMON_ACCEPTS=("${_ZSUGGESTION_DAEMON_DISPLAYS[@]}")
  _ZSUGGESTION_DAEMON_DESCRIPTIONS=("${_ZSUGGESTION_DAEMON_DISPLAYS[@]}")
  _zsuggestion_menu_publish
  print -r -- "${(j:,:)_ZSUGGESTION_MENU_DISPLAYS}"
}
publish 1
publish 0
"#,
        ) else {
            return;
        };
        assert_eq!(output, "git push,git,git log\ngit,git push,git log\n");
    }

    #[test]
    fn selection_follows_the_row_the_user_moved_to() {
        // move TO_INDEX ROWS...: the user selects a row of the first list, then
        // the rows change to each following list.
        let Some(output) = run_zsh(
            &[ROWS],
            r#"_ZSUGGESTION_FUZZY_ACTIVE=0
move() {
  local index=$1; shift
  _ZSUGGESTION_MENU_DISPLAYS=(${=1}); shift
  _ZSUGGESTION_MENU_INDEX=$index; _zsuggestion_menu_pick
  local -a selected
  while (( $# )); do
    _ZSUGGESTION_MENU_DISPLAYS=(${=1}); shift
    _zsuggestion_menu_reselect
    selected+=("${_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]}")
  done
  print -r -- "$selected"
}
move 3 'a b c' 's t a b c'
move 2 's t a' 'a' 's t a'
move 1 'a b' 's a b'
move 2 'h1 h2' 'a h1 h2'
move 3 'a h1 h2' 'a b h1'
"#,
        ) else {
            return;
        };
        assert_eq!(output, "c\na t\ns\nh2\na\n");
    }

    #[test]
    fn zsh_syntax_check_matches_daemon() {
        let inputs = [
            "cd src",
            "cd 'a;b'",
            "cd \"a|b\" c",
            r"cd a\;b",
            "ls; cd s",
            "cd {a,b}",
            "cd a # note",
            "cd 'unterminated;",
            "cd \"it's\" x",
            "cd a\tb",
            "cd $(pwd)",
            "cd a > b",
        ];
        let mut script = String::new();
        for input in inputs {
            script.push_str(&format!(
                "_zsuggestion_has_unquoted_syntax {} && print 1 || print 0\n",
                shell_quote(input)
            ));
        }
        let Some(output) = run_zsh(&[ROWS], &script) else {
            return;
        };
        let expected: String = inputs
            .iter()
            .map(|input| {
                if crate::domain::has_unquoted_syntax(input) {
                    "1\n"
                } else {
                    "0\n"
                }
            })
            .collect();
        assert_eq!(output, expected);
    }

    fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', r"'\''"))
    }

    #[test]
    fn renders_every_placeholder() {
        let integration = zsh_integration(&Settings::default()).unwrap();
        assert!(!integration.contains("__ZSUGGESTION_"));
    }

    #[test]
    fn zsh_integration_uses_configured_completion_key() {
        let mut settings = Settings::default();
        let integration = zsh_integration(&settings).unwrap();
        assert!(integration.contains("bindkey '^@' zsuggestion-complete"));
        assert!(integration.contains("bindkey '^[[Z' zsuggestion-shift-tab"));
        assert!(integration.contains("--format zsh-v4"));
        assert!(integration.contains("_ZSUGGESTION_MENU_REFRESH_TICKS=5"));
        assert!(integration.contains("zle -C zsuggestion-native-capture"));
        assert!(
            integration
                .contains("builtin compadd -A __zsuggestion_hits -D __zsuggestion_hit_displays")
        );
        assert!(integration.contains("add-zsh-hook precmd _zsuggestion_ensure_compsys"));
        assert!(integration.contains("(( 1 )) || return 0"));
        assert!(integration.contains("zmodload zsh/zle"));
        assert!(integration.contains("bindkey '^[[C' zsuggestion-accept-ghost"));
        assert!(integration.contains("bindkey '^[f' zsuggestion-accept-ghost-word"));
        assert!(integration.contains("${(@)region_highlight:#*memo=zsuggestion*}"));
        assert!(integration.contains("_ZSUGGESTION_FOREIGN_HIGHLIGHTS"));
        assert!(integration.contains("_ZSUGGESTION_MENU_RESTORE_INDEX"));
        assert!(!integration.contains("_ZSUGGESTION_MENU_RESTORE_DISPLAY"));
        assert!(!integration.contains("select-pane"));
        assert!(!integration.contains("ASTER_TMUX_SHELL_TITLE"));
        assert!(!integration.contains("zsuggestion-menu-enter"));
        assert!(!integration.contains("bindkey '^M' zsuggestion"));
        assert!(
            integration.contains("bindkey -M zsuggestion-fuzzy '^M' zsuggestion-fuzzy-execute")
        );

        settings.completion.key = "ctrl-x".to_owned();
        settings.ui.selected_background = "#3a3228".to_owned();
        let integration = zsh_integration(&settings).unwrap();
        assert!(integration.contains("bindkey '^X' zsuggestion-complete"));
        assert!(integration.contains("bg=#3a3228"));

        settings.completion.compinit = false;
        settings.ui.measure_prompt = false;
        let integration = zsh_integration(&settings).unwrap();
        assert!(integration.contains("(( 0 )) || return 0"));
        assert!(integration.contains("(( 0 && _ZSUGGESTION_PROMPT_QUERY ))"));
    }

    #[test]
    fn rendered_integration_is_valid_zsh() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let Ok(mut child) = Command::new("zsh")
            .args(["-n", "-f"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        else {
            eprintln!("skipping zsh syntax check because zsh is unavailable");
            return;
        };
        let script = zsh_integration(&Settings::default()).unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "zsh -n rejected the integration:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
