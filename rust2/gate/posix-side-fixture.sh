#!/bin/bash
# The POSIX namespace is mutable test input, not a shared installation.
# Recreate it for each side/case: otherwise driver `mkdir /tmp/x` leaves x
# behind for product `mkdir /tmp/x`, scoring "File exists" against GNU's 0.
prepare_posix_side_fixture() {
    local side_art="$1" exe="$2"
    rm -rf "$side_art"
    mkdir -p "$side_art/root/usr/bin" \
        "$side_art/tmp/winuxcmd-gate-posix" \
        "$side_art/tmp/var/tmp/winuxcmd-gate-posix" \
        "$side_art/home/winuxcmd-gate"
    local leaf
    for leaf in seq echo; do
        cp -f "$exe" "$side_art/root/usr/bin/$leaf.exe" 2>/dev/null
    done
}
