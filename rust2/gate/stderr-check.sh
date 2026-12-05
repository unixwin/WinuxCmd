#!/bin/bash
# gate/stderr-check.sh — byte-compare stderr of the Rust side against GNU
# for the rows of one case table, after a `run-gate.sh <cmd>` run
# (#1488 sed lane). run-gate.sh gates stdout + rc only; commands whose
# diagnostics are part of the contract (sed's "-e expression #N, char M"
# family, cmp's usage/EoF text) are checked here from the artifacts the gate
# already keeps:
#   Rust: target/gate/scratch/<id>.rust/.err
#   GNU : target/gate/gnu/<id>/.err
# win-mode rows are skipped (platform-inherent text). Rows listed in
# STDERR_ALLOW (comma-separated ids) are reported but do not fail.
#
# Fail-closed contract (2026-12-06): an earlier version silently dropped rows.
# The root cause was a stdin-eaten loop — the `head … | od … | tr … | head` in
# the DIFF branch inherited fd 0, which IS the table file, so the diagnostic
# preview consumed the following rows. With a dozen DIFF rows it reported
# 1 divergence where an honest scan of the SAME artifacts found 11. A checker
# that under-reports is worse than none, so this version:
#   * wraps the preview pipeline in `{ …; } </dev/null` so it cannot eat the
#     loop's stdin (and reads the source table from a temp file, not a
#     process substitution, which MSYS handles inconsistently);
#   * pins `cmp`/`head`/`od` to absolute system paths, not the product's
#     usr/bin on PATH, and HARD-FAILS if none resolve;
#   * COUNTS the rows it iterates and fails if that count != the table's
#     non-comment rows, so a dropped row is a red, never a quiet pass.
#
# Usage: bash gate/stderr-check.sh <cmd>
set -u
GATE_DIR="$(cd "$(dirname "$0")" && pwd)"
ART="$GATE_DIR/../target/gate"
cmd="${1:?usage: stderr-check.sh <cmd>}"
table="$GATE_DIR/cases/$cmd.tsv"
allow=",${STDERR_ALLOW:-},"

# Resolve byte tools to a non-product, non-ambiguous absolute path. The
# product puts its own applets on PATH (usr/bin, bin), which is exactly the
# shadowing that broke the old script; prefer the MSYS/Git-Bash system dirs.
pick_tool() {
    local tool="$1" c
    for c in \
        "/usr/bin/$tool" \
        "/bin/$tool" \
        "/c/Program Files/Git/usr/bin/$tool.exe" \
        "/c/Program Files/Git/usr/bin/$tool"; do
        if [ -x "$c" ] || [ -f "$c" ]; then printf '%s' "$c"; return 0; fi
    done
    return 1
}
CMP_BIN="$(pick_tool cmp)" || { echo "stderr-check: FATAL: no system cmp found (avoid the product usr/bin shadow)" >&2; exit 2; }
HEAD_BIN="$(pick_tool head)" || { echo "stderr-check: FATAL: no system head found" >&2; exit 2; }
OD_BIN="$(pick_tool od)" || { echo "stderr-check: FATAL: no system od found" >&2; exit 2; }

data_rows=$(grep -vc '^#\|^$' "$table" 2>/dev/null)
case "$data_rows" in ''|*[!0-9]*) data_rows=0 ;; esac

same=0; diff=0; allowed=0; missing=0; skipped=0; iterated=0
# Drive the loop from a temp file, NOT `while IFS=$'\t' read … < <(awk …)`:
# on this MSYS host the process-substitution + tab-IFS combination silently
# dropped rows (79 of 83 here), which is the same class of undercount the old
# script exhibited. awk splits the table deterministically into one
# "id<TAB>mode" per data row; a plain file read is stable, and the
# iterated==data_rows guard then catches any future drift.
pairs_tmp="$(mktemp 2>/dev/null || echo /tmp/stderr-check-pairs.$$)"
awk -F'\t' '!/^#/ && NF {print $1 "\t" $2}' "$table" > "$pairs_tmp"
while IFS=$'\t' read -r id mode; do
    case "$id" in ''|'#'*) continue ;; esac
    iterated=$((iterated+1))
    if [ "$mode" = win ]; then skipped=$((skipped+1)); continue; fi
    r="$ART/scratch/$id.rust/.err"; g="$ART/gnu/$id/.err"
    if [ ! -f "$r" ] || [ ! -f "$g" ]; then
        missing=$((missing+1)); echo "MISSING $id"; continue
    fi
    if "$CMP_BIN" -s "$r" "$g"; then
        same=$((same+1))
    elif [ "${allow#*,$id,}" != "$allow" ]; then
        allowed=$((allowed+1)); echo "ALLOWED $id"
    else
        diff=$((diff+1))
        echo "DIFF $id"
        # fd 0 of this shell IS the loop's table file. Every stage below
        # (od, tr, the trailing head) defaults to reading fd 0, so without the
        # group redirect they consume the following rows — the classic
        # stdin-eaten-loop undercount, and the real cause of the old script
        # dropping rows. The group's `</dev/null` covers every stage at once.
        echo "  rust: $({ "$HEAD_BIN" -c 200 "$r" | "$OD_BIN" -An -c | tr -s ' ' | "$HEAD_BIN" -3; } </dev/null)"
        echo "  gnu : $({ "$HEAD_BIN" -c 200 "$g" | "$OD_BIN" -An -c | tr -s ' ' | "$HEAD_BIN" -3; } </dev/null)"
    fi
done < "$pairs_tmp"
rm -f "$pairs_tmp"

echo "stderr-check $cmd: same=$same diff=$diff allowed=$allowed missing=$missing skipped=$skipped rows=$iterated/$data_rows"

# Fail-closed: any real divergence, any missing artifact, OR a row count that
# does not add up (the undercount class) is red.
status=0
[ "$diff" -eq 0 ] || status=1
[ "$missing" -eq 0 ] || status=1
if [ "$iterated" -ne "$data_rows" ]; then
    echo "stderr-check: FAIL: iterated $iterated rows but the table has $data_rows non-comment rows (dropped rows)" >&2
    status=1
fi
exit $status
