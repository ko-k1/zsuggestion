# Architecture

## Goals

zsuggestion stays correct and responsive with many shells open across tmux
panes and SSH sessions. Shell processes never load the history corpus; they
send small requests to one daemon on the current host.

```text
Zsh / future PTY UI
        |
        +-- forked native completion capture
        |
        | versioned request over Unix socket
        v
   zsuggestion daemon
        |
        +-- command inventory and parsed help (highest priority)
        +-- recorded history
        +-- bounded filesystem matches
        +-- lazy man/help description workers
        +-- additional dynamic providers (planned)
        |
        v
   SQLite shared state
```

The daemon sleeps until a client connects. Clients start it when none answers,
and wait for a stopping one to release its lock first. After answering a request
the daemon checks whether its program file was replaced, for example by an
upgrade; if so it stops, and the next request starts the new version. A ping
does not end it, because clients ping before a request that must not be sent
twice. A protocol version it does not support has the same effect: the client
stops the old daemon and starts its own.

## Shared state

The daemon owns one SQLite connection in WAL mode with a bounded busy timeout.
History imports use a separate short-lived connection so file parsing and bulk
insertion never hold the completion lock. All tmux panes on a host share the
same socket and database; SSH sessions talk to the daemon on the remote host,
so command history never leaks between machines.

Command descriptions, parsed root options, subcommands, and documented option
values live in a separate owner-private JSON cache keyed by executable identity.
Cache misses expire after one day; descriptions expire after 30 days or when
the executable changes. Cache loading is independent of the history database
and its completion lock. A request compares the modification times of the `PATH`
directories with the last scan, at most once per second, and lists the commands
again when one differs. `PATH` itself is the one the daemon was started with.

The shell sends only command text, working directory, timestamp, session ID,
and exit code. zsuggestion never collects stdout, stderr, environment values,
or command dependency graphs.

Imported history is tracked by canonical path, size, and modification time, so
an unchanged history file is not re-parsed on every shell start. Zsh
writes recorded commands to that file too, so a command's use count is the
larger of its recorded and imported runs, and its recorded exit codes decide
whether it was ever found. Completion lists history used in the current
directory first, then by latest observation; entries that failed the only time
they ran end their group unless `history.successful_first` is off. Search takes
history by latest observation alone.

## Completion tiers

Providers are queried in strict order:

1. Shell aliases, then installed commands and shell builtins for the command
   word.
2. Parsed and cached root-command options, subcommands, and values for the
   current command context.
3. Local filesystem matches at argument positions, bounded by the time spent
   reading the directory. Directories precede files, and each keeps at least
   half of the row budget when both have enough matches. For simple command
   lines, commands whose operands must be directories (`cd`, `pushd`, `mkdir`,
   `rmdir`) receive directories only, and commands that take no paths (`popd`,
   `dirs`) receive none. Compound commands, assignments, and wrappers fall
   back to all candidates because their first word no longer describes the
   command at the cursor.
4. Exact-prefix command history, skipping entries whose untyped words name
   paths that do not exist from the current directory, entries whose directory
   operand is an existing non-directory, duplicate directory rows already
   supplied by the filesystem tier for path-taking commands, and commands that
   only ever failed as not found (exit 126/127). Entries containing unmodelled
   shell syntax are kept conservatively.
5. Append-safe candidates from the active Zsh completion system.
6. No result.

The rendered menu keeps provider order within the regular suggestion tier:
installed commands, then per-command options, subcommands, and values, then
directories and files, followed by remaining native candidates. The daemon
orders commands, options, subcommands, and values by an exact match, then in
the order recorded history lists their use at that position, then by provider
order, and applies the tier budget afterwards. It also sends the words used at
that position, so that the frontend ranks native rows of the same kind among
them; unused native rows follow in Zsh's order. The limit on native rows does
not apply to used words. Recorded history sorts last in the same list, and its
rows only use the width that the other rows and their descriptions leave. While
native completion is pending and no regular row is known, history is held back
for about 300 ms, so it does not stand in for flags or subcommands that are
about to arrive. Fuzzy search ranks all sources together in order of match
quality; among equally good matches, commands in use precede history, which
precedes other commands. When rows change while the user is choosing, the
selection follows the row they moved to. A history row that duplicates a regular
suggestion of any kind, including a native one, is replaced by the regular row,
and an entry that is only a command name is never listed as history outside
`Ctrl-R`. Duplicates ignore trailing whitespace and, for commands whose operands
are paths, a trailing `/`; other commands (such as `git checkout`) keep `src`
and `src/` distinct.

