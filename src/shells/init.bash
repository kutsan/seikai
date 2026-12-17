_@FN@_delete_conversation() {
	command rm -f -- @SESSION@
}

_@FN@_exit_trap_command() {
	local -r trap_listing="$1"
	local -r without_prefix="${trap_listing#"trap -- '"}"
	local -r quoted_command="${without_prefix%"' EXIT"}"

	printf '%s' "${quoted_command//"'\''"/"'"}"
}

_@FN@_print_prompt_line() {
	local -r last_status="$1"

	(exit "$last_status")
	local -r expanded_prompt="${PS1@P}"
	local -r prompt_last_line="${expanded_prompt##*$'\n'}"

	printf '%s' "${prompt_last_line//[$'\001\002']/}" >/dev/tty
}

_@FN@_typed_key() {
	local -r binding_pattern='^"(.)":? "@BIN@-widget"$'
	local binding

	while IFS= read -r binding; do
		if [[ "$binding" =~ $binding_pattern ]]; then
			printf '%s' "${BASH_REMATCH[1]}"
			return
		fi
	done
}

@BIN@-widget() {
	local -r last_status=$?

	if ((BASH_VERSINFO[0] < 4)); then
		printf '%s\n' "@BIN@: needs bash 4 or newer, and this is bash $BASH_VERSION" >&2
		return
	fi

	if [[ -n "$READLINE_LINE" ]]; then
		local -r typed_key="$(bind -X | _@FN@_typed_key)"
		local -r before_cursor="${READLINE_LINE:0:READLINE_POINT}"
		local -r after_cursor="${READLINE_LINE:READLINE_POINT}"

		READLINE_LINE="${before_cursor}${typed_key}${after_cursor}"
		READLINE_POINT=$((READLINE_POINT + ${#typed_key}))
		return
	fi

	local -r exit_trap="$(trap -p EXIT)"

	if [[ "$exit_trap" != *"_@FN@_delete_conversation"* ]]; then
		trap -- "_@FN@_delete_conversation; $(_@FN@_exit_trap_command "$exit_trap")" EXIT
	fi

	if ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 501)); then
		_@FN@_print_prompt_line "$last_status"
	fi

	local accepted_command
	accepted_command="$(@VAR@_SHELL=bash @VAR@_SESSION=@SESSION@ command @BIN@ widget)"
	local -r exit_status=$?
	readonly accepted_command

	if [[ -n "$accepted_command" ]]; then
		READLINE_LINE="$accepted_command"
		READLINE_POINT="${#accepted_command}"
	fi

	if [[ "$(bind -v)" == *"enable-bracketed-paste on"* ]]; then
		printf '\e[?2004h' >/dev/tty
	fi

	if ((exit_status != 0)); then
		return 124
	fi

	printf '\r' >/dev/tty
}
