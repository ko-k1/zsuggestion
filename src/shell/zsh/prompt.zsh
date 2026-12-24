# Finds out where on the screen the edited word starts, so that the menu can
# open under it.

# Measure where the prompt ends by asking the terminal for the cursor
# position (DSR), so the popup lines up with the edited word under any prompt
# theme. Terminals that never answer fall back to ui.prompt_offset.
_zsuggestion_measure_prompt() {
  (( __ZSUGGESTION_UI_MEASURE_PROMPT__ && _ZSUGGESTION_PROMPT_QUERY )) || return 0
  [[ -z "$BUFFER" && "${TERM:-dumb}" != dumb && -w /dev/tty ]] || return 0
  local reply="" char col
  local -F deadline left
  if [[ -z "$_ZSUGGESTION_PROMPT_TIMEOUT" ]]; then
    _ZSUGGESTION_PROMPT_TIMEOUT=0.2
    [[ -n "${SSH_CONNECTION:-}" ]] && _ZSUGGESTION_PROMPT_TIMEOUT=0.5
  fi
  zle -R
  print -rn -- $'\e[6n' 2>/dev/null >/dev/tty || return 0
  # The limit covers the whole wait: if it started over with every key, a lost
  # answer would hold back all keys until typing pauses.
  deadline=$(( EPOCHREALTIME + _ZSUGGESTION_PROMPT_TIMEOUT ))
  while (( (left = deadline - EPOCHREALTIME) > 0 )) && read -rs -k 1 -t "$left" char; do
    reply+="$char"
    [[ "$char" == R && "$reply" == *$'\e['<->';'<->R ]] && break
  done
  if [[ "$reply" == *$'\e['<->';'<->R ]]; then
    col="${${reply##*;}%R}"
    _ZSUGGESTION_PROMPT_COLUMN=$(( col - 1 ))
    _ZSUGGESTION_PROMPT_ANSWERED=1
    reply="${reply%$'\e['*}"
  else
    # Never reuse a column measured under an earlier prompt. A reply that
    # arrives after the deadline reaches ZLE as typed text; the pre-redraw
    # hook strips it. Terminals that have never answered are not asked again.
    _ZSUGGESTION_PROMPT_COLUMN=-1
    _ZSUGGESTION_PROMPT_LATE=1
    (( _ZSUGGESTION_PROMPT_ANSWERED )) || _ZSUGGESTION_PROMPT_QUERY=0
  fi
  # Keys typed while waiting for the answer go back to the line editor.
  [[ -n "$reply" ]] && zle -U -- "$reply"
  return 0
}

# ZLE consumes the ESC of a late cursor-position reply and inserts the rest,
# such as "[12;5R". Remove it, adopt its column, and allow a longer deadline.
_zsuggestion_strip_late_prompt_reply() {
  (( _ZSUGGESTION_PROMPT_LATE )) || return 0
  [[ "$BUFFER" == *'['<->';'<->R* ]] || return 0
  local before="${BUFFER%%\[<->;<->R*}" rest late
  rest="${BUFFER[${#before}+1,-1]}"
  late="${(M)rest#\[<->;<->R}"
  [[ -n "$late" ]] || return 0
  BUFFER="${before}${rest[${#late}+1,-1]}"
  CURSOR=${#BUFFER}
  _ZSUGGESTION_PROMPT_COLUMN=$(( ${${late##*;}%R} - 1 ))
  _ZSUGGESTION_PROMPT_LATE=0
  _ZSUGGESTION_PROMPT_ANSWERED=1
  _ZSUGGESTION_PROMPT_QUERY=1
  (( _ZSUGGESTION_PROMPT_TIMEOUT < 2 )) &&
    _ZSUGGESTION_PROMPT_TIMEOUT=$(( _ZSUGGESTION_PROMPT_TIMEOUT * 2 ))
  return 0
}

# Sets REPLY to the screen column where the word being completed starts and
# _ZSUGGESTION_ANCHOR_HEAD to the buffer text before that word. Fuzzy
# search rows are whole command lines, so they start where the line does.
_zsuggestion_anchor() {
  local input="${1[1,$2]}" word head line prompt_column=$_ZSUGGESTION_PROMPT_COLUMN
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    head=""
  else
    word="${input##*[[:space:]]}"
    head="${input[1,$(( ${#input} - ${#word} ))]}"
  fi
  _ZSUGGESTION_ANCHOR_HEAD="$head"
  (( prompt_column < 0 )) && prompt_column=__ZSUGGESTION_UI_PROMPT_OFFSET__
  if [[ "$head" == *$'\n'* ]]; then
    line="${head##*$'\n'}"
    prompt_column=0
  else
    line="$head"
  fi
  REPLY=$(( (prompt_column + ${(m)#line}) % ${COLUMNS:-80} ))
}
