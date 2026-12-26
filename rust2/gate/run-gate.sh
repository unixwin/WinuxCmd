#!/bin/bash
# gate/run-gate.sh — three-way differential gate for WinuxCmd 2.0 wave1 (#1488).
#
# Sides:
#   RUST : rust2/target/debug/winuxcmd-driver.exe  (library semantics via dispatch)
#   CPP  : build-vs/usr/bin/winuxcmd.exe           (1.x C++ dispatcher, Debug build)
#   GNU  : WSL /usr/bin/<cmd>                      (coreutils 9.4 oracle)
#
# Case table: gate/cases/<cmd>.tsv, TAB-separated columns:
#   id | mode | setup | env | stdin | arg1 | arg2 | ...
#   mode : strict | sorted | exit | win | posix | posix-exit   (see below)
#   setup: POSIX sh snippet run inside the per-side scratch dir (may be empty)
#   env  : comma-separated K=V assignments (may be empty)
#   stdin: literal bytes for stdin (no newlines in cases; may be empty).
#          A column starting with the `@ESC@` marker is a printf(1) %b escape
#          string instead, so a row can feed arbitrary bytes (\x08 backspaces,
#          invalid UTF-8, multi-byte spaces) to both sides. Without the marker
#          the text stays literal — every pre-existing row keeps its current
#          meaning, backslash sequences included.
#          The exact sentinel @CLOSED@ means "run the gated command with fd 0
#          CLOSED" (`<&-`) instead of redirecting a .stdin file. The Windows
#          launch chain substitutes a live-but-empty handle for the closed
#          descriptor (see corpus/cat/03-closed-stdin.case and
#          tests/differential/README.md), which is exactly the deviation the
#          nl81/nl82 rows record; WSL delivers a genuinely closed fd 0.
#   args : one column per argv word. Two tokens are expanded per side:
#          @EMPTY@     a literal empty-string argument;
#          @SELF_PID@  the PID of a helper process THIS side owns. The harness
#                      starts a helper next to the case and kills it afterwards,
#                      so every side names a live process in its own process
#                      table instead of receiving the token as literal text.
#
# Modes:
#   strict     : stdout bytes AND exit status must equal GNU; C++ equality recorded
#   sorted     : strict, but stdout LINES compare after LC_ALL=C sort on both
#                sides — for directory walks whose order is the filesystem's
#                enumeration order (GNU find prints ext4 readdir/hash order,
#                NTFS enumerates in B-tree order; #1488 find lane)
#   exit       : exit status must equal GNU; stdout is platform-form-bound (recorded)
#   win        : no GNU comparison (platform-inherent output); Rust vs C++ status
#   posix      : strict comparison, but a failure counts as PENDING, not FAIL —
#                expected until the native_path Rust port (winux-core/path.rs,
#                the shell-namespace mapper behind niubash#346) lands. Flip the
#                run with POSIX_STRICT=1 once the port is in to gate them.
#   posix-exit : exit-mode comparison under the same pending semantics.
#
# Shadow stderr comparison (diagnostic, added for the stderr-coverage probe):
# every non-win row's Rust stderr is ALSO byte-compared with GNU's stderr and
# each mismatch is appended to target/gate/shadow-stderr.tsv — but the ledger
# verdict stays stdout+rc only, exactly as before. This is the measurement
# behind the "wording is verified" question: run-gate.sh never gates stderr,
# so a red shadow row is data, not a failure. `GATE_SHADOW_STDERR=0` skips the
# comparison (the ledger is identical either way).
#
# --posix-mode (shell-namespace harness mode, #1488 gate posix round):
#   Runs case tables from gate/cases-posix/ instead of gate/cases/, into a
#   separate ledger, with the shell-namespace fixture env applied to the
#   Windows sides: WINUXSH_ROOT (bare-/ and /usr/... spellings map into the
#   root), TMPDIR (/tmp and /var/tmp), HOME (/home maps to HOME's parent —
#   native_path.cppm:shell_tree_map_w). Case paths are written in POSIX
#   spelling; the GNU side resolves them natively (real /tmp under its own
#   sandbox prefix), the Windows sides must resolve them through the product
#   mapper. POSIX args handed to the Windows sides go through PowerShell, NOT
#   the local bash: the agent bash here is niubash-family and its MSYS
#   runtime rewrites POSIX spellings for native children (/tmp -> %TEMP%,
#   /usr/bin/X -> niubash-root) with MSYS_NO_PATHCONV and
#   MSYS2_ARG_CONV_EXCL both ineffective (measured 2026-11-12, see
#   gate/PROBE-METHODOLOGY.md). Python's subprocess in the qc layer is
#   verbatim by construction and needs no such detour.
#
#   posix-mode setup column convention: RELATIVE shell snippets run under
#   bash as usual (the MSYS layer never rewrites relative tokens); anything
#   with a POSIX spelling must be a `;`-separated list of simple applet
#   invocations (no quotes/redirections), which the harness runs THROUGH THE
#   SIDE'S OWN EXE — the mapper under test creates the fixture, exactly like
#   rubash driving its coreutils. The GNU side always runs setup as a plain
#   sh snippet (native oracle).
#
# Case-table names vs program names: a TSV stem may differ from the program
# name all three sides must invoke. `bracket.tsv` tests the `[` program —
# invoking the stem "bracket" instead silently turned all 26 rows into
# command-not-found on EVERY side (rc 127 == 127 == 127), i.e. vacuous-green
# (found by the #1488 QC sweep, 2026-11-10). INVOCATION_NAME maps the TSV
# stem to the program name passed to Rust dispatch / C++ dispatcher /
# GNU `env`; the ledger keeps the TSV stem as the grouping label.
#
# --product-face: also gate the existing C++ dispatcher captures against GNU.
# No sampling: strict/sorted/exit/posix/posix-exit rows are all scored, using
# the SAME stdout/status rule as the driver. Product mismatches remain red
# evidence, even for posix rows; product-face-baseline.json ratchets the gate
# on new failures and requires resolved entries to be removed. Known debt is
# visible, never counted as a pass. win/note rows have no GNU contract and are
# explicitly excluded; existing symlink-fixture skips stay visible, never green.
# Stderr remains diagnostic, not gated. No extra case execution is needed:
# the historical three-way harness already runs CPP_BIN for every case.
#
# Usage: bash gate/run-gate.sh [--posix-mode] [--product-face] [command ...]
set -u

# invocation program name for a case-table command stem
invocation_name() {
    case "$1" in
        bracket) printf '[' ;;
        *) printf '%s' "$1" ;;
    esac
}

# A setup column that needs a REAL symlink on the Windows sides. Windows
# hosts without SeCreateSymbolicLinkPrivilege (no Developer Mode, no
# elevation) refuse `ln -s` with EPERM, so the fixture the row wants never
# exists. Detected by pattern because the setup is an opaque sh snippet.
setup_needs_symlink() {
    case "$1" in
        # `wsl.exe ln -s` materialises a WSL DrvFs LX reparse point, which
        # needs no SeCreateSymbolicLinkPrivilege (#1732); the kernel-side
        # `ln -s` in the same conditional only builds the GNU fixture.
        *'wsl.exe ln'*) return 1 ;;
        # A directory junction is the unprivileged directory-link form on
        # Windows (mklink /J), so a row whose exe branch creates one runs
        # even when the host has no Developer Mode.
        *'mklink /J'*|*'mklink /j'*) return 1 ;;
        *'ln -s'*|*'ln --symbolic'*|*'mklink'*) return 0 ;;
        *) return 1 ;;
    esac
}

GATE_DIR="$(cd "$(dirname "$0")" && pwd)"
RUST2="$(cd "$GATE_DIR/.." && pwd)"
TREE="$(cd "$RUST2/.." && pwd)"
RUST_BIN="${RUST_BIN:-$RUST2/target/debug/winuxcmd-driver.exe}"
CPP_BIN="${CPP_BIN:-$TREE/build-vs/usr/bin/winuxcmd.exe}"
# Isolate new runs without overwriting earlier ledgers or fixture evidence.
ART="${GATE_ARTIFACT_DIR:-$RUST2/target/gate}"
GNU_REMOTE_ROOT="${GATE_GNU_REMOTE_ROOT:-/tmp/winuxcmd-gate}"
GNU_MIRROR="$ART/gnu"

