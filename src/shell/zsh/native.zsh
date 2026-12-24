# Captures what Zsh's own completion system offers.

# Native flag, subcommand, and value candidates come from the Zsh completion
# system, as with fzf-tab. Load it at the first prompt when .zshrc has not,
# so a compinit call later in .zshrc still wins.
_zsuggestion_ensure_compsys() {
  add-zsh-hook -d precmd _zsuggestion_ensure_compsys
  (( __ZSUGGESTION_AUTO_COMPINIT__ )) || return 0
  (( $+functions[_main_complete] || $+functions[compdef] )) && return 0
  autoload -Uz compinit &&
    compinit -i -d "${ZSH_COMPDUMP:-${ZDOTDIR:-$HOME}/.zcompdump}" 2>/dev/null
  return 0
}

_zsuggestion_native_cancel() {
  local fd="$_ZSUGGESTION_NATIVE_REQUEST_FD"
  (( _ZSUGGESTION_MENU_GENERATION++ ))
  if (( fd >= 0 )); then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
  fi
  if (( _ZSUGGESTION_NATIVE_REQUEST_PID > 0 )); then
    kill "$_ZSUGGESTION_NATIVE_REQUEST_PID" 2>/dev/null
  fi
  _ZSUGGESTION_NATIVE_REQUEST_FD=-1
  _ZSUGGESTION_NATIVE_REQUEST_PID=-1
  _ZSUGGESTION_NATIVE_REQUEST_TICKS=0
  _ZSUGGESTION_NATIVE_START_TICKS=0
  _ZSUGGESTION_NATIVE_INFLIGHT_BUFFER=""
  _ZSUGGESTION_NATIVE_INFLIGHT_CURSOR=0
}

# Runs the completion widget $1 for a key that the user pressed. Ctrl-C then only
# stops the completion, as in plain Zsh, so the ticker must not report it.
_zsuggestion_call_native_completion() {
  local widget="$1" ticking=$(( _ZSUGGESTION_MENU_TICK_FD >= 0 ))
  _zsuggestion_menu_stop_ticker
  _ZSUGGESTION_IN_NATIVE_COMPLETION=1
  {
    zle "$widget"
  } always {
    _ZSUGGESTION_IN_NATIVE_COMPLETION=0
  }
  (( ticking )) && _zsuggestion_menu_start_ticker
  return 0
}

# Ctrl-C usually means "stop completing" to a completion widget, so ZLE
# forgets it when one ends. This one runs unasked in the background, where
# Ctrl-C is meant for the command line, so detect it and raise it again: the
# widget reports an interrupt of its own code, and one that hits ZLE's code
# around it still breaks the loop. A trap would be simpler, but zsh can crash
# when one runs during completion.
_zsuggestion_native_capture() {
  local interrupted=1 _zsuggestion_capture_interrupted=0
  _ZSUGGESTION_IN_NATIVE_COMPLETION=1
  {
    repeat 1; do
      zle zsuggestion-native-capture
      interrupted=$_zsuggestion_capture_interrupted
    done
  } always {
    _ZSUGGESTION_IN_NATIVE_COMPLETION=0
    (( interrupted )) && TRY_BLOCK_INTERRUPT=1
  }
}

# Starts native completion once typing rests for a moment. Shows the rows of the
# daemon if it is slow, and gives up on it if it takes too long.
_zsuggestion_native_tick() {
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
    # Wait for the daemon first, but not for long: it names the words that were
    # used before, which the capture keeps beyond the row limit.
    if (( _ZSUGGESTION_NATIVE_START_TICKS >= (_ZSUGGESTION_MENU_REQUEST_FD >= 0 ? 10 : 2) &&
          $+functions[_main_complete] )); then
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
}

