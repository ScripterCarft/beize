#!/usr/bin/env bash
# The test system tests itself: a fixed set of faults, each put into a copy
# (ci/counter-check.sh), and each has to be found, with the reason a person
# would need to read. Every night (ci/system.sh, PART=self), so that a new
# function has to prove itself and not the tools it is tested with.
#
#   ci/self-check.sh          all of it, some minutes
#   ci/self-check.sh --only TEXT   the faults whose name has TEXT
#   ci/self-check.sh --fits   only whether each fault can still be put in:
#                             code it changes may have moved (`bz check`)
#
# A fault that no longer fits: the code changed; write it anew, do not drop
# it. A new kind of trap gets a fault here.
set -euo pipefail
cd "$(dirname "$0")/.."

fits='' only=''
case ${1:-} in
    --fits) fits=1 ;;
    --only) only=${2:?which} ;;
    '') ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
esac
smoke=tools/bz/src/vm/smoke
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
names=()

# fault NAME TEXT (SED FILE)... -- COMMAND...: TEXT is what the red run says.
fault() {
    local name=$1 text=$2 faults=()
    shift 2
    [[ $name == *"$only"* ]] || return 0
    while [ "$1" != -- ]; do
        if sed "$1" "$2" | cmp -s - "$2"; then
            echo "FAILED: the fault \"$name\" changes nothing in $2 any more: write it anew" >&2
            exit 1
        fi
        faults+=(-e "$1" "$2")
        shift 2
    done
    [ -z "$fits" ] || return 0
    # A desktop in a VM is drawn by the CPUs: no more at once than they carry.
    while [ "$(jobs -pr | wc -l)" -ge $(($(nproc) / 10 + 1)) ]; do
        wait -n || true
    done
    local n=${#names[@]}
    (
        ci/counter-check.sh -w "$text" "${faults[@]}" "$@" < /dev/null > "$out/$n" 2>&1 \
            && : > "$out/$n.found"
    ) &
    names+=("$name")
}

[ -n "$fits$only" ] || ci/counter-check-test.sh

# How a scenario may be written.
fault 'a pause that guesses' 'wait for what you wait for' \
    's/^    let said = paced_said(shell, UNIT)?;/    std::thread::sleep(Duration::from_secs(1));\n&/' $smoke/desktop/frames.rs \
    -- ./bz exec cargo test -q -p bz every_pause
fault 'a wait that counts by hand' 'cannot find function `wait_until_said`' \
    's/^    let said = paced_said(shell, UNIT)?;/    wait_until_said(shell, "", "x", 1)?;\n&/' $smoke/desktop/frames.rs \
    -- ./bz exec cargo check -q -p bz
fault 'a pause whose time is put in' 'fixed pauses' \
    's/^    home(&shell)?;/&\n    shell.capture(\&format!("sleep {}", AHEAD.as_secs()))?;/' $smoke/desktop/files.rs \
    -- ./bz exec cargo test -q -p bz no_pause_is_added
# What holds a push.
fault 'a gate that lets go before it judged' 'before it is judged' \
    's/^    let slow = still_slow(took, times, again)?;/    fs::write(passed(paths), tree)?;\n&/' tools/bz/src/check.rs \
    -- ./bz exec cargo test -q -p bz a_slower_gate
fault 'a run that does not say what it computed' 'a_runs_times_are_kept' \
    's/line(&name(d.scenario), d.took, d.cpu)/line(\&name(d.scenario), d.took, Duration::ZERO)/' $smoke/mod.rs \
    -- ./bz exec cargo test -q -p bz a_runs_times
fault 'a window that ends by a guessed time' 'the window stays until the test ends it' \
    's|/run/t/beize-testclient --paced window|/run/t/beize-testclient --seconds 9 --paced window|' $smoke/desktop/frames.rs \
    -- ./bz exec cargo test -q -p bz no_window_ends
fault 'a query that fails before the first answer' '`| found` instead of `| grep`' \
    "s/| found '^window '/| grep '^window '/" $smoke/desktop/mod.rs \
    -- ./bz exec cargo test -q -p bz a_query_that
# The product says a place, and it is the wrong one.
fault 'a menu that says the wrong place' 'a press at Copy' \
    's|(r.y + r.h / 2.0) as i32|(r.y + r.h * 1.5) as i32|' os/beize-ui/src/menu.rs \
    -- ./bz exec cargo test -q -p beize-ui
# In the VM: a step that fails in the middle of a command, a service that is
# not as it should be, an app that does not answer, input that is lost.
fault 'a guest command that fails unnoticed' '(exit status 0) in `false; for i in' \
    's/"for i in $(seq 300); do \[ \\"$({KEYBOARD_BYTES})/"false; for i in $(seq 300); do [ \\"$({KEYBOARD_BYTES})/' $smoke/desktop/wait.rs \
    -- ./bz smoke --only desktop-menus
fault 'a check of what runs' 'without its system call filter' \
    's/SECCOMP-2/SECCOMP-9/' $smoke/access.rs \
    -- ./bz smoke --only privileges
fault 'an app that keeps quiet' 'its app did not say its rows' \
    's/info!("menu rows: {}"/info!("menu: {}"/' os/beize-terminal/src/main.rs \
    -- ./bz smoke --only desktop-menus
fault 'keys lost by a busy desktop' 'first look here: keys or moves were lost' \
    's/^        InputEvent::Keyboard { event } => key::<LibinputInputBackend>(state, &event),/        InputEvent::Keyboard { event } => { std::thread::sleep(std::time::Duration::from_millis(60)); key::<LibinputInputBackend>(state, \&event) }/' os/beize-compositor/src/input.rs \
    's/^const KERNEL_KEEPS: usize = 63;/const KERNEL_KEEPS: usize = 6300;/' tools/bz/src/vm/console.rs \
    -- ./bz smoke --only desktop-menus

if [ -n "$fits" ]; then
    exit 0
fi
wait
[ ${#names[@]} -gt 0 ] || { echo "no fault is called \"$only\"" >&2; exit 2; }
failed=0
for n in "${!names[@]}"; do
    if [ -e "$out/$n.found" ]; then
        echo "  ok: found: ${names[$n]}"
    else
        failed=$((failed + 1))
        echo "FAILED: not found, or proves nothing: ${names[$n]}" >&2
        tail -n 40 "$out/$n" | cut -c1-600 >&2
    fi
done
[ $failed = 0 ] || { echo "$failed of ${#names[@]} faults were not found: the test system is at fault" >&2; exit 1; }
echo "the test system found all ${#names[@]} faults"
