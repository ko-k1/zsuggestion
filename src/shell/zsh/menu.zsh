# Opens, updates, accepts from, and closes the menu.

_zsuggestion_menu_clear() {
  local preserve_buffer="${1:-0}"
  if (( _ZSUGGESTION_MENU_KEYTIMEOUT >= 0 )); then
    KEYTIMEOUT=$_ZSUGGESTION_MENU_KEYTIMEOUT
    _ZSUGGESTION_MENU_KEYTIMEOUT=-1
  fi
  _zsuggestion_menu_cancel_request
  _ZSUGGESTION_MENU_ACTIVE=0
  _ZSUGGESTION_MENU_INDEX=1
  _ZSUGGESTION_MENU_PICK=""
  _ZSUGGESTION_MENU_START=1
  _ZSUGGESTION_RESTORE_HIGHLIGHTS=0
  _ZSUGGESTION_CAPTURE_FOREIGN_HIGHLIGHTS=0
  _zsuggestion_fuzzy_reset
  _zsuggestion_preview_clear
  (( preserve_buffer )) || _ZSUGGESTION_MENU_BUFFER=""
  _ZSUGGESTION_MENU_ACCEPTS=()
  _ZSUGGESTION_MENU_DISPLAYS=()
  _ZSUGGESTION_MENU_DESCRIPTIONS=()
  _ZSUGGESTION_MENU_KINDS=()
  _ZSUGGESTION_MENU_SOURCES=()
  _ZSUGGESTION_DAEMON_ACCEPTS=()
  _ZSUGGESTION_DAEMON_DISPLAYS=()
  _ZSUGGESTION_DAEMON_DESCRIPTIONS=()
  _ZSUGGESTION_DAEMON_KINDS=()
  _ZSUGGESTION_DAEMON_SOURCES=()
  _ZSUGGESTION_NATIVE_ACCEPTS=()
  _ZSUGGESTION_NATIVE_DISPLAYS=()
  _ZSUGGESTION_NATIVE_DESCRIPTIONS=()
  _ZSUGGESTION_NATIVE_KINDS=()
  if (( _ZSUGGESTION_MENU_OWNS_DISPLAY )); then
    POSTDISPLAY=""
    region_highlight=( "${(@)region_highlight:#*memo=zsuggestion*}" )
    _ZSUGGESTION_MENU_OWNS_DISPLAY=0
  fi
}

