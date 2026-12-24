# Drives everything that waits: ZLE has no timers, so a background process
# wakes it up while something is pending.

# Besides driving the handlers, the ticker keeps Ctrl-C working. When it
# arrives while a handler runs, or right next to one, ZLE records it but acts
# on it only at the next key, unless a signal ends its wait for input. The
# ticker stays in the shell's process group, so it receives the Ctrl-C too and
# then sends a few SIGCHLD. It must not do so at other times: zsh loses output
# when a signal interrupts it while writing to the terminal. The ticker has to
# outlive every handler for this to work.
#
# Zsh also forgets a Ctrl-C that arrives in an `always` block or at the end of a
# completion widget. So the ticker reports it, and _zsuggestion_menu_tick
# cancels the line if it is still there. Every line has a ticker of its own, so
# that the report of a Ctrl-C that did work never reaches the next line.
#
# With $1, the ticker starts by sending that many SIGCHLD.
_zsuggestion_menu_start_ticker() {
  (( _ZSUGGESTION_MENU_TICK_FD >= 0 )) && return 0
  setopt localoptions nomonitor
  local fd
  exec {fd}< <(
    local wakes=${1:-0} interrupted=0 message
    trap 'wakes=10 interrupted=1' INT
    while
      if (( _ZSUGGESTION_HAS_ZSELECT )); then
        zselect -t 3 || true
      else
        sleep 0.03 || (( wakes ))
      fi
    do
      message=tick
      (( interrupted )) && interrupted=0 message=interrupt
      print -r -- "$message" || exit
      (( wakes > 0 && wakes-- )) && kill -CHLD $$
    done
  )
  _ZSUGGESTION_MENU_TICK_FD="$fd"
  _ZSUGGESTION_MENU_IDLE_TICKS=0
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

# Cancels the line for a Ctrl-C that Zsh forgot, unless it meant something else.
# This is a widget, so that WIDGET is the one that waits for keys, if any.
_zsuggestion_menu_interrupted() {
  # Ctrl-C only leaves the prompts of these widgets.
  [[ "$WIDGET" == (*incremental*|vi-history-search-*|execute-*named-cmd|where-is) ]] && return 0
  # A trap for it decides whether the line stays, and has already run.
  # In a subshell, trap would leave out some traps, so let it write to a file.
  () { trap >| "$1"; [[ "$(<"$1")" == *INT* ]] } =(:) && return 0
  _zsuggestion_menu_stop_ticker
  _zsuggestion_menu_start_ticker 10
  zle .send-break
}

# Whether something still needs the ticker.
_zsuggestion_menu_pending() {
  [[ -n "$_ZSUGGESTION_PREVIEW_PATH" || -n "$_ZSUGGESTION_PREVIEW_COMMAND" ]] && return 0
  (( _ZSUGGESTION_NATIVE_REQUEST_FD >= 0 || _ZSUGGESTION_MENU_REQUEST_FD >= 0 )) && return 0
  (( ! _ZSUGGESTION_NATIVE_REQUESTED )) && [[ -n "$_ZSUGGESTION_MENU_REQUEST_BUFFER" ]] && return 0
  (( _ZSUGGESTION_MENU_REQUEST_DIRTY || _ZSUGGESTION_MENU_REFRESH_TICKS > 0 ))
}

# Call at every tick. Stops the ticker when nothing has needed it for three
# ticks: right after a Ctrl-C, its report is still on the way.
_zsuggestion_menu_idle_stop() {
  local message
  (( _ZSUGGESTION_MENU_TICK_FD >= 0 )) || return 0
  if _zsuggestion_menu_pending; then
    _ZSUGGESTION_MENU_IDLE_TICKS=0
    return 0
  fi
  # Ticks that added up while the shell was busy say nothing about the time
  # since then, and a report may wait behind them.
  while IFS= read -r -t 0 -u "$_ZSUGGESTION_MENU_TICK_FD" message; do
    [[ "$message" == interrupt ]] || continue
    zle zsuggestion-menu-interrupted
    return
  done
  (( ++_ZSUGGESTION_MENU_IDLE_TICKS < 3 )) || _zsuggestion_menu_stop_ticker
}

_zsuggestion_menu_tick() {
  local fd="$1" tick
  (( fd == _ZSUGGESTION_MENU_TICK_FD )) || return 0
  if ! IFS= read -r -u "$fd" tick; then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
    _ZSUGGESTION_MENU_TICK_FD=-1
    return 0
  fi
  if [[ "$tick" == interrupt ]]; then
    zle zsuggestion-menu-interrupted
    return
  fi
  (( _ZSUGGESTION_IN_NATIVE_COMPLETION )) && return 0
  _zsuggestion_preview_tick
  _zsuggestion_native_tick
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
  _zsuggestion_menu_send_request
  return 0
}
