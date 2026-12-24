//! Runs Zsh with zsuggestion loaded in an isolated tmux server.

use std::ffi::OsStr;
use std::fs;
use std::ops::Deref;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tempfile::{TempDir, tempdir};

/// How long to wait for something that has to happen.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// A tmux server running Zsh with zsuggestion loaded. Dereferences to the pane
/// it starts with, and stops the server and the daemon when dropped.
pub struct ZleSession {
    pane: Pane,
    binary: PathBuf,
    config: PathBuf,
    state: PathBuf,
    socket: PathBuf,
    zdotdir: PathBuf,
    temporary: TempDir,
}

/// A tmux pane that runs Zsh.
pub struct Pane {
    server: String,
    target: String,
    state_dump: PathBuf,
    sync_file: PathBuf,
    escape_request: PathBuf,
}

/// What the frontend knows at one moment, reported by a test widget.
#[derive(Debug)]
pub struct ZleState {
    /// Whether the menu is open.
    pub active: bool,
    /// The number of rows.
    pub count: usize,
    /// The line that the rows belong to.
    pub menu_buffer: String,
    /// The edited line.
    pub buffer: String,
    /// The number of the selected row, starting at 1.
    pub index: usize,
    /// The line that the selected row stands for.
    pub selected: String,
    /// Whether history search or fuzzy search is open.
    pub searching: bool,
    /// Whether the rows answer the whole search query.
    pub settled: bool,
    pub query: String,
    /// The lines that the rows stand for.
    pub displays: Vec<String>,
    /// The text after the cursor on the edited line.
    pub ghost: String,
    /// Where each row comes from.
    pub sources: Vec<String>,
    /// The file and the lines of the preview.
    #[expect(dead_code, reason = "shown when a test fails")]
    preview: String,
    /// Differs between two dumps.
    sequence: String,
}

impl ZleSession {
    /// Starts a server and checks that suggestions appear without disturbing
    /// what else the shell shows. Leaves an empty command line.
    pub fn new() -> Self {
        if !command_exists("tmux") || !command_exists("zsh") {
            // libtest captures `eprintln!`, and `exit` would discard it, so
            // write to the raw stderr handle to keep the skip visible.
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr().lock(),
                "warning: skipping all ZLE integration tests because tmux or zsh is unavailable"
            );
            std::process::exit(0);
        }

        let temporary = tempdir().unwrap();
        let root = temporary.path();
        let state = root.join("state");
        let zdotdir = root.join("zsh");
        for directory in [&state, &zdotdir] {
            fs::create_dir(directory).unwrap();
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::create_dir(root.join("bin")).unwrap();
        let session = Self {
            pane: Pane {
                server: unique_server_name(),
                target: "test:0.0".to_owned(),
                state_dump: root.join("zle-state"),
                sync_file: root.join("zle-sync"),
                escape_request: root.join("zle-escape"),
            },
            binary: PathBuf::from(env!("CARGO_BIN_EXE_zsuggestion")),
            config: root.join("zsuggestion.toml"),
            socket: state.join("zsuggestion.sock"),
            state,
            zdotdir,
            temporary,
        };
        session.write_fixtures();

        let started = tmux(
            &session.server,
            &["-f", "/dev/null", "new-session", "-d", "-s", "test"],
            &[&session.shell_command("")],
        );
        assert!(
            started.status.success(),
            "failed to start isolated tmux server"
        );
        thread::sleep(Duration::from_millis(300));

        session.tmux("select-pane", &["-T", "user-title"]);
        session.send_keys_literal(":");
        session.send_keys("Enter");
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            session.display("#{pane_title}"),
            "user-title",
            "zsuggestion overwrote a user-owned tmux pane title"
        );