_zsuggestion_menu_accept() {
  local accept="${_ZSUGGESTION_MENU_ACCEPTS[$_ZSUGGESTION_MENU_INDEX]}"
  local display="${_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]}"
  local source="${_ZSUGGESTION_MENU_SOURCES[$_ZSUGGESTION_MENU_INDEX]}"
  local kind="${_ZSUGGESTION_MENU_KINDS[$_ZSUGGESTION_MENU_INDEX]}"
  (( CURSOR == ${#BUFFER} )) || return 1
  if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
    # Until new results arrive the rows still answer an earlier query, so
    # accepting one could run a command the query does not match.
    (( _ZSUGGESTION_FUZZY_SETTLED )) || return 1
    _zsuggestion_menu_clear
    BUFFER="$accept"
    [[ "$source" == command && "$BUFFER" != *[[:space:]]* ]] && BUFFER+=" "
    CURSOR=${#BUFFER}
    _ZSUGGESTION_MENU_BUFFER="$BUFFER"
    _zsuggestion_menu_schedule
    return 0
  fi
  LBUFFER+="$accept"
  if [[ ( "$source" == native || "$kind" == file || "$kind" == option ||
          "$kind" == subcommand || "$kind" == value ) &&
        "$BUFFER" == "$display" &&
        "${BUFFER[-1]}" != [@/:=,[:space:]] ]]; then
    LBUFFER+=" "
  fi
  POSTDISPLAY=""
  _zsuggestion_menu_clear
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
  _zsuggestion_menu_schedule
}

_zsuggestion_menu_refresh() {
  local previous_buffer="$_ZSUGGESTION_MENU_BUFFER" delta="" accept
  local index
  local -a accepts displays descriptions kinds sources
  local selected_kind="${_ZSUGGESTION_MENU_KINDS[$_ZSUGGESTION_MENU_INDEX]}"
  if (( _ZSUGGESTION_MENU_ACTIVE )) && [[ "$BUFFER" == "$previous_buffer"* ]]; then
    delta="${BUFFER[${#previous_buffer}+1,-1]}"
    for (( index = 1; index <= ${#_ZSUGGESTION_MENU_DISPLAYS}; index++ )); do
      [[ "${_ZSUGGESTION_MENU_DISPLAYS[$index]}" == "$BUFFER"* ]] || continue
      accept="${_ZSUGGESTION_MENU_ACCEPTS[$index]}"
      if [[ -n "$delta" ]]; then
        [[ "$accept" == "$delta"* ]] || continue
        accept="${accept[${#delta}+1,-1]}"
      fi
      if [[ -z "$accept" ]]; then
        if [[ "${_ZSUGGESTION_MENU_KINDS[$index]}" == file &&
              "${_ZSUGGESTION_MENU_DISPLAYS[$index]}" == "$BUFFER" ]]; then
          accept=" "
        else
          continue
        fi
      fi
      accepts+=("$accept")
      displays+=("${_ZSUGGESTION_MENU_DISPLAYS[$index]}")
      descriptions+=("${_ZSUGGESTION_MENU_DESCRIPTIONS[$index]}")
      kinds+=("${_ZSUGGESTION_MENU_KINDS[$index]}")
      sources+=("${_ZSUGGESTION_MENU_SOURCES[$index]}")
    done
  fi
  # When only history still matches, wait for new results instead of putting it
  # first for a moment, unless the user was already on a history row.
  if (( ${#displays} )) && [[ "$selected_kind" == history || "${kinds[1]}" != history ]]; then
    _ZSUGGESTION_MENU_ACCEPTS=("${accepts[@]}")
    _ZSUGGESTION_MENU_DISPLAYS=("${displays[@]}")
    _ZSUGGESTION_MENU_DESCRIPTIONS=("${descriptions[@]}")
    _ZSUGGESTION_MENU_KINDS=("${kinds[@]}")
    _ZSUGGESTION_MENU_SOURCES=("${sources[@]}")
    _zsuggestion_menu_reselect
    # Keep the current viewport; render re-clamps it around the selection
    # so a refresh never makes the visible window jump.
    _ZSUGGESTION_MENU_BUFFER="$BUFFER"
    _ZSUGGESTION_CAPTURE_FOREIGN_HIGHLIGHTS=1
    _zsuggestion_menu_render
  else
    _zsuggestion_menu_clear
  fi
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
  if [[ -n "$BUFFER" ]] && (( CURSOR == ${#BUFFER} )); then
    _zsuggestion_menu_schedule
  fi
}

_zsuggestion_menu_publish() {
  local index display REPLY
  local -a redraw_hooks apply_hooks
  # Commands, structured, filesystem, and history each get their own
  # candidate budget; native results get a separate budget.
  local limit=$(( __ZSUGGESTION_COMPLETION_MAX_CANDIDATES__ * 4 + __ZSUGGESTION_NATIVE_LIMIT__ ))
  _ZSUGGESTION_MENU_ACCEPTS=()
  _ZSUGGESTION_MENU_DISPLAYS=()
  _ZSUGGESTION_MENU_DESCRIPTIONS=()
  _ZSUGGESTION_MENU_KINDS=()
  _ZSUGGESTION_MENU_SOURCES=()

  for (( index = 1; index <= ${#_ZSUGGESTION_DAEMON_ACCEPTS}; index++ )); do
    display="${_ZSUGGESTION_DAEMON_DISPLAYS[$index]}"
    [[ -n "$display" ]] && (( ! ${_ZSUGGESTION_MENU_DISPLAYS[(Ie)$display]} )) || continue
    _ZSUGGESTION_MENU_ACCEPTS+=("${_ZSUGGESTION_DAEMON_ACCEPTS[$index]}")
    _ZSUGGESTION_MENU_DISPLAYS+=("$display")
    _ZSUGGESTION_MENU_DESCRIPTIONS+=("${_ZSUGGESTION_DAEMON_DESCRIPTIONS[$index]}")
    _ZSUGGESTION_MENU_KINDS+=("${_ZSUGGESTION_DAEMON_KINDS[$index]}")
    _ZSUGGESTION_MENU_SOURCES+=("${_ZSUGGESTION_DAEMON_SOURCES[$index]}")
    (( ${#_ZSUGGESTION_MENU_ACCEPTS} >= limit )) && break
  done

  _zsuggestion_menu_merge_native $limit

  # Search results are already in order of match quality.
  (( _ZSUGGESTION_FUZZY_ACTIVE )) || _zsuggestion_menu_sort
  _zsuggestion_menu_reselect

  _ZSUGGESTION_MENU_RESTORE_INDEX=$_ZSUGGESTION_MENU_INDEX
  zstyle -a zle-line-pre-redraw widgets redraw_hooks
  apply_hooks=( "${(@)redraw_hooks:#*:_zsh_highlight__zle-line-pre-redraw}" )
  if (( ${#apply_hooks} != ${#redraw_hooks} )); then
    zstyle zle-line-pre-redraw widgets "${apply_hooks[@]}"
    {
      zle zsuggestion-menu-apply
    } always {
      zstyle zle-line-pre-redraw widgets "${redraw_hooks[@]}"
    }
  else
    zle zsuggestion-menu-apply
  fi
  region_highlight=( "${_ZSUGGESTION_RENDERED_HIGHLIGHTS[@]}" )
}

_zsuggestion_menu_apply_result() {
  local -a rendered_highlights
  if (( ${#_ZSUGGESTION_MENU_ACCEPTS} == 0 )); then
    _ZSUGGESTION_MENU_ACTIVE=0
    if (( _ZSUGGESTION_MENU_KEYTIMEOUT >= 0 )); then
      KEYTIMEOUT=$_ZSUGGESTION_MENU_KEYTIMEOUT
      _ZSUGGESTION_MENU_KEYTIMEOUT=-1
    fi
    region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
    if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
      _zsuggestion_menu_render
    else
      POSTDISPLAY=""
      zle -R
    fi
    rendered_highlights=( "${region_highlight[@]}" )
    _ZSUGGESTION_RENDERED_HIGHLIGHTS=( "${rendered_highlights[@]}" )
    _ZSUGGESTION_RESTORE_HIGHLIGHTS=1
    zle -R
    region_highlight=( "${rendered_highlights[@]}" )
    return 0
  fi
  _ZSUGGESTION_MENU_ACTIVE=1
  if (( _ZSUGGESTION_MENU_KEYTIMEOUT < 0 )); then
    _ZSUGGESTION_MENU_KEYTIMEOUT=$KEYTIMEOUT
  fi
  (( KEYTIMEOUT > 2 )) && KEYTIMEOUT=2
  _ZSUGGESTION_MENU_INDEX=$_ZSUGGESTION_MENU_RESTORE_INDEX
  (( _ZSUGGESTION_MENU_INDEX > ${#_ZSUGGESTION_MENU_DISPLAYS} )) && _ZSUGGESTION_MENU_INDEX=${#_ZSUGGESTION_MENU_DISPLAYS}
  (( _ZSUGGESTION_MENU_INDEX < 1 )) && _ZSUGGESTION_MENU_INDEX=1
  _ZSUGGESTION_MENU_RESTORE_INDEX=1
  # Async results can land mid-navigation: keep the viewport where the user
  # left it instead of snapping the selection to the top of the window.
  (( _ZSUGGESTION_MENU_INDEX == 1 )) && _ZSUGGESTION_MENU_START=1
  _ZSUGGESTION_MENU_BUFFER="$_ZSUGGESTION_MENU_REQUEST_BUFFER"
  region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
  _zsuggestion_menu_render
  rendered_highlights=( "${region_highlight[@]}" )
  _ZSUGGESTION_RENDERED_HIGHLIGHTS=( "${rendered_highlights[@]}" )
  _ZSUGGESTION_RESTORE_HIGHLIGHTS=1
  zle -R
  region_highlight=( "${rendered_highlights[@]}" )
}

_zsuggestion_menu_line_init() {
  # Ctrl-C skips the line-finish hook. Drop what the cancelled line still has
  # pending first: measuring the prompt waits for input, which lets handlers
  # run, and a late reply would put the old text back on this line.
  _zsuggestion_menu_clear
  _zsuggestion_measure_prompt
  _ZSUGGESTION_FUZZY_ACTIVE=0
  _ZSUGGESTION_FUZZY_QUERY=""
  POSTDISPLAY=""
  _ZSUGGESTION_MENU_BUFFER="$BUFFER"
  _zsuggestion_menu_start_ticker
}

_zsuggestion_menu_line_finish() {
  _ZSUGGESTION_PROMPT_LATE=0
  _zsuggestion_menu_clear
  _zsuggestion_menu_stop_ticker
}

_zsuggestion_menu_pre_redraw() {
  _zsuggestion_strip_late_prompt_reply
  if (( _ZSUGGESTION_CAPTURE_FOREIGN_HIGHLIGHTS )); then
    _ZSUGGESTION_FOREIGN_HIGHLIGHTS=( "${(@)region_highlight:#*memo=zsuggestion*}" )
    _ZSUGGESTION_CAPTURE_FOREIGN_HIGHLIGHTS=0
  elif (( _ZSUGGESTION_MENU_ACTIVE || _ZSUGGESTION_FUZZY_ACTIVE )) &&
       [[ "$BUFFER" == "$_ZSUGGESTION_MENU_BUFFER" ]]; then
    region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
    _ZSUGGESTION_RESTORE_HIGHLIGHTS=0
  elif (( _ZSUGGESTION_RESTORE_HIGHLIGHTS )); then
    region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
    _ZSUGGESTION_RESTORE_HIGHLIGHTS=0
  elif [[ -n "$BUFFER" ]]; then
    _ZSUGGESTION_FOREIGN_HIGHLIGHTS=( "${(@)region_highlight:#*memo=zsuggestion*}" )
  elif [[ -n "$_ZSUGGESTION_MENU_REQUEST_BUFFER" ]]; then
    region_highlight=( "${_ZSUGGESTION_FOREIGN_HIGHLIGHTS[@]}" )
  else
    _ZSUGGESTION_FOREIGN_HIGHLIGHTS=()
  fi
  if [[ "$BUFFER" != "$_ZSUGGESTION_MENU_BUFFER" ]]; then
    _zsuggestion_menu_clear
    _ZSUGGESTION_MENU_BUFFER="$BUFFER"
    [[ -n "$BUFFER" ]] && (( CURSOR == ${#BUFFER} )) && _zsuggestion_menu_schedule
  elif (( CURSOR != ${#BUFFER} )); then
    if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
      _zsuggestion_menu_clear
      _ZSUGGESTION_MENU_BUFFER="$BUFFER"
    else
      _zsuggestion_menu_cancel_request
    fi
  fi
  (( _ZSUGGESTION_MENU_ACTIVE || _ZSUGGESTION_FUZZY_ACTIVE )) && _zsuggestion_menu_render
}
