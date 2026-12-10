_lever() {
    local cur cmds
    COMPREPLY=()
    cur="${COMP_WORDS[COMP_CWORD]}"
    cmds="integrate open revert list remove pin unpin update update-all inspect check check-all notify import fix-icons fix-desktop contrast dedupe autodetect set-update"
    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$cmds" -- "$cur") )
        return
    fi
    case "${COMP_WORDS[1]}" in
        integrate|open|inspect)
            COMPREPLY=( $(compgen -f -- "$cur") )
            ;;
        autodetect)
            COMPREPLY=( $(compgen -W "--apply" -- "$cur") )
            ;;
        list)
            COMPREPLY=( $(compgen -W "--json" -- "$cur") )
            ;;
    esac
}
complete -F _lever lever
