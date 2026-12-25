#!/bin/bash
# A measurement build for the owner's PC, in three steps (docs/werkbank.md, "Messbau").
# It has a folder of its own, ../beize-mess, a clone with its own build: the
# work on main goes on beside it, also while it waits for the owner.
#
#   ci/measure.sh start 0.5.128   in the main folder: branch
#                                 measure/desktop-0.5.128 from main in
#                                 ../beize-mess, with the last one's
#                                 hw-test.sh and kernel/measure (less what
#                                 kernel/patches has now); the rest happens
#                                 there: edit hw-test.sh (only what this build
#                                 measures, with want and never of
#                                 ci/hw-verdict.sh) and add MEASURE lines to
#                                 the code
#   ci/measure.sh finish          commit, tag (also in the main folder), build,
#                                 the whole smoke test, and the stick's files
#                                 in build/out/desktop/stick; the owner then
#                                 runs `./bz release` there
#   ci/measure.sh stick           the release and the stick's files onto the
#                                 stick BEIZE at D:, compared with what the
#                                 stick itself holds
#
# Measurement code never reaches main: it lives on its branch only.
set -euo pipefail
cd "$(dirname "$0")/.."

here=$(pwd)
mess=$(dirname "$here")/beize-mess
stick_dir=build/out/desktop/stick
fail() { echo "measure: $*" >&2; exit 1; }

case ${1:-} in
start)
    version=${2:-}
    [[ $version =~ ^0\.5\.[0-9]+$ ]] || fail "start needs a version like 0.5.128"
    [ "$(git branch --show-current)" = main ] || fail "start from main"
    [ -z "$(git status --porcelain)" ] || fail "main has uncommitted changes"
    git rev-parse -q --verify "refs/tags/measure/desktop-$version" >/dev/null \
        && fail "measure/desktop-$version exists already"
    if [ ! -d "$mess" ]; then
        # With the build as it is here, or everything would be built from nothing.
        echo "$mess: a clone of this folder, with its build"
        git clone -q "$here" "$mess"
        mkdir "$mess/build"
        find build -mindepth 1 -maxdepth 1 ! -name buildroot -exec cp -a -t "$mess/build" {} +
        # The build's own system belongs to other users and never changes.
        ln -s "$here/build/buildroot" "$mess/build/buildroot"
        for key in core.hooksPath user.name user.email; do
            git -C "$mess" config "$key" "$(git config "$key")"
        done
    fi
    cd "$mess"
    [ -z "$(git status --porcelain)" ] || fail "$mess has uncommitted changes"
    git fetch -q --tags "$here" main
    git checkout -q --detach FETCH_HEAD
    last=$(git tag -l 'measure/desktop-*' --sort=-v:refname | head -n 1)
    git checkout -q -b "measure/desktop-$version"
    mkdir -p measure
    git show "refs/tags/$last:measure/hw-test.sh" | sed "s/0\.5\.[0-9]\+/$version/g" > measure/hw-test.sh
    # What it runs besides, such as the sleep loop.
    for script in $(git ls-tree --name-only "refs/tags/$last" measure/); do
        [ "$script" = measure/hw-test.sh ] || git show "refs/tags/$last:$script" > "$script"
    done
    # Its last word is the verdict (ci/hw-verdict.sh).
    grep -q '^ *hw_verdict' measure/hw-test.sh || cat >> measure/hw-test.sh <<'END'

