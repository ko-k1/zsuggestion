# Draws the menu below the edited line.
#
# _zsuggestion_menu_render holds the layout in its local variables. The
# _zsuggestion_render_* functions are its steps: they read and set those.

# Sets REPLY to the icon of a row of kind $1.
_zsuggestion_kind_icon() {
  if (( _ZSUGGESTION_UTF8_UI )); then
    case "$1" in
      history) REPLY="↺" ;;
      command) REPLY="❯" ;;
      native) REPLY="⇥" ;;
      file) REPLY="·" ;;
      directory) REPLY="▸" ;;
      option) REPLY="-" ;;
      subcommand) REPLY="›" ;;
      value) REPLY="=" ;;
      *) REPLY="." ;;
    esac
  else
    case "$1" in
      history) REPLY="H" ;;
      command) REPLY="$" ;;
      native) REPLY="T" ;;
      file) REPLY="F" ;;
      directory) REPLY="D" ;;
      option) REPLY="O" ;;
      subcommand) REPLY="S" ;;
      value) REPLY="V" ;;
      *) REPLY="." ;;
    esac
  fi
}

# Styles the characters from offset $1 to $2 of the line and the text after it.
_zsuggestion_highlight() {
  region_highlight+=("$1 $2 $3 memo=zsuggestion")
}

