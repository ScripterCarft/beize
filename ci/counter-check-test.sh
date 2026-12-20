#!/usr/bin/env bash
# Tests ci/counter-check.sh: what every other check is proven with must not
# say "found" when nothing was proven. Some seconds each, no VM.
set -euo pipefail
cd "$(dirname "$0")/.."
file=$(mktemp ci/counter-check-test.XXXXXX)
new=$file.new
made=target/buildroot/counter-check-test.$$
out=$(mktemp)
trap 'rm -f "$file" "$new" "$made" "$out"' EXIT
echo good > "$file"

# expect STATUS TEXT NAME ARGUMENTS...: what it ends with and says
expect() {
    local status=$1 text=$2 name=$3 is=0
    shift 3
    ci/counter-check.sh "$@" > "$out" 2>&1 || is=$?
    if [ "$is" != "$status" ] || ! grep -qF -- "$text" "$out"; then
        echo "FAILED: $name: ended with $is, not $status, or did not say \"$text\":" >&2
        cat "$out" >&2
        exit 1
    fi
    echo "  ok: $name"
}
check='grep -q good "$1" || { echo it is bad; exit 1; }'
bad=(-e s/good/bad/ "$file")
run=(-- bash -c "$check" - "$file")

expect 0 'found: red with the fault' 'a fault found' -w 'it is bad' "${bad[@]}" "${run[@]}"
expect 1 'NOT FOUND: green' 'a check that misses the fault' -w 'it is bad' "${bad[@]}" -- test -e "$file"
expect 1 'NOT FOUND: red, but' 'red for another reason' -w 'another reason' "${bad[@]}" "${run[@]}"
expect 1 'PROVES NOTHING: red without' 'a check that is always red' -w 'it is bad' "${bad[@]}" \
    -- bash -c 'echo it is bad; exit 1' -
expect 2 'changes nothing' 'a fault that changes nothing' -w 'it is bad' -e s/none/bad/ "$file" "${run[@]}"
[ "$(cat "$file")" = good ] || { echo "FAILED: the fault reached the working tree" >&2; exit 1; }

# Beside a run: it started once it made its overlay's log.
# beside COMMAND...: does it while the next run waits for it
beside() {
    (
        until compgen -G "${XDG_CACHE_HOME:-$HOME/.cache}/beize/counter-check.*/log" > /dev/null; do
            sleep 0.1
        done
        "$@"
    ) &
}
slow=(-- bash -c "sleep 4; $check" - "$file")
beside touch "$made"
expect 1 'PROVES NOTHING: the working tree changed' 'built beneath a run' -w 'it is bad' "${bad[@]}" "${slow[@]}"
wait
beside touch "$new"
expect 1 'PROVES NOTHING: the working tree changed' 'a new file beneath a run' -w 'it is bad' "${bad[@]}" "${slow[@]}"
wait
rm "$new"
beside sh -c "echo bad > $file"
expect 0 'found: red with the fault' 'a source edited beside a run does not reach it' \
    -w 'it is bad' "${bad[@]}" "${slow[@]}"
wait
echo "counter-check.sh does what it says"
