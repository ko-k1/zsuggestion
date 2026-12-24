# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Record user-visible behavior changes here; omit internal refactors, chores, and
documentation fixes that users cannot observe. Add new entries under
`Unreleased`, describe the outcome rather than the implementation, and move
entries into a dated version section when a release is tagged. Remove section
headings that have no entries for a release.

## [Unreleased]

### Added

- `Ctrl-R` searches your command history in the completion menu, styled like
  the rest of zsuggestion: the typed line seeds the query, `Ctrl-R` again moves
  down, `Tab` edits, `Enter` runs, and `Escape` restores the line. Fuzzy search
  now also works without `fzf`, matching every typed word.
- Repository documentation now includes a documentation index, vision, status,
  roadmap, architecture decision records, changelog, project policies, and
  generated agent guidance for the supported harnesses.

### Changed

- The completion menu is plainer. A row is an icon, the suggestion, and a dimmed
  description; the kind labels, the key hints below the menu, and the line along
  its right side are gone. A thin scrollbar appears only when rows are hidden.
  Descriptions use the freed width, and placeholders such as "File" or "System
  command" are no longer shown.
- The preview on wide terminals has no heading, and one dimmed line gives the
  type and size of a file. The description of a command appears there only when
  its row cuts it off.
- `ui.selected_source`, the description color of the selected row, now defaults
  to `7`, because black was hard to read on the gray selection. Existing config
  files keep the value they have.
- The selected row no longer has a vertical bar on its left; its background
  color marks it. Rows are one column narrower.
- Command history, which comes last in the completion menu, no longer flashes up
  before flags and subcommands arrive, and long entries no longer shorten the
  descriptions of the rows above them.
- Commands, aliases, flags, and subcommands you used most recently are listed
  first, including those that come from Zsh completion, such as the subcommands
  of `git`. Previously they were cut to the first few in alphabetical or
  documented order, so typing `g` could leave out `git` entirely.
- History entries used in the current directory are listed first, then the most
  recent ones, and entries that failed the only time they ran come last in each
  group. The same order decides which commands and subcommands lead their list.
  Previously only recency counted, so a mistyped `git stats` could stay above
  `git status`. `Ctrl-R` still lists the most recent first.
- A command you ran without arguments is no longer listed as history, because
  it only repeated the command itself. `Ctrl-R` still finds it.
- `Space Space` opens fuzzy search only on an empty command line. Inside a
  command, or while indenting a continuation line, two spaces are now ordinary
  text, so `Enter` runs what you typed instead of a search result.
- On Linux, zsuggestion no longer runs programs with `--help` to describe them,
  because a program that ignores the argument would do its real work.
  Descriptions there come from man pages only.

### Fixed

- `Space Space` lists results in order of match quality. Previously every
  command was moved above every history entry, however badly it matched, and
  `Enter` could run it. Without `fzf`, exact and prefix matches now come first.
- The selection stays on the row you moved to when slower results arrive or you
  keep typing. Previously `Tab` could fill a different row.
- History entries that no longer apply (for example because their files are
  gone) or that repeat a suggestion no longer push out older entries that do.
- Importing your Zsh history no longer brings back mistyped commands that were
  not found, and no longer counts commands twice.
- Files are listed even when a directory has many subdirectories, and matches
  are found in directories with thousands of entries. Previously eight
  subdirectories could hide every file, and `cd` looked at the first 1,024
  entries only.
- Commands with a dot in their name, such as `python3.14` and `mkfs.ext4`, are
  still suggested after you type the dot, and so are their flags.
- Programs you install or remove appear in or leave the menu within about a
  second. Previously this took a restart of the daemon.
- The daemon sleeps until it is needed. Previously it woke about 200 times a
  second, which used CPU and battery all the time.
- The shell that starts the daemon no longer leaves a helper process behind.
  Previously it kept waking up for several minutes, stayed until that shell
  closed, and interrupted the next prompt after every `Ctrl-C`.
- After an upgrade the new version takes over by itself. Previously the old
  daemon kept answering until you ran `zsuggestion stop`.
- Files offered by some Zsh completions no longer appear above flags,
  subcommands, and directories, and command names from Zsh completion are
  sorted instead of appearing in random order.
- `Ctrl-R` and `Space Space` find results for a query that starts with `-`, such
  as `-rf`. Previously the list stayed empty.
- Pasting while searching with `Ctrl-R` or `Space Space` adds the text to the
  query. Previously the search closed and each pasted line ran immediately.
- `Enter`, `Tab`, and `Ctrl-Space` no longer accept a search result left over
  from an earlier query while new results are still loading; the key beeps
  instead.
- `Ctrl-C` cancels the command line also when pressed while suggestions are
  loading. Previously it was sometimes ignored, for good or until the next key,
  or the cancelled text came back on the new line, most often over SSH.
- Keys are no longer held back at a new prompt until you pause typing when the
  terminal does not report its cursor position.
- The subcommands, flags, and values you used most recently lead a long list from
  Zsh completion also when the daemon answers slowly. Previously they could be
  missing on a busy machine.
- Results of slow Zsh completion appear also while descriptions are still being
  loaded. Previously they could be dropped until you typed another key.
- History no longer stays hidden until slow Zsh completion finishes when the
  history lookup itself takes longer than about 300 ms.
- Subcommands, flags, and values from Zsh completion (for example branches and
  `--create` after `git switch `) are listed above directories and files again
  instead of below them.
- The menu no longer stops at `max_candidates` rows of the first matching kind:
  directories, files, and history still appear after a full list of commands,
  subcommands, or options.
- Native Zsh completions for nested paths (`ls src/…`) and option values
  (`--color=…`) are now shown, and native directories end in `/`.
- History no longer suggests paths that do not exist from the current
  directory (for example `cat notes.md` recorded elsewhere, or `./deploy.sh`),
  or commands that only ever failed with "command not found". Option values,
  chmod/chown operands, interpreter script arguments, and wrapped commands are
  not mistaken for paths. Entries containing shell syntax the tokenizer does
  not model, such as a trailing comment, are kept conservatively.
- History rows that duplicate a regular suggestion of any kind (command,
  option, subcommand, value, file, or directory, from the daemon or native
  Zsh completion) are replaced by the regular row. For commands
  whose operands are paths, `ls src` and `ls src/` count as the same row.
- For simple command lines, directory-only commands (`cd`, `pushd`, `mkdir`,
  `rmdir`) now suggest directories only, and `popd`/`dirs` no longer receive
  filesystem paths. A recorded `cd src` no longer repeats the filesystem's
  `cd src/` row.

[Unreleased]: https://github.com/ko-k1/zsuggestion/commits/main
