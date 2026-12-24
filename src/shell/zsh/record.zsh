# Records finished commands in the shared history.

_zsuggestion_preexec() {
  _ZSUGGESTION_COMMAND="$1"
  _ZSUGGESTION_COMMAND_CWD="$PWD"
  return 0
}

_zsuggestion_precmd() {
  local exit_code=$?
  if [[ -n "$_ZSUGGESTION_COMMAND" ]]; then
    local session_id="${HOST:-unknown}:${TMUX_PANE:-${SSH_TTY:-local}}:$$"
    print -rn -- "$_ZSUGGESTION_COMMAND" | command zsuggestion record \
      --stdin \
      --cwd "$_ZSUGGESTION_COMMAND_CWD" \
      --exit-code "$exit_code" \
      --session "$session_id" >/dev/null 2>&1 &!
    _ZSUGGESTION_COMMAND=""
    _ZSUGGESTION_COMMAND_CWD=""
  fi
  return 0
}
