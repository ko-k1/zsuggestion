//! ZLE (Zsh Line Editor) integration tests.
//!
//! Each test starts an isolated tmux server running Zsh with zsuggestion loaded,
//! drives keystrokes through tmux, and asserts on the rendered popup menu and
//! ZLE state. Tests are independent: each spins up its own tmux session so a
//! failure in one test does not cascade into others.

mod harness;

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use harness::{PATIENCE, ZleSession, poll, shell_quote};

/// Polls until `condition` holds and returns whether it did.
fn wait_until(condition: impl Fn() -> bool) -> bool {
    poll(PATIENCE, Duration::from_millis(10), || {
        condition().then_some(())
    })
    .is_some()
}

/// A command that leaves `marker` behind, so a test can tell whether it ran.
fn marker_command(marker: &Path) -> String {
    format!("print -r -- ran > {}", shell_quote(marker))
}

#[test]
fn popup_appears_and_accept_candidate() {
    let session = ZleSession::new();

    // Accept the highlighted candidate with Ctrl-Space.
    session.send_keys_literal("zsu");
    session.wait_for_pane_contains("❯ zsuggestion");
    session.send_keys("C-Space");
    assert!(
        wait_until(|| session.capture_styled().contains("\u{1b}[32mzsuggestion")),
        "accepted command was not fully highlighted:\n{:?}",
        session.capture_styled()
    );

    // Key bindings are preserved after zsuggestion loads.
    session.clear_line();
    let binding_file = session.path("enter-binding");
    session.run_line(&format!(
        "{{ bindkey '^M'; bindkey '^I'; bindkey '^[[Z'; }} > {}",
        shell_quote(&binding_file)
    ));
    let binding = fs::read_to_string(&binding_file).unwrap_or_else(|error| {
        panic!(
            "Enter did not execute bindkey: {error}\n{}",
            session.capture()
        )
    });
    assert!(binding.contains(r#""^M" accept-line"#));
    assert!(binding.contains(r#""^I" zsuggestion-tab"#));
    assert!(binding.contains("zsuggestion-shift-tab"));
}

#[test]
fn path_menu_arrow_keys_and_escape() {
    let session = ZleSession::new();

    session.send_keys_literal("cd ");
    thread::sleep(Duration::from_millis(500));
    let state = session.state();
    assert!(state.active, "cd path menu was not active");
    assert!(
        state.count > 1,
        "cd path menu did not contain multiple candidates: {state:?}"
    );
    assert_eq!(
        state.index, 1,
        "async provider merging moved the menu away from row 1: {state:?}"
    );

    session.send_keys("Down");
    thread::sleep(Duration::from_millis(150));
    let state = session.state();
    assert!(state.active, "arrow key closed the popup menu");
    assert_eq!(
        state.index, 2,
        "Down did not move the popup selection while open"
    );

    session.send_keys("Up");
    thread::sleep(Duration::from_millis(150));
    assert_eq!(
        session.state().index,
        1,
        "Up did not move the popup selection back"
    );

    // Escape dismisses the popup.
    let escaped = session.escape();
    assert!(!escaped.active, "escape did not dismiss the popup");
    assert_eq!(escaped.buffer, "cd ", "escape changed the command buffer");

    // History up/down work after escape.
    session.send_keys("Up");
    thread::sleep(Duration::from_millis(350));
    let state = session.state();
    assert!(!state.active);
    assert_eq!(state.buffer, "history-arrow-up");

    session.send_keys("Down");
    let state = session.state();
    assert!(!state.active);
    assert_eq!(state.buffer, "history-arrow-down");

    session.clear_line();
}

#[test]
fn rows_have_no_left_bar_and_line_up_with_the_edited_word() {
    let session = ZleSession::new();
    let directory_rows = |capture: &str| -> Vec<String> {
        capture
            .lines()
            .filter(|line| line.contains(" ▸ "))
            .map(str::to_owned)
            .collect()
    };
    let wait_for_rows = |minimum: usize| {
        directory_rows(&session.wait_for_capture("directory rows", |capture| {
            directory_rows(capture).len() >= minimum
        }))
    };
    let assert_rows = |rows: &[String]| {
        for row in rows {
            assert!(!row.contains('▌'), "a row had a bar on its left: {row:?}");
            let icon_column = row.chars().position(|c| c == '▸').unwrap();
            // The cursor returns to the edited word after the rows are drawn.
            assert!(
                wait_until(|| session.cursor_x() == icon_column + 2),
                "candidate text was not under the edited word: {row:?}"
            );
        }
    };

    session.send_keys_literal("cd ");
    assert_rows(&wait_for_rows(2));

    // A narrow terminal shows only the selected row.
    session.clear_line();
    session.resize(36, 24);
    session.send_keys_literal("cd ");
    let rows = wait_for_rows(1);
    assert_rows(&rows[rows.len() - 1..]);
}

#[test]
fn history_is_bottom_tier() {
    let session = ZleSession::new();

    session.record_command("cargo release patch --execute");
    session.send_keys_literal("cargo release patch ");
    let state = session.wait_for_state("history priority menu never appeared", |state| {
        state.active
            && state
                .displays
                .iter()
                .any(|display| display == "cargo release patch --execute")
    });
    assert_eq!(
        state.sources.last().map(String::as_str),
        Some("history"),
        "recorded history is no longer the bottom tier: {state:?}"
    );
    assert!(
        state.sources.iter().any(|source| source == "filesystem"),
        "filesystem fixture did not compete with history: {state:?}"
    );

    session.clear_line();
}

#[test]
fn history_shares_the_list_below_other_rows() {
    let session = ZleSession::new();
    for command in [
        "zsuggestion-native-fixture native/x -v",
        // Zsh completion offers this one too.
        "zsuggestion-native-fixture native/third/file",
        "zsuggestion-slow-fixture slow-history",
    ] {
        session.record_command(command);
    }

    // Native completion takes 120 ms here. History is known earlier, but must
    // not lead the list while that is pending.
    session.send_keys_literal("zsuggestion-native-fixture na");
    let deadline = Instant::now() + PATIENCE;
    let capture = loop {
        let capture = session.capture();
        assert!(
            capture.contains("= native/") || !capture.contains('↺'),
            "history came first:\n{capture}"
        );
        // Rows are drawn from top to bottom, so this one completes the list.
        if capture.contains("↺ native/x -v") {
            break capture;
        }
        assert!(Instant::now() < deadline, "menu was absent:\n{capture}");
        thread::sleep(Duration::from_millis(10));
    };
    let position = |text: &str| {
        capture
            .find(text)
            .unwrap_or_else(|| panic!("{text:?} was not listed:\n{capture}"))
    };
    assert!(
        position("native/second/file") < position("↺ native/x -v")
            && position("native/third/file") < position("↺ native/x -v"),
        "history is not below the other rows:\n{capture}"
    );
    assert!(
        capture.matches("= native/third/file").count() == 1
            && !capture.contains("↺ native/third/file"),
        "the regular row did not replace its history duplicate:\n{capture}"
    );

    // Down reaches history without leaving the list, and Tab fills it.
    for _ in 0..3 {
        session.send_keys("Down");
    }
    let selected = session.state().selected;
    assert_eq!(selected, "zsuggestion-native-fixture native/x -v");
    let capture = session.capture();
    assert!(capture.contains("native/second/file"), "{capture}");
    session.send_keys("Tab");
    assert_eq!(session.state().buffer.trim_end(), selected);

    // Slow native completion does not withhold history, and goes above it.
    session.clear_line();
    session.send_keys_literal("zsuggestion-slow-fixture slow");
    session.wait_for_pane_contains("↺ slow-history");
    session.wait_for_pane_contains("= slow-value");
    let capture = session.capture();
    let value = capture.rfind("= slow-value").unwrap();
    assert!(
        capture[value..].contains("↺ slow-history"),
        "history is not below the late value:\n{capture}"
    );

    session.clear_line();
}

#[test]
fn menu_shows_only_rows() {
    let session = ZleSession::new();
    // The rows below the edited line, which is the last one with the prompt.
    let rows = || -> Vec<String> {
        let capture = session.capture();
        let lines: Vec<&str> = capture.trim_end().lines().collect();
        let edited = lines
            .iter()
            .rposition(|line| line.starts_with("% ") || line.starts_with("# "))
            .unwrap_or_else(|| panic!("the prompt was absent:\n{capture}"));
        lines[edited + 1..]
            .iter()
            .map(|line| line.trim().to_owned())
            .collect()
    };

    // The icon already tells the kind of a file or directory, and all rows fit,
    // so neither a label, a scrollbar, nor key hints are drawn.
    session.run_line(&format!("cd {}", shell_quote(session.path(""))));
    session.send_keys_literal("cat filesystem-");
    session.wait_for_pane_contains("· filesystem-beta");
    assert_eq!(rows(), ["· filesystem-alpha", "· filesystem-beta"]);
    session.clear_line();

    // More rows than fit get a scrollbar thumb.
    session.send_keys_literal("zsuggestion-many-fixture ");
    session.wait_for_pane_contains("› task-003");
    assert!(wait_until(|| rows().len() == 6), "{:?}", rows());
    let listed = rows();
    assert!(
        listed[0].starts_with("› task-001 ") && listed[0].ends_with(" ▐"),
        "{listed:?}"
    );
    assert_eq!(listed[1..3], ["› task-002", "› task-003"]);

    session.clear_line();
}

#[test]
fn long_history_does_not_squeeze_other_rows() {
    let session = ZleSession::new();
    let fitting = "zsuggestion long-history-argument second";
    let too_long = format!("zsuggestion{}", " long-history-argument".repeat(4));
    for command in [fitting, &too_long] {
        session.record_command(command);
    }
    session.run_line("alias zsuggestion-alias='echo described'");
    session.send_keys_literal("zsu");
    let capture = session.wait_for_capture("both history rows", |capture| {
        capture.matches('↺').count() == 2
    });
    // The menu of an earlier line stays on screen above the current one.
    let command = capture
        .lines()
        .rfind(|line| line.contains("❯ zsuggestion-alias "))
        .unwrap();
    assert!(
        command.contains("  alias for echo described"),
        "a long history row shortened a description:\n{capture}"
    );
    // This row is wider than its column, but its description leaves room.
    assert!(
        capture.contains(&format!("↺ {fitting} ")),
        "history did not use its free space:\n{capture}"
    );

    session.clear_line();
}

#[test]
fn selection_follows_its_row_when_native_results_arrive() {
    let session = ZleSession::new();

    // The repository's directories are listed at once. The native value takes
    // 1.2 s and then sorts above them, which moves every row down by one.
    session.send_keys_literal("zsuggestion-slow-fixture ");
    session.wait_for_pane_contains("▸ docs/");
    session.send_keys("Down");
    session.send_keys("Down");
    let selected = session.state().selected;
    assert!(
        selected.starts_with("zsuggestion-slow-fixture "),
        "no directory was selected: {selected:?}"
    );

    session.wait_for_pane_contains("= slow-value");
    let state = session.state();
    assert_eq!(
        state.displays[0], "zsuggestion-slow-fixture slow-value",
        "the native value is not listed first: {state:?}"
    );
    assert_eq!(state.selected, selected, "the selection moved: {state:?}");

    session.send_keys("Tab");
    assert_eq!(
        session.state().buffer.trim_end(),
        selected,
        "Tab filled another row"
    );

    session.clear_line();
}

#[test]
fn used_subcommands_lead_native_rows() {
    let session = ZleSession::new();
    // Zsh lists this one far behind the rows that the menu takes from it.
    session.record_command("zsuggestion-many-fixture task-140");
    // Also when the daemon, which knows what was used, needs a while to answer.
    session.wrap_zsuggestion("[ \"$1\" = complete ] && sleep 0.12");
    session.send_keys_literal("zsuggestion-many-fixture ");
    session.wait_for_pane_contains("task-001");
    let state = session.state();
    assert_eq!(
        state.displays[..2],
        [
            "zsuggestion-many-fixture task-140",
            "zsuggestion-many-fixture task-001"
        ],
        "the used subcommand is not listed first: {state:?}"
    );

    session.clear_line();
}

#[test]
fn history_that_arrives_late_is_not_withheld() {
    let session = ZleSession::new();
    session.record_command("zsuggestion-slow-fixture slow-history");

    // Answer only after the point where history stops waiting for slow native
    // completion, as happens on a busy machine.
    session.wrap_zsuggestion("[ \"$1\" = complete ] && sleep 0.6");

    session.send_keys_literal("zsuggestion-slow-fixture slow");
    session.wait_for_pane_contains("↺ slow-history");
    session.wait_for_pane_contains("= slow-value");

    session.clear_line();
}

#[test]
fn slow_native_rows_survive_a_refresh() {
    let session = ZleSession::new();
    // The daemon still looks for descriptions, so the frontend keeps asking it
    // during the 1.2 s that Zsh completion takes.
    session.wrap_zsuggestion("[ \"$1\" = complete ] && { printf 'true\\0\\0'; exit; }");

    session.send_keys_literal("zsuggestion-slow-fixture slow");
    session.wait_for_pane_contains("= slow-value");

    session.clear_line();
}

#[test]
fn long_command_rows_preserve_suffixes() {
    let session = ZleSession::new();
    let command = "zsuggestion-command-with-a-very-long-name";
    // Rows are drawn below the edited line, which holds the full text.
    let wait_for_rows = |expected: [&str; 2]| {
        session.wait_for_capture(&format!("rows {expected:?}"), |capture| {
            let rows: Vec<&str> = capture
                .lines()
                .filter(|line| line.contains(" = "))
                .collect();
            // Rows of a cancelled line stay on screen above the current ones.
            let current = &rows[rows.len().saturating_sub(2)..];
            current.len() == 2
                && current
                    .iter()
                    .zip(expected)
                    .all(|(row, text)| row.trim_end().ends_with(text))
        });
    };

    // A long command does not shorten its rows: they show the edited word.
    session.send_keys_literal(&format!("{command} v"));
    wait_for_rows([" = visible-first-option", " = visible-second-option"]);

    session.clear_line();

    // A word wider than the popup keeps its end, which tells the rows apart.
    session.send_keys_literal(&format!("{command} w"));
    wait_for_rows([
        "-does-not-fit-in-the-popup-first",
        "-does-not-fit-in-the-popup-second",
    ]);
    assert_eq!(session.capture().matches(" = …").count(), 2);

    // Once the typed part covers the difference, only the rest is shown.
    session.send_keys_literal("ide-option-name-with-more-text-that-does-not");
    wait_for_rows([
        " = … -fit-in-the-popup-first",
        " = … -fit-in-the-popup-second",
    ]);

    session.clear_line();
}

#[test]
fn bracketed_paste_does_not_replace_line() {
    let session = ZleSession::new();

    session.send_keys_literal("echo before");
    thread::sleep(Duration::from_millis(100));
    session.send_keys_literal("\u{1b}[200~ pasted\u{1b}[201~");
    session.send_keys_literal(" after");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(
        session.state().buffer,
        "echo before pasted after",
        "typing after bracketed paste replaced the existing line"
    );

    session.clear_line();
}

#[test]
fn native_completion_tab_fill_and_ssh_scp() {
    let session = ZleSession::new();
    let first_row = "zsuggestion-native-fixture native/path/file";

    // Native completion is debounced, not synchronous.
    session.send_keys_literal("zsuggestion-native-fixture na");
    assert!(
        !session.capture().contains("native/path/file"),
        "native completion ran synchronously instead of waiting for the debounce"
    );
    session.wait_for_capture("the first row and its ghost text", |capture| {
        capture.contains(" = native/path/file") && capture.contains(first_row)
    });

    // Candidates are retained while typing the next character.
    session.send_keys_literal("t");
    let capture = session.capture();
    assert!(
        capture.contains(" = native/path/file") && capture.contains(first_row),
        "matching candidates flashed off while the next request was pending:\n{capture}"
    );

    // Shift-Tab selects the next candidate and ghost text reflects it.
    session.send_keys("C-n");
    session.send_keys("C-n");
    session.send_keys("BTab");
    let state = session.state();
    assert_eq!(
        (state.index, state.selected.as_str()),
        (2, "zsuggestion-native-fixture native/second/file"),
        "Shift-Tab did not select the next candidate: {state:?}"
    );
    assert_eq!(
        state.ghost, "ive/second/file",
        "selected candidate was not reflected in ghost text"
    );

    // Ordinary typing updates the buffer after selection.
    session.send_keys_literal("i");
    let state = session.state();
    assert_eq!(
        [&state.menu_buffer, &state.buffer],
        ["zsuggestion-native-fixture nati"; 2],
        "ordinary typing did not update the buffer after selection: {state:?}"
    );

    // Backspace resumes completion from the edited buffer.
    session.send_keys("BSpace");
    session.wait_for_pane_contains(first_row);

    // Tab fills the selected candidate and native completion continues.
    session.send_keys("C-n");
    let state = session.state();
    let selected = &state.displays[state.index - 1];
    session.send_keys("Tab");
    assert_eq!(
        session.state().buffer,
        format!("{selected} "),
        "Tab did not fill the selected candidate"
    );
    session.wait_for_state(
        "native completion did not continue after accepting a complete match",
        |state| {
            state
                .displays
                .iter()
                .any(|display| display.contains("next-value"))
        },
    );

    session.clear_line();

    // SSH candidate.
    session.send_keys_literal("ssh ali");
    session.wait_for_pane_contains("ssh alice@example.com");
    session.send_keys("Tab");
    assert_eq!(
        session.state().buffer,
        "ssh alice@example.com ",
        "Tab did not fill the SSH candidate"
    );

    session.clear_line();

    // SCP remote destination candidate.
    session.send_keys_literal("scp zzu");
    session.wait_for_pane_contains("scp zzuser@example.com:/srv/app/file");
    session.send_keys("Tab");
    assert_eq!(
        session.state().buffer,
        "scp zzuser@example.com:/srv/app/file ",
        "Tab did not fill the remote destination candidate"
    );

    session.clear_line();
}

#[test]
fn native_user_prefix_is_not_duplicated() {
    let session = ZleSession::new();

    session.send_keys_literal("zsuggestion-user-prefix-fixture prefix");
    let capture = session.wait_for_pane_contains("zsuggestion-user-prefix-fixture prefixbody");
    assert!(
        !capture.contains("preprefixbody"),
        "native completion with -U duplicated IPREFIX:\n{capture}"
    );

    session.send_keys("Tab");
    assert_eq!(
        session.state().buffer,
        "zsuggestion-user-prefix-fixture prefixbody ",
        "accepting the -U candidate inserted the wrong text"
    );

    session.clear_line();
}

#[test]
fn filesystem_unique_candidate_and_exact_path() {
    let session = ZleSession::new();
    let directory = session.path("").to_str().unwrap().to_owned();

    let prefix = format!("scp -r {directory}filesystem-");
    session.send_keys_literal(&prefix);
    session.wait_for_capture("generic filesystem candidates for scp", |capture| {
        capture.matches(" · ").count() >= 2
    });
    let state = session.state();
    assert_eq!(
        [&state.menu_buffer, &state.buffer],
        [&prefix; 2],
        "zsuggestion did not retain the scp path prefix: {state:?}"
    );

    session.send_keys("Tab");
    let state = session.state();
    assert_ne!(state.index, 0, "menu was not active after the fill");
    assert!(
        state.buffer.starts_with(&prefix),
        "ambiguous path Tab did not fill the selected row"
    );

    // Narrow to a unique candidate.
    session.clear_line();
    session.send_keys_literal(&prefix);
    session.send_keys_literal("a");
    session.wait_for_state("narrowed filesystem candidate was absent", |state| {
        state.count >= 1
    });
    session.send_keys("Tab");
    let state = session.state();
    let accepted = format!("scp -r {directory}filesystem-alpha ");
    assert_eq!(
        [&state.menu_buffer, &state.buffer],
        [&accepted; 2],
        "Tab did not accept the unique filesystem candidate: {state:?}"
    );

    session.clear_line();

    // Exact file path fill.
    session.send_keys_literal(&format!("nv {directory}kitty.con"));
    session.wait_for_pane_contains("f.bak");
    let state = session.state();
    let selected = &state.displays[state.index - 1];
    session.send_keys("Tab");
    assert_eq!(
        session.state().buffer,
        format!("{selected} "),
        "Tab did not fill the selected file candidate"
    );

    session.clear_line();
}

#[test]
fn reload_zshrc_restarts_ticker() {
    let session = ZleSession::new();

    session.run_line(&format!(
        "zle -D _zsuggestion-native-space; source {}",
        shell_quote(session.zshrc())
    ));
    let rebound_file = session.path("reloaded-bindings");
    session.run_line(&format!(
        "{{ bindkey '^I'; bindkey '^[[Z'; bindkey '^@'; }} > {}",
        shell_quote(&rebound_file)
    ));
    let rebound = fs::read_to_string(&rebound_file).unwrap();
    assert!(rebound.contains(r#""^I" zsuggestion-tab"#));
    assert!(rebound.contains("zsuggestion-shift-tab"));
    assert!(rebound.contains(r#""^@" zsuggestion-complete"#));

    // Suggestions only appear while the ticker runs.
    session.run_line("clear");
    session.send_keys_literal("zsu");
    session.wait_for_pane_contains("❯ zsuggestion");

    session.clear_line();
}

#[test]
fn fuzzy_mode_ghost_and_escape() {
    let session = ZleSession::new();
    let executed = session.path("fuzzy-executed");

    session.record_command("echo fuzzy-history-target");
    session.record_command("echo fuzzy-history-target-secondary");
    session.record_command(&format!(
        "print -r -- fuzzy-enter-executed > {}",
        shell_quote(&executed)
    ));

    session.clear_line();
    session.send_keys_literal("  fzht");
    session.wait_for_pane_contains("echo fuzzy-history-target");
    let first = session.state();
    assert_eq!(first.buffer, "fzht");
    assert!(first.searching);
    assert_eq!(first.query, "fzht");
    assert_eq!(
        first.ghost,
        format!("  → {}", first.selected),
        "selected fuzzy candidate was not reflected in ghost text"
    );
    assert_eq!(
        session.cursor_x(),
        6,
        "fuzzy query did not retain ZLE's real cursor"
    );
    assert!(
        first.count >= 2,
        "fuzzy fixture did not produce scrollable candidates"
    );

    // Scrolling updates ghost text.
    session.send_keys("C-n");
    let scrolled = session.state();
    assert_ne!(scrolled.selected, first.selected);
    assert_eq!(
        scrolled.ghost,
        format!("  → {}", scrolled.selected),
        "scrolling did not update fuzzy ghost text"
    );

    // Escape dismisses fuzzy mode.
    let escaped = session.escape();
    assert_eq!(escaped.buffer, "", "fuzzy escape state: {escaped:?}");
    assert!(!escaped.searching);
    assert_eq!(escaped.query, "");

    // Re-enter fuzzy and accept with Tab.
    session.send_keys_literal("  fzht");
    session.wait_for_search_rows();
    session.send_keys("Tab");
    let accepted = session.state();
    assert!(
        accepted.buffer.starts_with("echo fuzzy-history-target"),
        "Tab did not accept fuzzy candidate: {accepted:?}"
    );
    assert!(!accepted.searching);

    session.clear_line();

    // Fuzzy Enter executes the selected command.
    session.send_keys_literal("  fuzzy-enter-executed");
    session.wait_for_search_rows();
    session.send_keys("Enter");
    session.wait_for_zle();
    assert_eq!(
        fs::read_to_string(&executed).unwrap_or_default(),
        "fuzzy-enter-executed\n",
        "fuzzy Enter selected the command without executing it"
    );

    // An interrupted search leaves nothing behind for the next one.
    session.send_keys_literal("  stale");
    let state = session.state();
    assert!(state.searching);
    assert_eq!(state.query, "stale");
    session.clear_line();

    session.send_keys_literal("  fresh");
    let state = session.state();
    assert!(state.searching);
    assert_eq!(state.query, "fresh");
    let escaped = session.escape();
    assert_eq!(escaped.buffer, "");
    assert!(!escaped.searching);
    assert_eq!(escaped.query, "");

    session.clear_line();
}

#[test]
fn search_accepts_a_query_that_starts_with_a_dash() {
    let session = ZleSession::new();
    session.record_command("echo -n dashed-query");
    session.clear_line();
    session.send_keys("C-r");
    session.send_keys_literal("-n dash");
    session.wait_for_pane_contains("echo -n dashed-query");
}

#[test]
fn history_search_ctrl_r() {
    let session = ZleSession::new();
    let executed = session.path("ctrl-r-executed");
    let execute_command = format!("print -r -- ctrl-r-enter > {}", shell_quote(&executed));
    for command in [
        "echo ctrl-r-alpha",
        "echo ctrl-r-beta",
        execute_command.as_str(),
    ] {
        session.record_command(command);
    }

    // The typed line seeds a history-only query that replaces the whole line.
    session.clear_line();
    session.send_keys_literal("ctrl-r");
    session.send_keys("C-r");
    session.wait_for_pane_contains("↺ echo ctrl-r-beta");
    session.wait_for_pane_contains("↺ echo ctrl-r-alpha");
    let state = session.state();
    assert_eq!(state.buffer, "ctrl-r");
    assert!(state.searching, "Ctrl-R did not enter search: {state:?}");
    assert_eq!(state.query, "ctrl-r");
    assert!(state.count >= 2, "{state:?}");
    assert!(
        state.sources.iter().all(|source| source == "history"),
        "Ctrl-R offered non-history rows: {state:?}"
    );
    assert_eq!(state.ghost, format!("  → {}", state.selected));

    // Ctrl-R again moves down the list.
    session.send_keys("C-r");
    let moved = session.state();
    assert_eq!(moved.index, 2, "second Ctrl-R did not move down: {moved:?}");

    // Escape restores the line as it was before Ctrl-R.
    let escaped = session.escape();
    assert_eq!(escaped.buffer, "ctrl-r", "{escaped:?}");
    assert!(!escaped.searching);

    // On an empty line Ctrl-R lists recent history; Tab fills the selection.
    session.clear_line();
    session.send_keys("C-r");
    let listed = session.wait_for_search_rows();
    assert_eq!(listed.buffer, "");
    assert!(listed.searching);
    session.send_keys("Tab");
    let accepted = session.state();
    assert_eq!(
        accepted.buffer, listed.selected,
        "Tab did not fill: {accepted:?}"
    );
    assert!(!accepted.searching);

    // Enter runs the selected history entry.
    session.clear_line();
    session.send_keys_literal("ctrl-r-enter");
    session.send_keys("C-r");
    session.wait_for_search_rows();
    session.send_keys("Enter");
    session.wait_for_zle();
    assert_eq!(
        fs::read_to_string(&executed).unwrap_or_default(),
        "ctrl-r-enter\n"
    );
}

#[test]
fn ctrl_c_clears_the_line_while_suggestions_load() {
    let session = ZleSession::new();
    let held = session.path("held");
    let prompts = session.path("prompts");
    let hold = session.path("hold.zsh");
    // Keeps the function named by the argument busy, the first time it runs for
    // `ls zz`, so that Ctrl-C reliably arrives while it is running.
    fs::write(
        &hold,
        format!(
            r#"zmodload zsh/datetime
typeset -gA _test_held
_test_hold() {{
  [[ "$_ZSUGGESTION_MENU_REQUEST_BUFFER" == "ls zz" ]] || return 0
  (( ! ${{+_test_held[$1]}} )) || return 0
  _test_held[$1]=1
  local -F end=$(( EPOCHREALTIME + 2 ))
  print -r -- "$1" > {held}
  while (( EPOCHREALTIME < end )); do :; done
}}
_test_prompt() {{ print -r -- prompt >> {prompts} }}
typeset -gU precmd_functions
precmd_functions+=(_test_prompt)
functions[$1]="_test_hold $1; ${{functions[$1]}}"
"#,
            held = shell_quote(&held),
            prompts = shell_quote(&prompts),
        ),
    )
    .unwrap();
    let prompt_count = || fs::read_to_string(&prompts).map_or(0, |text| text.lines().count());

    for function in [
        "_zsuggestion_menu_tick",
        "_zsuggestion_menu_request_ready",
        "_zsuggestion_native_capture_start",
        "_zsuggestion_native_request_ready",
    ] {
        session.run_line(&format!("source {} {function}", shell_quote(&hold)));

        session.send_keys_literal("ls zz");
        assert!(
            wait_until(|| fs::read_to_string(&held).is_ok_and(|name| name.trim() == function)),
            "{function} did not run:\n{}",
            session.capture()
        );
        let before = prompt_count();
        session.send_keys("C-c");
        // Do not press anything else meanwhile: another key would also wake ZLE.
        assert!(
            wait_until(|| prompt_count() > before),
            "Ctrl-C during {function} did not cancel the line:\n{}",
            session.capture()
        );

        session.send_keys_literal("x");
        assert_eq!(session.state().buffer, "x", "after {function}");
        session.clear_line();
    }
}

/// Types `zsu` and presses Ctrl-C at the end of `handler`, in an `always` block,
/// where Zsh forgets the key. Returns the edited line after that.
fn line_after_forgotten_ctrl_c(session: &ZleSession, handler: &str) -> String {
    let held = session.path("held");
    let hold = session.path("hold.zsh");
    fs::write(
        &hold,
        format!(
            r#"zmodload zsh/datetime
_test_hold() {{
  [[ "$_ZSUGGESTION_MENU_REQUEST_BUFFER" == zsu && ! -e {held} ]] || return 0
  local -F end=$(( EPOCHREALTIME + 0.6 ))
  : > {held}
  while (( EPOCHREALTIME < end )); do :; done
}}
functions[{handler}]+='; {{ : }} always {{ _test_hold }}'
"#,
            held = shell_quote(&held),
        ),
    )
    .unwrap();
    session.run_line(&format!("source {}", shell_quote(&hold)));
    session.send_keys_literal("zsu");
    assert!(
        wait_until(|| held.exists()),
        "{handler} did not run:\n{}",
        session.capture()
    );
    // Late enough for ticks to wait in front of the report.
    thread::sleep(Duration::from_millis(200));
    session.send_keys("C-c");
    thread::sleep(Duration::from_millis(1200));
    session.state().buffer
}

#[test]
fn ctrl_c_clears_the_line_where_zsh_forgets_it() {
    for handler in [
        "_zsuggestion_native_capture",
        // Nothing is pending after this one, so the ticker stops.
        "_zsuggestion_native_request_ready",
    ] {
        let session = ZleSession::new();
        let line = line_after_forgotten_ctrl_c(&session, handler);
        assert_eq!(line, "", "after {handler}");
    }
}

#[test]
fn ctrl_c_leaves_the_line_to_a_trap() {
    let session = ZleSession::new();
    let trapped = session.path("trapped");
    session.run_line(&format!(
        "trap 'print -r -- trapped >> {}' INT",
        shell_quote(&trapped)
    ));
    let line = line_after_forgotten_ctrl_c(&session, "_zsuggestion_native_capture");
    assert_eq!(line, "zsu");
    assert_eq!(fs::read_to_string(&trapped).unwrap(), "trapped\n");
}

#[test]
fn ctrl_c_during_tab_completion_keeps_the_line() {
    let session = ZleSession::new();
    // Busy in the shell itself: a program would get the Ctrl-C to itself.
    session.run_line(
        "zmodload zsh/datetime; _busy() { local -F end=$(( EPOCHREALTIME + 1.2 )); while (( EPOCHREALTIME < end )); do :; done }; compdef _busy busy",
    );
    // Tab comes before any suggestion, so it starts Zsh's own completion.
    session.send_keys_literal("busy x");
    session.send_keys("Tab");
    thread::sleep(Duration::from_millis(400));
    session.send_keys("C-c");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(session.state().buffer, "busy x");
    session.clear_line();
}

#[test]
fn keys_are_handled_when_the_terminal_does_not_answer() {
    let session = ZleSession::new();
    // The terminal answered before, so the frontend asks at every prompt. Leave
    // the question out, as if the answer got lost.
    session.run_line(
        "functions[_zsuggestion_measure_prompt]=${functions[_zsuggestion_measure_prompt]/print -rn -- *tty/:}",
    );
    session.send_keys("Enter");
    assert!(
        session.handles_keys_within(Duration::from_secs(2)),
        "steady typing held back all keys:\n{}",
        session.capture()
    );
}

#[test]
fn cancelled_text_does_not_return_on_the_next_line() {
    let session = ZleSession::new();
    let asked = session.path("asked");
    // The reply for the cancelled line arrives while the next line waits for a
    // slow terminal to report its cursor position.
    session.wrap_zsuggestion(&format!(
        "[ \"$1\" = complete ] && {{ : > {}; sleep 0.4; }}",
        shell_quote(&asked)
    ));
    session
        .run_line("functions[_zsuggestion_measure_prompt]='local key; read -rs -k 1 -t 1.5 key'");

    let _ = fs::remove_file(&asked);
    session.send_keys_literal("zsu");
    assert!(
        wait_until(|| asked.exists()),
        "no suggestions were requested"
    );
    session.send_keys("C-c");
    thread::sleep(Duration::from_secs(2));

    let state = session.state();
    assert!(
        state.buffer.is_empty() && !state.active,
        "the cancelled line came back: {state:?}\n{}",
        session.capture()
    );
}

#[test]
fn paste_into_search_extends_the_query() {
    let session = ZleSession::new();
    let first = session.path("pasted-first");
    let second = session.path("pasted-second");
    let commands = [marker_command(&first), marker_command(&second)];
    let paste = format!("\u{1b}[200~{}\n\u{1b}[201~", commands.join("\n"));

    for open_search in ["C-r", "Space Space"] {
        session.send_keys(open_search);
        assert!(session.state().searching, "{open_search}");

        session.send_keys_literal(&paste);
        thread::sleep(Duration::from_millis(500));
        assert!(
            !first.exists() && !second.exists(),
            "pasting into {open_search} search ran the pasted lines"
        );
        let state = session.state();
        assert!(
            state.searching,
            "{open_search} paste left search: {state:?}"
        );
        assert_eq!(state.query, commands.join(" "), "{open_search}");

        session.clear_line();
    }
}

#[test]
fn double_space_inside_a_command_is_literal() {
    let session = ZleSession::new();
    let decoy = session.path("double-space-decoy");
    let output = session.path("double-space-output");
    session.record_command(&format!("{} # tail", marker_command(&decoy)));

    // Both unquoted and quoted; "tail" matches the recorded decoy.
    let typed = format!("print -r --  'one  tail' > {}", shell_quote(&output));
    session.send_keys_literal(&typed);
    thread::sleep(Duration::from_millis(500));
    let state = session.state();
    assert!(!state.searching, "a double space opened search: {state:?}");
    assert_eq!(state.buffer, typed);
    session.send_keys("Enter");
    session.wait_for_zle();
    assert_eq!(fs::read_to_string(&output).unwrap(), "one  tail\n");
    assert!(!decoy.exists(), "Enter ran a command that was not typed");

    // Indenting a continuation line does not open search either.
    session.run_line("for item in 1; do");
    session.send_keys_literal("  ");
    let state = session.state();
    assert!(!state.searching, "indentation opened search: {state:?}");
    assert_eq!(state.buffer, "  ");
    session.clear_line();
}

#[test]
fn search_does_not_accept_rows_of_an_earlier_query() {
    let session = ZleSession::new();
    let stale = session.path("stale-row-a");
    let wanted = session.path("stale-row-b");
    for marker in [&stale, &wanted] {
        session.record_command(&marker_command(marker));
    }

    // Each key arrives in the same burst as the last query edit, before the
    // rows can be replaced.
    for key in ["\r", "\t"] {
        session.send_keys("C-r");
        session.send_keys_literal("stale-row-a");
        assert_eq!(session.wait_for_search_rows().count, 1);
        session.send_keys_literal(&format!("\u{7f}b{key}"));
        thread::sleep(Duration::from_millis(500));
        assert!(!stale.exists(), "Enter ran a row of the earlier query");
        let state = session.wait_for_search_rows();
        assert!(state.searching, "{key:?} accepted a stale row: {state:?}");
        assert_eq!(state.query, "stale-row-b");
        session.clear_line();
    }

    // Once the rows answer the query, Enter runs the one that is shown.
    session.send_keys("C-r");
    session.send_keys_literal("stale-row-b");
    session.wait_for_search_rows();
    session.send_keys("Enter");
    session.wait_for_zle();
    assert!(wanted.exists(), "Enter did not run the matching row");
    assert!(!stale.exists());
}

#[test]
fn command_and_file_previews() {
    let session = ZleSession::new();
    session.record_command("echo fuzzy-history-target");

    // Previews need a wide terminal, and history rows have none.
    session.resize(140, 40);
    thread::sleep(Duration::from_millis(50));
    session.send_keys_literal("echo fuzzy");
    let capture = session.wait_for_pane_contains("↺ fuzzy-history-target");
    assert!(
        capture
            .trim_end()
            .lines()
            .last()
            .is_some_and(|line| line.contains("↺ fuzzy-history-target")),
        "history-only suggestions opened an unnecessary preview:\n{capture}"
    );

    // Command preview for `ls`, an alias of `eza`, in its own colors.
    session.clear_line();
    session.send_keys_literal("ls ");
    assert!(
        wait_until(|| {
            let capture = session.capture_styled();
            capture.contains("\u{1b}[31meza-alias-preview")
                && capture.contains("preview-target.txt")
        }),
        "safe eza-backed ls command preview was absent:\n{}",
        session.capture_styled()
    );

    session.clear_line();

    // File preview: switch rows and the preview follows.
    session.send_keys_literal(&format!(
        "zsuggestion-preview-fixture {}",
        session.path("preview-target.").display()
    ));
    let capture = session.wait_for_pane_contains("preview-first-line");
    assert!(
        capture.contains("text file, "),
        "lazy wide-terminal file preview was incomplete; state was {:?}:\n{capture}",
        session.state()
    );

    session.send_keys("C-n");
    thread::sleep(Duration::from_millis(20));
    assert!(
        !session.capture().contains("preview-first-line"),
        "the previous preview remained visible while switching rows"
    );
    let capture = session.wait_for_pane_contains("preview-other-candidate");
    assert!(
        !capture.contains("preview-first-line"),
        "the second preview did not replace the first cleanly"
    );

    session.resize(80, 24);
    session.clear_line();
}

#[test]
fn ascii_non_utf8_fallback_menu() {
    let session = ZleSession::new();
    let ascii = session.new_window("ascii", "LC_ALL=C LANG=C");
    ascii.wait_for_zle();

    ascii.send_keys_literal("zsu");
    let capture = ascii.wait_for_pane_contains(" $ zsuggestion");
    assert!(
        !capture.contains("| $"),
        "the selected row still had a bar on its left:\n{capture}"
    );
    assert!(
        !capture.contains("<e2>") && !capture.contains('╭'),
        "non-UTF-8 menu still contained Unicode rendering:\n{capture}"
    );
    assert!(wait_until(|| ascii.cursor_x() == 5));

    ascii.send_keys("BSpace");
    assert!(wait_until(|| ascii.cursor_x() == 4));
    assert_eq!(ascii.state().buffer, "zs");

    ascii.send_keys_literal("u");
    thread::sleep(Duration::from_millis(150));
    ascii.resize(20, 15);
    ascii.send_keys("C-l");
    thread::sleep(Duration::from_millis(100));
    let capture = ascii.capture();
    assert!(
        capture.contains("zsuggestion") && !capture.contains("+-"),
        "narrow terminal did not retain a compact suggestion:\n{capture}"
    );
    assert!(wait_until(|| ascii.cursor_x() == 5));

    ascii.send_keys("C-c");
    ascii.wait_for_zle();
}