_zsuggestion_native_request_ready() {
  local fd="$1" accept display description kind
  local -a accepts displays descriptions kinds
  # Stale fd: whoever replaced it already unregistered and closed it. zle can
  # still dispatch it in the same poll round, and the number may be reused.
  (( fd == _ZSUGGESTION_NATIVE_REQUEST_FD )) || return 0
  if [[ "$_ZSUGGESTION_MENU_BUFFER" != "$_ZSUGGESTION_NATIVE_INFLIGHT_BUFFER" ]] ||
     (( _ZSUGGESTION_NATIVE_INFLIGHT_GENERATION != _ZSUGGESTION_MENU_GENERATION )); then
    zle -F "$fd" 2>/dev/null
    exec {fd}<&-
    _ZSUGGESTION_NATIVE_REQUEST_FD=-1
    _ZSUGGESTION_NATIVE_REQUEST_PID=-1
    _ZSUGGESTION_NATIVE_REQUEST_TICKS=0
    _ZSUGGESTION_NATIVE_INFLIGHT_BUFFER=""
    _ZSUGGESTION_NATIVE_INFLIGHT_CURSOR=0
    return 0
  fi

  zle -F "$fd"
  BUFFER="$_ZSUGGESTION_NATIVE_INFLIGHT_BUFFER"
  CURSOR=$_ZSUGGESTION_NATIVE_INFLIGHT_CURSOR
  while IFS= read -r -u "$fd" -d '' accept &&
        IFS= read -r -u "$fd" -d '' display &&
        IFS= read -r -u "$fd" -d '' description &&
        IFS= read -r -u "$fd" -d '' kind; do
    accepts+=("$accept")
    displays+=("$display")
    descriptions+=("$description")
    kinds+=("$kind")
  done
  exec {fd}<&-
  _ZSUGGESTION_NATIVE_REQUEST_FD=-1
  _ZSUGGESTION_NATIVE_REQUEST_PID=-1
  _ZSUGGESTION_NATIVE_REQUEST_TICKS=0

  _zsuggestion_rows_set NATIVE
  _zsuggestion_menu_publish
}

_zsuggestion_native_capture_widget() {
  {
    _zsuggestion_native_capture_start
  } always {
    (( TRY_BLOCK_INTERRUPT )) && _zsuggestion_capture_interrupted=1
  }
}

