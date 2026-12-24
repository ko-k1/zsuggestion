# Search over history and commands (Space Space) or history only (Ctrl-R).

_zsuggestion_fuzzy_reset() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE && _ZSUGGESTION_FUZZY_KEYTIMEOUT >= 0 )); then
    KEYTIMEOUT=$_ZSUGGESTION_FUZZY_KEYTIMEOUT
  fi
  if (( _ZSUGGESTION_FUZZY_ACTIVE )) && [[ -n "$_ZSUGGESTION_FUZZY_PREVIOUS_KEYMAP" ]]; then
    zle -K "$_ZSUGGESTION_FUZZY_PREVIOUS_KEYMAP" 2>/dev/null
  fi
  _ZSUGGESTION_FUZZY_ACTIVE=0
  _ZSUGGESTION_FUZZY_QUERY=""
  _ZSUGGESTION_FUZZY_KEYTIMEOUT=-1
  _ZSUGGESTION_FUZZY_PREVIOUS_KEYMAP=""
  _ZSUGGESTION_FUZZY_SCOPE=all
  _ZSUGGESTION_FUZZY_ORIGINAL=""
  _ZSUGGESTION_FUZZY_ORIGINAL_CURSOR=0
}

# Usage: _zsuggestion_fuzzy_start SCOPE QUERY. The line becomes the editable
# QUERY; Escape restores the current line.
_zsuggestion_fuzzy_start() {
  _ZSUGGESTION_FUZZY_ORIGINAL="$BUFFER"
  _ZSUGGESTION_FUZZY_ORIGINAL_CURSOR=$CURSOR
  _ZSUGGESTION_FUZZY_KEYTIMEOUT=$KEYTIMEOUT
  _ZSUGGESTION_FUZZY_PREVIOUS_KEYMAP="$KEYMAP"
  KEYTIMEOUT=1
  _ZSUGGESTION_FUZZY_ACTIVE=1
  zle -K zsuggestion-fuzzy
  _ZSUGGESTION_FUZZY_SCOPE="$1"
  _ZSUGGESTION_FUZZY_QUERY="$2"
  _ZSUGGESTION_MENU_INDEX=1
  _ZSUGGESTION_MENU_START=1
  _zsuggestion_fuzzy_refresh
}

_zsuggestion_fuzzy_refresh() {
  _ZSUGGESTION_FUZZY_SETTLED=0
  BUFFER="$_ZSUGGESTION_FUZZY_QUERY"
  CURSOR=${#BUFFER}
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
  _zsuggestion_menu_schedule
  _zsuggestion_menu_render
}

# Pasted text extends the search query. Line breaks become spaces, so a
# multi-line paste can neither leave search nor run anything.
_zsuggestion_fuzzy_paste() {
  local pasted
  zle .bracketed-paste pasted
  pasted="${pasted//[[:cntrl:]]/ }"
  _ZSUGGESTION_FUZZY_QUERY+="${pasted%"${pasted##*[^[:space:]]}"}"
  _zsuggestion_fuzzy_refresh
}

_zsuggestion_fuzzy_execute() {
  if (( ! _ZSUGGESTION_FUZZY_ACTIVE || ! _ZSUGGESTION_MENU_ACTIVE )); then
    zle beep
    return
  fi
  _zsuggestion_menu_accept || return
  zle _zsuggestion-native-enter
}

# Ctrl-R: fuzzy-search shared history in the completion popup, like fzf's
# history widget. The current line seeds the query and Escape restores it.
# Pressing it again moves down the list; from Space Space search it narrows
# the same query to history.
_zsuggestion_history_search() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    if [[ "$_ZSUGGESTION_FUZZY_SCOPE" == history ]]; then
      _zsuggestion_menu_down
    else
      _ZSUGGESTION_FUZZY_SCOPE=history
      _ZSUGGESTION_MENU_INDEX=1
      _ZSUGGESTION_MENU_START=1
      _zsuggestion_fuzzy_refresh
    fi
    return
  fi
  _zsuggestion_menu_clear 1
  POSTDISPLAY=""
  _zsuggestion_fuzzy_start history "$BUFFER"
}