# ---- flags + shell-namespace fixture ----
POSIX_MODE=0
PRODUCT_FACE=0
COMMANDS=()
for a in "$@"; do
    case "$a" in
        --posix-mode) POSIX_MODE=1 ;;
        --product-face) PRODUCT_FACE=1 ;;
        --help|-h)
            cat <<'HELP'
Usage: bash gate/run-gate.sh [--posix-mode] [--product-face] [command ...]

Without commands, run every table in gate/cases/ (cases-posix/ in posix mode).
  --product-face  Also score the real CPP_BIN (winuxcmd.exe) against GNU.
                  Every strict/sorted/exit/posix/posix-exit row; no sampling.
                  Same stdout/status comparison as the driver; stderr is
                  diagnostic only. Disagreements stay red in the evidence;
                  product-face-baseline.json ratchets known debt. NEW red
                  rows fail; RESOLVED entries must be removed (also fails).
                  This applies to posix rows too (no pending exemption).
                  win/note rows have no GNU contract and are excluded;
                  host symlink-fixture skips are counted explicitly.
                  Reuses existing C++ captures, not an extra execution.
                  Missing/unrunnable CPP_BIN: product: not run, exit 3.
  --posix-mode    Use shell-namespace fixtures and gate/cases-posix/.
  --help, -h      Show this help without requiring executables or WSL.

Environment: RUST_BIN, CPP_BIN (default ../build-vs/usr/bin/winuxcmd.exe;
requires the winuxcmd.exe name and a successful WinuxCmd --version banner),
GATE_ARTIFACT_DIR, GATE_GNU_REMOTE_ROOT, POSIX_STRICT, GATE_SORT_BIN.
GATE_PRODUCT_BASELINE overrides the baseline path (default gate/product-face-baseline.json).
GATE_PYTHON selects Python 3 for product ratcheting and the col held-stdin
check (default python3). --product-face col checks both driver and product.
faces.tsv records separate driver/product verdicts for EVERY input row.
Old invocations retain driver-only scoring and report product: not run.
HELP
            exit 0 ;;
        *) COMMANDS+=("$a") ;;
    esac
done
# Source only the byte/status comparator; it has no execution side effects.
source "$GATE_DIR/product-face.sh"
source "$GATE_DIR/posix-side-fixture.sh"
PRODUCT_READY=0
PRODUCT_REASON="disabled (use --product-face)"
if [ "$PRODUCT_FACE" -eq 1 ]; then
    # CI supplies a Windows path from GITHUB_ENV, local bash needs its own form.
    CPP_BIN=$(cygpath -u "$CPP_BIN" 2>/dev/null || printf '%s' "$CPP_BIN")
    PRODUCT_REASON="missing or unrunnable CPP_BIN: $CPP_BIN"
    if product_is_runnable "$CPP_BIN"; then
        PRODUCT_READY=1
        PRODUCT_REASON=""
    fi
fi
if [ "$PRODUCT_READY" -ne 1 ]; then
    printf 'product: not run (%s)\n' "$PRODUCT_REASON"
fi
POSIX_STRICT="${POSIX_STRICT:-0}"
CASES_DIR="$GATE_DIR/cases"
LEDGER="$ART/ledger.tsv"
# Diagnostic side channel (never gated): one row per non-win case whose Rust
# stderr bytes differ from GNU's. See the shadow-stderr note in the header.
SHADOW_STDERR="$ART/shadow-stderr.tsv"
SHADOW_STDERR_ON="${GATE_SHADOW_STDERR:-1}"
# Per-command wall clock, consumed by the CI matrix planner (docs in the
# workflow's rust2-gate header): command<TAB>rows<TAB>elapsed_ms.
TIMING="$ART/timing.tsv"
FACES="$ART/faces.tsv"
# POSIX spellings the posix corpus may write to, and their GNU-side sandbox
# prefixes (cleaned after each GNU case; the Windows sides land inside the
# fixture dirs under target/gate/posix/, owned by this harness).
POSIX_GNU_PREFIXES="/tmp/winuxcmd-gate-posix /var/tmp/winuxcmd-gate-posix /home/winuxcmd-gate"
if [ "$POSIX_MODE" -eq 1 ]; then
    CASES_DIR="$GATE_DIR/cases-posix"
    LEDGER="$ART/ledger-posix.tsv"
    SHADOW_STDERR="$ART/shadow-stderr-posix.tsv"
    POSIX_ART="$ART/posix"
    POSIX_ROOT="$POSIX_ART/root"    # WINUXSH_ROOT: /, /usr/... land here
    POSIX_TMP="$POSIX_ART/tmp"      # TMPDIR: /tmp and /var/tmp land here
    POSIX_HOME="$POSIX_ART/home/u"  # HOME: /home/<name> lands in HOME's parent
    # fixture env handed to the Windows sides (see native_path.cppm
    # shell_tree_map_w: __RUBASH_SHELL_ROOT beats NIU_ROOT beats WINUXSH_ROOT;
    # we set the neutral __RUBASH_SHELL_ROOT so no host NIU_ROOT can shadow
    # the fixture; TMPDIR must beat TEMP/TMP which it does by priority).
    POSIX_FIXENV="__RUBASH_SHELL_ROOT=$POSIX_ROOT,TMPDIR=$POSIX_TMP,HOME=$POSIX_HOME"
    mkdir -p "$POSIX_ROOT/usr/bin" "$POSIX_TMP/var/tmp" "$POSIX_ART/home"
    # Mirror the GNU-side sandbox prefixes (POSIX_GNU_PREFIXES): the GNU
    # script pre-creates them before every case and removes them after, so
    # a row touching a prefix before any `mkdir -p` setup materializes it
    # must see the same tree shape on the Windows sides. Without this the
    # first /tmp rows ran before mkp02's -p created the dir and pended
    # (chp01/mkp01, posix ledger). Clean-then-create keeps reruns honest.
    for p in "$POSIX_TMP/winuxcmd-gate-posix" \
             "$POSIX_TMP/var/tmp/winuxcmd-gate-posix" \
             "$POSIX_ART/home/winuxcmd-gate"; do
        rm -rf "$p"
        mkdir -p "$p"
    done
    # /usr/bin/<applet> exe-fold cases need the leaf to exist under the root;
    # mirror the wired exes the way the real install root does.
    for leaf in seq echo; do
        src="$CPP_BIN"
        [ -f "$src" ] || src="$RUST_BIN"
        cp -f "$src" "$POSIX_ROOT/usr/bin/$leaf.exe" 2>/dev/null
    done
    printf 'posix-mode fixture: root=%s tmp=%s home-parent=%s\n' \
        "$POSIX_ROOT" "$POSIX_TMP" "$POSIX_ART/home"
