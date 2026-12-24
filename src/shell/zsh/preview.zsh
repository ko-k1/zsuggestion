# Previews of the selected file or listing on wide terminals.

_zsuggestion_preview_cancel() {
  local fd="$_ZSUGGESTION_PREVIEW_FD"
  if (( fd >= 0 )); then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
  fi
  (( _ZSUGGESTION_PREVIEW_PID > 0 )) && kill "$_ZSUGGESTION_PREVIEW_PID" 2>/dev/null
  _ZSUGGESTION_PREVIEW_FD=-1
  _ZSUGGESTION_PREVIEW_PID=-1
  _ZSUGGESTION_PREVIEW_TICKS=0
}

_zsuggestion_preview_clear() {
  _zsuggestion_preview_cancel
  _ZSUGGESTION_PREVIEW_TARGET=""
  _ZSUGGESTION_PREVIEW_PATH=""
  _ZSUGGESTION_PREVIEW_COMMAND=""
  _ZSUGGESTION_PREVIEW_LINES=()
  _ZSUGGESTION_PREVIEW_STYLES=()
}

_zsuggestion_preview_consider() {
  local display source target path command_name alias_command
  local -a display_words
  if (( ${COLUMNS:-80} < 100 || ! _ZSUGGESTION_MENU_ACTIVE )); then
    _zsuggestion_preview_clear
    return
  fi
  display="${_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]}"
  source="${_ZSUGGESTION_MENU_SOURCES[$_ZSUGGESTION_MENU_INDEX]}"
  target="${source}:${display}"
  [[ "$target" == "$_ZSUGGESTION_PREVIEW_TARGET" ]] && return
  _zsuggestion_preview_clear
  _ZSUGGESTION_PREVIEW_TARGET="$target"
  command_name="${${display%%[[:space:]]*}:t}"
  alias_command="${aliases[ls]:-}"
  if [[ "$command_name" == ls &&
        ( "$alias_command" == eza || "$alias_command" == "eza "* ) ]]; then
    _ZSUGGESTION_PREVIEW_COMMAND="${alias_command}${display#$command_name}"
  elif [[ "$command_name" == ls || "$command_name" == gls || "$command_name" == eza ]]; then
    _ZSUGGESTION_PREVIEW_COMMAND="$display"
  elif [[ "$source" == native || "$source" == filesystem ]]; then
    display_words=("${(z)display}")
    path="${(Q)display_words[-1]}"
    [[ -n "$path" ]] || return
    [[ "$path" == "~/"* ]] && path="$HOME/${path#\~/}"
    _ZSUGGESTION_PREVIEW_PATH="$path"
    _zsuggestion_menu_start_ticker
  fi
}

# Starts the preview that is wanted once the selection rests for a moment, and
# gives up on one that takes too long.
_zsuggestion_preview_tick() {
  [[ -n "$_ZSUGGESTION_PREVIEW_PATH" || -n "$_ZSUGGESTION_PREVIEW_COMMAND" ]] || return 0
  (( _ZSUGGESTION_PREVIEW_TICKS++ ))
  if (( _ZSUGGESTION_PREVIEW_FD < 0 && _ZSUGGESTION_PREVIEW_TICKS >= 2 )); then
    local fd target="$_ZSUGGESTION_PREVIEW_TARGET"
    # Emit everything at once: the handler reads to EOF, so output that
    # trickled in would block ZLE until the preview command finished.
    exec {fd}< <(
      local output
      if [[ -n "$_ZSUGGESTION_PREVIEW_COMMAND" ]]; then
        output="$(command zsuggestion preview-command \
          --line "$_ZSUGGESTION_PREVIEW_COMMAND" \
          --cwd "$PWD" 2>/dev/null)"
      else
        output="$(command zsuggestion preview-file \
          --path "$_ZSUGGESTION_PREVIEW_PATH" \
          --cwd "$PWD" 2>/dev/null)"
      fi
      print -rn -- "$target"$'\0'"$output"
    )
    _ZSUGGESTION_PREVIEW_FD="$fd"
    _ZSUGGESTION_PREVIEW_PID=$!
    _ZSUGGESTION_PREVIEW_TICKS=0
    zle -F "$fd" _zsuggestion_preview_ready
  elif (( _ZSUGGESTION_PREVIEW_FD >= 0 && _ZSUGGESTION_PREVIEW_TICKS > 34 )); then
    _zsuggestion_preview_cancel
    _ZSUGGESTION_PREVIEW_PATH=""
    _ZSUGGESTION_PREVIEW_COMMAND=""
    _ZSUGGESTION_PREVIEW_LINES=("Preview timed out")
    _ZSUGGESTION_PREVIEW_STYLES=("")
    zle -R
  fi
}

_zsuggestion_preview_ready() {
  local fd="$1" line style response_target
  local styled=$(( ${#_ZSUGGESTION_PREVIEW_COMMAND} > 0 ))
  local -a lines styles
  # Stale fd: whoever replaced it already unregistered and closed it. zle can
  # still dispatch it in the same poll round, and the number may be reused.
  (( fd == _ZSUGGESTION_PREVIEW_FD )) || return 0
  zle -F "$fd"
  if ! IFS= read -r -u "$fd" -d '' response_target ||
     [[ "$response_target" != "$_ZSUGGESTION_PREVIEW_TARGET" ]]; then
    exec {fd}<&-
    _ZSUGGESTION_PREVIEW_FD=-1
    _ZSUGGESTION_PREVIEW_PID=-1
    _ZSUGGESTION_PREVIEW_TICKS=0
    return 0
  fi
  if (( styled )); then
    while IFS= read -r -u "$fd" -d '' line &&
          IFS= read -r -u "$fd" -d '' style; do
      lines+=("$line")
      styles+=("$style")
      (( ${#lines} >= 8 )) && break
    done
  else
    while IFS= read -r -u "$fd" -d '' line; do
      lines+=("$line")
      # The first line only describes the file.
      (( ${#lines} == 1 )) && styles+=("0:${#line}:fg=__ZSUGGESTION_UI_MUTED__") || styles+=("")
      (( ${#lines} >= 8 )) && break
    done
  fi
  exec {fd}<&-
  _ZSUGGESTION_PREVIEW_FD=-1
  _ZSUGGESTION_PREVIEW_PID=-1
  _ZSUGGESTION_PREVIEW_TICKS=0
  _ZSUGGESTION_PREVIEW_PATH=""
  _ZSUGGESTION_PREVIEW_COMMAND=""
  if (( ${#lines} )); then
    _ZSUGGESTION_PREVIEW_LINES=("${lines[@]}")
    _ZSUGGESTION_PREVIEW_STYLES=("${styles[@]}")
  else
    _ZSUGGESTION_PREVIEW_LINES=("Preview unavailable")
    _ZSUGGESTION_PREVIEW_STYLES=("")
  fi
  _zsuggestion_menu_publish
}
