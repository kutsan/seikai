_@FN@_delete_conversation() {
	command rm -f -- @SESSION@
}

_@FN@_redraw_prompt_below() {
	emulate -L zsh -o PROMPT_SUBST

	local -r line_breaks="${${(%%)PROMPT}//[^$'\n']/}"

	builtin printf '%s' "$line_breaks" >/dev/tty
	builtin zle reset-prompt
}

@BIN@-widget() {
	emulate -L zsh

	if [[ -n "$BUFFER" ]]; then
		if [[ "$KEYS" == [[:print:]] ]]; then
			builtin zle self-insert
		fi
		return
	fi

	builtin autoload -Uz add-zsh-hook
	add-zsh-hook zshexit _@FN@_delete_conversation

	local accepted_command
	accepted_command="$(@VAR@_SHELL=zsh @VAR@_SESSION=@SESSION@ command @BIN@ widget)"
	local -r exit_status=$?
	readonly accepted_command

	if [[ -n "$accepted_command" ]]; then
		BUFFER="$accepted_command"
		CURSOR="${#BUFFER}"
	fi

	if ((${+zle_bracketed_paste})); then
		builtin printf '%s' "${zle_bracketed_paste[1]}" >/dev/tty
	fi

	if ((exit_status == 0)); then
		builtin zle reset-prompt
	else
		_@FN@_redraw_prompt_below
	fi
}

zle -N @BIN@-widget
