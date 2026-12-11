#!/bin/bash
# A monitor for the smoke test (tools/bz/src/vm/smoke/sound.rs), in the
# brightness service's place: no screen of QEMU's speaks DDC/CI. It answers
# the shell as the service does (io.beize.Brightness) for a screen "DP-1"
# whose brightness is the number in the file $1; without the file, there is
# no such screen. The connection is stdin, as the service's.
while IFS= read -r -d '' call; do
    case $call in
        *io.beize.Brightness.Set*)
            value=${call##*\"value\":}
            echo "${value%%\}*}" > "$1" || exit
            printf '{"parameters":{}}\0' >&0
            ;;
        *)
            screens=
            if [ -e "$1" ]; then
                screens="{\"name\":\"DP-1\",\"value\":$(< "$1"),\"max\":100}"
            fi
            continues=
            case $call in *'"more":true'*) continues=',"continues":true' ;; esac
            printf '{"parameters":{"screens":[%s]}%s}\0' "$screens" "$continues" >&0
            ;;
    esac
done
