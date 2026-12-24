# The rows of the menu: their order, duplicates, and the selected one. Nothing
# here needs the line editor, so tests can call it from a plain script.

# Call after the user moves the selection. Remembers the row they moved to,
# and nothing while the first row is only selected by default.
_zsuggestion_menu_pick() {
  _ZSUGGESTION_MENU_PICK=""
  (( _ZSUGGESTION_MENU_INDEX > 1 )) &&
    _ZSUGGESTION_MENU_PICK="${_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]}"
  return 0
}

# Call after the rows change. Rows arrive and leave asynchronously and are
# sorted by kind, so follow the row the user moved to instead of its number:
# otherwise Tab would accept a different one. While that row is absent, for
# example until native completion answers, select the first row.
_zsuggestion_menu_reselect() {
  (( _ZSUGGESTION_FUZZY_ACTIVE )) && return 0
  _ZSUGGESTION_MENU_INDEX=1
  [[ -n "$_ZSUGGESTION_MENU_PICK" ]] || return 0
  _ZSUGGESTION_MENU_INDEX=${_ZSUGGESTION_MENU_DISPLAYS[(Ie)$_ZSUGGESTION_MENU_PICK]}
  (( _ZSUGGESTION_MENU_INDEX )) || _ZSUGGESTION_MENU_INDEX=1
  return 0
}

# Menu order: commands, then options, subcommands, and values, then
# directories and files, then unclassified native rows, then history.
# Directories and files share a rank so they keep provider order. The sort
# is stable, so daemon rows precede native rows of the same rank; native
# subcommands, flags, and values (`git switch --`, branch names) still rank
# above daemon filesystem matches.
_zsuggestion_candidate_rank() {
  case "$1" in
    command) REPLY=0 ;;
    option | subcommand | value) REPLY=1 ;;
    directory | file) REPLY=2 ;;
    history) REPLY=5 ;;
    *) REPLY=4 ;;
  esac
}

# Sets REPLY to the place of the row $1 among the words used at the cursor:
# 0 when it repeats the typed text, 1 for the best used word, 999 for a word
# that was never used. The daemon orders its own rows by the same rule. Zsh
# offers flags that take a value with a trailing `=`.
_zsuggestion_used_rank() {
  local typed="$_ZSUGGESTION_MENU_REQUEST_BUFFER" word
  REPLY=0
  [[ "$1" == "$typed" ]] && return 0
  word="${1#"${typed%"${typed##*[[:space:]]}"}"}"
  REPLY=${_ZSUGGESTION_USED_WORDS[(Ie)${${word%%[[:space:]]*}%=}]}
  (( REPLY )) || REPLY=999
}

