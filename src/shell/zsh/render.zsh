# Draws the menu below the edited line.

_zsuggestion_menu_render() {
  local index display description kind icon row line_start ghost=""
  local ellipsis="…"
  local history_icon="↺" command_icon="❯" native_icon="⇥"
  local fuzzy_ghost_prefix="  → "
  local file_icon="·" directory_icon="▸" option_icon="-" subcommand_icon="›" value_icon="="
  if (( ! _ZSUGGESTION_UTF8_UI )); then
    ellipsis="~"
    history_icon="H"
    command_icon="$"
    native_icon="T"
    file_icon="F"
    directory_icon="D"
    option_icon="O"
    subcommand_icon="S"
    value_icon="V"
    fuzzy_ghost_prefix="  -> "
  fi
  local input="${BUFFER:-$_ZSUGGESTION_MENU_REQUEST_BUFFER}"
  local cursor_position=$CURSOR
  if [[ -z "$BUFFER" && -n "$_ZSUGGESTION_MENU_REQUEST_BUFFER" ]]; then
    cursor_position=$_ZSUGGESTION_MENU_REQUEST_CURSOR
  fi
  local total=${#_ZSUGGESTION_MENU_DISPLAYS}
  local selected="$_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]"
  if (( cursor_position == ${#input} )); then
    if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
      [[ -n "$selected" ]] && ghost="${fuzzy_ghost_prefix}${selected}"
    elif [[ -n "$input" && "$selected" == "$input"* ]]; then
      ghost="${selected[${#input}+1,-1]}"
    fi
  fi
  region_highlight=( "${(@)region_highlight:#*memo=zsuggestion*}" )
  POSTDISPLAY="$ghost"
  local buffer_end=${#input}
  if (( _ZSUGGESTION_FUZZY_ACTIVE && ${#_ZSUGGESTION_FUZZY_QUERY} )); then
    region_highlight+=("0 $buffer_end fg=__ZSUGGESTION_UI_ACCENT__,bold memo=zsuggestion")
  fi
  if [[ -n "$ghost" ]]; then
    region_highlight+=("$buffer_end $(( buffer_end + ${#ghost} )) fg=__ZSUGGESTION_UI_GHOST__ memo=zsuggestion")
  fi
  local box_width=$(( ${COLUMNS:-80} - 2 ))
  (( box_width > __ZSUGGESTION_UI_MENU_WIDTH__ )) && box_width=__ZSUGGESTION_UI_MENU_WIDTH__
  if (( box_width < 40 )); then
    _zsuggestion_preview_clear
    local compact_width=$(( ${COLUMNS:-80} - 1 ))
    if (( total > 0 && compact_width >= 8 )); then
      _zsuggestion_anchor "$input" "$cursor_position"
      local compact_head="$_ZSUGGESTION_ANCHOR_HEAD" compact_typed="$input"
      local compact_padding compact_display="$selected" compact_completion=""
      if [[ -n "$compact_head" && "$compact_display" == "$compact_head"* ]]; then
        compact_display="${compact_display[${#compact_head}+1,-1]}"
        compact_typed="${input[${#compact_head}+1,$cursor_position]}"
      fi
      # Start under the edited word; move left only as far as the row needs.
      local compact_indent=$(( REPLY - 3 ))
      local compact_max_indent=$(( ${COLUMNS:-80} - 1 - 3 - ${(m)#compact_display} ))
      (( compact_indent > compact_max_indent )) && compact_indent=$compact_max_indent
      (( compact_indent < 0 )) && compact_indent=0
      compact_width=$(( ${COLUMNS:-80} - 1 - compact_indent ))
      printf -v compact_padding '%*s' "$compact_indent" ""
      if (( ${#compact_display} > compact_width - 3 )); then
        if (( ! _ZSUGGESTION_FUZZY_ACTIVE )) && [[ "$compact_display" == "$compact_typed"* ]]; then
          compact_completion="${compact_display[${#compact_typed}+1,-1]}"
        fi
        if [[ -n "$compact_completion" ]] &&
           (( ${#compact_completion} <= compact_width - 5 )); then
          compact_display="${ellipsis} ${compact_completion}"
        else
          local compact_tail_width=$(( compact_width - 3 - ${#ellipsis} ))
          local compact_tail_start=$(( ${#compact_display} - compact_tail_width + 1 ))
          compact_display="${ellipsis}${compact_display[$compact_tail_start,-1]}"
        fi
      fi
      kind="$_ZSUGGESTION_MENU_KINDS[$_ZSUGGESTION_MENU_INDEX]"
      case "$kind" in
        history) icon="$history_icon" ;;
        command) icon="$command_icon" ;;
        native) icon="$native_icon" ;;
        file) icon="$file_icon" ;;
        directory) icon="$directory_icon" ;;
        option) icon="$option_icon" ;;
        subcommand) icon="$subcommand_icon" ;;
        value) icon="$value_icon" ;;
        *) icon="." ;;
      esac
      row=" ${icon} ${compact_display}"
      (( ${#row} < compact_width )) && row+=" "
      local compact_start=$(( ${#input} + ${#POSTDISPLAY} + 1 + compact_indent ))
      POSTDISPLAY+=$'\n'"${compact_padding}${row}"
      region_highlight+=("$compact_start $(( compact_start + ${#row} )) bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,fg=__ZSUGGESTION_UI_SELECTED_TEXT__ memo=zsuggestion")
    fi
    _ZSUGGESTION_MENU_OWNS_DISPLAY=1
    return 0
  fi

  if (( total == 0 )); then
    region_highlight=( "${(@)region_highlight:#*memo=zsuggestion*}" )
    POSTDISPLAY=""
    if (( _ZSUGGESTION_FUZZY_ACTIVE && ${#_ZSUGGESTION_FUZZY_QUERY} )); then
      region_highlight+=("0 ${#input} fg=__ZSUGGESTION_UI_ACCENT__,bold memo=zsuggestion")
    fi
    # Keep Ctrl-R search visible while nothing matches.
    if (( _ZSUGGESTION_FUZZY_ACTIVE )) && [[ "$_ZSUGGESTION_FUZZY_SCOPE" == history ]]; then
      POSTDISPLAY="  ${history_icon} no history matches"
      region_highlight+=("${#input} $(( ${#input} + ${#POSTDISPLAY} )) fg=__ZSUGGESTION_UI_MUTED__ memo=zsuggestion")
    fi
    _ZSUGGESTION_MENU_OWNS_DISPLAY=1
    return 0
  fi
  local window_size=$total
  (( window_size > __ZSUGGESTION_UI_MAX_VISIBLE__ )) && window_size=__ZSUGGESTION_UI_MAX_VISIBLE__
  local max_start=$(( total - window_size + 1 ))
  if (( window_size > 2 )); then
    (( _ZSUGGESTION_MENU_INDEX <= _ZSUGGESTION_MENU_START && _ZSUGGESTION_MENU_START > 1 )) && \
      _ZSUGGESTION_MENU_START=$(( _ZSUGGESTION_MENU_INDEX - 1 ))
    (( _ZSUGGESTION_MENU_INDEX >= _ZSUGGESTION_MENU_START + window_size - 1 )) && \
      _ZSUGGESTION_MENU_START=$(( _ZSUGGESTION_MENU_INDEX - window_size + 2 ))
  else
    (( _ZSUGGESTION_MENU_INDEX < _ZSUGGESTION_MENU_START )) && _ZSUGGESTION_MENU_START=$_ZSUGGESTION_MENU_INDEX
    (( _ZSUGGESTION_MENU_INDEX >= _ZSUGGESTION_MENU_START + window_size )) && \
      _ZSUGGESTION_MENU_START=$(( _ZSUGGESTION_MENU_INDEX - window_size + 1 ))
  fi
  (( _ZSUGGESTION_MENU_START > max_start )) && _ZSUGGESTION_MENU_START=$max_start
  (( _ZSUGGESTION_MENU_START < 1 )) && _ZSUGGESTION_MENU_START=1
  local end=$(( _ZSUGGESTION_MENU_START + window_size - 1 ))

  # Like an IDE completion popup: rows show the word being completed, the
  # popup starts under that word, and its width fits the content. History is
  # the bottom tier: its often long rows only use the room that the other
  # rows and their descriptions leave.
  _zsuggestion_anchor "$input" "$cursor_position"
  local anchor_column=$REPLY anchor_head="$_ZSUGGESTION_ANCHOR_HEAD"
  local anchor_word="${input[${#anchor_head}+1,$cursor_position]}"
  # Leave out placeholders that only repeat what the icon of the row says.
  local -a descriptions
  descriptions=("${(@)_ZSUGGESTION_MENU_DESCRIPTIONS/#%(Directory|File|System command)/}")
  local shown max_title=0 max_history=0 max_description=0
  for (( index = 1; index <= total; index++ )); do
    shown="$_ZSUGGESTION_MENU_DISPLAYS[$index]"
    [[ -n "$anchor_head" && "$shown" == "$anchor_head"* ]] && shown="${shown[${#anchor_head}+1,-1]}"
    description="$descriptions[$index]"
    if (( ! _ZSUGGESTION_FUZZY_ACTIVE )) && [[ "$_ZSUGGESTION_MENU_KINDS[$index]" == history ]]; then
      shown+="$description"
      (( ${(m)#shown} > max_history )) && max_history=${(m)#shown}
    elif (( ${(m)#shown} > max_title )); then
      max_title=${(m)#shown}
    fi
    (( ${(m)#description} > max_description )) && max_description=${(m)#description}
  done
  # A row is " icon title  description ", then the scrollbar when rows are
  # hidden. Without descriptions, their column and the gap before it go.
  local has_scrollbar=$(( total > window_size ))
  local gap_width=$(( max_description > 0 ? 2 : 0 ))
  local text_width=$(( box_width - 4 - gap_width - has_scrollbar ))
  local title_width=$max_title description_width=$max_description
  if (( title_width + description_width > text_width )); then
    description_width=$(( text_width - title_width ))
    (( description_width < 12 )) && description_width=12
    (( description_width > max_description )) && description_width=$max_description
    title_width=$(( text_width - description_width ))
  fi
  local spare_width=$(( text_width - title_width - description_width ))
  local history_missing=$(( max_history - title_width - description_width ))
  (( history_missing > spare_width )) && history_missing=$spare_width
  (( history_missing > 0 )) && (( title_width += history_missing ))
  local min_text_width=$(( 16 - gap_width - has_scrollbar ))
  (( title_width + description_width < min_text_width )) &&
    title_width=$(( min_text_width - description_width ))
  box_width=$(( title_width + description_width + 4 + gap_width + has_scrollbar ))
  # Half a column wide, so it stays apart from the background of the selected
  # row next to it.
  local thumb="▐"
  (( _ZSUGGESTION_UTF8_UI )) || thumb="|"
  local thumb_size=0 thumb_pos=0
  if (( has_scrollbar )); then
    thumb_size=$(( window_size * window_size / total ))
    (( thumb_size < 1 )) && thumb_size=1
    thumb_pos=$(( (_ZSUGGESTION_MENU_START - 1) * (window_size - thumb_size) / (total - window_size) ))
  fi

  # Rows start with a space, an icon, and a space, so shift left by three
  # columns to put candidate text exactly under the edited word.
  local indent=$(( anchor_column - 3 ))
  local max_indent=$(( ${COLUMNS:-80} - box_width - 1 ))
  (( indent > max_indent )) && indent=$max_indent
  (( indent < 0 )) && indent=0
  local padding
  printf -v padding '%*s' "$indent" ""

  _zsuggestion_preview_consider

  for (( index = _ZSUGGESTION_MENU_START; index <= end; index++ )); do
    display="$_ZSUGGESTION_MENU_DISPLAYS[$index]"
    local display_truncated=0 completion_tail="" typed_part="$input"
    if [[ -n "$anchor_head" && "$display" == "$anchor_head"* ]]; then
      display="${display[${#anchor_head}+1,-1]}"
      typed_part="$anchor_word"
    fi
    description="$descriptions[$index]"
    kind="$_ZSUGGESTION_MENU_KINDS[$index]"
    local row_title_width=$title_width row_description_width=$description_width
    # A long history row also uses the blank part of its description column.
    if [[ "$kind" == history ]] &&
       (( ! _ZSUGGESTION_FUZZY_ACTIVE && ${#display} > title_width &&
          ${#description} < description_width )); then
      row_description_width=${#description}
      (( row_title_width += description_width - row_description_width ))
    fi
    if (( ${#display} > row_title_width )); then
      display_truncated=1
      if (( ! _ZSUGGESTION_FUZZY_ACTIVE )) && [[ "$display" == "$typed_part"* ]]; then
        completion_tail="${display[${#typed_part}+1,-1]}"
      fi
      if [[ -n "$completion_tail" ]] && (( ${#completion_tail} <= row_title_width - 2 )); then
        display="${ellipsis} ${completion_tail}"
      else
        local tail_width=$(( row_title_width - ${#ellipsis} ))
        local tail_start=$(( ${#display} - tail_width + 1 ))
        display="${ellipsis}${display[$tail_start,-1]}"
      fi
    fi
    if (( ${#description} > row_description_width )); then
      description="${description[1,$(( row_description_width - 1 ))]}${ellipsis}"
    fi
    case "$kind" in
      history) icon="$history_icon" ;;
      command) icon="$command_icon" ;;
      native) icon="$native_icon" ;;
      file) icon="$file_icon" ;;
      directory) icon="$directory_icon" ;;
      option) icon="$option_icon" ;;
      subcommand) icon="$subcommand_icon" ;;
      value) icon="$value_icon" ;;
      *) icon="." ;;
    esac
    printf -v row ' %s %-*s%*s%-*s ' \
      "$icon" "$row_title_width" "$display" "$gap_width" "" \
      "$row_description_width" "$description"

    line_start=$(( ${#input} + ${#POSTDISPLAY} + 1 + indent ))
    POSTDISPLAY+=$'\n'"${padding}${row}"
    local row_end=$(( line_start + ${#row} )) title_start=$(( line_start + 3 ))
    local match_style="fg=__ZSUGGESTION_UI_SELECTED_TEXT__,bold"
    local description_style="fg=__ZSUGGESTION_UI_MUTED__"
    if (( index == _ZSUGGESTION_MENU_INDEX )); then
      match_style="bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,${match_style}"
      description_style="bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,fg=__ZSUGGESTION_UI_SELECTED_SOURCE__"
      region_highlight+=("$line_start $row_end bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,fg=__ZSUGGESTION_UI_SELECTED_TEXT__ memo=zsuggestion")
    else
      region_highlight+=("$line_start $title_start fg=__ZSUGGESTION_UI_MUTED__ memo=zsuggestion")
      region_highlight+=("$title_start $row_end fg=__ZSUGGESTION_UI_TEXT__ memo=zsuggestion")
    fi

    local match_length=0
    (( ! _ZSUGGESTION_FUZZY_ACTIVE && ! display_truncated )) && match_length=${#typed_part}
    (( match_length > row_title_width )) && match_length=$row_title_width
    (( match_length > 0 )) &&
      region_highlight+=("$title_start $(( title_start + match_length )) $match_style memo=zsuggestion")
    if [[ -n "$description" ]]; then
      local description_start=$(( title_start + row_title_width + gap_width ))
      region_highlight+=("$description_start $(( description_start + ${#description} )) $description_style memo=zsuggestion")
    fi

    if (( has_scrollbar )); then
      local row_offset=$(( index - _ZSUGGESTION_MENU_START ))
      if (( row_offset >= thumb_pos && row_offset < thumb_pos + thumb_size )); then
        POSTDISPLAY+="$thumb"
        region_highlight+=("$row_end $(( row_end + 1 )) fg=__ZSUGGESTION_UI_MUTED__ memo=zsuggestion")
      fi
    fi
  done

  # Wide terminals show a preview below the rows: the start of a file, a
  # directory listing, or a command description that its row cuts off.
  local -a preview_lines
  if (( ${#_ZSUGGESTION_PREVIEW_LINES} )); then
    [[ "${_ZSUGGESTION_PREVIEW_LINES[1]}" == ("Preview unavailable"|"Preview timed out") ]] ||
      preview_lines=("${_ZSUGGESTION_PREVIEW_LINES[@]}")
  elif [[ "${_ZSUGGESTION_MENU_SOURCES[$_ZSUGGESTION_MENU_INDEX]}" == command ]]; then
    description="$descriptions[$_ZSUGGESTION_MENU_INDEX]"
    (( ${#description} > description_width )) && preview_lines=("$description")
  fi
  # Line up with the candidate text, after the icons.
  printf -v padding '%*s' "$(( indent + 3 ))" ""
  local preview_width=$(( ${COLUMNS:-80} - indent - 4 ))
  (( preview_width > 96 )) && preview_width=96
  if (( ${COLUMNS:-80} >= 100 && preview_width >= 40 && ${#preview_lines} )); then
    local preview_line preview_style style_span style_start style_end style_value style_rest
    POSTDISPLAY+=$'\n'
    for (( index = 1; index <= ${#preview_lines} && index <= 8; index++ )); do
      preview_line="${preview_lines[$index]}"
      (( ${#preview_line} > preview_width )) && \
        preview_line="${preview_line[1,$(( preview_width - 1 ))]}${ellipsis}"
      line_start=$(( ${#input} + ${#POSTDISPLAY} + 1 + indent + 3 ))
      POSTDISPLAY+=$'\n'"${padding}${preview_line}"
      region_highlight+=("$line_start $(( line_start + ${#preview_line} )) fg=__ZSUGGESTION_UI_TEXT__ memo=zsuggestion")
      preview_style="${_ZSUGGESTION_PREVIEW_STYLES[$index]}"
      for style_span in ${(s:;:)preview_style}; do
        style_start="${style_span%%:*}"
        style_rest="${style_span#*:}"
        style_end="${style_rest%%:*}"
        style_value="${style_rest#*:}"
        [[ "$style_start" == <-> && "$style_end" == <-> && -n "$style_value" ]] || continue
        (( style_start >= ${#preview_line} )) && continue
        (( style_end > ${#preview_line} )) && style_end=${#preview_line}
        (( style_start < style_end )) && \
          region_highlight+=("$(( line_start + style_start )) $(( line_start + style_end )) ${style_value} memo=zsuggestion")
      done
    done
  fi
  _ZSUGGESTION_MENU_OWNS_DISPLAY=1
}
