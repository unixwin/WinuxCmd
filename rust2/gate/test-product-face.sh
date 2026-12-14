#!/bin/bash
# Harness regression tests only: no product claims and no case-table edits.
set -eu
source "$(dirname "$0")/product-face.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/p" "$scratch/g"
# A missing product and a success-only script are not a runnable product.
if product_is_runnable "$scratch/missing/winuxcmd.exe"; then exit 1; fi
printf '#!/bin/bash\nexit 0\n' > "$scratch/winuxcmd.exe"
chmod +x "$scratch/winuxcmd.exe"
if product_is_runnable "$scratch/winuxcmd.exe"; then exit 1; fi
echo 'product identity: 2 checks passed'
printf 'b\na\000z\n' > "$scratch/p/.out"
printf 'a\000z\nb\n' > "$scratch/g/.out"
reject() {
    if product_compare "$@"; then
        echo "unexpected pass: $*" >&2
        exit 1
    fi
}
reject strict "$scratch/p" "$scratch/g" 0 0
product_compare sorted "$scratch/p" "$scratch/g" 0 0
product_compare exit "$scratch/p" "$scratch/g" 0 0
reject posix "$scratch/p" "$scratch/g" 0 0
reject posix-exit "$scratch/p" "$scratch/g" 1 0
cp "$scratch/g/.out" "$scratch/p/.out"
product_compare strict "$scratch/p" "$scratch/g" 0 0
reject strict "$scratch/p" "$scratch/g" 1 0
reject exit "$scratch/p" "$scratch/g" MISSING MISSING
reject exit "$scratch/p" "$scratch/g" '' ''
# A failed sort must not inherit byte equality or reuse stale sorted files.
GATE_SORT_BIN=false reject sorted "$scratch/p" "$scratch/g" 0 0
rm "$scratch/p/.out"
reject exit "$scratch/p" "$scratch/g" 0 0
reject strict "$scratch/p" "$scratch/g" 0 0
echo 'product comparator: 12 checks passed'

source "$(dirname "$0")/posix-side-fixture.sh"
# No executable is launched: the test copies an inert file as fixture payload.
printf 'fixture' > "$scratch/exe"
prepare_posix_side_fixture "$scratch/namespace/rust" "$scratch/exe"
prepare_posix_side_fixture "$scratch/namespace/cpp" "$scratch/exe"
mkdir "$scratch/namespace/rust/tmp/winuxcmd-gate-posix/created"
[ ! -e "$scratch/namespace/cpp/tmp/winuxcmd-gate-posix/created" ]
prepare_posix_side_fixture "$scratch/namespace/rust" "$scratch/exe"
[ ! -e "$scratch/namespace/rust/tmp/winuxcmd-gate-posix/created" ]
[ -f "$scratch/namespace/cpp/root/usr/bin/seq.exe" ]
echo 'posix fixture isolation: 3 checks passed'
