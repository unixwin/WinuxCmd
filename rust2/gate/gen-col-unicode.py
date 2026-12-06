#!/usr/bin/env python3
"""Generate rust2/crates/winux-cmds/src/col_unicode.rs from the host glibc.

`col` decides what to keep, what to swallow and how many columns a character
advances from three libc queries per character (text-utils/col.c
process_char / handle_not_graphic):

    iswgraph(ch)   store it, else handle_not_graphic
    iswspace(ch)   (inside handle_not_graphic) advance without storing
    wcwidth(ch)    columns it occupies, and how many backspaces rub it out

Every one of those is a LOCALE ANSWER, and the gate pins its oracle to
pristine util-linux 2.39.3 under LC_ALL=C.UTF-8 (gate/run-gate.sh
GATE_GNU_LOCALE). Guessing them from character blocks - which the port did -
is wrong in ways that are visible in the output: glibc's iswspace excludes
U+00A0/U+2007/U+202F (so NBSP is graphic and stores width 1, while
U+2003/U+3000 are spaces that advance 1 and 2 columns), and wcwidth is 0 for
every combining mark, not just U+0300..U+036F.

This script asks the same libc the oracle uses, so the table is the oracle's
answer rather than an approximation of it:

    cc -O2 gen-col-unicode.py's embedded probe -> interval dump
    python3 gen-col-unicode.py > .../col_unicode.rs

Run it on the distro that owns the gate oracle (Ubuntu 24.04, glibc 2.39) and
keep the emitted file in sync with the probe. The three derived facts the
emitted module relies on are asserted here, not assumed:

  * iswprint(c) == (wcwidth(c) != -1) for every c except U+0000, which is
    unprintable but zero-width. col.c only reaches NUL through -p, and the
    module special-cases it.
  * iswgraph(c) == iswprint(c) && !iswspace(c).
  * wcwidth(c) is 0, 1 or 2 once the -1 set is removed.

Usage:
    python3 gen-col-unicode.py            # rewrite the Rust module
    python3 gen-col-unicode.py --check    # exit 1 if the file is stale
"""

from __future__ import annotations

import argparse
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUTPUT = ROOT / "rust2" / "crates" / "winux-cmds" / "src" / "col_unicode.rs"
LOCALE = "C.UTF-8"

PROBE = r"""
#define _XOPEN_SOURCE 700
#include <locale.h>
#include <stdio.h>
#include <wchar.h>
#include <wctype.h>

static void emit(const char *name, int (*pred)(wint_t))
{
    unsigned cp, start = 0;
    int cur = 0, first = 1;

    printf("%s = [", name);
    for (cp = 0; cp <= 0x10FFFF; cp++) {
        int v;
        if (cp >= 0xD800 && cp <= 0xDFFF)
            v = 0;
        else
            v = pred((wint_t) cp) ? 1 : 0;
        if (cp == 0) {
            cur = v;
            start = 0;
            continue;
        }
        if (v != cur) {
            if (cur)
                printf(first ? "(0x%X,0x%X)" : ",(0x%X,0x%X)", start, cp - 1), first = 0;
            cur = v;
            start = cp;
        }
    }
    if (cur)
        printf(first ? "(0x%X,0x%X)" : ",(0x%X,0x%X)", start, 0x10FFFF);
    printf("]\n");
}

static int is_space(wint_t c) { return iswspace(c) != 0; }
static int is_print(wint_t c) { return iswprint(c) != 0; }
static int is_graph(wint_t c) { return iswgraph(c) != 0; }
static int w_zero(wint_t c) { return wcwidth((wchar_t) c) == 0; }
static int w_two(wint_t c) { return wcwidth((wchar_t) c) == 2; }
static int w_neg(wint_t c) { return wcwidth((wchar_t) c) == -1; }

int main(void)
{
    if (!setlocale(LC_ALL, "C.UTF-8"))
        return 2;
    emit("space", is_space);
    emit("print", is_print);
    emit("graph", is_graph);
    emit("width0", w_zero);
    emit("width2", w_two);
    emit("width_neg", w_neg);
    return 0;
}
"""


def probe() -> dict[str, list[tuple[int, int]]]:
    with tempfile.TemporaryDirectory() as tmp:
        src = pathlib.Path(tmp) / "probe.c"
        exe = pathlib.Path(tmp) / "probe"
        src.write_text(PROBE, encoding="utf-8")
        subprocess.run(["cc", "-O2", "-o", str(exe), str(src)], check=True)
        out = subprocess.run([str(exe)], check=True, capture_output=True, text=True).stdout
    tables: dict[str, list[tuple[int, int]]] = {}
    for line in out.splitlines():
        if not line.strip():
            continue
        name, rest = line.split(" = ")
        body = rest.strip()[1:-1]
        ranges = []
        if body:
            for piece in body.split("),("):
                lo, hi = piece.strip("()").split(",")
                ranges.append((int(lo, 0), int(hi, 0)))
        tables[name] = ranges
    return tables


