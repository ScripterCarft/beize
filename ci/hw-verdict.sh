#!/bin/bash
# What a hardware test found, at its end and in one look: green, RED or not
# measured. Reads the logs hw-test.sh collected; changes nothing.
#
#   ci/hw-verdict.sh RESULTS     the checks every build must pass, on the results
#                              directory (here or on the PC)
#
# hw-test.sh of a measurement build (ci/measure.sh) sources it from the stick,
# adds what that build measures and asks for the verdict:
#
#   . "$here/hw-verdict.sh"
#   hw_common "$out"
#   want  "the desktop takes the mode over" "$out/user-journal.log" 'mode: taken over'
#   never "no modeset at signing in" "$out/user-journal.log" 'mode: set'
#   hw_verdict
#
# A log that is missing or empty is never green: nothing was measured.

hw_green=() hw_red=() hw_open=()

# want WHAT FILE PATTERN: green if the log has a line like it.
want() {
    if [ ! -s "$2" ]; then
        hw_open+=("$1 (${2##*/} fehlt)")
    elif grep -aqE -- "$3" "$2"; then
        hw_green+=("$1")
    else
        hw_red+=("$1: nicht in ${2##*/}")
    fi
}

# never WHAT FILE PATTERN: green if the log has no line like it; else the
# first one is shown.
never() {
    local found
    if [ ! -s "$2" ]; then
        hw_open+=("$1 (${2##*/} fehlt)")
    elif found=$(grep -aE -m 1 -- "$3" "$2"); then
        hw_red+=("$1: $(cut -c1-150 <<< "$found")")
    else
        hw_green+=("$1")
    fi
}

# at FILE PATTERN: when the first line like it was logged, in ms since the start.
at() {
    grep -aE -m 1 -- "$2" "$1" 2> /dev/null | sed -nE 's/^\[ *([0-9]+)\.([0-9]{3}).*/\1\2/p'
}

# The keyboard works soon after the password field shows. It hangs off a hub
# behind a hub: 1.9 to 2.3 s, once 6 (24.12.). The owner's by its name, for
# mice call themselves keyboards too, and where it first appears: one that
# never does is the failure looked for.
keyboard_in_time() {
    local what="Tastatur höchstens 2,5 s nach der Anmeldung" shows types
    shows=$(at "$2" 'beize-login: the greeter shows$')
    types=$(at "$1" 'kernel: input: .*Neo Code 75.* as /devices/.*/usb')
    if [ -z "$shows" ]; then
        hw_open+=("$what (keine Anmeldung im Protokoll)")
    elif [ -z "$types" ]; then
        hw_red+=("$what: die Tastatur kam nie")
    elif [ $((10#$types - 10#$shows)) -le 2500 ]; then
        hw_green+=("$what")
    else
        hw_red+=("$what: $((10#$types - 10#$shows)) ms")
    fi
}

# What every build must pass, whatever it measures.
hw_common() {
    local out=$1
    want "Anmeldung erschienen" "$out/system-journal.log" 'beize-login: the greeter shows'
    keyboard_in_time "$out/kernel.log" "$out/system-journal.log"
    want "Desktop erschienen" "$out/system-journal.log" "beize-login: .*'s desktop shows"
    want "Bild von der Grafikkarte (nouveau)" "$out/user-journal.log" 'GPU /dev/dri/card[0-9]+ \(nouveau\)'
    want "Monitor mit 240 Hz" "$out/user-journal.log" 'at 240 Hz'
    # Only the first start of a new system is counted, and marked; a test in
    # two rounds collects the logs in the second.
    local marked=$out/system-journal.log
    if grep -aqs "Marked boot as 'good'" "$out/previous-boot.log"; then marked=$out/previous-boot.log; fi
    want "Start als gut vermerkt" "$marked" "Marked boot as 'good'"
    never "kein Dienst gescheitert" "$out/system-journal.log" 'systemd\[1\]: .*(Failed with result|Failed to start)'
    never "kein Dienst des Desktops gescheitert" "$out/user-journal.log" 'systemd\[[0-9]+\]: .*(Failed with result|Failed to start)'
    never "kein Absturz" "$out/system-journal.log" 'code=dumped|segfault at|dumped core'
    never "kein Fehler im Kernel" "$out/kernel.log" 'kernel: .*(BUG:|WARNING: |Oops|Kernel panic|general protection|soft lockup|blocked for more than)'
    never "keine Störung der Grafikkarte" "$out/kernel.log" 'nouveau.*(timeout|fault|hang|killed|reset)'
    want "Herunterfahren davor zu Ende" "$out/previous-boot.log" 'systemd-shutdown\[1\]: Sending SIGTERM to remaining processes'
}

# The verdict; fails unless everything is green.
hw_verdict() {
    local line
    echo
    echo "== Ergebnis: ${#hw_green[@]} grün, ${#hw_red[@]} rot, ${#hw_open[@]} nicht gemessen"
    for line in "${hw_green[@]}"; do echo "  grün  $line"; done
    for line in "${hw_open[@]}"; do echo "  OFFEN $line"; done
    for line in "${hw_red[@]}"; do echo "  ROT   $line"; done
    [ ${#hw_red[@]} = 0 ] && [ ${#hw_open[@]} = 0 ] && [ ${#hw_green[@]} -gt 0 ]
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
    [ -d "${1:-}" ] || { sed -n '2,/^$/{/^$/d;s/^# \{0,1\}//;p}' "$0" >&2; exit 2; }
    hw_common "$1"
    hw_verdict
fi
