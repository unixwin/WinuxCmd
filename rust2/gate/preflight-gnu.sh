#!/bin/bash
# gate/preflight-gnu.sh — prove the GNU oracle side is real before scoring.
#
# The 2026 #1632 precedent: a gate run whose GNU leg never came up quietly
# compared the Rust side against `MISSING`, which is red for strict rows but
# vacuous for the win-mode rows and impossible to audit after the fact. The
# CI matrix job therefore runs this script inside WSL and THROWS on a non-zero
# exit instead of letting run-gate.sh score whatever the distro happens to
# have.
#
# Checks, all read-only:
#   1. every requested program resolves on the distro's PATH (run-gate.sh
#      invokes each through `env <name>`, so a missing name is a MISSING leg);
#   2. the resolved environment is GNU, shown by the distro's own
#      coreutils/findutils version banners (hostname/getconf are not
#      coreutils, so no per-name --version test is applied);
#   3. the GNU scratch root the runner uses is writable.
#
# Usage: bash gate/preflight-gnu.sh <scratch-root> <command> [...]
set -u

scratch="${1:-}"
if [ -n "$scratch" ]; then
    shift
else
    scratch="${GATE_GNU_REMOTE_ROOT:-/tmp/winuxcmd-gate}"
fi

if [ "$#" -eq 0 ]; then
    echo 'preflight: no command names given' >&2
    exit 2
fi

missing=0
for c in "$@"; do
    # TSV stems may differ from the program name (bracket.tsv drives `[`);
    # run-gate.sh's invocation_name() maps the same way.
    probe="$c"
    [ "$c" = bracket ] && probe='['
    # Commands with NO GNU oracle on purpose. cygpath is a Windows-only path
    # converter: Ubuntu ships no binary, and its gate table is win-mode only
    # (the preserved C++ body is the oracle), so run-gate.sh never reads the
    # GNU status for it. Requiring the name to resolve would only red a shard
    # that cannot have an oracle to prove — the #1632 guard below still checks
    # the distro's coreutils/findutils are real for every other program.
    case "$c" in
        cygpath)
            echo "preflight: $c has no GNU oracle (win-only table; C++ body is the oracle)" >&2
            continue ;;
    esac
    if ! command -v "$probe" >/dev/null 2>&1; then
        # A table with no GNU-comparing row never reads the GNU side: every row
        # is `win` (Rust status vs the C++ body) or `note`. Requiring the name
        # to resolve would abort the whole shard before any row is scored, and
        # because a preflight-killed shard uploads no ledger the aggregate then
        # reports every table in that shard as UNCOVERED - strictly worse than
        # leaving the command uncovered. Skip the probe for exactly that shape,
        # and only that shape: one `strict`/`sorted`/`exit`/`posix` row brings
        # the probe back.
        here=$(cd "$(dirname "$0")" && pwd)
        table="$here/cases/$c.tsv"
        if [ -f "$table" ] && ! awk -F'\t' '
                /^#/ { next }
                NF >= 2 && $2 ~ /^(strict|sorted|exit|posix|posix-exit)$/ { found=1; exit }
                END { exit found ? 0 : 1 }
            ' "$table"; then
            echo "preflight: $c has no GNU-comparing rows (win/note only); GNU side not required" >&2
            continue
        fi
        echo "preflight: MISSING GNU program: $c (probed as $probe)" >&2
        missing=1
    fi
done
[ "$missing" -eq 0 ] || exit 3

# `env` and `timeout` are the two wrappers run-gate.sh needs on every row.
for c in env timeout; do
    command -v "$c" >/dev/null 2>&1 || {
        echo "preflight: MISSING GNU wrapper: $c" >&2
        exit 3
    }
done

ls_version=$(ls --version 2>/dev/null | head -1)
xargs_version=$(xargs --version 2>/dev/null | head -1)
echo "preflight: $ls_version"
echo "preflight: $xargs_version"
case "$ls_version" in
    *GNU\ coreutils*) ;;
    *) echo 'preflight: ls is not GNU coreutils; the oracle side is not usable' >&2; exit 4 ;;
esac
case "$xargs_version" in
    *GNU\ findutils*) ;;
    *) echo 'preflight: xargs is not GNU findutils; the oracle side is not usable' >&2; exit 4 ;;
esac

mkdir -p "$scratch" 2>/dev/null && rm -rf "$scratch/.preflight" &&
    mkdir -p "$scratch/.preflight" || {
    echo "preflight: scratch root not writable: $scratch" >&2
    exit 5
}
rm -rf "$scratch/.preflight"
printf 'PREFLIGHT OK: progs=%s oracle="%s" scratch=%s\n' "$#" "$ls_version" "$scratch"