def member(ranges, cp):
    lo, hi = 0, len(ranges) - 1
    while lo <= hi:
        mid = (lo + hi) // 2
        a, b = ranges[mid]
        if cp < a:
            hi = mid - 1
        elif cp > b:
            lo = mid + 1
        else:
            return True
    return False


def verify(tables):
    space, print_, graph = tables["space"], tables["print"], tables["graph"]
    w0, w2, wneg = tables["width0"], tables["width2"], tables["width_neg"]
    problems = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        printed = member(print_, cp)
        negative = member(wneg, cp)
        if cp == 0:
            # glibc: NUL is unprintable and zero width (not -1, because the
            # "width of NUL" is 0). col.c reaches it only through -p.
            if printed or negative:
                problems.append(f"U+0000: print={printed} width_neg={negative}")
            continue
        if printed == negative:
            problems.append(f"U+{cp:04X}: print={printed} width_neg={negative}")
            continue
        if member(graph, cp) != (printed and not member(space, cp)):
            problems.append(f"U+{cp:04X}: graph != print && !space")
            continue
        widths = [w for w, tab in ((0, w0), (2, w2)) if member(tab, cp)]
        if len(widths) > 1:
            problems.append(f"U+{cp:04X}: width in {widths}")
        if widths == [0] and not printed:
            problems.append(f"U+{cp:04X}: zero width but unprintable")
    if problems:
        raise SystemExit("probe disagrees with col's model:\n  " + "\n  ".join(problems[:20]))
    print(f"verified: space={len(space)} width0={len(w0)} width2={len(w2)} "
          f"nonprint={len(wneg)} intervals", file=sys.stderr)
    if problems:
        raise SystemExit("probe disagrees with col's model:\n  " + "\n  ".join(problems[:20]))
    print(f"verified: space={len(space)} width0={len(w0)} width2={len(w2)} "
          f"nonprint={len(wneg)} intervals", file=sys.stderr)


def rust_ranges(name: str, doc: str, ranges) -> str:
    lines = [f"/// {doc}", f"pub const {name}: &[(u32, u32)] = &["]
    # One interval per line: that is rustfmt's preferred shape for a tuple
    # array (it sets `short_array_element_width_threshold` to 10, and every
    # `(0x..., 0x...)` element exceeds it), so `cargo fmt --check` stays clean
    # on the generated file.
    for lo, hi in ranges:
        lines.append(f"    (0x{lo:X}, 0x{hi:X}),")
    lines.append("];")
    return "\n".join(lines)


