#!/usr/bin/env bash
# Full system check as run by CI: build the whole system from source and boot
# it. Runs in Beize's buildroot (ADR 0021) – the CI's container image – with
# root privileges and ideally /dev/kvm.
#
# Two levels, as in Chromium's and Fedora's CI: SMOKE=quick on every push
# (install and two boots of each variant with all checks of an ordinary
# start: a fixed budget of about five minutes), SMOKE=full every night and
# before every release (every scenario, on the desktop – what computers
# get). New scenarios go into the full level, never into every push.
#
# PART says which part of it this computer does, so several share the work:
# base, desktop, or a share of the desktop's scenarios (2/4, `bz smoke
# --share`); all, as by hand, is everything. Two parts only the night has:
# self, the test system tested itself (ci/self-check.sh), and pictures, the
# gallery, which is red if it does not get to a state it shows.
set -euo pipefail
cd "$(dirname "$0")/.."

SMOKE=${SMOKE:-full}
PART=${PART:-all}
case $SMOKE:$PART in
    quick:all | quick:base | quick:desktop) smoke=(--quick) ;;
    full:all | full:base | full:desktop) smoke=() ;;
    full:[0-9]*/[0-9]*) smoke=(--share "$PART") ;;
    full:pictures) smoke=(--only gallery --only control-center) ;;
    full:self) smoke=() ;;
    *) echo "SMOKE must be quick or full, PART all, base, desktop or, in full, self, pictures or a share like 2/4; not $SMOKE and $PART" >&2; exit 1 ;;
esac

# What the build runs on (build jobs and test VMs follow from it).
echo "build host: $(nproc) CPUs, $(awk '/MemTotal/ {printf "%.1f", $2 / 1048576}' /proc/meminfo) GiB, $(df -h --output=avail . | tail -1) free"
# GitHub's runners differ: a start over its time budget is read by this.
echo "CPU:$(sed -n 's/^model name.*://p' /proc/cpuinfo | head -n 1)"
echo "buildroot: $(cat /etc/beize-buildroot)"

# Every source's signature again (CI: weekly and by hand); a build verifies
# new sources itself.
if [ "${VERIFY_SOURCES:-true}" = true ]; then
    ./bz verify
fi
# The base on its own (ADR 0025): it builds and passes its smoke test without
# a package of the desktop. Free space after each step: a full build is close
# to what a runner has.
if [ "$PART" = all ] || [ "$PART" = base ]; then
    ./bz build --locked --variant base
    ci/digest.sh
    df -h .
    ./bz smoke --quick --variant base
fi
# The desktop on top, from the same packages.
if [ "$PART" != base ]; then
    ./bz build --locked --variant desktop
    df -h .
    if [ "$PART" = self ]; then
        ci/self-check.sh
    else
        ./bz smoke "${smoke[@]}" --variant desktop
    fi
fi
df -h .
