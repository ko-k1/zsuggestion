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
  local fd="$1" tick
  (( fd == _ZSUGGESTION_MENU_TICK_FD )) || return 0
  if ! IFS= read -r -u "$fd" tick; then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
    _ZSUGGESTION_MENU_TICK_FD=-1
    return 0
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
