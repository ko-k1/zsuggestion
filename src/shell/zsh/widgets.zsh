# What each key does while the menu is open, and otherwise.

_zsuggestion_self_insert() {
  if (( _ZSUGGESTION_IN_BRACKETED_PASTE )); then
    zle _zsuggestion-native-self-insert
    return
  fi
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    _ZSUGGESTION_FUZZY_QUERY+="$KEYS"
    _zsuggestion_fuzzy_refresh
    return
  fi
  zle _zsuggestion-native-self-insert
  _zsuggestion_menu_refresh
}

# zsh-autosuggestions style: Right, End, Ctrl-F, and Ctrl-E accept the ghost
# text of the highlighted row; Alt-F and Ctrl-Right accept its next word.
# Elsewhere each key keeps the widget it had before zsuggestion loaded.
_zsuggestion_ghost_text() {
  REPLY=""
  (( _ZSUGGESTION_MENU_ACTIVE && ! _ZSUGGESTION_FUZZY_ACTIVE && CURSOR == ${#BUFFER} )) || return 1
  REPLY="${POSTDISPLAY%%$'\n'*}"
  [[ -n "$REPLY" ]]
}

_zsuggestion_accept_ghost() {
  if _zsuggestion_ghost_text; then
    _zsuggestion_menu_accept
    return
  fi
  _zsuggestion_accept_fallback .forward-char
}

_zsuggestion_accept_ghost_word() {
  local ghost word
  if _zsuggestion_ghost_text; then
    ghost="$REPLY"
    word="${ghost%%[^[:space:]]*}"
    ghost="${ghost[${#word}+1,-1]}"
    word+="${ghost%%[[:space:]]*}"
    if [[ -n "$word" ]]; then
      LBUFFER+="$word"
      _zsuggestion_menu_refresh
      return
    fi
  fi
  _zsuggestion_accept_fallback .forward-word
}

_zsuggestion_space() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    _ZSUGGESTION_FUZZY_QUERY+=" "
    _zsuggestion_fuzzy_refresh
    return
  fi
  # Only at the start of a new command: inside one, or while indenting a
  # continuation line, a double space is ordinary text.
  if [[ "$CONTEXT" == start && "$BUFFER" == " " ]] && (( CURSOR == 1 )); then
    BUFFER=""
    _zsuggestion_fuzzy_start all ""
    return
  fi
  zle _zsuggestion-native-space
  _zsuggestion_menu_refresh
}

_zsuggestion_backward_delete() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    if [[ -n "$_ZSUGGESTION_FUZZY_QUERY" ]]; then
      _ZSUGGESTION_FUZZY_QUERY="${_ZSUGGESTION_FUZZY_QUERY[1,-2]}"
      _zsuggestion_fuzzy_refresh
    elif [[ "$_ZSUGGESTION_FUZZY_SCOPE" == history ]]; then
      zle beep
    else
      _zsuggestion_menu_clear
      zle _zsuggestion-native-backward-delete
      _zsuggestion_menu_refresh
    fi
    return
  fi
  zle _zsuggestion-native-backward-delete
  _zsuggestion_menu_refresh
}

_zsuggestion_bracketed_paste() {
  _zsuggestion_menu_clear 1
  POSTDISPLAY=""
  _ZSUGGESTION_IN_BRACKETED_PASTE=1
  {
    zle _zsuggestion-native-bracketed-paste
  } always {
    _ZSUGGESTION_IN_BRACKETED_PASTE=0
  }
  _zsuggestion_menu_refresh
}

_zsuggestion_interrupt() {
  _zsuggestion_menu_clear 1
  POSTDISPLAY=""
  _ZSUGGESTION_FUZZY_ACTIVE=0
  _ZSUGGESTION_FUZZY_QUERY=""
  _ZSUGGESTION_MENU_REQUEST_BUFFER=""
  zle _zsuggestion-native-interrupt
}

_zsuggestion_tab() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    if (( _ZSUGGESTION_MENU_ACTIVE )); then
      _zsuggestion_menu_accept
    else
      zle beep
    fi
    return
  fi
  if (( _ZSUGGESTION_MENU_ACTIVE && CURSOR == ${#BUFFER} )); then
    _zsuggestion_menu_accept
    return
  fi
  _zsuggestion_menu_clear
  POSTDISPLAY=""
  _zsuggestion_call_native_completion _zsuggestion-native-tab
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
}

_zsuggestion_shift_tab() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    (( _ZSUGGESTION_MENU_INDEX > 1 )) && (( _ZSUGGESTION_MENU_INDEX-- ))
    _zsuggestion_menu_pick
    _zsuggestion_menu_render
    zle -R
    return
  fi
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    zle beep
    return
  fi
  _zsuggestion_menu_clear
  POSTDISPLAY=""
  _zsuggestion_call_native_completion _zsuggestion-native-shift-tab
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
}

_zsuggestion_complete() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE && ! _ZSUGGESTION_MENU_ACTIVE )); then
    zle beep
    return
  fi
  if (( _ZSUGGESTION_MENU_ACTIVE && CURSOR == ${#BUFFER} )); then
    _zsuggestion_menu_accept
  elif (( CURSOR == ${#BUFFER} )) && _zsuggestion_menu_query; then
    _zsuggestion_menu_accept
  else
    (( _ZSUGGESTION_MENU_ACTIVE )) && _zsuggestion_menu_clear 1
    _zsuggestion_call_native_completion _zsuggestion-native-trigger
  fi
}

_zsuggestion_menu_down() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    (( _ZSUGGESTION_MENU_INDEX < ${#_ZSUGGESTION_MENU_ACCEPTS} )) && (( _ZSUGGESTION_MENU_INDEX++ ))
    _zsuggestion_menu_pick
    _zsuggestion_menu_render
    zle -R
  elif (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    zle beep
  else
    zle _zsuggestion-native-down
    _zsuggestion_menu_refresh
  fi
}

_zsuggestion_menu_up() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    (( _ZSUGGESTION_MENU_INDEX > 1 )) && (( _ZSUGGESTION_MENU_INDEX-- ))
    _zsuggestion_menu_pick
    _zsuggestion_menu_render
    zle -R
  elif (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    zle beep
  else
    zle _zsuggestion-native-up
    _zsuggestion_menu_refresh
  fi
}

_zsuggestion_escape() {
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    local original="$_ZSUGGESTION_FUZZY_ORIGINAL"
    local original_cursor=$_ZSUGGESTION_FUZZY_ORIGINAL_CURSOR
    _zsuggestion_menu_clear
    BUFFER="$original"
    CURSOR=$original_cursor
    _ZSUGGESTION_MENU_BUFFER="$BUFFER"
    [[ "$BUFFER" == *[![:space:]]* ]] && (( CURSOR == ${#BUFFER} )) &&
      _zsuggestion_menu_schedule
    region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
    zle -R
    return
  fi
  if (( _ZSUGGESTION_MENU_ACTIVE || _ZSUGGESTION_MENU_OWNS_DISPLAY )); then
    _zsuggestion_menu_clear 1
    POSTDISPLAY=""
    region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
    zle -R
    return
  fi
  zle _zsuggestion-native-escape
}

_zsuggestion_history_move() {
  local native_widget="$1"
  _zsuggestion_menu_clear 1
  POSTDISPLAY=""
  zle "$native_widget"
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
  zle -R
}

_zsuggestion_history_up() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    zle zsuggestion-menu-up
    return
  fi
  _zsuggestion_history_move _zsuggestion-native-history-up
}

_zsuggestion_history_up_application() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    zle zsuggestion-menu-up
    return
  fi
  _zsuggestion_history_move _zsuggestion-native-history-up-application
}

_zsuggestion_history_down() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    zle zsuggestion-menu-down
    return
  fi
  _zsuggestion_history_move _zsuggestion-native-history-down
}

_zsuggestion_history_down_application() {
  if (( _ZSUGGESTION_MENU_ACTIVE )); then
    zle zsuggestion-menu-down
    return
  fi
  _zsuggestion_history_move _zsuggestion-native-history-down-application
}
