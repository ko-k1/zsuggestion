# Drives everything that waits: ZLE has no timers, so a background process
# wakes it up while something is pending.

# Besides driving the handlers, the ticker keeps Ctrl-C working. When it
# arrives while a handler runs, or right next to one, ZLE records it but acts
# on it only at the next key, unless a signal ends its wait for input. The
# ticker stays in the shell's process group, so it receives the Ctrl-C too and
# then sends a few SIGCHLD. It must not do so at other times: zsh loses output
# when a signal interrupts it while writing to the terminal. The ticker has to
# outlive every handler for this to work.
_zsuggestion_menu_start_ticker() {
  (( _ZSUGGESTION_MENU_TICK_FD >= 0 )) && return 0
  setopt localoptions nomonitor
  local fd
  exec {fd}< <(
    local wakes=0
    trap 'wakes=10' INT
    while
      if (( _ZSUGGESTION_HAS_ZSELECT )); then
        zselect -t 3 || true
      else
        sleep 0.03 || (( wakes ))
      fi
    do
      print -r -- tick || exit
      (( wakes > 0 && wakes-- )) && kill -CHLD $$
    done
  )
  _ZSUGGESTION_MENU_TICK_FD="$fd"
  zle -F "$fd" _zsuggestion_menu_tick
}

_zsuggestion_menu_stop_ticker() {
  local fd="$_ZSUGGESTION_MENU_TICK_FD"
  if (( fd >= 0 )); then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
    _ZSUGGESTION_MENU_TICK_FD=-1
  fi
}

_zsuggestion_menu_idle_stop() {
  (( _ZSUGGESTION_MENU_TICK_FD >= 0 )) || return 0
  [[ -n "$_ZSUGGESTION_PREVIEW_PATH" || -n "$_ZSUGGESTION_PREVIEW_COMMAND" ]] && return 0
  (( _ZSUGGESTION_NATIVE_REQUEST_FD >= 0 || _ZSUGGESTION_MENU_REQUEST_FD >= 0 )) && return 0
  if (( ! _ZSUGGESTION_NATIVE_REQUESTED )) && [[ -n "$_ZSUGGESTION_MENU_REQUEST_BUFFER" ]]; then
    return 0
  fi
  (( _ZSUGGESTION_MENU_REQUEST_DIRTY )) && return 0
  (( _ZSUGGESTION_MENU_REFRESH_TICKS > 0 )) && return 0
  _zsuggestion_menu_stop_ticker
}