# Succeeds when $1 contains shell syntax outside quotes that the daemon's
# path classifier does not model; a port of `words::has_unquoted_syntax`.
_zsuggestion_has_unquoted_syntax() {
  emulate -L zsh
  # Fast path: without any candidate syntax character there is nothing to
  # scan, which keeps long plain lines from paying for the loop below.
  [[ "$1" == *[\;\&\|\<\>\(\)\{\}\#[:cntrl:]]* ]] || return 1
  local character quote=
  local -i escaped=0
  # Split once: indexing `${text[index]}` is O(n) per lookup in multibyte
  # locales, which made the scan quadratic on long lines.
  for character in "${(@s::)1}"; do
    if (( escaped )); then
      escaped=0
    elif [[ "$character" == \\ ]]; then
      escaped=1
    elif [[ -n "$quote" ]]; then
      [[ "$character" == "$quote" ]] && quote=
    elif [[ "$character" == [\'\"] ]]; then
      quote="$character"
    elif [[ "$character" == [\;\&\|\<\>\(\)\{\}\#] ||
            ( "$character" == [[:cntrl:]] && "$character" != $'\t' ) ]]; then
      return 0
    fi
  done
  return 1
}

# Succeeds when the command word of $1, after alias expansion, takes path
# operands. The list is rendered from the daemon's own classification so
# the frontend and daemon agree.
_zsuggestion_menu_path_operands() {
  emulate -L zsh
  setopt extended_glob
  local -a path_operand_commands=(__ZSUGGESTION_PATH_OPERAND_COMMANDS__)
  local line="$1" word rest
  local -i depth=0
  local -A seen
  # Mirror `aliases::expand_leading_alias`: once an argument follows the
  # command word, replace the leading alias chain with its values.
  while (( depth++ < 8 )) && [[ "$line" == *[[:space:]]* ]]; do
    word="${line%%[[:space:]]*}"
    [[ -n "$word" && -z "${seen[$word]}" ]] && (( ${+aliases[$word]} )) || break
    seen[$word]=1
    rest="${line#"$word"}"
    line="${aliases[$word]##[[:space:]]#}$rest"
  done
  # Mirror `paths::classification_command`: the expanded line is not
  # classified when it contains unquoted shell syntax.
  _zsuggestion_has_unquoted_syntax "$line" && return 1
  word="${${line##[[:space:]]#}%%[[:space:]]*}"
  (( ${path_operand_commands[(Ie)$word]} ))
}

# Sets REPLY to the key that identifies duplicate rows: the display without
# trailing whitespace and, when $2 is 1, without trailing slashes.
_zsuggestion_menu_dedup_key() {
  emulate -L zsh
  setopt extended_glob
  REPLY="${1%%[[:space:]]##}"
  (( $2 )) && REPLY="${REPLY%%/##}"
}

# Stable insertion sort of the menu rows by _zsuggestion_candidate_rank, and
# for commands, options, subcommands, and values also by their use.
_zsuggestion_menu_sort() {
  if (( ${#_ZSUGGESTION_MENU_ACCEPTS} > 1 )); then
    local -a ranks perm sorted_accepts sorted_displays sorted_descriptions sorted_kinds sorted_sources
    integer rank_index inner_index moving moving_rank other other_rank
    ranks=()
    for (( rank_index = 1; rank_index <= ${#_ZSUGGESTION_MENU_KINDS}; rank_index++ )); do
      _zsuggestion_candidate_rank \
        "${_ZSUGGESTION_MENU_KINDS[$rank_index]}" \
        "${_ZSUGGESTION_MENU_SOURCES[$rank_index]}"
      moving_rank=$(( REPLY * 1000 ))
      if (( moving_rank <= 1000 )); then
        _zsuggestion_used_rank "${_ZSUGGESTION_MENU_DISPLAYS[$rank_index]}"
        (( moving_rank += REPLY ))
      fi
      ranks+=("$moving_rank")
    done
    perm=()
    for (( rank_index = 1; rank_index <= ${#ranks}; rank_index++ )); do
      perm+=("$rank_index")
    done
    for (( rank_index = 2; rank_index <= ${#perm}; rank_index++ )); do
      moving="${perm[$rank_index]}"
      moving_rank="${ranks[$moving]}"
      for (( inner_index = rank_index - 1; inner_index >= 1; inner_index-- )); do
        other="${perm[$inner_index]}"
        other_rank="${ranks[$other]}"
        (( other_rank <= moving_rank )) && break
        perm[inner_index+1]="$other"
      done
      perm[inner_index+1]="$moving"
    done
    for (( rank_index = 1; rank_index <= ${#perm}; rank_index++ )); do
      other="${perm[$rank_index]}"
      sorted_accepts+=("${_ZSUGGESTION_MENU_ACCEPTS[$other]}")
      sorted_displays+=("${_ZSUGGESTION_MENU_DISPLAYS[$other]}")
      sorted_descriptions+=("${_ZSUGGESTION_MENU_DESCRIPTIONS[$other]}")
      sorted_kinds+=("${_ZSUGGESTION_MENU_KINDS[$other]}")
      sorted_sources+=("${_ZSUGGESTION_MENU_SOURCES[$other]}")
    done
    _ZSUGGESTION_MENU_ACCEPTS=("${sorted_accepts[@]}")
    _ZSUGGESTION_MENU_DISPLAYS=("${sorted_displays[@]}")
    _ZSUGGESTION_MENU_DESCRIPTIONS=("${sorted_descriptions[@]}")
    _ZSUGGESTION_MENU_KINDS=("${sorted_kinds[@]}")
    _ZSUGGESTION_MENU_SOURCES=("${sorted_sources[@]}")
  fi
}

# Appends native candidates to the menu rows within the $1 row budget.
_zsuggestion_menu_merge_native() {
  emulate -L zsh
  # A regular native suggestion of any kind (option, subcommand, value,
  # file, or directory) overrides a duplicate history row, so history stays
  # the bottom tier. Duplicates are matched like the daemon matches them:
  # ignoring trailing whitespace and, for commands whose operands are
  # paths, a trailing `/` (`ls src` and `ls src/` are the same row).
  local -A history_rows
  local key display
  integer index limit=$1
  _zsuggestion_menu_path_operands "$_ZSUGGESTION_MENU_REQUEST_BUFFER"
  local -i path_operands=$(( ! $? ))
  for (( index = 1; index <= ${#_ZSUGGESTION_MENU_DISPLAYS}; index++ )); do
    [[ "${_ZSUGGESTION_MENU_SOURCES[$index]}" == history ]] || continue
    _zsuggestion_menu_dedup_key "${_ZSUGGESTION_MENU_DISPLAYS[$index]}" $path_operands
    [[ -n "${history_rows[$REPLY]}" ]] || history_rows[$REPLY]=$index
  done

  integer existing
  for (( index = 1; index <= ${#_ZSUGGESTION_NATIVE_ACCEPTS}; index++ )); do
    display="${_ZSUGGESTION_NATIVE_DISPLAYS[$index]}"
    [[ -n "$display" ]] || continue
    _zsuggestion_menu_dedup_key "$display" $path_operands
    key="$REPLY"
    existing=${history_rows[$key]:-0}
    if (( existing )) && [[ "${_ZSUGGESTION_MENU_SOURCES[$existing]}" == history ]]; then
      _ZSUGGESTION_MENU_ACCEPTS[$existing]="${_ZSUGGESTION_NATIVE_ACCEPTS[$index]}"
      _ZSUGGESTION_MENU_DISPLAYS[$existing]="$display"
      _ZSUGGESTION_MENU_DESCRIPTIONS[$existing]="${_ZSUGGESTION_NATIVE_DESCRIPTIONS[$index]}"
      _ZSUGGESTION_MENU_KINDS[$existing]="${_ZSUGGESTION_NATIVE_KINDS[$index]:-native}"
      _ZSUGGESTION_MENU_SOURCES[$existing]="native"
      continue
    fi
    (( ${_ZSUGGESTION_MENU_DISPLAYS[(Ie)$display]} )) && continue
    # The budget limits appended rows only; replacing a history row above
    # adds nothing, so it runs even when the daemon filled the menu. Used
    # words are few and lead the list, so they are never left out.
    if (( ${#_ZSUGGESTION_MENU_ACCEPTS} >= limit )); then
      _zsuggestion_used_rank "$display"
      (( REPLY < 999 )) || continue
    fi
    _ZSUGGESTION_MENU_ACCEPTS+=("${_ZSUGGESTION_NATIVE_ACCEPTS[$index]}")
    _ZSUGGESTION_MENU_DISPLAYS+=("$display")
    _ZSUGGESTION_MENU_DESCRIPTIONS+=("${_ZSUGGESTION_NATIVE_DESCRIPTIONS[$index]}")
    _ZSUGGESTION_MENU_KINDS+=("${_ZSUGGESTION_NATIVE_KINDS[$index]:-native}")
    _ZSUGGESTION_MENU_SOURCES+=("native")
  done
}
