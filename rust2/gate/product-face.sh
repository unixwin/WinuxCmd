#!/bin/bash
# Shared by run-gate.sh and its self-test.
# Refuse arbitrary scripts/stubs that merely return 0 for --version: they are
# not the product and can make exit-only rows vacuously green.
product_is_runnable() {
    local exe="$1" leaf="${1##*/}" version
    [ "${leaf,,}" = winuxcmd.exe ] && [ -f "$exe" ] || return 1
    if command -v timeout >/dev/null 2>&1; then
        version=$(timeout 10 "$exe" --version 2>/dev/null) || return 1
    else
        version=$("$exe" --version 2>/dev/null) || return 1
    fi
    case "$version" in
        'WinuxCmd '[0-9]*) return 0 ;;
        *) return 1 ;;
    esac
}

# Return 0 only for complete captures satisfying the row's existing GNU rule.
# stdout_match is exported to the caller for the evidence ledger.
product_compare() {
    local mode="$1" pdir="$2" gdir="$3" p_rc="$4" g_rc="$5"
    stdout_match=no
    case "$p_rc" in ''|*[!0-9]*) return 1 ;; esac
    case "$g_rc" in ''|*[!0-9]*) return 1 ;; esac
    [ -f "$pdir/.out" ] && [ -f "$gdir/.out" ] || return 1
    case "$mode" in
        sorted)
            local sort_bin="${GATE_SORT_BIN:-sort}"
            if LC_ALL=C "$sort_bin" "$pdir/.out" > "$pdir/.out.sorted" \
               && LC_ALL=C "$sort_bin" "$gdir/.out" > "$gdir/.out.sorted" \
               && cmp -s "$pdir/.out.sorted" "$gdir/.out.sorted"; then
                stdout_match=yes
            fi ;;
        *) cmp -s "$pdir/.out" "$gdir/.out" && stdout_match=yes ;;
    esac
    [ "$p_rc" = "$g_rc" ] || return 1
    case "$mode" in
        strict|sorted|posix) [ "$stdout_match" = yes ] ;;
        exit|posix-exit) return 0 ;;
        *) return 1 ;;
    esac
}