_zsuggestion_menu_tick() {
  local fd="$1" tick query_fd buffer cwd cursor reply
  local -a alias_args
  (( fd == _ZSUGGESTION_MENU_TICK_FD )) || return 0
  if ! IFS= read -r -u "$fd" tick; then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
    _ZSUGGESTION_MENU_TICK_FD=-1
    return 0
  fi
  (( _ZSUGGESTION_IN_NATIVE_COMPLETION )) && return 0
  if [[ -n "$_ZSUGGESTION_PREVIEW_PATH" || -n "$_ZSUGGESTION_PREVIEW_COMMAND" ]]; then
    (( _ZSUGGESTION_PREVIEW_TICKS++ ))
    if (( _ZSUGGESTION_PREVIEW_FD < 0 && _ZSUGGESTION_PREVIEW_TICKS >= 2 )); then
      local preview_fd preview_target="$_ZSUGGESTION_PREVIEW_TARGET"
      # Emit everything at once: the handler reads to EOF, so output that
      # trickled in would block ZLE until the preview command finished.
      exec {preview_fd}< <(
        local preview_output
        if [[ -n "$_ZSUGGESTION_PREVIEW_COMMAND" ]]; then
          preview_output="$(command zsuggestion preview-command \
            --line "$_ZSUGGESTION_PREVIEW_COMMAND" \
            --cwd "$PWD" 2>/dev/null)"
        else
          preview_output="$(command zsuggestion preview-file \
            --path "$_ZSUGGESTION_PREVIEW_PATH" \
            --cwd "$PWD" 2>/dev/null)"
        fi
        print -rn -- "$preview_target"$'\0'"$preview_output"
      )
      _ZSUGGESTION_PREVIEW_FD="$preview_fd"
      _ZSUGGESTION_PREVIEW_PID=$!
      _ZSUGGESTION_PREVIEW_TICKS=0
      zle -F "$preview_fd" _zsuggestion_preview_ready
    elif (( _ZSUGGESTION_PREVIEW_FD >= 0 && _ZSUGGESTION_PREVIEW_TICKS > 34 )); then
      _zsuggestion_preview_cancel
      _ZSUGGESTION_PREVIEW_PATH=""
      _ZSUGGESTION_PREVIEW_COMMAND=""
      _ZSUGGESTION_PREVIEW_LINES=("Preview timed out")
      _ZSUGGESTION_PREVIEW_STYLES=("")
      zle -R
    fi
  fi
  if (( _ZSUGGESTION_NATIVE_REQUEST_FD >= 0 )); then
    (( _ZSUGGESTION_NATIVE_REQUEST_TICKS++ ))
    if (( _ZSUGGESTION_NATIVE_REQUEST_TICKS > 50 )); then
      _zsuggestion_native_cancel
      _zsuggestion_menu_publish
    elif (( _ZSUGGESTION_NATIVE_REQUEST_TICKS >= 10 && ! _ZSUGGESTION_MENU_ACTIVE &&
            ${#_ZSUGGESTION_DAEMON_ACCEPTS} )); then
      # Slow native completion: stop holding history back, also when it only
      # arrives after this point.
      _zsuggestion_menu_publish
    fi
  fi
  if (( ! _ZSUGGESTION_FUZZY_ACTIVE && ! _ZSUGGESTION_NATIVE_REQUESTED )) &&
     [[ -n "$_ZSUGGESTION_MENU_REQUEST_BUFFER" ]]; then
    (( _ZSUGGESTION_NATIVE_START_TICKS++ ))
    if (( _ZSUGGESTION_NATIVE_START_TICKS >= 2 )) && (( $+functions[_main_complete] )); then
      _ZSUGGESTION_NATIVE_REQUESTED=1
      _ZSUGGESTION_NATIVE_INFLIGHT_BUFFER="$_ZSUGGESTION_MENU_REQUEST_BUFFER"
      _ZSUGGESTION_NATIVE_INFLIGHT_CURSOR=$_ZSUGGESTION_MENU_REQUEST_CURSOR
      _ZSUGGESTION_NATIVE_INFLIGHT_GENERATION=$_ZSUGGESTION_MENU_GENERATION
      _zsuggestion_native_capture
      # Without a capture to wait for, show whatever was held for it.
      (( _ZSUGGESTION_NATIVE_REQUEST_FD < 0 && ${#_ZSUGGESTION_DAEMON_ACCEPTS} )) &&
        _zsuggestion_menu_publish
    fi
  fi
  if (( ! _ZSUGGESTION_MENU_REQUEST_DIRTY )); then
    if (( _ZSUGGESTION_MENU_REFRESH_TICKS > 0 )); then
      (( _ZSUGGESTION_MENU_REFRESH_TICKS-- ))
      (( _ZSUGGESTION_MENU_REFRESH_TICKS == 0 )) || return 0
      _ZSUGGESTION_MENU_REQUEST_DIRTY=1
    else
      _zsuggestion_menu_idle_stop
      return 0
    fi
  fi

  _ZSUGGESTION_MENU_REQUEST_DIRTY=0
  buffer="$_ZSUGGESTION_MENU_REQUEST_BUFFER"
  cwd="$_ZSUGGESTION_MENU_REQUEST_CWD"
  cursor="$_ZSUGGESTION_MENU_REQUEST_CURSOR"
  # History search lists recent commands before anything is typed.
  if [[ -z "$buffer" ]] && (( ! _ZSUGGESTION_FUZZY_ACTIVE )); then
    return 0
  fi

  _zsuggestion_menu_cancel_query
  _ZSUGGESTION_MENU_INFLIGHT_BUFFER="$buffer"
  _ZSUGGESTION_MENU_INFLIGHT_CURSOR=$cursor
  _ZSUGGESTION_MENU_INFLIGHT_GENERATION=$_ZSUGGESTION_MENU_GENERATION
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    exec {query_fd}< <(command zsuggestion fuzzy \
      --query "$_ZSUGGESTION_FUZZY_QUERY" \
      --scope "$_ZSUGGESTION_FUZZY_SCOPE" \
      --cwd "$cwd" \
      --format zsh-v4 2>/dev/null)
  else
    _zsuggestion_alias_args "$buffer"
    alias_args=("${reply[@]}")
    exec {query_fd}< <(print -rn -- "$buffer" | command zsuggestion complete \
      --stdin \
      --cursor "$cursor" \
      --cwd "$cwd" \
      "${alias_args[@]}" \
      --format zsh-v4 2>/dev/null)
  fi
  _ZSUGGESTION_MENU_REQUEST_FD="$query_fd"
  zle -F "$query_fd" _zsuggestion_menu_request_ready
  _zsuggestion_menu_idle_stop
  return 0
}
