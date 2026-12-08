#!/bin/bash
# gate/stderr-check.sh - byte-compare stderr of the Rust side against GNU
# for the rows of one case table, after a `run-gate.sh <cmd>` run
# (#1488 sed lane). run-gate.sh gates stdout + rc only; commands whose
# diagnostics are part of the contract (sed's "-e expression #N, char M"
# family) are checked here from the artifacts the gate already keeps:
#   Rust: target/gate/scratch/<id>.rust/.err
#   GNU : target/gate/gnu/<id>/.err
# win-mode rows are skipped (platform-inherent text). Rows listed in
# STDERR_ALLOW (comma-separated ids) are reported but do not fail.
#
# The table is read into memory first (mapfile) and every helper pipeline
# gets </dev/null. Reading the table from the loop's own stdin is what broke
# this script before: the `head|od|tr|head` used to print a DIFF resolves to
# the product's applets on MSYS, those applets consume stdin, and the loop
# then saw EOF early or skipped rows. Measured on nl's 82-row table: 14 rows
# visited, and the recorded "79/80 same" was a count over one sixth of it.
# A truncated visit is now a hard failure rather than a smaller number.
#
# Usage: bash gate/stderr-check.sh <cmd>
set -u
GATE_DIR="$(cd "$(dirname "$0")" && pwd)"
ART="$GATE_DIR/../target/gate"
cmd="${1:?usage: stderr-check.sh <cmd>}"
table="$GATE_DIR/cases/$cmd.tsv"
allow=",${STDERR_ALLOW:-},"

if [ ! -f "$table" ]; then
    echo "stderr-check $cmd: no case table at $table" >&2
    exit 2
fi

rows=()
while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in ''|'#'*) continue ;; esac
    rows+=("$line")
done < "$table"
expected=${#rows[@]}

same=0; diff=0; allowed=0; missing=0; skipped=0; visited=0
for line in "${rows[@]}"; do
    visited=$((visited+1))
    IFS=$'\t' read -r id mode _rest <<< "$line"
    [ "$mode" = win ] && { skipped=$((skipped+1)); continue; }
    r="$ART/scratch/$id.rust/.err"; g="$ART/gnu/$id/.err"
    if [ ! -f "$r" ] || [ ! -f "$g" ]; then
        missing=$((missing+1)); echo "MISSING $id"; continue
    fi
    if cmp -s "$r" "$g"; then
        same=$((same+1))
    elif [ "${allow#*,$id,}" != "$allow" ]; then
        allowed=$((allowed+1)); echo "ALLOWED $id"
    else
        diff=$((diff+1))
        echo "DIFF $id"
        # od only - no head/tr in the pipeline: on MSYS those can resolve to
        # the product's applets, which consume their stdin and would print an
        # empty dump for exactly the rows that matter.
        echo "  rust: $(od -An -c -N 200 "$r" 2>/dev/null | sed -n '1,3p')"
        echo "  gnu : $(od -An -c -N 200 "$g" 2>/dev/null | sed -n '1,3p')"
    fi
done

echo "stderr-check $cmd: same=$same diff=$diff allowed=$allowed missing=$missing skipped=$skipped visited=$visited table=$expected"
if [ "$visited" -ne "$expected" ]; then
    echo "stderr-check $cmd: FAILED - visited $visited of $expected rows; the table was truncated" >&2
    exit 2
fi
[ "$diff" -eq 0 ] && [ "$missing" -eq 0 ]
