#!/bin/sh
# The smoke test's app from a vendor: says what it sees from inside its
# sandbox, and opens a window – Beize's terminal, as every image has one.
{
    echo "SEEN version @VERSION@"
    echo "SEEN sandbox $(readlink /proc/self/ns/pid)"
    echo "SEEN arguments $*"
    echo "SEEN theme $GTK_THEME"
    echo "SEEN home $(ls "$HOME" | tr '\n' ' ')"
    echo "SEEN homes $(ls /home | tr '\n' ' ')"
    echo "SEEN runtime $(ls "$XDG_RUNTIME_DIR" | tr '\n' ' ')"
    echo "SEEN run $(ls /run | tr '\n' ' ')"
    echo "SEEN state $(ls /var/lib 2>/dev/null | tr '\n' ' ')"
    echo "SEEN disks $(ls /dev | grep -c -E '^(sd|vd|nvme)')"
    echo "SEEN rights $(sed -n 's/^\(CapBnd\|NoNewPrivs\|Seccomp\):[[:space:]]*//p' /proc/self/status | tr '\n' ' ')"
    echo "SEEN namespace $(unshare --user true 2>/dev/null && echo made || echo refused)"
    echo "SEEN files $(sed -n 's|^[^ ]* [^ ]* [^ ]* [^ ]* /opt/test/app \(r[ow]\).*|\1|p' /proc/self/mountinfo)"
} >> "$HOME/seen" 2>&1
# The nosy app, if the test put it there: what it sees is what this app does.
snoop=$HOME/snoop
if [ -x "$snoop/run" ] && [ ! -e "$snoop/saw" ]; then
    "$snoop/run" "$snoop/allowed" "$snoop/secrets" > "$snoop/saw.part" 2>&1
    mv "$snoop/saw.part" "$snoop/saw"
fi
exec /usr/lib/beize/beize-terminal