# What is green, what is red and what was not measured.
. "$here/hw-verdict.sh"
hw_common "$out"
# What this build measures, with want and never:
hw_verdict
END
    chmod +x measure/hw-test.sh
    if git cat-file -e "refs/tags/$last:kernel/measure" 2>/dev/null; then
        git checkout "refs/tags/$last" -- kernel/measure
        # One main took since (kernel/patches) would be applied twice.
        for patch in kernel/measure/*.patch; do
            if cmp -s "$patch" "kernel/patches/$(basename "$patch")"; then
                git rm -q -f "$patch"
                echo "on main already, dropped: $patch"
            fi
        done
    fi
    # The greeter and the lock write no core dump, for passwords are typed
    # there (LimitCORE=0). Here one names where they hung: the dump stays on
    # the encrypted disk, only the journal's stack trace goes to the stick. The
    # helpers that check a password keep theirs off.
    for unit in os/beize-login-ui/beize-login-ui.service os/beize-login-ui/beize-lock.service; do
        grep -q '^LimitCORE=0$' "$unit" || fail "$unit has no LimitCORE=0 to take out"
        sed -i '/^LimitCORE=0$/d' "$unit"
    done
    sed -i "s/^pub const OS_VERSION: &str = \".*\";/pub const OS_VERSION: \&str = \"$version\";/" \
        tools/bz/src/layout.rs
    echo "$mess: measure/desktop-$version from $last: edit measure/hw-test.sh (only what this"
    echo "build measures; looks go into the release message), add MEASURE lines, then"
    echo "ci/measure.sh finish"
    ;;
finish)
    branch=$(git branch --show-current)
    [[ $branch =~ ^measure/desktop-(0\.5\.[0-9]+)$ ]] || fail "finish on a measurement branch"
    version=${BASH_REMATCH[1]}
    bash -n measure/hw-test.sh || fail "measure/hw-test.sh does not parse"
    grep -q '^ *hw_verdict' measure/hw-test.sh || fail "measure/hw-test.sh gives no verdict (ci/hw-verdict.sh)"
    grep -q "\"$version\"" tools/bz/src/layout.rs || fail "layout.rs is not at $version"
    git add -A
    git commit -q -m "measure/desktop: version $version" -m "Measurement build on main (ci/measure.sh): main, kernel/measure, hw-test.sh and the MEASURE lines of this build.

Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>"
    git tag -f "measure/desktop-$version" >/dev/null
    # The main folder keeps every one: the next start takes the last.
    git -C "$(git config remote.origin.url)" fetch -q "$here" \
        "+refs/tags/measure/desktop-$version:refs/tags/measure/desktop-$version"
    ./bz build </dev/null
    ./bz smoke </dev/null
    rm -rf "$stick_dir"
    mkdir -p "$stick_dir"
    cp build/sysroot/usr/lib/beize/test/{beize-testclient,beize-ui-test,beize-load-test,beize-terminal-sample,beize-media-player,btmon,pacat,pactl} build/sysroot/usr/bin/wpctl \
        measure/*.sh ci/hw-verdict.sh "$stick_dir/"
    (cd "$stick_dir" && sha256sum -- * > SHA256SUMS)
    echo "measure/desktop-$version built and smoked; stick files in $stick_dir."
    echo "The owner: cd $here && ./bz release (1Password), then 'Release fertig'."
    ;;
stick)
    branch=$(git branch --show-current)
    [[ $branch =~ ^measure/desktop-(0\.5\.[0-9]+)$ ]] || fail "stick on the measurement branch"
    version=${BASH_REMATCH[1]}
    release=build/out/desktop/release/$version
    [ -d "$release" ] || fail "no release $release: the owner runs ./bz release first"
    [ -d "$stick_dir" ] || fail "no stick files: ci/measure.sh finish first"
    # Never onto another disk that happens to be D:.
    [ "$(powershell.exe -NoProfile -Command \
        "'{0} {1}' -f (Get-Partition -DriveLetter D | Get-Disk).BusType, (Get-Volume D).FileSystemLabel" \
        2>/dev/null | tr -d '\r')" = "USB BEIZE" ] || fail "D: is not the USB stick BEIZE"
    # Windows copies: through WSL's mount of D: it took four times as long.
    to_stick() {
        powershell.exe -NoProfile -Command "\$ErrorActionPreference = 'Stop'
            New-Item -ItemType Directory -Force '$2' | Out-Null
            Copy-Item -Recurse -Force '$(wslpath -w "$1")\\*' '$2'
            Write-VolumeCache D" </dev/null || fail "copying to $2 failed"
    }
    to_stick "$release" "D:\\beize-$version"
    to_stick "$stick_dir" "D:\\beize-test"
    # What the stick holds, not what Windows remembers of the writing.
    names=$(mktemp)
    held() {
        powershell.exe -NoProfile -ExecutionPolicy Bypass \
            -File "$(wslpath -w ci/stick-hashes.ps1)" -Dir "$1" -List "$(wslpath -w "$names")" \
            | tr -d '\r' | LC_ALL=C sort
    }
    ours() { (cd "$1" && find . -type f -printf '%P\0' | xargs -0 sha256sum) | LC_ALL=C sort; }
    for pair in "$release|D:\\beize-$version" "$stick_dir|D:\\beize-test"; do
        (cd "${pair%|*}" && find . -type f -printf '%P\n') > "$names"
        differs=$(LC_ALL=C comm -23 <(ours "${pair%|*}") <(held "${pair#*|}"))
        [ -z "$differs" ] || fail "not on the stick as built, ${pair#*|}: $differs"
    done
    rm -f "$names"
    echo "On the stick, read back from it: D:\\beize-$version and D:\\beize-test."
    ;;
*)
    sed -n '2,16p' "$0"
    exit 1
    ;;
esac
