function _@FN@_typed_keys
    string match --regex --groups-only -- '^bind (?:-M \S+ )?(\S) @BIN@-widget$' $argv
end

function @BIN@-widget
    if test -n "$(commandline --current-buffer)"
        set --local typed_keys (_@FN@_typed_keys (bind))

        if set --query typed_keys[1]
            commandline --insert -- "$typed_keys[1]"
        end
        return
    end

    function _@FN@_delete_conversation --on-event fish_exit
        command rm -f -- @SESSION@
    end

    set --local accepted_command (@VAR@_SHELL=fish @VAR@_SESSION=@SESSION@ command @BIN@ widget | string collect)
    set --local exit_status "$pipestatus[1]"

    if test -n "$accepted_command"
        commandline --replace -- "$accepted_command"
    end

    if test "$exit_status" -ne 0
        string repeat --no-newline --count "$(math (count (fish_prompt)) - 1)" \n >/dev/tty
    end

    commandline --function repaint
end
