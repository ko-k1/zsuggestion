# Asks the daemon for rows.

_zsuggestion_menu_cancel_query() {
  local fd="$_ZSUGGESTION_MENU_REQUEST_FD"
  (( _ZSUGGESTION_MENU_GENERATION++ ))
  if (( fd >= 0 )); then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
  fi
  _ZSUGGESTION_MENU_REQUEST_FD=-1
  _ZSUGGESTION_MENU_INFLIGHT_BUFFER=""
  _ZSUGGESTION_MENU_INFLIGHT_CURSOR=0
}

_zsuggestion_menu_cancel_request() {
  _zsuggestion_menu_cancel_query
  _zsuggestion_native_cancel
  _ZSUGGESTION_MENU_REQUEST_BUFFER=""
  _ZSUGGESTION_MENU_REQUEST_CWD=""
  _ZSUGGESTION_MENU_REQUEST_CURSOR=0
  _ZSUGGESTION_MENU_REQUEST_DIRTY=0
  _ZSUGGESTION_MENU_REFRESH_TICKS=0
  _ZSUGGESTION_MENU_RESTORE_INDEX=1
  _ZSUGGESTION_NATIVE_REQUESTED=0
  _ZSUGGESTION_NATIVE_START_TICKS=0
}

# Collects only the aliases a completion request needs, so the shared daemon
# never stores shell state: names extending the command word while it is
# being typed, or the leading alias chain once arguments begin.
_zsuggestion_alias_args() {
  emulate -L zsh
  setopt extended_glob
  reply=()
  local buffer="$1" word name
  local -i depth=0
  local -A seen
  (( ${#aliases} )) || return 0
  if [[ "$buffer" != *[[:space:]]* ]]; then
    [[ "$buffer" == [[:alnum:]_+-][[:alnum:]_.+-]# ]] || return 0
    for name in ${${(ok)aliases[(I)${(b)buffer}*]}[1,32]}; do
      reply+=("--alias=${name}=${aliases[$name]}")
    done
    return 0
  fi
  word="${buffer%%[[:space:]]*}"
  while (( depth++ < 8 )) && [[ -n "$word" && -z "${seen[$word]}" ]] &&
        (( ${+aliases[$word]} )); do
    seen[$word]=1
    reply+=("--alias=${word}=${aliases[$word]}")
    word="${${aliases[$word]##[[:space:]]#}%%[[:space:]]*}"
  done
}

_zsuggestion_menu_query() {
  local LC_ALL=C cursor_byte accept display description kind source reply
  local -a alias_args
  _zsuggestion_menu_cancel_request
  cursor_byte=${#LBUFFER}
  _zsuggestion_alias_args "$BUFFER"
  alias_args=("${reply[@]}")
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
  _ZSUGGESTION_MENU_ACCEPTS=()
  _ZSUGGESTION_MENU_DISPLAYS=()
  _ZSUGGESTION_MENU_DESCRIPTIONS=()
  _ZSUGGESTION_MENU_KINDS=()
  _ZSUGGESTION_MENU_SOURCES=()
  while IFS= read -r -d '' accept &&
        IFS= read -r -d '' display &&
        IFS= read -r -d '' description &&
        IFS= read -r -d '' kind &&
        IFS= read -r -d '' source; do
    _ZSUGGESTION_MENU_ACCEPTS+=("$accept")
    _ZSUGGESTION_MENU_DISPLAYS+=("$display")
    _ZSUGGESTION_MENU_DESCRIPTIONS+=("$description")
    _ZSUGGESTION_MENU_KINDS+=("$kind")
    _ZSUGGESTION_MENU_SOURCES+=("$source")
  done < <(print -rn -- "$BUFFER" | command zsuggestion complete \
    --stdin \
    --cursor "$cursor_byte" \
    --cwd "$PWD" \
    "${alias_args[@]}" \
    --format zsh 2>/dev/null)
  if (( ${#_ZSUGGESTION_MENU_ACCEPTS} == 0 )); then
    _zsuggestion_menu_clear 1
    return 1
  fi
  _ZSUGGESTION_MENU_ACTIVE=1
  _ZSUGGESTION_MENU_INDEX=1
  _ZSUGGESTION_MENU_PICK=""
  _ZSUGGESTION_MENU_START=1
  _zsuggestion_menu_render
  return 0
}

_zsuggestion_menu_schedule() {
  local LC_ALL=C
  _zsuggestion_menu_cancel_query
  _zsuggestion_native_cancel
  _ZSUGGESTION_MENU_REQUEST_BUFFER="$BUFFER"
  _ZSUGGESTION_MENU_REQUEST_CWD="$PWD"
  _ZSUGGESTION_MENU_REQUEST_CURSOR=${#LBUFFER}
  _ZSUGGESTION_MENU_REQUEST_DIRTY=1
  _ZSUGGESTION_NATIVE_REQUESTED=0
  _ZSUGGESTION_NATIVE_START_TICKS=0
  _zsuggestion_menu_start_ticker
  _ZSUGGESTION_DAEMON_ACCEPTS=()
  _ZSUGGESTION_DAEMON_DISPLAYS=()
  _ZSUGGESTION_DAEMON_DESCRIPTIONS=()
  _ZSUGGESTION_DAEMON_KINDS=()
  _ZSUGGESTION_DAEMON_SOURCES=()
  _ZSUGGESTION_USED_WORDS=()
  _ZSUGGESTION_NATIVE_ACCEPTS=()
  _ZSUGGESTION_NATIVE_DISPLAYS=()
  _ZSUGGESTION_NATIVE_DESCRIPTIONS=()
  _ZSUGGESTION_NATIVE_KINDS=()
}

_zsuggestion_menu_request_ready() {
  local fd="$1" accept display description kind source pending response_pending used
  local any_pending=0
  local -a accepts displays descriptions kinds sources
  # Stale fd: whoever replaced it already unregistered and closed it. zle can
  # still dispatch it in the same poll round, and the number may be reused.
  (( fd == _ZSUGGESTION_MENU_REQUEST_FD )) || return 0
  if [[ "$_ZSUGGESTION_MENU_BUFFER" != "$_ZSUGGESTION_MENU_INFLIGHT_BUFFER" ]] ||
     (( _ZSUGGESTION_MENU_INFLIGHT_GENERATION != _ZSUGGESTION_MENU_GENERATION )); then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
    _ZSUGGESTION_MENU_REQUEST_FD=-1
    _ZSUGGESTION_MENU_INFLIGHT_BUFFER=""
    _ZSUGGESTION_MENU_INFLIGHT_CURSOR=0
    return 0
  fi

  zle -F "$fd"
  BUFFER="$_ZSUGGESTION_MENU_INFLIGHT_BUFFER"
  CURSOR=$_ZSUGGESTION_MENU_INFLIGHT_CURSOR
  if IFS= read -r -u "$fd" -d '' response_pending && [[ "$response_pending" == true ]]; then
    any_pending=1
  fi
  IFS= read -r -u "$fd" -d '' used
  while IFS= read -r -u "$fd" -d '' accept &&
        IFS= read -r -u "$fd" -d '' display &&
        IFS= read -r -u "$fd" -d '' description &&
        IFS= read -r -u "$fd" -d '' kind &&
        IFS= read -r -u "$fd" -d '' source &&
        IFS= read -r -u "$fd" -d '' pending; do
    accepts+=("$accept")
    displays+=("$display")
    descriptions+=("$description")
    kinds+=("$kind")
    sources+=("$source")
    [[ "$pending" == true ]] && any_pending=1
  done
  exec {fd}<&-

  _ZSUGGESTION_MENU_REQUEST_FD=-1
  _ZSUGGESTION_FUZZY_SETTLED=$_ZSUGGESTION_FUZZY_ACTIVE
  _ZSUGGESTION_DAEMON_ACCEPTS=("${accepts[@]}")
  _ZSUGGESTION_DAEMON_DISPLAYS=("${displays[@]}")
  _ZSUGGESTION_DAEMON_DESCRIPTIONS=("${descriptions[@]}")
  _ZSUGGESTION_DAEMON_KINDS=("${kinds[@]}")
  _ZSUGGESTION_DAEMON_SOURCES=("${sources[@]}")
  _ZSUGGESTION_USED_WORDS=()
  [[ -n "$used" ]] && _ZSUGGESTION_USED_WORDS=("${(@s: :)used}")
  (( any_pending )) && _ZSUGGESTION_MENU_REFRESH_TICKS=5 || _ZSUGGESTION_MENU_REFRESH_TICKS=0
  (( _ZSUGGESTION_MENU_REFRESH_TICKS > 0 )) && _zsuggestion_menu_start_ticker
  if (( ! _ZSUGGESTION_FUZZY_ACTIVE && ${#accepts} == 0 &&
        ! _ZSUGGESTION_MENU_ACTIVE )); then
    _ZSUGGESTION_NATIVE_ACCEPTS=()
    _ZSUGGESTION_NATIVE_DISPLAYS=()
    _ZSUGGESTION_NATIVE_DESCRIPTIONS=()
    _ZSUGGESTION_NATIVE_KINDS=()
    return 0
  fi
  # The daemon has no regular rows, but native completion may still supply
  # them: hold history back so it never stands in for flags or subcommands.
  # The native result, or the ticker if that is slow, publishes it.
  if (( ! _ZSUGGESTION_FUZZY_ACTIVE && $+functions[_main_complete] )) &&
     [[ ${#accepts} == 0 || "${kinds[1]}" == history ]] &&
     (( ! _ZSUGGESTION_NATIVE_REQUESTED || _ZSUGGESTION_NATIVE_REQUEST_FD >= 0 )); then
    return 0
  fi
  _zsuggestion_menu_publish
}