def render(tables) -> str:
    header = f'''//! glibc {LOCALE} character classification for `col`, generated - do not edit.
//!
//! `col` asks libc three questions per character and every one is a locale
//! answer, not a Unicode-block guess: `iswgraph` (store or not),
//! `iswspace` (advance a space without storing) and `wcwidth` (columns, and
//! how many backspaces rub the character out). The gate's oracle is pristine
//! util-linux 2.39.3 under `LC_ALL={LOCALE}`, so the port has to carry that
//! locale's answers: NBSP is *graphic* (glibc's `iswspace` excludes U+00A0,
//! U+2007 and U+202F), U+2003 is a space one column wide, U+3000 a space two
//! columns wide, and every combining mark is zero width.
//!
//! The tables are the probed run-length intervals of the oracle's own libc.
//! Regenerate with `python3 rust2/gate/gen-col-unicode.py`, which compiles
//! the probe, asserts the three identities this module relies on, and
//! rewrites this file. `--check` verifies the checked-in copy is current.
//!
//! Identities (asserted by the generator for every scalar value):
//! `iswprint(c) == (wcwidth(c) != -1)` except U+0000, which is unprintable
//! and zero width; `iswgraph(c) == iswprint(c) && !iswspace(c)`; and
//! `wcwidth(c)` is otherwise 0, 1 or 2.

/// True when `cp` falls in one of the sorted, disjoint `ranges`.
fn in_ranges(ranges: &[(u32, u32)], cp: u32) -> bool {{
    let mut lo = 0usize;
    let mut hi = ranges.len();
    while lo < hi {{
        let mid = (lo + hi) / 2;
        let (start, end) = ranges[mid];
        if cp < start {{
            hi = mid;
        }} else if cp > end {{
            lo = mid + 1;
        }} else {{
            return true;
        }}
    }}
    false
}}

{rust_ranges("SPACE", "glibc iswspace: column-advancing spaces that are never stored.", tables["space"])}

{rust_ranges("WIDTH0", "glibc wcwidth == 0: stored, occupies no column (combining marks, format characters).", tables["width0"])}

{rust_ranges("WIDTH2", "glibc wcwidth == 2: wide East Asian and emoji glyphs.", tables["width2"])}

{rust_ranges("NONPRINT", "glibc wcwidth == -1 / iswprint == 0: control, unassigned, separators, noncharacters.", tables["width_neg"])}
/// glibc `iswspace(c)` in the {LOCALE} locale (probed, not Unicode White_Space:
/// NBSP, U+2007 and U+202F are *not* spaces to glibc).
pub fn iswspace(c: char) -> bool {{
    in_ranges(SPACE, c as u32)
}}

/// glibc `iswprint(c)` in the {LOCALE} locale. U+0000 is the one value glibc
/// calls unprintable while giving it zero width; `col` only sees it through
/// `-p`, so it stays unprintable here.
pub fn iswprint(c: char) -> bool {{
    c != '\\0' && !in_ranges(NONPRINT, c as u32)
}}

/// glibc `wcwidth(c)` in the {LOCALE} locale: -1 for unprintable, 0 for
/// zero-width (U+0000 and the combining/format ranges), 2 for wide, else 1.
pub fn wcwidth(c: char) -> i32 {{
    let cp = c as u32;
    if c == '\\0' {{
        0
    }} else if in_ranges(NONPRINT, cp) {{
        -1
    }} else if in_ranges(WIDTH0, cp) {{
        0
    }} else if in_ranges(WIDTH2, cp) {{
        2
    }} else {{
        1
    }}
}}

/// glibc `iswgraph(c)`: printable and not a space (NBSP qualifies).
pub fn iswgraph(c: char) -> bool {{
    iswprint(c) && !iswspace(c)
}}

#[cfg(test)]
mod tests {{
    use super::*;

    /// The shapes R10 lists: NBSP stores at width 1, U+2003 advances one
    /// column, U+3000 advances two - all three probed against the oracle.
    #[test]
    fn unicode_spaces_match_glibc() {{
        assert!(iswgraph('\\u{{a0}}'));
        assert!(!iswspace('\\u{{a0}}'));
        assert_eq!(wcwidth('\\u{{a0}}'), 1);

        for wide_space in ['\\u{{2003}}', '\\u{{3000}}'] {{
            assert!(iswspace(wide_space));
            assert!(!iswgraph(wide_space));
        }}
        assert_eq!(wcwidth('\\u{{2003}}'), 1);
        assert_eq!(wcwidth('\\u{{3000}}'), 2);
    }}

    #[test]
    fn combining_marks_are_zero_width() {{
        assert_eq!(wcwidth('\\u{{300}}'), 0);
        assert_eq!(wcwidth('\\u{{489}}'), 0);
        assert!(iswgraph('\\u{{300}}'));
    }}

    #[test]
    fn wide_glyphs_are_two_columns() {{
        assert_eq!(wcwidth('你'), 2);
        assert_eq!(wcwidth('\\u{{ff01}}'), 2);
        assert!(iswgraph('你'));
    }}

    #[test]
    fn controls_and_unassigned_are_unprintable() {{
        for c in ['\\u{{0}}', '\\u{{1}}', '\\u{{7f}}', '\\u{{9f}}', '\\u{{2028}}'] {{
            assert!(!iswprint(c));
            assert!(!iswgraph(c));
        }}
        assert_eq!(wcwidth('\\u{{0}}'), 0);
        assert_eq!(wcwidth('\\u{{1}}'), -1);
        assert_eq!(wcwidth('\\u{{2028}}'), -1);
    }}
}}
'''
    return header


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true",
                        help="exit 1 when the checked-in table is stale")
    args = parser.parse_args()
    tables = probe()
    verify(tables)
    rendered = render(tables)
    if args.check:
        current = OUTPUT.read_text(encoding="utf-8") if OUTPUT.is_file() else ""
        if current != rendered:
            print(f"{OUTPUT} is stale; rerun {pathlib.Path(__file__).name}", file=sys.stderr)
            return 1
        print(f"{OUTPUT} is current", file=sys.stderr)
        return 0
    OUTPUT.write_text(rendered, encoding="utf-8", newline="\n")
    print(f"wrote {OUTPUT} ({len(rendered)} bytes)", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
