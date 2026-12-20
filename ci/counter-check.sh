#!/usr/bin/env bash
# Counter-check: puts a fault in and requires a check to find it, for the
# reason given – and, at the same time, to be green without the fault: one
# that is always red finds nothing. Each in an overlay of its own over the
# working tree, which stays as it is, and several run at once. The sources are
# copied as it starts: edits beside it do not reach it. What was built is not:
# should `./bz` build in the working tree meanwhile, the run says that it
# proves nothing, whatever came out.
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
# Ends with 0 if the check found the fault, 1 if not or if it proves nothing,
# 2 if the fault could not be put in. ci/counter-check-test.sh tests it.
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
    others=''
    for old in "$cache"/counter-check.*/; do
        [ "$old" -ef "$base" ] && continue
        if [ ! -e "$old/lock" ] || flock -n "$old/lock" true; then
            drop "$old"
        else
            others=1
        fi
    done
    if [ -n "$control" ]; then
        trap 'kill -- "-$control" 2>/dev/null || true; rm -f "$control_log"; drop "$base"' EXIT
    else
        trap 'drop "$base"' EXIT
    fi
    cd "$repo"
    # bz itself up to date first: the next `./bz` beside this run then finds
    # nothing to build. Not under a run that began before.
    if [ -z "$others" ]; then
        ./bz exec cargo build --quiet --profile bz -p bz < /dev/null 8>&- 9>&- || exit 2
    fi
    sources() { git ls-files -z --cached --others --exclude-standard | sort -zu; }
    sources > "$base/sources"
    # Not one deleted, but still in the index.
    while IFS= read -r -d '' file; do
        [ ! -e "$file" ] && [ ! -L "$file" ] || printf '%s\0' "$file"
    done < "$base/sources" | xargs -0 cp -a --parents -t "$base/upper" --
    : > "$base/started"
    # What came into the working tree since, and the run could see: what a
    # build makes, and files that are new.
    changed() {
        # The buildroot's own (./bz sets it); in the CI, whose jobs run in the
        # buildroot from the start, Cargo's usual one.
        local target=target/buildroot
        [ ! -e /etc/beize-buildroot ] || target=${CARGO_TARGET_DIR:-target}
        local made=("$target" build/out build/sysroot build/tools build/manifests
            build/work/stamps build/work/cargo-target build/work/variant-*/usr-tree
            build/work/variant-*/test-medium.erofs)
        find "${made[@]}" -type f -cnewer "$base/started" 2>/dev/null || true
        sources | comm -z -13 "$base/sources" - | tr '\0' '\n'
    }
    exec 8>&-
    status=0
    unshare --user --map-current-user --keep-caps --mount \
        "$self" --mount "$base" "$@" || status=$?
    changed > "$base/changed"
    if [ -s "$base/changed" ] && [ "$status" != 2 ]; then
        echo "PROVES NOTHING: the working tree changed beneath it, $(wc -l < "$base/changed") files:" >&2
        head -n 5 "$base/changed" >&2
        echo "Let ./bz finish there first, or start it after this run." >&2
        status=1
    fi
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