# Sets REPLY to the display $1, which is wider than $3, cut to that width. Its
# end tells rows apart, so keep that: only what completes the typed text $2 if
# that fits, and otherwise as much as possible.
_zsuggestion_cut_display() {
  local display="$1" typed="$2" width=$3 completion=""
  if (( ! _ZSUGGESTION_FUZZY_ACTIVE )) && [[ "$display" == "$typed"* ]]; then
    completion="${display[${#typed}+1,-1]}"
  fi
  if [[ -n "$completion" ]] && (( ${#completion} <= width - 2 )); then
    REPLY="${ellipsis} ${completion}"
  else
    local tail_start=$(( ${#display} - (width - ${#ellipsis}) + 1 ))
    REPLY="${ellipsis}${display[$tail_start,-1]}"
  fi
}

_zsuggestion_menu_render() {
  local REPLY ellipsis="…" ghost=""
  (( _ZSUGGESTION_UTF8_UI )) || ellipsis="~"
  local input="${BUFFER:-$_ZSUGGESTION_MENU_REQUEST_BUFFER}"
  local cursor_position=$CURSOR
  if [[ -z "$BUFFER" && -n "$_ZSUGGESTION_MENU_REQUEST_BUFFER" ]]; then
    cursor_position=$_ZSUGGESTION_MENU_REQUEST_CURSOR
  fi
  local total=${#_ZSUGGESTION_MENU_DISPLAYS}
  local selected="$_ZSUGGESTION_MENU_DISPLAYS[$_ZSUGGESTION_MENU_INDEX]"
  if (( cursor_position == ${#input} )); then
    if (( _ZSUGGESTION_FUZZY_ACTIVE )); then
      if [[ -n "$selected" ]]; then
        (( _ZSUGGESTION_UTF8_UI )) && ghost="  → ${selected}" || ghost="  -> ${selected}"
      fi
    elif [[ -n "$input" && "$selected" == "$input"* ]]; then
      ghost="${selected[${#input}+1,-1]}"
    fi
  fi
  region_highlight=( "${(@)region_highlight:#*memo=zsuggestion*}" )
  POSTDISPLAY="$ghost"
  if (( _ZSUGGESTION_FUZZY_ACTIVE && ${#_ZSUGGESTION_FUZZY_QUERY} )); then
    _zsuggestion_highlight 0 ${#input} "fg=__ZSUGGESTION_UI_ACCENT__,bold"
  fi
  if [[ -n "$ghost" ]]; then
    _zsuggestion_highlight ${#input} $(( ${#input} + ${#ghost} )) "fg=__ZSUGGESTION_UI_GHOST__"
  fi
  _ZSUGGESTION_MENU_OWNS_DISPLAY=1

  local box_width=$(( ${COLUMNS:-80} - 2 ))
  (( box_width > __ZSUGGESTION_UI_MENU_WIDTH__ )) && box_width=__ZSUGGESTION_UI_MENU_WIDTH__
  if (( box_width < 40 )); then
    _zsuggestion_preview_clear
    (( total > 0 )) && _zsuggestion_render_compact
    return 0
  fi
  if (( total == 0 )); then
    _zsuggestion_render_empty
    return 0
  fi

  local window_size first last
  _zsuggestion_render_scroll

  _zsuggestion_anchor "$input" "$cursor_position"
  local anchor_column=$REPLY anchor_head="$_ZSUGGESTION_ANCHOR_HEAD"
  local anchor_word="${input[${#anchor_head}+1,$cursor_position]}"
  # Leave out placeholders that only repeat what the icon of the row says.
  local -a descriptions
  descriptions=("${(@)_ZSUGGESTION_MENU_DESCRIPTIONS/#%(Directory|File|System command)/}")
  local title_width description_width gap_width has_scrollbar indent padding
  _zsuggestion_render_layout

  _zsuggestion_preview_consider

  local index
  for (( index = first; index <= last; index++ )); do
    _zsuggestion_render_row
  done
  _zsuggestion_render_preview
}

# Without room for columns, shows only the selected row.
_zsuggestion_render_compact() {
  local width=$(( ${COLUMNS:-80} - 1 ))
  (( width >= 8 )) || return 0
  _zsuggestion_anchor "$input" "$cursor_position"
  local indent=$(( REPLY - 3 )) head="$_ZSUGGESTION_ANCHOR_HEAD"
  local display="$selected" typed="$input" padding row
  if [[ -n "$head" && "$display" == "$head"* ]]; then
    display="${display[${#head}+1,-1]}"
    typed="${input[${#head}+1,$cursor_position]}"
  fi
  # Start under the edited word; move left only as far as the row needs.
  local max_indent=$(( width - 3 - ${(m)#display} ))
  (( indent > max_indent )) && indent=$max_indent
  (( indent < 0 )) && indent=0
  (( width -= indent ))
  printf -v padding '%*s' "$indent" ""
  if (( ${#display} > width - 3 )); then
    _zsuggestion_cut_display "$display" "$typed" $(( width - 3 ))
    display="$REPLY"
  fi
  _zsuggestion_kind_icon "$_ZSUGGESTION_MENU_KINDS[$_ZSUGGESTION_MENU_INDEX]"
  row=" ${REPLY} ${display}"
  (( ${#row} < width )) && row+=" "
  local start=$(( ${#input} + ${#POSTDISPLAY} + 1 + indent ))
  POSTDISPLAY+=$'\n'"${padding}${row}"
  _zsuggestion_highlight $start $(( start + ${#row} )) \
    "bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,fg=__ZSUGGESTION_UI_SELECTED_TEXT__"
}

# Keeps Ctrl-R search visible while nothing matches.
_zsuggestion_render_empty() {
  (( _ZSUGGESTION_FUZZY_ACTIVE )) && [[ "$_ZSUGGESTION_FUZZY_SCOPE" == history ]] || return 0
  _zsuggestion_kind_icon history
  POSTDISPLAY="  ${REPLY} no history matches"
  _zsuggestion_highlight ${#input} $(( ${#input} + ${#POSTDISPLAY} )) "fg=__ZSUGGESTION_UI_MUTED__"
}

# Sets window_size, first, and last to the rows on screen: moves the window only
# as far as the selection needs, with a row of context when there is room.
_zsuggestion_render_scroll() {
  window_size=$total
  (( window_size > __ZSUGGESTION_UI_MAX_VISIBLE__ )) && window_size=__ZSUGGESTION_UI_MAX_VISIBLE__
  first=$_ZSUGGESTION_MENU_START
  if (( window_size > 2 )); then
    (( _ZSUGGESTION_MENU_INDEX <= first && first > 1 )) && first=$(( _ZSUGGESTION_MENU_INDEX - 1 ))
    (( _ZSUGGESTION_MENU_INDEX >= first + window_size - 1 )) &&
      first=$(( _ZSUGGESTION_MENU_INDEX - window_size + 2 ))
  else
    (( _ZSUGGESTION_MENU_INDEX < first )) && first=$_ZSUGGESTION_MENU_INDEX
    (( _ZSUGGESTION_MENU_INDEX >= first + window_size )) &&
      first=$(( _ZSUGGESTION_MENU_INDEX - window_size + 1 ))
  fi
  (( first > total - window_size + 1 )) && first=$(( total - window_size + 1 ))
  (( first < 1 )) && first=1
  last=$(( first + window_size - 1 ))
  _ZSUGGESTION_MENU_START=$first
}

# Sets the widths of the columns and where they start.
#
# Like an IDE completion popup: rows show the word being completed, the popup
# starts under that word, and its width fits the content. History is the bottom
# tier: its often long rows only use the room that the other rows and their
# descriptions leave.
_zsuggestion_render_layout() {
  local index shown description max_title=0 max_history=0 max_description=0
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
  has_scrollbar=$(( total > window_size ))
  gap_width=$(( max_description > 0 ? 2 : 0 ))
  local text_width=$(( box_width - 4 - gap_width - has_scrollbar ))
  title_width=$max_title description_width=$max_description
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

  # Rows start with a space, an icon, and a space, so shift left by three
  # columns to put candidate text exactly under the edited word.
  indent=$(( anchor_column - 3 ))
  local max_indent=$(( ${COLUMNS:-80} - box_width - 1 ))
  (( indent > max_indent )) && indent=$max_indent
  (( indent < 0 )) && indent=0
  printf -v padding '%*s' "$indent" ""
}

# Adds the row at $index.
_zsuggestion_render_row() {
  local display="$_ZSUGGESTION_MENU_DISPLAYS[$index]" typed="$input"
  if [[ -n "$anchor_head" && "$display" == "$anchor_head"* ]]; then
    display="${display[${#anchor_head}+1,-1]}"
    typed="$anchor_word"
  fi
  local description="$descriptions[$index]" kind="$_ZSUGGESTION_MENU_KINDS[$index]"
  local row_title_width=$title_width row_description_width=$description_width
  # A long history row also uses the blank part of its description column.
  if [[ "$kind" == history ]] &&
     (( ! _ZSUGGESTION_FUZZY_ACTIVE && ${#display} > title_width &&
        ${#description} < description_width )); then
    row_description_width=${#description}
    (( row_title_width += description_width - row_description_width ))
  fi
  # The part of the row that repeats the typed text.
  local match_length=0
  if (( ${#display} > row_title_width )); then
    _zsuggestion_cut_display "$display" "$typed" $row_title_width
    display="$REPLY"
  elif (( ! _ZSUGGESTION_FUZZY_ACTIVE )); then
    match_length=${#typed}
    (( match_length > row_title_width )) && match_length=$row_title_width
  fi
  if (( ${#description} > row_description_width )); then
    description="${description[1,$(( row_description_width - 1 ))]}${ellipsis}"
  fi
  local row
  _zsuggestion_kind_icon "$kind"
  printf -v row ' %s %-*s%*s%-*s ' \
    "$REPLY" "$row_title_width" "$display" "$gap_width" "" \
    "$row_description_width" "$description"

  local row_start=$(( ${#input} + ${#POSTDISPLAY} + 1 + indent ))
  local row_end=$(( row_start + ${#row} )) title_start=$(( row_start + 3 ))
  POSTDISPLAY+=$'\n'"${padding}${row}"
  local match_style="fg=__ZSUGGESTION_UI_SELECTED_TEXT__,bold"
  local description_style="fg=__ZSUGGESTION_UI_MUTED__"
  if (( index == _ZSUGGESTION_MENU_INDEX )); then
    match_style="bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,${match_style}"
    description_style="bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,fg=__ZSUGGESTION_UI_SELECTED_SOURCE__"
    _zsuggestion_highlight $row_start $row_end \
      "bg=__ZSUGGESTION_UI_SELECTED_BACKGROUND__,fg=__ZSUGGESTION_UI_SELECTED_TEXT__"
  else
    _zsuggestion_highlight $row_start $title_start "fg=__ZSUGGESTION_UI_MUTED__"
    _zsuggestion_highlight $title_start $row_end "fg=__ZSUGGESTION_UI_TEXT__"
  fi
  (( match_length > 0 )) &&
    _zsuggestion_highlight $title_start $(( title_start + match_length )) "$match_style"
  if [[ -n "$description" ]]; then
    local description_start=$(( title_start + row_title_width + gap_width ))
    _zsuggestion_highlight $description_start $(( description_start + ${#description} )) \
      "$description_style"
  fi
  (( has_scrollbar )) && _zsuggestion_render_thumb
}

# Adds the scrollbar thumb to the row at $index if it belongs there.
_zsuggestion_render_thumb() {
  # Half a column wide, so it stays apart from the background of the selected
  # row next to it.
  local thumb="▐" thumb_size=$(( window_size * window_size / total ))
  (( _ZSUGGESTION_UTF8_UI )) || thumb="|"
  (( thumb_size < 1 )) && thumb_size=1
  local thumb_start=$(( (first - 1) * (window_size - thumb_size) / (total - window_size) ))
  local offset=$(( index - first ))
  if (( offset >= thumb_start && offset < thumb_start + thumb_size )); then
    POSTDISPLAY+="$thumb"
    _zsuggestion_highlight $row_end $(( row_end + 1 )) "fg=__ZSUGGESTION_UI_MUTED__"
  fi
}

# Wide terminals show a preview below the rows: the start of a file, a directory
# listing, or a command description that its row cuts off.
_zsuggestion_render_preview() {
  local -a lines
  if (( ${#_ZSUGGESTION_PREVIEW_LINES} )); then
    [[ "${_ZSUGGESTION_PREVIEW_LINES[1]}" == ("Preview unavailable"|"Preview timed out") ]] ||
      lines=("${_ZSUGGESTION_PREVIEW_LINES[@]}")
  elif [[ "${_ZSUGGESTION_MENU_SOURCES[$_ZSUGGESTION_MENU_INDEX]}" == command ]]; then
    local description="$descriptions[$_ZSUGGESTION_MENU_INDEX]"
    (( ${#description} > description_width )) && lines=("$description")
  fi
  local width=$(( ${COLUMNS:-80} - indent - 4 ))
  (( width > 96 )) && width=96
  (( ${COLUMNS:-80} >= 100 && width >= 40 && ${#lines} )) || return 0

  # Line up with the candidate text, after the icons.
  local preview_indent=$(( indent + 3 ))
  printf -v padding '%*s' "$preview_indent" ""
  local index line line_start span rest style style_start style_end
  POSTDISPLAY+=$'\n'
  for (( index = 1; index <= ${#lines} && index <= 8; index++ )); do
    line="${lines[$index]}"
    (( ${#line} > width )) && line="${line[1,$(( width - 1 ))]}${ellipsis}"
    line_start=$(( ${#input} + ${#POSTDISPLAY} + 1 + preview_indent ))
    POSTDISPLAY+=$'\n'"${padding}${line}"
    _zsuggestion_highlight $line_start $(( line_start + ${#line} )) "fg=__ZSUGGESTION_UI_TEXT__"
    # Styles are "start:end:style" triples separated by semicolons.
    for span in ${(s:;:)_ZSUGGESTION_PREVIEW_STYLES[$index]}; do
      style_start="${span%%:*}"
      rest="${span#*:}"
      style_end="${rest%%:*}"
      style="${rest#*:}"
      [[ "$style_start" == <-> && "$style_end" == <-> && -n "$style" ]] || continue
      (( style_start >= ${#line} )) && continue
      (( style_end > ${#line} )) && style_end=${#line}
      (( style_start < style_end )) &&
        _zsuggestion_highlight $(( line_start + style_start )) $(( line_start + style_end )) "$style"
    done
  done
}
