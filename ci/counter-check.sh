#!/usr/bin/env bash
# Counter-check: puts a fault in and requires a check to find it, for the
# reason given – and, at the same time, to be green without the fault: one
# that is always red finds nothing. Each in an overlay of its own over the working tree, which stays
# as it is: work goes on beside it, and several run at once.
#
#   ci/counter-check.sh -w TEXT (-e SED FILE | -r COMMIT FILE)... -- COMMAND...
#
#   -w TEXT         what the red run must say: one that does not build, or is
#                   red for another reason, proves nothing
#   -e SED FILE     the fault: sed's expression on FILE
#   -r COMMIT FILE  the fault: FILE as it was in COMMIT
#
#   ci/counter-check.sh -w 'without its system call filter' \
#       -e 's/SECCOMP-2/SECCOMP-9/' tools/bz/src/vm/smoke/access.rs \
#       -- ./bz smoke --only privileges
#
# Do not change the working tree while it starts up and builds. Ends with 0
# if the check found the fault, 1 if not or if it is red without it too, 2 if the fault could not be put in.
# With 1 the whole log and those of failed scenarios stay, and it says where.
set -euo pipefail
self=$(readlink -f "$0")
repo=$(dirname "$(dirname "$self")")

if [ "${1:-}" = --mount ]; then
    base=$2
    shift 2
    mount -t overlay overlay \
        -o "lowerdir=$repo,upperdir=$base/upper,workdir=$base/work,userxattr" "$repo"
    exec setpriv --ambient-caps=-all --inh-caps=-all "$self" --inside "$base" "$@"
fi

if [ "${1:-}" != --inside ]; then
    control=''
    if [ "${1:-}" != --control ]; then
        control_log=$(mktemp)
        # A group of its own, so that all of it ends with this run.
        setsid "$self" --control "$@" < /dev/null > "$control_log" 2>&1 &
        control=$!
        trap 'kill -- "-$control" 2>/dev/null || true; rm -f "$control_log"' EXIT
    fi
    # The overlay's own files may not lie in the tree below it.
    cache=${XDG_CACHE_HOME:-$HOME/.cache}/beize
    mkdir -p "$cache"
    # One sets up at a time: a fresh one without its lock looks abandoned.
    exec 8> "$cache/setup"
    flock 8
    base=$(mktemp -d "$cache/counter-check.XXXXXX")
    mkdir "$base/upper" "$base/work"
    drop() { chmod -R u+rwX "$1" 2>/dev/null; rm -rf "$1"; }
    # Held by all that runs in here: what a killed run left has no holder.
    exec 9> "$base/lock"
    flock 9
    for old in "$cache"/counter-check.*/; do
        if [ ! -e "$old/lock" ] || flock -n "$old/lock" true; then
            drop "$old"
        fi
    done
    if [ -n "$control" ]; then
        trap 'kill -- "-$control" 2>/dev/null || true; rm -f "$control_log"; drop "$base"' EXIT
    else
        trap 'drop "$base"' EXIT
    fi
    exec 8>&-
    status=0
    unshare --user --map-current-user --keep-caps --mount \
        "$self" --mount "$base" "$@" || status=$?
    if [ "$status" = 1 ] && [ -e "$base/log" ]; then
        kept=$cache/kept/$(date +%Y%m%d-%H%M%S)-$$
        mkdir -p "$kept"
        cp "$base/log" "$kept/"
        cp "$base"/upper/build/work/logs/failed/* "$kept/" 2>/dev/null || true
        echo "the whole log: $kept" >&2
        # The newest ten.
        ls -d "$cache"/kept/*/ | head -n -10 | while read -r old; do rm -rf "$old"; done
    fi
    if [ -n "$control" ] && [ "$status" = 0 ]; then
        wait "$control" || status=$?
        if [ "$status" = 0 ]; then
            echo "found: red with the fault, as it should be, and green without it" >&2
        else
            cat "$control_log" >&2
        fi
    fi
    exit "$status"
fi

base=$2
shift 2
control=''
if [ "${1:-}" = --control ]; then
    control=1
    shift
fi
cd "$repo"
# Never a fault in the real tree.
[ "$(stat -f -c %T "$repo")" = overlayfs ] || { echo "no overlay; stopped" >&2; exit 2; }
wanted='' faults=0
while [ $# -gt 0 ] && [ "$1" != -- ]; do
    case $1 in
        -w)
            wanted=$2
            shift 2
            continue
            ;;
        -e) sed "$2" "$3" > "$base/fault" ;;
        -r) git show "$2:$3" > "$base/fault" ;;
        *)
            echo "unknown argument $1" >&2
            exit 2
            ;;
    esac
    if cmp -s "$base/fault" "$3"; then
        echo "the fault changes nothing in $3" >&2
        exit 2
    fi
    [ -n "$control" ] || cat "$base/fault" > "$3"
    faults=$((faults + 1))
    shift 3
done
[ $# -gt 1 ] && [ -n "$wanted" ] && [ $faults -gt 0 ] || {
    sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$self" >&2
    exit 2
}
shift
if [ -n "$control" ]; then
    "$@" < /dev/null > "$base/log" 2>&1 && exit 0
    tail -n 30 "$base/log" >&2
    echo "PROVES NOTHING: red without the fault too" >&2
    exit 1
fi
echo "==> with the fault, and beside it without: $*" >&2
if "$@" < /dev/null > "$base/log" 2>&1; then
    echo "NOT FOUND: green with the fault" >&2
    exit 1
fi
if ! grep -a -F -- "$wanted" "$base/log" | tail -n 3 | cut -c1-400; then
    tail -n 30 "$base/log" >&2
    echo "NOT FOUND: red, but it did not say \"$wanted\"" >&2
    exit 1
fi
