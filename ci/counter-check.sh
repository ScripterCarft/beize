#!/usr/bin/env bash
# Counter-check: puts a fault in and requires a check to find it, for the
# reason given. In an overlay of its own over the working tree, which stays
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
# if the check found the fault, 1 if not, 2 if the fault could not be put in.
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
    # The overlay's own files may not lie in the tree below it.
    cache=${XDG_CACHE_HOME:-$HOME/.cache}/beize
    mkdir -p "$cache"
    base=$(mktemp -d "$cache/counter-check.XXXXXX")
    mkdir "$base/upper" "$base/work"
    trap 'chmod -R u+rwX "$base" 2>/dev/null; rm -rf "$base"' EXIT
    status=0
    unshare --user --map-current-user --keep-caps --mount \
        "$self" --mount "$base" "$@" || status=$?
    exit "$status"
fi

base=$2
shift 2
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
    cat "$base/fault" > "$3"
    faults=$((faults + 1))
    shift 3
done
[ $# -gt 1 ] && [ -n "$wanted" ] && [ $faults -gt 0 ] || {
    sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$self" >&2
    exit 2
}
shift
echo "==> with the fault: $*" >&2
if "$@" < /dev/null > "$base/log" 2>&1; then
    echo "NOT FOUND: green with the fault" >&2
    exit 1
fi
if ! grep -a -F -- "$wanted" "$base/log" | tail -n 3 | cut -c1-400; then
    tail -n 30 "$base/log" >&2
    echo "NOT FOUND: red, but it did not say \"$wanted\"" >&2
    exit 1
fi
echo "found: red with the fault, as it should be" >&2
