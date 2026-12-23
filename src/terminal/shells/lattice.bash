_lattice_tag=$LATTICE_TAG
_lattice_login=$LATTICE_LOGIN
unset LATTICE_TAG LATTICE_LOGIN
if [ -n "$_lattice_login" ]; then
    [ -r /etc/profile ] && . /etc/profile
    for _lattice_file in ~/.bash_profile ~/.bash_login ~/.profile; do
        if [ -r "$_lattice_file" ]; then
            . "$_lattice_file"
            break
        fi
    done
    unset _lattice_file
elif [ -r ~/.bashrc ]; then
    . ~/.bashrc
fi
unset _lattice_login

if [[ -n $_lattice_tag ]] && shopt -q promptvars &&
    ((BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4))); then
    _lattice_number=0
    _lattice_began=
    _lattice_history=
    _lattice_now=
    _lattice_plain=
    _lattice_before=("${PROMPT_COMMAND[@]}")

    _lattice_code() {
        return "$1"
    }

    _lattice_encode() {
        local text=$1
        text=${text//%/%25}
        text=${text//;/%3B}
        text=${text//\\/%5C}
        text=${text//$'\n'/%0A}
        text=${text//$'\t'/%09}
        _lattice_plain=${text//[[:cntrl:]]/}
    }

    _lattice_prompt() {
        local code=$? now=${EPOCHREALTIME/[.,]/} took= folder=$PWD last step result=';;'
        last=$(HISTTIMEFORMAT= builtin history 1)
        [[ $last =~ ^\ *([0-9]+)\*?\ *(.*)$ ]]
        if [[ -n $_lattice_began ]]; then
            ((_lattice_began)) && took=$(((now - _lattice_began) / 1000))
            _lattice_plain=
            [[ ${BASH_REMATCH[1]} != "$_lattice_history" ]] && _lattice_encode "${BASH_REMATCH[2]}"
            result="$code;$took;$_lattice_plain"
        fi
        _lattice_history=${BASH_REMATCH[1]}
        _lattice_began=
        [[ -n $MSYSTEM ]] && folder=$(builtin pwd -W)
        _lattice_encode "$folder"
        _lattice_number=$((_lattice_number + 1))
        _lattice_now="$_lattice_tag;$_lattice_number;$_lattice_plain;$result"
        for step in "${_lattice_before[@]}"; do
            _lattice_code "$code"
            eval "$step"
        done
        [[ ${PROMPT_COMMAND[*]} == _lattice_prompt ]] || _lattice_before=()
        [[ $PS1 == *_lattice_now* ]] ||
            PS1='\[\e]8;;${_lattice_now}\a\]'"$PS1"'\[\e]8;;${_lattice_tag}\a\]'
        [[ $PS0 == *_lattice_began* ]] ||
            PS0='\e]8;;\a${_lattice_began:$((_lattice_began=${EPOCHREALTIME/[.,]/}+0,0)):0}'"$PS0"
        return "$code"
    }

    unset PROMPT_COMMAND
    PROMPT_COMMAND=_lattice_prompt
fi
