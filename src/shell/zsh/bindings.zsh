# Installs the hooks, widgets, and key bindings, and remembers the widgets that
# they replace.

autoload -Uz add-zsh-hook
autoload -Uz add-zle-hook-widget
# add-zle-hook-widget silently does nothing until zsh/zle is loaded, which
# otherwise only happens if something earlier in .zshrc defined a widget.
zmodload zsh/zle 2>/dev/null
# For the time limit in _zsuggestion_measure_prompt.
zmodload zsh/datetime 2>/dev/null
zmodload zsh/zselect 2>/dev/null && _ZSUGGESTION_HAS_ZSELECT=1
if (( $+functions[_zsh_autosuggest_bind_widgets] )); then
  typeset -g ZSH_AUTOSUGGEST_MANUAL_REBIND=1
  precmd_functions=(${precmd_functions:#_zsh_autosuggest_start})
fi
add-zsh-hook preexec _zsuggestion_preexec
add-zsh-hook precmd _zsuggestion_precmd
add-zsh-hook precmd _zsuggestion_ensure_compsys
add-zle-hook-widget line-init _zsuggestion_menu_line_init
add-zle-hook-widget line-finish _zsuggestion_menu_line_finish
add-zle-hook-widget line-pre-redraw _zsuggestion_menu_pre_redraw
preexec_functions=(_zsuggestion_preexec ${preexec_functions:#_zsuggestion_preexec})
precmd_functions=(_zsuggestion_precmd ${precmd_functions:#_zsuggestion_precmd})

# Sets REPLY to the widget that key $1 runs, or to $2 if it runs none.
_zsuggestion_bound_widget() {
  REPLY="${$(bindkey "$1")##* }"
  [[ -n "$REPLY" && "$REPLY" != undefined-key ]] || REPLY="$2"
}

# Loading the frontend again must not take its own widgets for the ones it
# replaced, so remember those only the first time.
if [[ -z "${widgets[_zsuggestion-native-self-insert]:-}" ]]; then
  () {
    local name key default REPLY
    # An application-mode arrow key without a widget runs the one of the normal
    # arrow key, on the line before it.
    for name key default in \
      trigger '__ZSUGGESTION_COMPLETION_KEY__' set-mark-command \
      down '^N' down-line-or-history \
      up '^K' kill-line \
      shift-tab '^[[Z' reverse-menu-complete \
      escape '^[' undefined-key \
      enter '^M' accept-line \
      history-up '^[[A' up-line-or-history \
      history-up-application '^[OA' '' \
      history-down '^[[B' down-line-or-history \
      history-down-application '^[OB' '' \
      space ' ' self-insert \
      interrupt '^C' send-break \
      tab '^I' expand-or-complete
    do
      _zsuggestion_bound_widget "$key" "${default:-$REPLY}"
      typeset -g "_ZSUGGESTION_PREVIOUS_${(U)name//-/_}=$REPLY"
      zle -A "$REPLY" "_zsuggestion-native-$name"
    done
  }
  zle -A self-insert _zsuggestion-native-self-insert
  zle -A backward-delete-char _zsuggestion-native-backward-delete
  zle -A bracketed-paste _zsuggestion-native-bracketed-paste
fi
# A shell that loaded an older version lacks the widgets added since.
if [[ -z "${widgets[_zsuggestion-native-space]:-}" ]]; then
  if [[ -z "${_ZSUGGESTION_PREVIOUS_SPACE:-}" || "$_ZSUGGESTION_PREVIOUS_SPACE" == zsuggestion-space ]]; then
    typeset -g _ZSUGGESTION_PREVIOUS_SPACE="${$(bindkey ' ')##* }"
    if [[ -z "$_ZSUGGESTION_PREVIOUS_SPACE" || "$_ZSUGGESTION_PREVIOUS_SPACE" == "undefined-key" ||
          "$_ZSUGGESTION_PREVIOUS_SPACE" == zsuggestion-space ]]; then
      if [[ -n "${widgets[magic-space]:-}" ]]; then
        _ZSUGGESTION_PREVIOUS_SPACE=magic-space
      else
        _ZSUGGESTION_PREVIOUS_SPACE=self-insert
      fi
    fi
  fi
  zle -A "$_ZSUGGESTION_PREVIOUS_SPACE" _zsuggestion-native-space
fi
if [[ -z "${widgets[_zsuggestion-native-escape]:-}" ]]; then
  if [[ -z "${_ZSUGGESTION_PREVIOUS_ESCAPE:-}" || "$_ZSUGGESTION_PREVIOUS_ESCAPE" == zsuggestion-escape ]]; then
    typeset -g _ZSUGGESTION_PREVIOUS_ESCAPE="${$(bindkey '^[')##* }"
    [[ -z "$_ZSUGGESTION_PREVIOUS_ESCAPE" || "$_ZSUGGESTION_PREVIOUS_ESCAPE" == zsuggestion-escape ]] && \
      _ZSUGGESTION_PREVIOUS_ESCAPE=undefined-key
  fi
  zle -A "$_ZSUGGESTION_PREVIOUS_ESCAPE" _zsuggestion-native-escape
fi
if [[ -z "${widgets[_zsuggestion-native-interrupt]:-}" ]]; then
  if [[ -z "${_ZSUGGESTION_PREVIOUS_INTERRUPT:-}" || "$_ZSUGGESTION_PREVIOUS_INTERRUPT" == zsuggestion-interrupt ]]; then
    typeset -g _ZSUGGESTION_PREVIOUS_INTERRUPT="${$(bindkey '^C')##* }"
    [[ -z "$_ZSUGGESTION_PREVIOUS_INTERRUPT" || "$_ZSUGGESTION_PREVIOUS_INTERRUPT" == "undefined-key" ||
          "$_ZSUGGESTION_PREVIOUS_INTERRUPT" == zsuggestion-interrupt ]] && \
      _ZSUGGESTION_PREVIOUS_INTERRUPT=send-break
  fi
  zle -A "$_ZSUGGESTION_PREVIOUS_INTERRUPT" _zsuggestion-native-interrupt
fi
if [[ -z "${widgets[_zsuggestion-native-enter]:-}" ]]; then
  typeset -g _ZSUGGESTION_PREVIOUS_ENTER="${$(bindkey '^M')##* }"
  [[ -z "$_ZSUGGESTION_PREVIOUS_ENTER" || "$_ZSUGGESTION_PREVIOUS_ENTER" == "undefined-key" ||
        "$_ZSUGGESTION_PREVIOUS_ENTER" == zsuggestion-fuzzy-execute ]] && \
    _ZSUGGESTION_PREVIOUS_ENTER=accept-line
  zle -A "$_ZSUGGESTION_PREVIOUS_ENTER" _zsuggestion-native-enter
fi
typeset -gA _ZSUGGESTION_ACCEPT_FALLBACK _ZSUGGESTION_ACCEPT_FALLBACK_STRING
() {
  # Read the current bindings once. "bindkey -s" string bindings are
  # replayed as input, since they have no widget to call.
  local line key default
  local -a words
  local -A bound bound_string
  local -A defaults=(
    '^[[C' forward-char '^[OC' forward-char '^F' forward-char
    '^E' end-of-line '^[[F' end-of-line '^[OF' end-of-line
    '^[f' forward-word '^[[1;5C' forward-word
  )
  for line in "${(@f)$(bindkey -L 2>/dev/null)}"; do
    words=( "${(@Q)${(z)line}}" )
    [[ "${words[1]}" == bindkey ]] || continue
    if [[ "${words[2]}" == -s ]]; then
      (( ${+defaults[${words[3]}]} )) && bound_string[${words[3]}]="${words[4]}"
    elif [[ "${words[2]}" != -* ]]; then
      (( ${+defaults[${words[2]}]} )) && bound[${words[2]}]="${words[3]}"
    fi
  done
  for key default in "${(@kv)defaults}"; do
    [[ -n "${_ZSUGGESTION_ACCEPT_FALLBACK[${(g:c:)key}]:-}${_ZSUGGESTION_ACCEPT_FALLBACK_STRING[${(g:c:)key}]:-}" ]] &&
      continue
    if (( ${+bound_string[$key]} )); then
      _ZSUGGESTION_ACCEPT_FALLBACK_STRING[${(g:c:)key}]="${(g:c:)bound_string[$key]}"
      continue
    fi
    line="${bound[$key]:-}"
    [[ -z "$line" || "$line" == undefined-key || "$line" == zsuggestion-accept-ghost* ]] &&
      line="$default"
    _ZSUGGESTION_ACCEPT_FALLBACK[${(g:c:)key}]="$line"
  done
}

_zsuggestion_accept_fallback() {
  if (( ${+_ZSUGGESTION_ACCEPT_FALLBACK_STRING[$KEYS]} )); then
    zle -U -- "${_ZSUGGESTION_ACCEPT_FALLBACK_STRING[$KEYS]}"
  else
    zle "${_ZSUGGESTION_ACCEPT_FALLBACK[$KEYS]:-$1}"
  fi
}
zle -N zsuggestion-accept-ghost _zsuggestion_accept_ghost
zle -N zsuggestion-accept-ghost-word _zsuggestion_accept_ghost_word
bindkey '^[[C' zsuggestion-accept-ghost
bindkey '^[OC' zsuggestion-accept-ghost
bindkey '^F' zsuggestion-accept-ghost
bindkey '^E' zsuggestion-accept-ghost
bindkey '^[[F' zsuggestion-accept-ghost
bindkey '^[OF' zsuggestion-accept-ghost
bindkey '^[f' zsuggestion-accept-ghost-word
bindkey '^[[1;5C' zsuggestion-accept-ghost-word
zle -N zsuggestion-tab _zsuggestion_tab
bindkey '^I' zsuggestion-tab
zle -N zsuggestion-complete _zsuggestion_complete
zle -N zsuggestion-fuzzy-execute _zsuggestion_fuzzy_execute
zle -N zsuggestion-history-search _zsuggestion_history_search
zle -N zsuggestion-menu-down _zsuggestion_menu_down
zle -N zsuggestion-menu-up _zsuggestion_menu_up
zle -N zsuggestion-shift-tab _zsuggestion_shift_tab
zle -N zsuggestion-escape _zsuggestion_escape
zle -N zsuggestion-history-up _zsuggestion_history_up
zle -N zsuggestion-history-up-application _zsuggestion_history_up_application
zle -N zsuggestion-history-down _zsuggestion_history_down
zle -N zsuggestion-history-down-application _zsuggestion_history_down_application
zle -N zsuggestion-menu-ready _zsuggestion_menu_request_ready
zle -N zsuggestion-menu-apply _zsuggestion_menu_apply_result
zle -N zsuggestion-menu-tick _zsuggestion_menu_tick
zle -N zsuggestion-menu-interrupted _zsuggestion_menu_interrupted
zle -C zsuggestion-native-capture .complete-word _zsuggestion_native_capture_widget
zle -N self-insert _zsuggestion_self_insert
zle -N zsuggestion-space _zsuggestion_space
zle -N backward-delete-char _zsuggestion_backward_delete
zle -N bracketed-paste _zsuggestion_bracketed_paste
zle -N zsuggestion-fuzzy-paste _zsuggestion_fuzzy_paste
zle -N zsuggestion-interrupt _zsuggestion_interrupt
bindkey '__ZSUGGESTION_COMPLETION_KEY__' zsuggestion-complete
bindkey '^N' zsuggestion-menu-down
bindkey '^K' zsuggestion-menu-up
bindkey '^[[Z' zsuggestion-shift-tab
bindkey '^[' zsuggestion-escape
bindkey '^[[A' zsuggestion-history-up
bindkey '^[OA' zsuggestion-history-up-application
bindkey '^[[B' zsuggestion-history-down
bindkey '^[OB' zsuggestion-history-down-application
bindkey '^C' zsuggestion-interrupt
bindkey ' ' zsuggestion-space
bindkey '^R' zsuggestion-history-search
bindkey -N zsuggestion-fuzzy
bindkey -M zsuggestion-fuzzy -R ' '-'~' self-insert
bindkey -M zsuggestion-fuzzy ' ' zsuggestion-space
bindkey -M zsuggestion-fuzzy '^?' backward-delete-char
bindkey -M zsuggestion-fuzzy '^H' backward-delete-char
bindkey -M zsuggestion-fuzzy '^I' zsuggestion-tab
bindkey -M zsuggestion-fuzzy '^N' zsuggestion-menu-down
bindkey -M zsuggestion-fuzzy '^K' zsuggestion-menu-up
bindkey -M zsuggestion-fuzzy '^[[A' zsuggestion-menu-up
bindkey -M zsuggestion-fuzzy '^[OA' zsuggestion-menu-up
bindkey -M zsuggestion-fuzzy '^[[B' zsuggestion-menu-down
bindkey -M zsuggestion-fuzzy '^[OB' zsuggestion-menu-down
bindkey -M zsuggestion-fuzzy '__ZSUGGESTION_COMPLETION_KEY__' zsuggestion-complete
bindkey -M zsuggestion-fuzzy '^M' zsuggestion-fuzzy-execute
bindkey -M zsuggestion-fuzzy '^C' zsuggestion-interrupt
bindkey -M zsuggestion-fuzzy '^[' zsuggestion-escape
bindkey -M zsuggestion-fuzzy '^[[200~' zsuggestion-fuzzy-paste
bindkey -M zsuggestion-fuzzy '^R' zsuggestion-history-search

if [[ -n "${HISTFILE:-}" && -r "$HISTFILE" ]]; then
  command zsuggestion import-history --file "${HISTFILE:A}" >/dev/null 2>&1 &!
fi