Shell aliases are shell-local, so the frontend sends them with each request
rather than registering them with the shared daemon. While the command word is
being typed it sends at most 32 aliases whose names extend that word; once
arguments begin it sends only the leading alias chain (up to eight links,
stopping at cycles). The daemon offers matching aliases as command rows ahead of
the executables they shadow, and expands the leading alias before resolving
options, subcommands, and values. Global and suffix aliases are not expanded.

## Daemon lifecycle

Client commands first attempt the Unix socket. When unavailable, the client
starts `zsuggestion daemon` in a new process session and waits for a
successful ping. Concurrent startup attempts are serialized by an owner-private
lock held for the daemon's lifetime; only the lock owner may inspect or remove
a stale socket and bind the endpoint.

The daemon inherits nothing else that the shell has open. Zsh passes its pipes
on to every program, and the frontend's ticker stops only when no process holds
the other end of its pipe anymore.

The socket and state directories are owner-only. A stale socket left by an
unclean shutdown is removed only after a connection attempt proves no daemon
is listening.

## Configuration

Configuration is strict TOML with unknown fields rejected. Paths follow XDG
locations by default and can be overridden with
`ZSUGGESTION_CONFIG`, `ZSUGGESTION_STATE_DIR`, and `ZSUGGESTION_SOCKET`. The
daemon loads configuration at startup; live reload is planned.

## Source layout

```text
src/
  main.rs            thin CLI entry point; parses and dispatches to cli::run
  lib.rs             crate root and module map
  cli/               clap definitions, request building, response handling
  clock/             wall-clock helpers shared by the CLI, daemon, and caches
  config/            strict TOML settings and XDG/override paths
  output/            JSON / NUL-separated completion output formats
  preview/           bounded file and allowlisted command previews
  process/           waiting for child processes with a time limit
  shell/             assembles and renders the Zsh frontend
    mod.rs           part order and placeholder substitution
    zsh/             the frontend, one file per concern
      state.zsh      shared state
      record.zsh     recording of finished commands
      prompt.zsh     screen position of the edited word
      rows.zsh       row lists: order, duplicates, selection
      request.zsh    requests to the daemon
      native.zsh     capture of Zsh's own completion
      preview.zsh    previews on wide terminals
      search.zsh     Space Space and Ctrl-R search
      render.zsh     drawing of the menu
      menu.zsh       opening, updating, accepting, and closing the menu
      ticker.zsh     wakes ZLE while something is pending
      widgets.zsh    what each key does
      bindings.zsh   hooks, widgets, key bindings, and their fallbacks
  transport/         versioned JSON protocol over Unix socket
    client.rs        socket client; lazily starts the daemon
    daemon.rs        lock, socket, and connection threads
    service.rs       request validation and answers
    protocol.rs      versioned request/response envelopes
  catalog/           command inventory and lazy help/man enrichment
    mod.rs           CommandCatalog and prefix queries
    inventory.rs     PATH discovery
    enrichment/      help/man probing, parsing, and persistence
      model.rs       what help and man pages reveal, and its limits
      job.rs         one program to look up, by its executable file
      worker.rs      known enrichment and the workers that look up the rest
      known.rs       authored descriptions and shell builtins
      parse.rs       conservative man/help parsers
      probe.rs       time-bounded man and sandboxed macOS --help probes
      cache.rs       fingerprinted, owner-private JSON enrichment cache
  domain/            completion orchestration; independent of the transport
    mod.rs           complete(), fuzzy(), request validation, tier merging
    candidate.rs     candidates, aliases, and the completion response
    completion/      tiered candidate providers
      mod.rs         command, structured, and history tiers
      context.rs     root-option, subcommand, and option-value contexts
      segments.rs    segment acceptance for history candidates
      usage.rs       recency of the words recorded at the cursor
      words.rs       splitting of a line into shell words
      tiers/
        aliases.rs   alias validation, candidates, leading-alias expansion
        filesystem.rs bounded path candidates
        history.rs   recorded-history candidates
        paths.rs     shared command/path classification
        plausibility.rs whether the paths of a recorded command still exist
    fuzzy/           fzf-ranked history and command search (Space Space)
                     and history-only search (Ctrl-R)
  persistence/       SQLite history store and Zsh history import
test/
  daemon.rs          starting the daemon from a client command
  zle_integration.rs end-to-end ZLE tests
  harness.rs         isolated tmux server, test shell, and ZLE state
```

Edit the Zsh frontend in `src/shell/zsh/`; its parts are embedded with
`include_str!`, so a rebuild picks up changes. CI runs `zsh -n` on them, and a
unit test syntax-checks the rendered output.