_zsuggestion_native_capture_start() {
  local fd
  exec {fd}< <(
    local __zsuggestion_original_lbuffer="$LBUFFER" __zsuggestion_original_current=$CURRENT
    local -a __zsuggestion_accepts __zsuggestion_displays __zsuggestion_descriptions __zsuggestion_kinds

    compadd() {
      local __zsuggestion_argument __zsuggestion_capture_rc __zsuggestion_current_prefix="$PREFIX"
      local __zsuggestion_added_prefix="" __zsuggestion_hidden_prefix="" __zsuggestion_ignored_prefix=""
      local __zsuggestion_added_suffix="" __zsuggestion_hidden_suffix="" __zsuggestion_ignored_suffix=""
      local __zsuggestion_display_array="" __zsuggestion_passthrough=0 __zsuggestion_flags __zsuggestion_flag __zsuggestion_value
      local __zsuggestion_file_flag=0 __zsuggestion_file_prefix=""
      local __zsuggestion_user_completion=0
      local __zsuggestion_index=1 __zsuggestion_flag_index
      # Calls that only ask compadd for matches (-A, -O, -D) add nothing.
      for __zsuggestion_argument in "$@"; do
        [[ "$__zsuggestion_argument" == (-|--) ]] && break
        [[ "$__zsuggestion_argument" == (-A|-O|-D) ]] && __zsuggestion_passthrough=1
      done
      # Parse compadd options, including clustered forms such as "-ld name"
      # that _describe and _git use for their description arrays.
      while (( __zsuggestion_index <= $# )); do
        __zsuggestion_argument="${@[__zsuggestion_index]}"
        case "$__zsuggestion_argument" in
          --|-) break ;;
          -?*)
            __zsuggestion_flags="${__zsuggestion_argument#-}"
            for (( __zsuggestion_flag_index = 1; __zsuggestion_flag_index <= ${#__zsuggestion_flags}; __zsuggestion_flag_index++ )); do
              __zsuggestion_flag="${__zsuggestion_flags[__zsuggestion_flag_index]}"
              [[ "$__zsuggestion_flag" == [OAD] ]] && __zsuggestion_passthrough=1
              [[ "$__zsuggestion_flag" == U ]] && __zsuggestion_user_completion=1
              [[ "$__zsuggestion_flag" == f ]] && __zsuggestion_file_flag=1
              if [[ "$__zsuggestion_flag" == o ]]; then
                # -o takes an optional order list, attached or separate.
                [[ -z "${__zsuggestion_flags[__zsuggestion_flag_index+1,-1]}" &&
                   "${@[__zsuggestion_index+1]}" == (match|nosort|numeric|reverse)* ]] &&
                  (( __zsuggestion_index++ ))
                break
              fi
              [[ "$__zsuggestion_flag" == [PpiSsIdJVXxrRMFEWOAD] ]] || continue
              __zsuggestion_value="${__zsuggestion_flags[__zsuggestion_flag_index+1,-1]}"
              if [[ -z "$__zsuggestion_value" ]]; then
                (( __zsuggestion_index++ ))
                __zsuggestion_value="${@[__zsuggestion_index]}"
              fi
              case "$__zsuggestion_flag" in
                P) __zsuggestion_added_prefix="$__zsuggestion_value" ;;
                p) __zsuggestion_hidden_prefix="$__zsuggestion_value" ;;
                i) __zsuggestion_ignored_prefix="$__zsuggestion_value" ;;
                S) __zsuggestion_added_suffix="$__zsuggestion_value" ;;
                s) __zsuggestion_hidden_suffix="$__zsuggestion_value" ;;
                I) __zsuggestion_ignored_suffix="$__zsuggestion_value" ;;
                d) __zsuggestion_display_array="$__zsuggestion_value" ;;
                W) __zsuggestion_file_prefix="$__zsuggestion_value" ;;
              esac
              break
            done
            ;;
          *) break ;;
        esac
        (( __zsuggestion_index++ ))
      done
      if (( __zsuggestion_passthrough ||
            ( ${#__zsuggestion_accepts} >= __ZSUGGESTION_NATIVE_LIMIT__ && ! ${#_ZSUGGESTION_USED_WORDS} ) )); then
        builtin compadd "$@"
        return
      fi

      # Like fzf-tab: let compadd filter the words and, through -D, keep the
      # caller's display strings ("word  -- description") aligned with them.
      local -a __zsuggestion_hits __zsuggestion_hit_displays
      [[ -n "$__zsuggestion_display_array" ]] && __zsuggestion_hit_displays=( "${(@P)__zsuggestion_display_array}" )
      builtin compadd -A __zsuggestion_hits -D __zsuggestion_hit_displays "$@" 2>/dev/null
      # Command names arrive in hash order, and Zsh sorts them only when it
      # lists them. Sort before the row limit cuts them off.
      if [[ -z "$__zsuggestion_display_array" ]] &&
         (( __zsuggestion_original_current <= 1 || ${funcstack[(I)_command_names]} )); then
        __zsuggestion_hits=( "${(@o)__zsuggestion_hits}" )
      fi

      # The row limit does not apply to words that were used before: they lead
      # the menu, wherever Zsh lists them.
      local -a __zsuggestion_used_hits
      __zsuggestion_used_hits=( "${(@)__zsuggestion_hits:*_ZSUGGESTION_USED_WORDS}" )

      # The completed word is IPREFIX, -i, -P, -p, the match, then -s, -S,
      # -I. Prefixes are kept (path_files completes "src/m" with -p src/ and
      # option values arrive after IPREFIX "--color="); only a cursor inside
      # the word or open quoting is skipped. With -U, compadd ignores
      # IPREFIX and uses only -i, so it must not be added twice.
      if [[ -z "$ISUFFIX$QIPREFIX$QISUFFIX$SUFFIX" ]]; then
        local __zsuggestion_word_prefix="$IPREFIX$__zsuggestion_current_prefix"
        local __zsuggestion_insert_prefix="$__zsuggestion_ignored_prefix$__zsuggestion_added_prefix$__zsuggestion_hidden_prefix"
        (( __zsuggestion_user_completion )) || __zsuggestion_insert_prefix="$IPREFIX$__zsuggestion_insert_prefix"
        local __zsuggestion_base_length=$(( ${#__zsuggestion_original_lbuffer} - ${#__zsuggestion_word_prefix} ))
        local __zsuggestion_base="" __zsuggestion_match __zsuggestion_full __zsuggestion_accept __zsuggestion_description __zsuggestion_kind __zsuggestion_tag="${curtag:-}"
        local __zsuggestion_hit_index
        (( __zsuggestion_base_length > 0 )) && __zsuggestion_base="${__zsuggestion_original_lbuffer[1,$__zsuggestion_base_length]}"
        if (( __zsuggestion_base_length >= 0 )) &&
           [[ -z "$__zsuggestion_word_prefix" ||
              "${__zsuggestion_original_lbuffer[$(( __zsuggestion_base_length + 1 )),-1]}" == "$__zsuggestion_word_prefix" ]]; then
          for (( __zsuggestion_hit_index = 1; __zsuggestion_hit_index <= ${#__zsuggestion_hits}; __zsuggestion_hit_index++ )); do
            __zsuggestion_match="${__zsuggestion_hits[$__zsuggestion_hit_index]}"
            if (( ${#__zsuggestion_accepts} >= __ZSUGGESTION_NATIVE_LIMIT__ )); then
              (( ${#__zsuggestion_used_hits} )) || break
              (( ${__zsuggestion_used_hits[(Ie)$__zsuggestion_match]} )) || continue
            fi
            [[ -n "$__zsuggestion_match" && "${(q)__zsuggestion_match}" == "$__zsuggestion_match" ]] || continue
            __zsuggestion_full="${__zsuggestion_base}${__zsuggestion_insert_prefix}${__zsuggestion_match}${__zsuggestion_hidden_suffix}${__zsuggestion_added_suffix}${__zsuggestion_ignored_suffix}"
            # compadd -f appends "/" to directories itself; mirror it so the
            # row is a directory and accepting it descends into it.
            if (( __zsuggestion_file_flag )) && [[ -z "$__zsuggestion_added_suffix$__zsuggestion_hidden_suffix" &&
                  "$__zsuggestion_file_prefix" != \(* &&
                  -d "${__zsuggestion_file_prefix:-$__zsuggestion_hidden_prefix}$__zsuggestion_match" ]]; then
              __zsuggestion_full+="/"
            fi
            [[ "$__zsuggestion_full" == "$__zsuggestion_original_lbuffer"* && "$__zsuggestion_full" != "$__zsuggestion_original_lbuffer" ]] || continue
            (( ${__zsuggestion_displays[(Ie)$__zsuggestion_full]} )) && continue
            __zsuggestion_accept="${__zsuggestion_full[${#__zsuggestion_original_lbuffer}+1,-1]}"
            [[ -n "$__zsuggestion_accept" ]] || continue

            __zsuggestion_description="${__zsuggestion_hit_displays[$__zsuggestion_hit_index]}"
            if [[ "$__zsuggestion_description" == *" -- "* ]]; then
              __zsuggestion_description="${${__zsuggestion_description#* -- }##[[:space:]]#}"
            else
              __zsuggestion_description=""
            fi
            case "$__zsuggestion_tag" in
              options|*-options|flags|switches) __zsuggestion_kind=option ;;
              directories|*-directories|directory-stack|named-directories) __zsuggestion_kind=directory ;;
              files|*-files|globbed-files|all-files|paths) __zsuggestion_kind=file ;;
              *)
                # External command names come from _command_names, also
                # after sudo or env; other "commands" tags are a tool's
                # own subcommands (cargo test, docker kill).
                if (( __zsuggestion_original_current <= 1 || ${funcstack[(I)_command_names]} )); then
                  __zsuggestion_kind=command
                else
                  case "$__zsuggestion_tag" in
                    commands|*-commands|*-subcommands|subcommands|commands-*) __zsuggestion_kind=subcommand ;;
                    *) __zsuggestion_kind=value ;;
                  esac
                fi
                ;;
            esac
            # _path_files reports the tag of whoever called it, so the tag
            # alone would rank these files with flags and subcommands.
            [[ "$__zsuggestion_kind" == value ]] && (( __zsuggestion_file_flag )) && __zsuggestion_kind=file
            [[ "$__zsuggestion_kind" == value && "$__zsuggestion_match" == -* ]] && __zsuggestion_kind=option
            [[ ( "$__zsuggestion_kind" == file || "$__zsuggestion_kind" == command ) && "$__zsuggestion_full" == */ ]] && __zsuggestion_kind=directory
            # Without a description, name the group, such as "heads local",
            # unless the icon already says as much.
            if [[ -z "$__zsuggestion_description" ]]; then
              case "$__zsuggestion_tag" in
                options|*-options|option-*|flags|switches) ;;
                directories|*-directories|directory-stack) ;;
                files|*-files|paths) ;;
                commands|*-commands|commands-*|subcommands|*-subcommands) ;;
                values|argument-*) ;;
                *) __zsuggestion_description="${__zsuggestion_tag//-/ }" ;;
              esac
            fi
            __zsuggestion_accepts+=("$__zsuggestion_accept")
            __zsuggestion_displays+=("$__zsuggestion_full")
            __zsuggestion_descriptions+=("$__zsuggestion_description")
            __zsuggestion_kinds+=("$__zsuggestion_kind")
          done
        fi
      fi

      builtin compadd "$@"
      __zsuggestion_capture_rc=$?
      return "$__zsuggestion_capture_rc"
    }

    _main_complete >/dev/null 2>&1
    local __zsuggestion_index
    for (( __zsuggestion_index = 1; __zsuggestion_index <= ${#__zsuggestion_accepts}; __zsuggestion_index++ )); do
      printf '%s\0%s\0%s\0%s\0' \
        "${__zsuggestion_accepts[$__zsuggestion_index]}" \
        "${__zsuggestion_displays[$__zsuggestion_index]}" \
        "${__zsuggestion_descriptions[$__zsuggestion_index]}" \
        "${__zsuggestion_kinds[$__zsuggestion_index]}"
    done
  )
  _ZSUGGESTION_NATIVE_REQUEST_FD="$fd"
  _ZSUGGESTION_NATIVE_REQUEST_PID=$!
  _ZSUGGESTION_NATIVE_REQUEST_TICKS=0
  zle -F "$fd" _zsuggestion_native_request_ready
  compstate[insert]=''
  compstate[list]=''
}