        session.send_keys_literal("zsu");
        session.wait_for_pane_contains("❯");
        let capture = session.capture_styled();
        assert!(
            capture.contains("\u{1b}[32mzsu"),
            "existing syntax highlight was lost after popup rendering:\n{capture:?}"
        );
        session.clear_line();
        session
    }

    fn write_fixtures(&self) {
        fs::write(&self.config, "[completion]\nmax_candidates = 24\n").unwrap();
        for (name, content) in [
            (
                "preview-target.txt",
                "preview-first-line\npreview-second-line\n",
            ),
            ("preview-target.zzz.txt", "preview-other-candidate\n"),
            ("filesystem-alpha", "alpha"),
            ("filesystem-beta", "beta"),
            ("kitty.conf", "font_family monospace\n"),
            ("kitty.conf.bak", "backup\n"),
        ] {
            fs::write(self.path(name), content).unwrap();
        }
        write_executable(
            &self.path("bin/eza"),
            "#!/bin/sh\nprintf '\\033[31meza-alias-preview\\033[0m\\npreview-target.txt\\n'\n",
        );
        fs::write(self.zshrc(), self.zshrc_content()).unwrap();
    }

    /// The command that starts Zsh for this session with extra environment
    /// `variables`.
    fn shell_command(&self, variables: &str) -> String {
        let path = format!(
            "{}:{}:{}",
            self.path("bin").display(),
            self.binary.parent().unwrap().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        format!(
            "env {variables} PATH={} ZDOTDIR={} ZSUGGESTION_CONFIG={} ZSUGGESTION_STATE_DIR={} ZSUGGESTION_SOCKET={} zsh -l",
            shell_quote(path),
            shell_quote(&self.zdotdir),
            shell_quote(&self.config),
            shell_quote(&self.state),
            shell_quote(&self.socket),
        )
    }

    /// Opens a second shell with extra environment `variables`.
    pub fn new_window(&self, name: &str, variables: &str) -> Pane {
        tmux(
            &self.server,
            &["new-window", "-d", "-t", "test", "-n", name],
            &[&self.shell_command(variables)],
        );
        Pane {
            server: self.server.clone(),
            target: format!("test:{name}.0"),
            state_dump: self.state_dump.clone(),
            sync_file: self.sync_file.clone(),
            escape_request: self.escape_request.clone(),
        }
    }

    /// A path in the directory of this session.
    pub fn path(&self, name: &str) -> PathBuf {
        self.temporary.path().join(name)
    }

    pub fn zshrc(&self) -> PathBuf {
        self.zdotdir.join(".zshrc")
    }

    /// Runs the zsuggestion binary against the daemon of this session.
    fn zsuggestion(&self, arguments: &[&str]) -> bool {
        Command::new(&self.binary)
            .args(arguments)
            .env("ZSUGGESTION_CONFIG", &self.config)
            .env("ZSUGGESTION_STATE_DIR", &self.state)
            .env("ZSUGGESTION_SOCKET", &self.socket)
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Records `command` as run successfully in the directory of this session.
    pub fn record_command(&self, command: &str) {
        let cwd = self.temporary.path().to_str().unwrap();
        let recorded = self.zsuggestion(&[
            "record",
            "--command",
            command,
            "--cwd",
            cwd,
            "--exit-code",
            "0",
            "--session",
            "zle-test",
        ]);
        assert!(recorded, "failed to record command {command:?}");
    }

    /// Makes the shell run the `before` line of `sh` ahead of every zsuggestion
    /// command.
    pub fn wrap_zsuggestion(&self, before: &str) {
        write_executable(
            &self.path("bin/zsuggestion"),
            &format!(
                "#!/bin/sh\n{before}\nexec {} \"$@\"\n",
                shell_quote(&self.binary)
            ),
        );
        self.run_line("rehash");
    }

    /// Test completions, highlighting, and widgets around zsuggestion.
    fn zshrc_content(&self) -> String {
        format!(
            r#"export PATH={helper_bin}:$PATH
autoload -Uz add-zle-hook-widget compinit
compinit -u
autoload -Uz bracketed-paste-magic
zle -N bracketed-paste bracketed-paste-magic
_zsuggestion_test_history_up() {{
  BUFFER=history-arrow-up
  CURSOR=${{#BUFFER}}
}}
_zsuggestion_test_history_down() {{
  BUFFER=history-arrow-down
  CURSOR=${{#BUFFER}}
}}
zle -N _zsuggestion_test_history_up
zle -N _zsuggestion_test_history_down
bindkey '^[[A' _zsuggestion_test_history_up
bindkey '^[OA' _zsuggestion_test_history_up
bindkey '^[[B' _zsuggestion_test_history_down
bindkey '^[OB' _zsuggestion_test_history_down
_zsuggestion_test_highlight() {{
  region_highlight=( "${{(@)region_highlight:#*memo=foreign-test*}}" )
  [[ -n "$BUFFER" ]] && region_highlight+=("0 ${{#BUFFER}} fg=green memo=foreign-test")
}}
add-zle-hook-widget line-pre-redraw _zsuggestion_test_highlight
_zsuggestion_test_native() {{
  sleep 0.12
  if (( CURRENT > 2 )); then
    compadd next-value
  else
    compadd native/path/file native/second/file native/third/file
  fi
}}
compdef _zsuggestion_test_native zsuggestion-native-fixture
_zsuggestion_test_slow() {{
  sleep 1.2
  compadd slow-value
}}
compdef _zsuggestion_test_slow zsuggestion-slow-fixture
_zsuggestion_test_many() {{
  local -a tasks=(task-{{001..150}})
  _describe -t commands task tasks
}}
compdef _zsuggestion_test_many zsuggestion-many-fixture
_zsuggestion_test_file() {{
  compadd {preview_file} {preview_file_two}
}}
compdef _zsuggestion_test_file zsuggestion-preview-fixture
_zsuggestion_test_scp() {{
  if [[ "$PREFIX" == zz* ]]; then
    compadd 'zzuser@example.com:/srv/app/file'
  else
    compadd file-alpha file-beta
  fi
}}
compdef _zsuggestion_test_scp scp
_zsuggestion_test_user_prefix() {{
  IPREFIX=pre
  PREFIX=fix
  compadd -U -i "$IPREFIX" -- fixbody
}}
compdef _zsuggestion_test_user_prefix zsuggestion-user-prefix-fixture
_zsuggestion_test_ssh() {{
  compadd alice@example.com
}}
compdef _zsuggestion_test_ssh ssh
_zsuggestion_test_long() {{
  compadd visible-first-option visible-second-option \
    wide-option-name-with-more-text-that-does-not-fit-in-the-popup-first \
    wide-option-name-with-more-text-that-does-not-fit-in-the-popup-second
}}
compdef _zsuggestion_test_long zsuggestion-command-with-a-very-long-name
alias ls=eza
eval "$({binary} init zsh)"
_zsuggestion_test_dump_state() {{
  _ZSUGGESTION_DUMP_SEQ=$(( ${{_ZSUGGESTION_DUMP_SEQ:-0}} + 1 ))
  if [[ -e {escape_request} ]]; then
    command rm -f -- {escape_request}
    _zsuggestion_escape
  fi
  local -a fields=(
    "$_ZSUGGESTION_MENU_ACTIVE" "${{#_ZSUGGESTION_MENU_ACCEPTS}}"
    "$_ZSUGGESTION_MENU_BUFFER" "$BUFFER" "$_ZSUGGESTION_MENU_INDEX"
    "${{_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]}}"
    "$_ZSUGGESTION_FUZZY_ACTIVE" "$_ZSUGGESTION_FUZZY_SETTLED" "$_ZSUGGESTION_FUZZY_QUERY"
    "${{(j:;:)_ZSUGGESTION_MENU_DISPLAYS}}" "${{POSTDISPLAY%%$'\n'*}}"
    "${{(j:;:)_ZSUGGESTION_MENU_SOURCES}}"
    "$_ZSUGGESTION_PREVIEW_PATH ${{(j:;:)_ZSUGGESTION_PREVIEW_LINES}}" "$_ZSUGGESTION_DUMP_SEQ"
  )
  # Zsh itself writes the file, in one go: a program such as mv would own the
  # terminal, and swallow a Ctrl-C that a test sends as soon as the file is there.
  print -r -- "${{(j:|:)fields}}" >| {state_dump}
}}
_zsuggestion_test_sync() {{
  : > {sync_file}
}}
zle -N _zsuggestion_test_dump_state
zle -N _zsuggestion_test_sync
# Not a sequence ending in ^D: on an empty line ZLE treats that as end of file.
bindkey '^X^T' _zsuggestion_test_dump_state
bindkey '^G' _zsuggestion_test_sync
bindkey -M zsuggestion-fuzzy '^X^T' _zsuggestion_test_dump_state
bindkey -M zsuggestion-fuzzy '^G' _zsuggestion_test_sync
PROMPT='%# '
"#,
            binary = shell_quote(&self.binary),
            helper_bin = shell_quote(self.path("bin")),
            preview_file = shell_quote(self.path("preview-target.txt")),
            preview_file_two = shell_quote(self.path("preview-target.zzz.txt")),
            state_dump = shell_quote(&self.state_dump),
            sync_file = shell_quote(&self.sync_file),
            escape_request = shell_quote(&self.escape_request)
        )
    }
}

impl Deref for ZleSession {
    type Target = Pane;

    fn deref(&self) -> &Pane {
        &self.pane
    }
}

impl Drop for ZleSession {
    fn drop(&mut self) {
        tmux(&self.server, &["kill-server"], &[]);
        self.zsuggestion(&["stop"]);
    }
}

impl Pane {
    /// Runs a tmux command on this pane.
    fn tmux(&self, command: &str, arguments: &[&str]) -> Output {
        tmux(&self.server, &[command, "-t", &self.target], arguments)
    }

    /// Presses the keys with these tmux names, separated by spaces.
    pub fn send_keys(&self, keys: &str) {
        let keys: Vec<&str> = keys.split(' ').collect();
        self.tmux("send-keys", &keys);
    }

    pub fn send_keys_literal(&self, text: &str) {
        self.tmux("send-keys", &["-l", "--", text]);
    }

    /// Runs `line` and waits for the next prompt.
    pub fn run_line(&self, line: &str) {
        self.send_keys_literal(line);
        self.send_keys("Enter");
        self.wait_for_zle();
    }

    /// Cancels the edited line with a single Ctrl-C.
    pub fn clear_line(&self) {
        self.send_keys("C-c");
        self.wait_for_zle();
        let state = self.state();
        assert!(
            state.buffer.is_empty(),
            "Ctrl-C kept the line: {state:?}\n{}",
            self.capture()
        );
    }

    /// Leaves search or closes the menu, like the Escape key but without the
    /// time that Zsh waits for the rest of a key sequence.
    pub fn escape(&self) -> ZleState {
        fs::write(&self.escape_request, "").unwrap();
        self.state()
    }

    /// Waits until the line editor handles keys.
    pub fn wait_for_zle(&self) {
        assert!(
            self.handles_keys_within(PATIENCE),
            "ZLE did not become ready:\n{}",
            self.capture()
        );
    }

    /// Whether the line editor handles a key within `limit` while one arrives
    /// every 50 ms.
    pub fn handles_keys_within(&self, limit: Duration) -> bool {
        let _ = fs::remove_file(&self.sync_file);
        poll(limit, Duration::ZERO, || {
            self.send_keys("C-g");
            poll(Duration::from_millis(50), Duration::from_millis(10), || {
                self.sync_file.exists().then_some(())
            })
        })
        .is_some()
    }

    /// The text on the screen.
    pub fn capture(&self) -> String {
        stdout(self.tmux("capture-pane", &["-p"]))
    }

    /// The text on the screen with its escape sequences.
    pub fn capture_styled(&self) -> String {
        stdout(self.tmux("capture-pane", &["-p", "-e"]))
    }

    /// Waits until the screen satisfies `condition` and returns its text.
    pub fn wait_for_capture(&self, what: &str, condition: impl Fn(&str) -> bool) -> String {
        poll(PATIENCE, Duration::from_millis(50), || {
            Some(self.capture()).filter(|capture| condition(capture))
        })
        .unwrap_or_else(|| panic!("the pane did not show {what}:\n{}", self.capture()))
    }

    pub fn wait_for_pane_contains(&self, expected: &str) -> String {
        self.wait_for_capture(&format!("{expected:?}"), |capture| {
            capture.contains(expected)
        })
    }

    pub fn state(&self) -> ZleState {
        let read = || ZleState::parse(&fs::read_to_string(&self.state_dump).ok()?);
        let before = read().map(|state| state.sequence);
        poll(PATIENCE, Duration::ZERO, || {
            self.send_keys("C-x C-t");
            poll(Duration::from_secs(1), Duration::from_millis(25), || {
                read().filter(|state| Some(&state.sequence) != before.as_ref())
            })
        })
        .unwrap_or_else(|| panic!("the ZLE state was never reported:\n{}", self.capture()))
    }

    /// Waits until the state satisfies `condition` and returns it.
    pub fn wait_for_state(&self, what: &str, condition: impl Fn(&ZleState) -> bool) -> ZleState {
        poll(PATIENCE, Duration::from_millis(50), || {
            Some(self.state()).filter(|state| condition(state))
        })
        .unwrap_or_else(|| panic!("{what}: {:?}\n{}", self.state(), self.capture()))
    }

    /// Waits until the search rows answer the whole query, so a key that
    /// accepts a row is not refused as too early.
    pub fn wait_for_search_rows(&self) -> ZleState {
        self.wait_for_state("no search rows", |state| state.settled && state.count > 0)
    }

    pub fn cursor_x(&self) -> usize {
        self.display("#{cursor_x}").parse().unwrap()
    }

    pub fn resize(&self, width: u32, height: u32) {
        self.tmux(
            "resize-window",
            &["-x", &width.to_string(), "-y", &height.to_string()],
        );
    }

    /// Expands a tmux format.
    fn display(&self, format: &str) -> String {
        stdout(self.tmux("display-message", &["-p", format]))
            .trim()
            .to_owned()
    }
}

impl ZleState {
    fn parse(dump: &str) -> Option<Self> {
        let fields: Vec<&str> = dump.trim_end().split('|').collect();
        let list =
            |text: &str| -> Vec<String> { text.split_terminator(';').map(str::to_owned).collect() };
        Some(Self {
            active: fields.first()? == &"1",
            count: fields.get(1)?.parse().ok()?,
            menu_buffer: (*fields.get(2)?).to_owned(),
            buffer: (*fields.get(3)?).to_owned(),
            index: fields.get(4)?.parse().ok()?,
            selected: (*fields.get(5)?).to_owned(),
            searching: fields.get(6)? == &"1",
            settled: fields.get(7)? == &"1",
            query: (*fields.get(8)?).to_owned(),
            displays: list(fields.get(9)?),
            ghost: (*fields.get(10)?).to_owned(),
            sources: list(fields.get(11)?),
            preview: (*fields.get(12)?).to_owned(),
            sequence: (*fields.get(13)?).to_owned(),
        })
    }
}

/// Calls `probe` until it returns a value, for at most `limit`.
pub fn poll<T>(
    limit: Duration,
    interval: Duration,
    mut probe: impl FnMut() -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(value) = probe() {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(interval);
    }
}

/// Quotes a string or path for Zsh and `sh`.
pub fn shell_quote(value: impl AsRef<OsStr>) -> String {
    let value = value.as_ref().to_str().unwrap();
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn write_executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs tmux on the isolated `server`. Failures are left to the caller: tests
/// notice them by what the screen shows.
fn tmux(server: &str, command: &[&str], arguments: &[&str]) -> Output {
    Command::new("tmux")
        .args(["-L", server])
        .args(command)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stdout(output: Output) -> String {
    String::from_utf8(output.stdout).unwrap()
}

/// Tests start in parallel, so the clock alone does not make a name unique.
fn unique_server_name() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("zsuggestion-ui-{}-{unique}-{sequence}", std::process::id())
}

fn command_exists(name: &str) -> bool {
    Command::new(name)
        .arg("-V")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}