fi
# WSL view of this checkout. Derived from $TREE (/d/repo/x -> /mnt/d/repo/x)
# instead of a hard-coded worktree path, so the gate runs from any worktree;
# override with TREE_MNT=... when the drive mapping differs.
if [ -z "${TREE_MNT:-}" ]; then
    case "$TREE" in
        /[a-zA-Z]/*) TREE_MNT="/mnt/$(printf %s "${TREE:1:1}" | tr 'A-Z' 'a-z')${TREE:2}" ;;
        [a-zA-Z]:/*) TREE_MNT="/mnt/$(printf %s "${TREE:0:1}" | tr 'A-Z' 'a-z')${TREE:2}" ;;
        *) TREE_MNT="$TREE" ;;
    esac
fi
# The artifact directory can be outside the default target/gate tree.
# Use its WSL view for BOTH script execution and result copies.
if [ -z "${ART_MNT:-}" ]; then
    case "$ART" in
        "$TREE"/*) ART_MNT="$TREE_MNT/${ART#"$TREE"/}" ;;
        /[a-zA-Z]/*) ART_MNT="/mnt/$(printf %s "${ART:1:1}" | tr 'A-Z' 'a-z')${ART:2}" ;;
        [a-zA-Z]:/*) ART_MNT="/mnt/$(printf %s "${ART:0:1}" | tr 'A-Z' 'a-z')${ART:2}" ;;
        *) ART_MNT="$ART" ;;
    esac
fi

mkdir -p "$ART/scratch" "$GNU_MIRROR"

# ---- symlink capability probe (SKIP accounting, prompt 19) ----
# Case setups build symlink fixtures with `ln -s`. MSYS's default
# winsymlinks mode does not fail when the host lacks
# SeCreateSymbolicLinkPrivilege: it silently COPIES the target and exits 0,
# so a setup's `ln -s ... || mklink /J ...` fallback never runs and the
# Windows side scores a directory copy against GNU's symlink (run
# 43894576822: `-type l` printed nothing and `%y` printed `d` for the
# fixture). nativestrict makes `ln -s` create a real symlink or fail, so a
# host with the privilege gets the real fixture and a host without it falls
# through to the row's own junction fallback.
export MSYS="${MSYS:+$MSYS:}winsymlinks:nativestrict"

# Probe once with the same `ln` the setup uses. On a host without the
# privilege ln now fails here, so affected rows are labeled skipped instead
# of measuring the host; keep the verdict in the artifact dir (parallel
# shards must not share it).
SYMLINK_CAP=0
_symprobe="$ART/.symlink-probe"
rm -rf "$_symprobe"; mkdir -p "$_symprobe"
printf 'x' > "$_symprobe/target"
if ( cd "$_symprobe" && ln -s target link ) 2>/dev/null && [ -L "$_symprobe/link" ]; then
    SYMLINK_CAP=1
fi
rm -rf "$_symprobe"
printf 'symlink-capability: %s\n' \
    "$([ "$SYMLINK_CAP" -eq 1 ] && echo yes || echo no)" \
    > "$ART/symlink-capability.txt"
# The GNU leg invokes native wsl.exe with leading-slash POSIX argv
# ("wsl.exe --exec /bin/bash /mnt/<drive>/..."). Git Bash (MSYS2) rewrites
# such arguments into Windows-native paths before the spawn — measured on
# the CI runner: /bin/bash arrived as D:/Git/usr/bin/bash and the distro
# failed execvpe for every case, so the whole GNU side scored MISSING
# while wsl.exe itself "succeeded" (exit swallowed). MSYS_NO_PATHCONV=1
# disables that rewriting under Git Bash and is ignored by the niubash
# family, where this call shape never converted in the first place.
export MSYS_NO_PATHCONV=1

# Preflight: prove one GNU-side roundtrip through the exact call shape
# below before spending minutes on the corpus, so a broken invocation
# fails here in seconds instead of MISSING-ing every row.
wsl.exe --exec /bin/bash -c "echo ok > '$ART_MNT/gnu-preflight'"
if [ ! -f "$ART/gnu-preflight" ]; then
    echo "FATAL: GNU-side WSL roundtrip failed (see the MSYS_NO_PATHCONV note above)" >&2
    exit 3
fi
rm -f "$ART/gnu-preflight"

if command -v timeout >/dev/null 2>&1; then WIN_TIMEOUT="timeout 10"; else WIN_TIMEOUT=""; fi

pass=0; fail=0; winpass=0; winfail=0
posixpass=0; posixpending=0; skipped=0; missing_tables=0
shadow_rows=0
driver_pass=0; face_total=0; product_pass=0; product_fail=0
face_skipped=0; face_excluded=0
PRODUCT_FAILED_CASES=()
FAILED_CASES=()
SKIPPED_CASES=()

# ---- shadow stderr comparison (diagnostic; never changes a verdict) ----
# Append one row per non-win case whose Rust stderr differs from GNU's to
# $SHADOW_STDERR. Columns:
#   command<TAB>id<TAB>mode<TAB>gate<TAB>r_bytes<TAB>g_bytes<TAB>first_diff
#   <TAB>rust_80hex<TAB>gnu_80hex
# `gate` is the row's real ledger verdict (green/red) as decided by
# stdout+rc above — a shadow row whose gate says red is not new information;
# the interesting count is "green gate, red stderr". first_diff is the
# 1-based byte offset of the first mismatch (`EOF@<n>` when one side is a
# strict prefix of the other). The samples are the first 80 bytes in hex so
# cp1252/UTF-8/CRLF skew is visible instead of mangled by a text editor.
shadow_hex80() {
    head -c 80 "$1" 2>/dev/null | LC_ALL=C od -An -v -tx1 | tr -d ' \n'
}

shadow_stderr_row() {
    local cmd="$1" id="$2" mode="$3" rfile="$4" gfile="$5" gate="$6"
    [ "$SHADOW_STDERR_ON" = "1" ] || return 0
    [ "$mode" = win ] && return 0
    [ -f "$rfile" ] || return 0
    [ -f "$gfile" ] || return 0
    cmp -s "$rfile" "$gfile" && return 0
    local rs gs off first
    rs=$(wc -c < "$rfile" 2>/dev/null | tr -d ' \r')
    gs=$(wc -c < "$gfile" 2>/dev/null | tr -d ' \r')
    first=$(LC_ALL=C cmp -l "$rfile" "$gfile" 2>/dev/null | head -n 1)
    if [ -n "$first" ]; then
        # cmp -l prints "<offset> <octal-r> <octal-g>" on a differing octet
        off=$(printf '%s' "$first" | awk '{print $1}')
    else
        # no octet pair printed: one side is a strict prefix of the other
        if [ "$rs" -le "$gs" ]; then off="EOF@$((rs + 1))"; else off="EOF@$((gs + 1))"; fi
    fi
    [ -n "$off" ] || off="?"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
        "$cmd" "$id" "$mode" "$gate" "$rs" "$gs" "$off" \
        "$(shadow_hex80 "$rfile")" "$(shadow_hex80 "$gfile")" \
        >> "$SHADOW_STDERR"
    shadow_rows=$((shadow_rows + 1))
}

# quote a word for single-quoted shell embedding on both sides
qsh() {
    local s="$1"
    s="${s//\'/\'\\\'\'}"
    printf "'%s'" "$s"
}

# quote a word for a PowerShell single-quoted string literal ('' escapes ')
psq() {
    local s="$1"
    s="${s//\'/\'\'}"
    printf "'%s'" "$s"
}

# Split the case table's stdin column into the printf form that materialises
# it and its payload. A `@ESC@` prefix selects printf(1) %b so a row can feed
# arbitrary bytes (\x08 backspaces, invalid UTF-8, multi-byte spaces);
# everything else stays a literal %s payload, which is what every
# pre-existing row means. Prints "<fmt><TAB><payload>".
stdin_spec() {
    local s="$1"
    case "$s" in
        @ESC@*) printf 'b\t%s' "${s#@ESC@}" ;;
        *) printf 's\t%s' "$s" ;;
    esac
}

# MSYS-form path -> Windows form for the PowerShell side (no-op fallback
# when cygpath is absent, e.g. running the gate from a native shell)
winpath() {
    local w
    if w=$(cygpath -w "$1" 2>/dev/null); then
        printf '%s' "$w"
    else
        printf '%s' "$1"
    fi
}

# env prefix for the simple command (shell assignments export to children).
# IMPORTANT: assignments must stay UNQUOTED as a whole — bash treats a
# quoted 'K=V' as a command word, not an assignment. Quote only the value
# when it contains characters that need it.
env_prefix() {
    local envstr="$1" out="" kv k v
    [ -z "$envstr" ] && return 0
    local items
    IFS=',' read -ra items <<< "$envstr"
    for kv in "${items[@]}"; do
        k="${kv%%=*}"
        v="${kv#*=}"
        if [ "$k" = "$kv" ]; then
            continue # malformed, no '='
        fi
        case "$v" in
            *[!A-Za-z0-9_@%+=:,./-]*)
                out="$out $k=$(qsh "$v")"
                ;;
            *)
                out="$out $k=$v"
                ;;
        esac
    done
    printf '%s' "$out"
}

# Quote a word for a raw Windows command line (Start-Process -ArgumentList
# takes a single raw string in Windows PowerShell 5.1 and joins arrays
# WITHOUT quoting, so the harness quotes each token itself). Corpus
# restriction: no embedded double quotes in posix-mode args (documented in
# PROBE-METHODOLOGY.md).
cmdq() {
    local s="$1"
    case "$s" in
        *" "*) printf '"%s"' "$s" ;;
        *'"'*) printf '"%s"' "$s" ;;
        *) printf '%s' "$s" ;;
    esac
}

# join tokens into a raw Windows command-line argument string
join_cmdq() {
    local out t
    out="$(cmdq "$1")"
    shift
    for t in "$@"; do
        out="$out $(cmdq "$t")"
    done
    printf '%s' "$out"
}

# POSIX-mode setup shape check: a `;`-separated list of simple applet
# invocations (no quotes, redirections, pipes, or shell builtins) — setup
# runs THROUGH THE SIDE'S OWN EXE so the mapper under test materializes the
# fixture, exactly like rubash driving its coreutils. Anything else is a
# harness bug and fails the case loudly.
posix_setup_is_applet_list() {
    local s="$1"
    case "$s" in
        *'"'*) return 1 ;;
        *"'"*) return 1 ;;
        *'`'*) return 1 ;;
        *'|'*|*'&'*) return 1 ;;
        *'<'*|*'>'*) return 1 ;;
        *'('*|*')'*) return 1 ;;
        *'\'*|*'$'*) return 1 ;;
    esac
    local seg
    local IFS=';'
    for seg in $s; do
        seg="${seg# }"
        case "$seg" in
            [A-Za-z0-9_]*) ;;
            *) return 1 ;;
        esac
    done
    return 0
}

# Run the windows sides (rust/cpp) for a posix-mode case. POSIX-spelled args
# go through PowerShell verbatim (the local bash is niubash-family and its
# MSYS runtime rewrites POSIX spellings for native children — see
# PROBE-METHODOLOGY.md channel 1; measured 2026-11-12): Start-Process with
# raw argument string and FILE redirects keeps both argv bytes and
# stdout/stderr bytes untouched (PS text pipelines would re-encode).
run_posix_win_side() {
    local side="$1" scase="$2" prog="$3" setup="$4" envstr="$5" stdin="$6"
    shift 6
    # NOT `local args=("$@")`: the agent-side bash (niubash 5.3.20, MSYS)
    # re-runs quote removal on a compound assignment given to `local`,
    # silently stripping every backslash from the arguments (`s/b/\&/`
    # reached both Windows AND GNU sides as `s/b/&/`; measured #1488 sed
    # lane). Declare first, assign after.
    local -a args
    args=("$@")
    local sdir="$scase.$side"
    mkdir -p "$sdir"
    local exe
    if [ "$side" = rust ]; then exe="$RUST_BIN"; else exe="$CPP_BIN"; fi
    # Each side must see a fresh namespace, not changes the driver just made.
    # Dynamic locals are also used by the generated setup/env below. Preserve
    # the legacy fixture path when product scoring was not requested.
    if [ "$PRODUCT_FACE" -eq 1 ]; then
        local side_art="$POSIX_ART/$side"
        prepare_posix_side_fixture "$side_art" "$exe"
        local POSIX_ROOT="$side_art/root"
        local POSIX_TMP="$side_art/tmp"
        local POSIX_HOME="$side_art/home/u"
    fi
    local ps1="$sdir/run.ps1"

    if [ "$stdin" = "@CLOSED@" ]; then
        # Start-Process always hands the child a real redirected or inherited
        # handle, so the @CLOSED@ premise cannot be expressed on this path.
        # Refuse loudly instead of feeding the literal sentinel as stdin.
        printf 'posix-mode cannot express the @CLOSED@ stdin premise (case %s)\n' \
            "$scase" >&2
        return 9
    fi

    if [ -n "$setup" ] && ! posix_setup_is_applet_list "$setup"; then
        printf 'posix-mode setup must be an applet list, got: %s (case %s)\n' \
            "$setup" "$scase" >&2
        return 9
    fi

    local exe_win sdir_win
    exe_win=$(winpath "$exe")
    sdir_win=$(winpath "$sdir")
    {
        printf '$ErrorActionPreference = "Continue"\n'
        # shell-namespace fixture (native_path.cppm shell_tree_map_w):
        # __RUBASH_SHELL_ROOT beats NIU_ROOT/WINUXSH_ROOT so no host value
        # can shadow the fixture; TMPDIR beats TEMP/TMP by priority. Values
        # are Windows-form: the product mapper joins native bases.
        printf '$env:__RUBASH_SHELL_ROOT = %s\n' "$(psq "$(winpath "$POSIX_ROOT")")"
        printf '$env:TMPDIR = %s\n' "$(psq "$(winpath "$POSIX_TMP")")"
        printf '$env:HOME = %s\n' "$(psq "$(winpath "$POSIX_HOME")")"
        local kv k v
        if [ -n "$envstr" ]; then
            local items
            IFS=',' read -ra items <<< "$envstr"
            for kv in "${items[@]}"; do
                k="${kv%%=*}"; v="${kv#*=}"
                [ "$k" = "$kv" ] && continue
                printf '$env:%s = %s\n' "$k" "$(psq "$v")"
            done
        fi
        printf 'Set-Location -LiteralPath %s\n' "$(psq "$sdir_win")"

        # ---- setup through the side exe (ignored rc, like the bash path) ----
        if [ -n "$setup" ]; then
            local seg
            local IFS=';'
            for seg in $setup; do
                seg="${seg# }"
                local -a toks=()
                local w
                IFS=$' \t'
                for w in $seg; do toks+=("$w"); done
                IFS=';'
                local segargs
                segargs=$(join_cmdq "${toks[0]}" "${toks[@]:1}")
                printf 'Start-Process -FilePath %s -ArgumentList %s -Wait -NoNewWindow | Out-Null\n' \
                    "$(psq "$exe_win")" "$(psq "$segargs")"
            done
        fi

        # ---- gated invocation ----
        # Start-Process joins an array argument list without adding quotes, so
        # keep the harness's manual cmdq quoting inside each element. Keeping
        # @SELF_PID@ as an array element lets the generated PowerShell replace
        # exactly that element with the helper's live Id; embedding a dollar
        # token in one single-quoted raw string would pass it literally.
        local -a psargs
        psargs=("$(psq "$(cmdq "$prog")")")
        local a
        for a in "${args[@]}"; do
            psargs+=("$(psq "$(cmdq "$a")")")
        done
        local arglist="" sep="" q
        for q in "${psargs[@]}"; do
            arglist="$arglist$sep$q"
            sep=","
        done
        printf '$GATE_ARGS = @(%s)\n' "$arglist"
        if [ "$has_self_pid" -eq 1 ]; then
            printf '$SELF_PID = (Start-Process -FilePath "ping.exe" -ArgumentList "-n 30 127.0.0.1" -PassThru -NoNewWindow -RedirectStandardOutput %s).Id\n' \
                "$(psq "$sdir_win/.self-pid-helper.out")"
            printf 'for ($i = 0; $i -lt $GATE_ARGS.Count; $i++) { if ($GATE_ARGS[$i] -eq "@SELF_PID@") { $GATE_ARGS[$i] = [string]$SELF_PID } }\n'
        fi
        if [ -n "$stdin" ]; then
            IFS=$'\t' read -r sin_fmt sin_payload <<< "$(stdin_spec "$stdin")"
            if [ "$sin_fmt" = b ]; then
                # PowerShell's Set-Content cannot materialise raw bytes from a
                # printf escape string; no posix-mode row uses the marker.
                echo "posix-mode row $scase needs @ESC@ stdin, which this path cannot write" >&2
                return 9
            fi
            printf 'Set-Content -LiteralPath %s -Value %s -NoNewline -Encoding Ascii\n' \
                "$(psq "$sdir_win/.stdin")" "$(psq "$sin_payload")"
            printf '$p = Start-Process -FilePath %s -ArgumentList $GATE_ARGS -Wait -PassThru -NoNewWindow -RedirectStandardInput %s -RedirectStandardOutput %s -RedirectStandardError %s\n' \
                "$(psq "$exe_win")" \
                "$(psq "$sdir_win/.stdin")" "$(psq "$sdir_win/.out")" "$(psq "$sdir_win/.err")"
        else
            printf '$p = Start-Process -FilePath %s -ArgumentList $GATE_ARGS -Wait -PassThru -NoNewWindow -RedirectStandardOutput %s -RedirectStandardError %s\n' \
                "$(psq "$exe_win")" \
                "$(psq "$sdir_win/.out")" "$(psq "$sdir_win/.err")"
        fi
        printf 'Set-Content -LiteralPath %s -Value $p.ExitCode -Encoding Ascii\n' \
            "$(psq "$sdir_win/.rc")"
        if [ "$has_self_pid" -eq 1 ]; then
            printf 'Stop-Process -Id $SELF_PID -Force -ErrorAction SilentlyContinue\n'
        fi
    } > "$ps1"
    powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$ps1" 2>/dev/null || printf '%s' "$ps1")" >/dev/null 2>&1
}

run_case() {
    local cmd="$1" id="$2" mode="$3" setup="$4" envstr="$5" stdin="$6"
    shift 6
    # NOT `local args=("$@")`: the agent-side bash (niubash 5.3.20, MSYS)
    # re-runs quote removal on a compound assignment given to `local`,
    # silently stripping every backslash from the arguments (`s/b/\&/`
    # reached both Windows AND GNU sides as `s/b/&/`; measured #1488 sed
    # lane). Declare first, assign after.
    local -a args
    args=("$@")

    local scase="$ART/scratch/$id"
    rm -rf "$scase" "$scase.rust" "$scase.cpp" "$scase.gnu.sh" "$GNU_MIRROR/$id"
    mkdir -p "$scase" "$GNU_MIRROR/$id"

    local envpre
    envpre=$(env_prefix "$envstr")
    local prog
    prog=$(invocation_name "$cmd")

    # ---------- @SELF_PID@ ----------
    # Rows needing a live pid expand the operand inside each side's own
    # script: one side's pid number is meaningless in another side's process
    # table, so each side starts and later kills its own helper.
    local has_self_pid=0
    case " ${args[*]} " in
        *" @SELF_PID@ "*) has_self_pid=1 ;;
    esac

    # ---------- windows sides (Rust driver, C++ dispatcher) ----------
    if [ "$POSIX_MODE" -eq 1 ]; then
        run_posix_win_side rust "$scase" "$prog" "$setup" "$envstr" "$stdin" "${args[@]}"
        run_posix_win_side cpp "$scase" "$prog" "$setup" "$envstr" "$stdin" "${args[@]}"
    else
        local side exe sdir exe_q
        for side in rust cpp; do
            sdir="$scase.$side"
            mkdir -p "$sdir"
            if [ "$side" = rust ]; then exe="$RUST_BIN"; else exe="$CPP_BIN"; fi
            exe_q=$(qsh "$exe")
            {
                # MSYS2 path conversion rewrites POSIX-looking arguments (/a/b/,
                # /dev/null, ...) for native children, which would corrupt pattern
                # and path operands before the gate compares them. The library
                # contract handles POSIX drive spellings itself (fs_win::api_path
                # folds /d/... forms), so the gate measures raw argv both sides.
                # The C++ package bin dir joins PATH for both Windows sides: it is
                # the WinuxCmd /usr/bin analog, and child-spawning commands (nohup,
                # timeout, env, xargs) exec their siblings through it exactly the
                # way a POSIX /usr/bin package resolves them.
                printf 'export MSYS_NO_PATHCONV=1\n'
                printf 'export PATH="$PATH:%s"\n' "$(dirname "$CPP_BIN")"
                printf 'export LC_ALL=%s\n' "$(qsh "${GATE_GNU_LOCALE:-C.UTF-8}")"
                printf 'export WSLENV="${WSLENV:+$WSLENV:}LC_ALL:LC_CTYPE:LANG"\n'
                if [ "$has_self_pid" -eq 1 ]; then
                    # This side launches a NATIVE Windows exe, so the operand has
                    # to be a Windows pid. `sleep 30 &` + `$!` gives an MSYS pid,
                    # a different number in the Windows process table: pd06 was
                    # handing 1430 to the driver and getting os error 87 (no such
                    # process) - and on CI that same number happened to be a live
                    # unrelated process, so the Rust side "passed" by listing
                    # something else while C++ failed. Both sides were green on
                    # main only because both failed identically. Start a native
                    # helper and resolve its WINPID before the row runs.
                    printf 'ping.exe -n 30 127.0.0.1 >/dev/null 2>&1 &\n'
                    printf 'MSYS_HELPER_PID=$!\n'
                    printf 'SELF_PID=""\n'
                    printf 'for _ in $(seq 1 80); do SELF_PID=$(ps -W | awk -v p="$MSYS_HELPER_PID" '"'"'$1==p {print $4}'"'"'); [ -n "$SELF_PID" ] && break; sleep 0.05; done\n'
                    printf 'if [ -z "$SELF_PID" ]; then echo "self-pid helper $MSYS_HELPER_PID has no WINPID" >&2; exit 98; fi\n'
                    printf 'sleep 0.5\n'
                fi
                [ -n "$setup" ] && printf '%s\n' "$setup"
                local sin_fmt sin_payload
                if [ "$stdin" = "@CLOSED@" ]; then
                    # The MSYS launch chain reopens fd 0 onto a live-but-empty
                    # handle for a native child, but `<&-` is still the honest
                    # closed-stdin premise rather than materializing the token.
                    printf '%s %s %s' "$envpre" "$WIN_TIMEOUT" "$exe_q"
                    printf ' %s' "$(qsh "$prog")"
                    local a
                    for a in "${args[@]}"; do
                        if [ "$a" = "@SELF_PID@" ]; then
                            printf ' "$SELF_PID"'
                        else
                            printf ' %s' "$(qsh "$a")"
                        fi
                    done
                    printf ' <&- > .out 2> .err\n'
                else
                    IFS=$'\t' read -r sin_fmt sin_payload <<< "$(stdin_spec "$stdin")"
                    printf 'printf %%%s %s > .stdin\n' "$sin_fmt" "$(qsh "$sin_payload")"
                    printf '%s %s %s' "$envpre" "$WIN_TIMEOUT" "$exe_q"
                    printf ' %s' "$(qsh "$prog")"
                    local a
                    for a in "${args[@]}"; do
                        if [ "$a" = "@SELF_PID@" ]; then
                            printf ' "$SELF_PID"'
                        else
                            printf ' %s' "$(qsh "$a")"
                        fi
                    done
                    printf ' < .stdin > .out 2> .err\n'
                fi
                printf 'echo $? > .rc\n'
                if [ "$has_self_pid" -eq 1 ]; then
                    # kill takes the MSYS pid, not the WINPID the row received.
                    printf 'kill "$MSYS_HELPER_PID" >/dev/null 2>&1\n'
                fi
            } > "$sdir/run.sh"
            ( cd "$sdir" && bash run.sh >/dev/null 2>&1 )
        done
    fi

    # ---------- landing-leak check (posix mode) ----------
    # A pending case must never be scored by an ACCIDENTAL literal landfall:
    # mkdir -p on an unmapped /tmp spelling happily creates D:/tmp/... and
    # matches GNU's rc, so the exact niubash#346 landfall bug would pass as
    # posix-ok. After the Windows sides run, walk each POSIX-spelled
    # operand's tail against the cwd-drive roots; anything existing beyond
    # the first component is a leak -> pending (never ok), and is removed so
    # reruns start clean.
    local landing="ok"
    if [ "$POSIX_MODE" -eq 1 ]; then
        local drive="${TREE:0:2}"
        local a tail zone cand leak_zone=""
        local -a operands=("${args[@]}")
        if [ -n "$setup" ]; then
            # tokenize the setup so `touch /tmp/x` contributes the spelling
            local w
            for w in $setup; do operands+=("$w"); done
        fi
        for a in "${operands[@]}"; do
            case "$a" in
                /tmp/*) tail="${a#/tmp/}"; zone="$drive/tmp" ;;
                /var/tmp/*) tail="${a#/var/tmp/}"; zone="$drive/var/tmp" ;;
                /home/*) tail="${a#/home/}"; zone="$drive/home" ;;
                /usr/*) tail="${a#/usr/}"; zone="$drive/usr" ;;
                *) continue ;;
            esac
            # walk the tail from full path up to (not including) the zone
            # root: an unmapped spelling lands LITERALLY on the cwd drive,
            # and any existing component beyond the pre-existing zone root
            # can only be this case's landfall (fixture lives elsewhere).
            cand="$zone/$tail"
            leak_zone=""
            while [ -n "$tail" ] && [ "$cand" != "$zone" ]; do
                if [ -e "$cand" ]; then
                    # keep walking: the TOPMOST existing component is the
                    # landfall root; removing it clears deeper leftovers too
                    leak_zone="$cand"
                    landing="leak"
                fi
                cand="${cand%/*}"
            done
            if [ "$landing" = "leak" ] && [ -n "$leak_zone" ]; then
                rm -rf "$leak_zone"
                break
            fi
        done
        if [ "$landing" = "leak" ]; then
            rm -rf "$leak_zone"
        fi
    fi

    # ---------- GNU side (WSL, native ext4 scratch) ----------
    local gdir="$GNU_REMOTE_ROOT/$id"
    {
        echo '#!/bin/bash'
        # Pin the oracle locale to the one the corpus expectations were
        # authored against (C.UTF-8 on the 24.04 attestation box). A fresh
        # distro defaulting to C emits coreutils help/diagnostics with
        # ASCII quotes where the corpus captured UTF-8 curly quotes, which
        # is byte skew, not a behavior delta. Override with
        # GATE_GNU_LOCALE when the distro lacks C.UTF-8.
        printf 'export LC_ALL=%s\n' "$(qsh "${GATE_GNU_LOCALE:-C.UTF-8}")"
        printf 'rm -rf %s; mkdir -p %s || exit 97\n' "$(qsh "$gdir")" "$(qsh "$gdir")"
        printf 'cd %s || exit 97\n' "$(qsh "$gdir")"
        if [ "$POSIX_MODE" -eq 1 ]; then
            # posix corpus writes under fixed sandbox prefixes; pre-create the
            # prefix dirs so read/probe cases see the same tree shape the
            # fixture pre-creates on the Windows side.
            printf 'mkdir -p'
            local pfx
            for pfx in $POSIX_GNU_PREFIXES; do
                printf ' %s' "$(qsh "$pfx")"
            done
            printf ' || exit 97\n'
        fi
        [ -n "$setup" ] && printf '%s\n' "$setup"
        if [ "$has_self_pid" -eq 1 ]; then
            printf 'sleep 30 >/dev/null 2>&1 &\n'
            printf 'SELF_PID=$!\n'
        fi
        local sin_fmt sin_payload
        if [ "$stdin" != "@CLOSED@" ]; then
            IFS=$'\t' read -r sin_fmt sin_payload <<< "$(stdin_spec "$stdin")"
            printf 'printf %%%s %s > .stdin\n' "$sin_fmt" "$(qsh "$sin_payload")"
        fi
        # `env <name>` invokes the real coreutils binary with argv[0] equal to
        # the bare command name, so GNU's program-name prefix in verbose and
        # usage messages matches what the Rust driver prints ("rmdir:", not
        # "/usr/bin/rmdir:"). timeout wraps env so a stuck command is killed.
        # WSL's bash honours `<&-` for the exec'd child, so @CLOSED@ reaches
        # GNU as a genuinely closed fd 0.
        printf 'timeout 10 env'
        if [ -n "$envstr" ]; then
            local kv
            local items
            IFS=',' read -ra items <<< "$envstr"
            for kv in "${items[@]}"; do
                printf ' %s' "$(qsh "$kv")"
            done
        fi
        printf ' %s' "$prog"
        local a
        for a in "${args[@]}"; do
            if [ "$a" = "@SELF_PID@" ]; then
                printf ' "$SELF_PID"'
            else
                printf ' %s' "$(qsh "$a")"
            fi
        done
        if [ "$stdin" = "@CLOSED@" ]; then
            printf ' <&- > .out 2> .err\n'
        else
            printf ' < .stdin > .out 2> .err\n'
        fi
        printf 'echo $? > .rc\n'
        if [ "$has_self_pid" -eq 1 ]; then
            printf 'kill "$SELF_PID" >/dev/null 2>&1\n'
        fi
        if [ "$POSIX_MODE" -eq 1 ]; then
            # sandbox the prefixes the corpus writes to (see header); each
            # prefix its own argument — one quoted blob would rm a single
            # space-named directory and leave the real prefixes behind
            printf 'rm -rf'
            local pfx
            for pfx in $POSIX_GNU_PREFIXES; do
                printf ' %s' "$(qsh "$pfx")"
            done
            printf '\n'
        fi
        printf 'cp .out .err .rc %s\n' "$(qsh "$ART_MNT/gnu/$id/")"
    } > "$scase.gnu.sh"
    wsl.exe --exec /bin/bash "$ART_MNT/scratch/$id.gnu.sh" >/dev/null 2>&1
    # wsl.exe can return before the artifact copy settles
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        [ -f "$GNU_MIRROR/$id/.rc" ] && break
        sleep 0.2
    done

    # ---------- read artifacts ----------
    local r_rc c_rc g_rc
    r_rc=$(cat "$scase.rust/.rc" 2>/dev/null || echo MISSING)
    c_rc=$(cat "$scase.cpp/.rc" 2>/dev/null || echo MISSING)
    g_rc=$(cat "$GNU_MIRROR/$id/.rc" 2>/dev/null || echo MISSING)

    # Shell variables cannot represent NUL. Compare captured files directly.
    local cpp_match=no cpp_out_match=no gnu_out_match=no gnu_rc_match=no
    cmp -s "$scase.rust/.out" "$scase.cpp/.out" && cpp_out_match=yes
    cmp -s "$scase.rust/.out" "$GNU_MIRROR/$id/.out" && gnu_out_match=yes
    [ "$r_rc" = "$g_rc" ] && gnu_rc_match=yes
    { [ "$cpp_out_match" = yes ] && [ "$r_rc" = "$c_rc" ]; } && cpp_match=yes

    local ok=0 note=""
    case "$mode" in
        strict)     [ "$gnu_out_match" = yes ] && [ "$r_rc" = "$g_rc" ] && ok=1 ;;
        sorted)
            # Order-insensitive byte comparison of the captured stdout files.
            # This branch used to read $r_out/$g_out, which are never assigned:
            # under `set -u` every sorted row compared "" == "" and passed
            # vacuously. Sort from the files, not from shell variables, so NUL
            # bytes, line endings and large outputs stay intact. GATE_SORT_BIN
            # lets a host where a product applet shadows the harness's coreutils
            # pin a real sort (CI's Git Bash resolves GNU sort); the default is
            # plain `sort`. The sorted verdict is written to the ledger's r=g
            # field, which matrix-summary.py re-derives with the same rule.
            local sort_bin="${GATE_SORT_BIN:-sort}"
            if [ -f "$scase.rust/.out" ] && [ -f "$GNU_MIRROR/$id/.out" ] \
               && LC_ALL=C "$sort_bin" "$scase.rust/.out" > "$scase.rust/.out.sorted" \
               && LC_ALL=C "$sort_bin" "$GNU_MIRROR/$id/.out" > "$GNU_MIRROR/$id/.out.sorted" \
               && cmp -s "$scase.rust/.out.sorted" "$GNU_MIRROR/$id/.out.sorted"; then
                gnu_out_match=yes
                [ "$r_rc" = "$g_rc" ] && ok=1
            fi ;;
        exit)       [ "$r_rc" = "$g_rc" ] && ok=1 ;;
        win)        [ "$r_rc" = "$c_rc" ] && ok=1 ;;
        posix)      [ "$gnu_out_match" = yes ] && [ "$r_rc" = "$g_rc" ] && ok=1 ;;
        posix-exit) [ "$r_rc" = "$g_rc" ] && ok=1 ;;
        note)       ok=1; note="record-only" ;;  # documented deviation, never gates
        *)          ok=0; note="bad-mode($mode)" ;;
    esac
    if [ "$mode" != note ]; then
        case "$r_rc" in
            ''|*[!0-9]*) ok=0; note="missing-or-invalid-rust-status" ;;
        esac
        if [ "$mode" = win ]; then
            case "$c_rc" in
                ''|*[!0-9]*) ok=0; note="missing-or-invalid-cpp-status" ;;
            esac
        else
            case "$g_rc" in
                ''|*[!0-9]*) ok=0; note="missing-or-invalid-gnu-status" ;;
            esac
        fi
    fi

    if [ -s "$GNU_MIRROR/$id/.err" ] && [ "$mode" != win ]; then
        {
            printf '=== %s (%s) GNU stderr ===\n' "$id" "$cmd"
            cat "$GNU_MIRROR/$id/.err"
            printf '\n'
        } >> "$ART/gnu-stderr-samples.txt"
    fi
    # Failed rows: keep the rust side's own stderr with the run's summary
    # (which is always uploaded) — exit-mode rows otherwise leave no trace
    # of WHY the rc differed, which is un-diagnosable from CI alone
    # (mk16-p-dir on the runner: rc 1 with no visible cause).
    if [ "$ok" != 1 ] && [ -s "$scase.rust/.err" ]; then
        {
            printf '=== %s (%s) rust stderr (r_rc=%s) ===\n' "$id" "$cmd" "${r_rc:-?}"
            cat "$scase.rust/.err"
            printf '\n'
        } >> "$ART/rust-failed-stderr.txt"
    fi

    # ---- SKIP: the host cannot build this row's symlink fixture ----
    # Never score it: a pass would be vacuous (both Windows sides see the
    # same missing operand) and a fail would red the gate on a host privilege.
    # Keep the row in the ledger with the reason so the dashboard shows it.
    local skip=0
    if [ "$SYMLINK_CAP" -ne 1 ] && setup_needs_symlink "$setup"; then
        skip=1
        ok=0
        note="skipped(no-symlink-privilege)"
    fi

    if [ $skip -eq 1 ]; then
        skipped=$((skipped+1))
        SKIPPED_CASES+=("$cmd/$id($mode)")
    elif [ "$mode" = win ]; then
        if [ $ok -eq 1 ]; then
            winpass=$((winpass+1))
        else
            winfail=$((winfail+1))
            FAILED_CASES+=("$cmd/$id($mode) r_rc=$r_rc c_rc=$c_rc")
        fi
    elif [ "$mode" = posix ] || [ "$mode" = posix-exit ]; then
        # pending semantics: failures are expected until the native_path Rust
        # port lands; POSIX_STRICT=1 turns them into hard failures. A landing
        # leak is a pending case too, even when the compared bytes matched.
        if [ "$landing" = "leak" ]; then
            ok=0
        fi
        if [ $ok -eq 1 ]; then
            posixpass=$((posixpass+1))
            note="posix-ok"
        elif [ "$POSIX_STRICT" = "1" ]; then
            fail=$((fail+1))
            note="posix-FAIL"
            FAILED_CASES+=("$cmd/$id($mode) r_rc=$r_rc g_rc=$g_rc stdout files: $scase.rust/.out $GNU_MIRROR/$id/.out")
        else
            posixpending=$((posixpending+1))
            note="posix-pending"
            [ "$landing" = "leak" ] && note="posix-pending(landing=leak)"
        fi
    else
        if [ $ok -eq 1 ]; then
            pass=$((pass+1))
        else
            fail=$((fail+1))
            FAILED_CASES+=("$cmd/$id($mode) r_rc=$r_rc g_rc=$g_rc stdout files: $scase.rust/.out $GNU_MIRROR/$id/.out")
        fi
    fi

    local shadow_gate="red"
    [ "$mode" = note ] && shadow_gate="record"
    [ $skip -eq 1 ] && shadow_gate="skipped"
    if [ $skip -eq 0 ] && [ "$mode" != note ] && [ $ok -eq 1 ]; then
        shadow_gate="green"
    fi
    if [ $skip -eq 0 ] && [ "$mode" != note ] && [ $ok -ne 1 ] \
       && { [ "$mode" = posix ] || [ "$mode" = posix-exit ]; } \
       && [ "$POSIX_STRICT" != "1" ]; then
        shadow_gate="pending"
    fi
    shadow_stderr_row "$cmd" "$id" "$mode" "$scase.rust/.err" \
        "$GNU_MIRROR/$id/.err" "$shadow_gate"

    # Independent product verdict: never replace the driver evidence or let
    # its green/pending result excuse a product mismatch. Keep the old ledger
    # byte-compatible for existing consumers and emit a companion row ledger.
    local driver_verdict=excluded product_verdict=excluded stdout_match=na
    local face_reason="no GNU contract ($mode)"
    case "$mode" in
        strict|sorted|exit|posix|posix-exit)
            if [ "$skip" -eq 1 ]; then
                driver_verdict=skipped; product_verdict=skipped
                face_reason=no-symlink-privilege
                face_skipped=$((face_skipped + 1))
            else
                face_total=$((face_total + 1))
                driver_verdict=red
                if [ "$ok" -eq 1 ]; then
                    driver_verdict=green
                    driver_pass=$((driver_pass + 1))
                elif [ "$shadow_gate" = pending ]; then
                    driver_verdict=pending
                fi
                if [ "$PRODUCT_READY" -ne 1 ]; then
                    product_verdict=not-run
                    face_reason="$PRODUCT_REASON"
                elif product_compare "$mode" "$scase.cpp" "$GNU_MIRROR/$id" "$c_rc" "$g_rc" \
                     && [ "$landing" != leak ]; then
                    product_verdict=green
                    face_reason=""
                    product_pass=$((product_pass + 1))
                else
                    product_verdict=red
                    face_reason="stdout/status mismatch"
                    if [ ! -f "$scase.cpp/.out" ] || [ ! -f "$GNU_MIRROR/$id/.out" ]; then
                        face_reason="incomplete capture"
                    elif [ "$landing" = leak ]; then
                        face_reason="landing leak"
                    fi
                    product_fail=$((product_fail + 1))
                    PRODUCT_FAILED_CASES+=("$cmd/$id($mode) driver=$driver_verdict product=RED p_rc=$c_rc g_rc=$g_rc out(p=g:$stdout_match)")
                    if [ -s "$scase.cpp/.err" ]; then
                        {
                            printf '=== %s (%s) product stderr (p_rc=%s) ===\n' "$id" "$cmd" "$c_rc"
                            cat "$scase.cpp/.err"
                            printf '\n'
                        } >> "$ART/product-failed-stderr.txt"
                    fi
                fi
            fi ;;
        *) face_excluded=$((face_excluded + 1)) ;;
    esac
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
        "$cmd" "$id" "$mode" "$driver_verdict" "$product_verdict" \
        "$r_rc" "$c_rc" "$g_rc" "$stdout_match" "$face_reason" >> "$FACES"

    printf '%s|%s|%s|rc(r/g/c)=%s/%s/%s|out(r=g:%s r=c:%s)|%s\n' \
        "$cmd" "$id" "$mode" "$r_rc" "$g_rc" "$c_rc" \
        "$gnu_out_match" "$cpp_match" "$note" >> "$LEDGER"
}

col_eof_rc=0
run_command() {
    local cmd="$1"
    local file="$CASES_DIR/$cmd.tsv"
    if [ ! -f "$file" ]; then
        echo "no case table for $cmd ($file)" >&2
        missing_tables=$((missing_tables+1))
        return
    fi
    local t0 rows t1
    t0=$(date +%s%3N)
    rows=$(grep -vc '^#\|^$' "$file" 2>/dev/null)
    case "$rows" in ''|*[!0-9]*) rows=0 ;; esac
    while IFS= read -r line <&3; do
        [ -z "$line" ] && continue
        case "$line" in '#'*) continue ;; esac
        # split on tabs PRESERVING empty fields (read collapses IFS-whitespace
        # runs, which silently deletes empty setup/env/stdin columns)
        fields=()
        tmp="$line"
        while [[ "$tmp" == *$'\t'* ]]; do
            fields+=("${tmp%%$'\t'*}")
            tmp="${tmp#*$'\t'}"
        done
        fields+=("$tmp")
        id="${fields[0]}"; mode="${fields[1]}"
        setup="${fields[2]:-}"; envstr="${fields[3]:-}"; stdin="${fields[4]:-}"
        args=("${fields[@]:5}")
        # @EMPTY@ encodes a literal empty-string argument
        local i
        for i in "${!args[@]}"; do
            [ "${args[$i]}" = "@EMPTY@" ] && args[$i]=""
        done
        run_case "$cmd" "$id" "$mode" "$setup" "$envstr" "$stdin" "${args[@]}"
    done 3< "$file"
    # cl18 supplies EOF. Gate latency separately from the GNU row counts.
    if [ "$cmd" = col ] && [ "$PRODUCT_READY" -eq 1 ]; then
        "${GATE_PYTHON:-python3}" "$(winpath "$GATE_DIR/col_eof_2224.py")" \
            --driver "$(winpath "$RUST_BIN")" --product "$(winpath "$CPP_BIN")" || col_eof_rc=$?
        if [ "$col_eof_rc" -ne 0 ]; then
            echo "ERROR: col held-stdin check failed (rc=$col_eof_rc)" >&2
        fi
    fi
    t1=$(date +%s%3N)
    printf '%s\t%s\t%s\n' "$cmd" "$rows" "$((t1 - t0))" >> "$TIMING"
}

: > "$LEDGER"
printf '# command\tid\tmode\tdriver\tproduct\tr_rc\tp_rc\tg_rc\tp_out_eq\treason\n' > "$FACES"
: > "$ART/product-failed-stderr.txt"
: > "$TIMING"
printf '# command\trows\telapsed_ms\n' >> "$TIMING"
: > "$ART/gnu-stderr-samples.txt"
# Shadow stderr ledger (diagnostic only, see header): one line per non-win
# case whose stderr differs from GNU's. The column header is a `#` comment so
# `awk -F'\t' '$1 !~ /^#/'` reads the file without a second pass.
{
    printf '# command\tid\tmode\tgate\tr_bytes\tg_bytes\tfirst_diff'
    printf '\trust_80hex\tgnu_80hex\n'
} > "$SHADOW_STDERR"

if [ "${#COMMANDS[@]}" -gt 0 ]; then
    for c in "${COMMANDS[@]}"; do run_command "$c"; done
else
    for f in "$CASES_DIR"/*.tsv; do
        run_command "$(basename "$f" .tsv)"
    done
fi

echo
echo "==================== GATE SUMMARY ===================="
echo "driver: $driver_pass/$face_total (GNU comparisons; pending is not pass)"
if [ "$PRODUCT_READY" -eq 1 ] && [ "$face_total" -gt 0 ]; then
    echo "product: $product_pass/$face_total (red=$product_fail)"
elif [ "$PRODUCT_READY" -eq 1 ]; then
    echo "product: not run (no eligible GNU rows)"
else
    echo "product: not run ($PRODUCT_REASON; eligible=$face_total)"
fi
echo "face coverage: all GNU-gated rows; skipped=$face_skipped excluded(win/note)=$face_excluded"
echo "faces:              $FACES"
if [ "${#PRODUCT_FAILED_CASES[@]}" -gt 0 ]; then
    echo "PRODUCT RED:"
    for f in "${PRODUCT_FAILED_CASES[@]}"; do echo "  $f"; done
fi
echo "GNU-gated cases:  pass=$pass fail=$fail"
echo "win-only cases:   pass=$winpass fail=$winfail"
if [ "$POSIX_MODE" -eq 1 ]; then
    echo "posix cases:      pass=$posixpass pending=$posixpending$([ "$POSIX_STRICT" = 1 ] && printf ' (POSIX_STRICT: pending counts as FAIL)')"
fi
echo "skipped cases:    $skipped (host cannot build the symlink fixture; symlink-capability=$([ "$SYMLINK_CAP" -eq 1 ] && echo yes || echo no))"
if [ ${#FAILED_CASES[@]} -gt 0 ]; then
    echo "FAILED:"
    for f in "${FAILED_CASES[@]}"; do echo "  $f"; done
fi
if [ ${#SKIPPED_CASES[@]} -gt 0 ]; then
    echo "SKIPPED:"
    for s in "${SKIPPED_CASES[@]}"; do echo "  $s"; done
fi
echo "timing:             $TIMING"
# Oracle identity: the corpus rows are attested against a specific GNU
# build (the 24.04 / coreutils 9.4 / C.UTF-8 box). An unpinned CI distro
# can ship different behavior (e.g. -h, brace validation), which shows up
# as rc/out skew on exactly the version-sensitive rows. Land the identity
# in the teed summary so every run states which oracle it compared with.
{
    echo "oracle identity (per distro query):"
    for c in "${COMMANDS[@]}"; do
        v=$(wsl.exe --exec /bin/bash -c \
            "LC_ALL=C.UTF-8 '$c' --version 2>/dev/null | head -1" 2>/dev/null)
        [ -n "$v" ] && echo "  $c=$v"
    done
    wsl.exe --exec /bin/bash -c \
        ". /etc/os-release 2>/dev/null && echo \"  distro=\$PRETTY_NAME\"" 2>/dev/null
}
echo "ledger:             $LEDGER"
echo "gnu stderr samples: $ART/gnu-stderr-samples.txt"
# Shadow stderr (diagnostic): how many rows would turn red if stderr were
# gated, split by the verdict the stdout+rc gate already gives them. This is
# printed, never folded into the exit status.
echo "shadow stderr:      $ART/shadow-stderr.tsv ($shadow_rows differing row(s), not gated)"
if [ -f "$SHADOW_STDERR" ] && [ "$shadow_rows" -gt 0 ]; then
    awk -F'\t' '
        $1 ~ /^#/ || NF < 4 { next }
        { n[$4]++; c[$1]++ }
        END {
            printf "  by gate verdict:"
            for (k in n) printf " %s=%d", k, n[k]
            printf "\n  by command:"
            for (k in c) printf " %s=%d", k, c[k]
            printf "\n"
        }
    ' "$SHADOW_STDERR"
fi
if [ "$missing_tables" -ne 0 ]; then
    echo "ERROR: $missing_tables requested command(s) had no case table" >&2
fi
# An explicitly requested but unavailable product is NOT a successful gate.
if [ "$PRODUCT_FACE" -eq 1 ] && [ "$PRODUCT_READY" -ne 1 ]; then
    exit 3
fi
product_ratchet_rc=0
if [ "$PRODUCT_FACE" -eq 1 ]; then
    # One policy implementation shared with the aggregate dashboard. Raw red
    # rows/counters above are untouched: ratchet-green is not product-green.
    # MSYS_NO_PATHCONV is set for WSL above; native Python therefore needs
    # explicit Windows paths, just like the PowerShell execution path.
    "${GATE_PYTHON:-python3}" "$(winpath "$GATE_DIR/product_faces.py")" \
        --faces "$(winpath "$FACES")" --ledger "$(winpath "$LEDGER")" \
        --corpus "$(basename "$CASES_DIR")" \
        --baseline "$(winpath "${GATE_PRODUCT_BASELINE:-$GATE_DIR/product-face-baseline.json}")" \
        > "$ART/product-ratchet.txt" 2>&1
    product_ratchet_rc=$?
    cat "$ART/product-ratchet.txt"
    if [ "$product_ratchet_rc" -ne 0 ]; then
        echo "ERROR: product ratchet failed (including missing/invalid evidence or Python)" >&2
    fi
fi
[ "$fail" -eq 0 ] && [ "$winfail" -eq 0 ] && [ "$missing_tables" -eq 0 ] &&
    [ "$product_ratchet_rc" -eq 0 ] && [ "$col_eof_rc" -eq 0 ]
