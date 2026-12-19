#!/usr/bin/env bash
# Gives every source file cargo compiles the time its content came about.
#
# bz tells a change by a file's content, cargo by its date. A file put back
# with its old date (`cp -a`) was a change to bz and none to cargo: cargo
# left the old program, and bz stored it under the new content's stamp
# (19.12., four test runs with the wrong compositor). Cargo's own cure,
# `-Z checksum-freshness`, is unstable. So before each run: a file whose
# content changed since the last one gets the time now, and one whose
# content did not gets the time back it had – a checkout, which dates
# everything anew, then recompiles nothing.
#
# Run from the repository's root, by `bz` before it calls cargo.
set -euo pipefail
export LC_ALL=C
record=build/work/source-times
mkdir -p build/work
work=$(mktemp -d build/work/source-times.XXXXXX)
trap 'rm -rf "$work"' EXIT

# What cargo reads: the workspace, and the one file bz includes from the
# image (tools/bz/src/image.rs).
sources=(os tools system/usr/lib/beize/loader.conf Cargo.toml Cargo.lock rust-toolchain.toml)
find "${sources[@]}" -name target -prune -o -type f -printf '%T@ %p\n' | sort -k2 > "$work/times"
cut -d ' ' -f 2- "$work/times" | tr '\n' '\0' | xargs -0 sha256sum > "$work/sums"
touch -a "$record"
# As find prints it: ten decimals.
now=$(date +%s.%N)0
awk -v now="$now" -v work="$work" '
    { path = substr($0, index($0, " ") + 1) }
    FILENAME == ARGV[1] { split($0, f, " "); p = substr($0, length(f[1]) + length(f[2]) + 3)
                          sum[p] = f[1]; time[p] = f[2]; next }
    FILENAME == ARGV[2] { is[path] = $1; next }
    { p = substr($0, 67); s = substr($0, 1, 64)
      at = (p in sum && sum[p] == s) ? time[p] : now
      print s, at, p > (work "/record")
      if (is[p] != at) print at " " p > (work "/set") }
' "$record" "$work/times" "$work/sums"
if [ -e "$work/set" ]; then
    while IFS= read -r line; do
        touch -m -d "@${line%% *}" -- "${line#* }"
    done < "$work/set"
fi
mv "$work/record" "$record"
