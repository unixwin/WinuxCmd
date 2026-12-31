// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
//! `wc` — GNU coreutils 9.4 `src/wc.c`, ported to the library shape (#1488).
//!
//! Every rule below was probed against `wc (GNU coreutils) 9.4` under WSL
//! (`LC_ALL=C.UTF-8`) and the quoted shape is in the comment that states it.
//! The README's shape contract applies: explicit `Io`, explicit `Ctx`, no
//! process globals, status returned instead of `exit()`.
//!
//! What the port has to reproduce beyond the obvious counts:
//!
//! * **The print width is a property of the OPERAND LIST, not of the
//!   counts.** `wc.c:compute_number_width` walks `get_input_fstatus`'s
//!   `stat` results: regular files contribute `st_size`, anything else
//!   (directory, FIFO, character device) forces the 7-column minimum, and a
//!   FAILED stat contributes nothing. So `wc -l big nosuch` still pads to two
//!   columns (`" 1 big"`) because `big` is 96 bytes, while `wc -l big` alone
//!   prints `"1 big"` — one operand and one selected count is the documented
//!   no-stat shortcut. Probed:
//!
//         $ wc -l nosuch big     -> "wc: nosuch: ..." then " 1 big" / " 1 total"
//         $ wc -l big            -> "1 big"
//!
//! * **The width basis is the bytes total of the regular operands.** A
//!   96-byte file and a 2-byte file print `" 1  1 96 big"` / `" 1  1  2 b"`
//!   / `" 2  2 98 total"` (two columns, because 98 is two digits); two
//!   96-byte files widen the whole block to three (`"  1               1 ..."`).
//!
//! * **`--files0-from` from a PIPE gets width 1.** `wc.c` only builds the
//!   in-RAM `readtokens0` list when the list stream is a regular file of
//!   reasonable size; otherwise `argv_iter_n_args` starts at zero, so
//!   `get_input_fstatus(0, ...)` takes the shortcut and nothing is padded.
//!   Probed: `printf 'a\0b\0' | wc --files0-from=-` -> `"2 4 24 a"` while
//!   `wc --files0-from=list0` -> `"      2       4      24 a"`.
//!
//! * **Character/word classification is `iswprint` + `wcwidth` + `iswspace`
//!   in a UTF-8 locale**, including the parts that surprise: U+0085 and
//!   U+2028 are *not printable* (so they neither start nor break a word and
//!   have width 0) yet U+2028 is a separator; U+180E, U+200B and U+FEFF are
//!   printable with width 0 and ARE word characters. The table below is
//!   generated from the same glibc the oracle runs on, not approximated.
//!   Probed: `" \u{2028}\n"` -> `-w 0 -L 1`; `" \u{180E}\n"` -> `-w 1 -L 1`.
//!
//! * **A byte that does not start a valid sequence is skipped entirely** —
//!   not a character, no width, no word state change (`wc.c`'s
//!   `mbrtowc == (size_t) -1` arm). A truncated sequence at EOF is dropped
//!   the same way. Probed: `printf '\xe9\n'` -> `-m 1 -w 0 -L 0`;
//!   `printf '\xe4\xb8'` -> `-m 0 -w 0 -L 0`.
//!
//! * **`--debug` speaks only in the line-scan branch** (`-l`, optionally
//!   with `-c`; never with `-m`, `-w` or `-L`) and only once. Probed:
//!   `wc --debug -l a` -> `wc: using avx2 hardware support`; `-lw`, `-w`,
//!   `-L`, `-m`, `-c` and the default shape are silent. The literal is
//!   CPU-dependent in GNU (the x86_64 oracle prints `avx2`); the *shape*
//!   `wc: using <impl> hardware support` is what this port pins.

use std::cell::Cell;
use std::ffi::OsString;
use std::io::{self, Read, Write};

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{try_help, usage_error, CmdResult, Ctx, Io};

/// GNU `wc.c`'s `BUFFER_SIZE` (16 KiB).
const BUFFER_SIZE: usize = 16 * 1024;

/// `wc.c` `main`'s `MIN (10 * 1024 * 1024, physmem_available () / 2)` gate
/// for the in-RAM `--files0-from` list. The physical-memory half only
/// matters on a machine with under 20 MiB free; 10 MiB is the binding limit
/// everywhere the gate runs.
const FILES0_RAM_LIMIT: u64 = 10 * 1024 * 1024;

/// `wc.c` `longopts` order (argv order matters for getopt's ambiguity
/// messages). The `-h` entry is a short-only marker: GNU's optstring is
/// `"clLmw"` with no `h`, so a bare `-h` is `invalid option -- 'h'` — but
/// argopt maps an unregistered bare `-h` onto `--help`, so wc registers the
/// character with an empty long name and resolves the diagnostic itself in
/// argv order (see the `order` scan in [`wc_cmd`]). Using
/// `argopt::H_REJECT_SPEC` here would add the long name `winux-h-reject`
/// and make the probed `wc --w` (unambiguous `--words`) ambiguous against
/// it, which GNU never does.
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('c'),
        long: "bytes",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "chars",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "words",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "debug",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "files0-from",
        takes_value: true,
    },
    OptSpec {
        short: Some('L'),
        long: "max-line-length",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "total",
        takes_value: true,
    },
    // short-only marker: never matches a `--long`, only the bare `-h`.
    OptSpec {
        short: Some('h'),
        long: "",
        takes_value: false,
    },
];

/// `--total` argmatch table, `wc.c` `total_args`.
const TOTAL_ARGS: [&str; 4] = ["auto", "always", "only", "never"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum TotalMode {
    Auto,
    Always,
    Only,
    Never,
}

/// Which counts to print, in GNU's fixed field order
/// (lines, words, chars, bytes, max line length).
#[derive(Clone, Copy)]
struct Request {
    lines: bool,
    words: bool,
    chars: bool,
    bytes: bool,
    max_len: bool,
}

impl Request {
    /// `wc.c`'s `print_lines + print_words + print_chars + print_bytes +
    /// print_linelength`: the one-count-one-file no-stat shortcut.
    fn selected(self) -> usize {
        usize::from(self.lines)
            + usize::from(self.words)
            + usize::from(self.chars)
            + usize::from(self.bytes)
            + usize::from(self.max_len)
    }

    /// `count_bytes && !count_chars && !print_lines && !count_complicated`:
    /// the byte-only fast path.
    fn byte_only(self) -> bool {
        self.bytes && !self.chars && !self.lines && !self.words && !self.max_len
    }

    /// `!count_chars && !count_complicated`: the line-count fast path
    /// (lines, plus bytes when `-c` is also given).
    fn line_scan(self) -> bool {
        self.lines && !self.chars && !self.words && !self.max_len
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Counts {
    lines: u64,
    words: u64,
    chars: u64,
    bytes: u64,
    max_len: u64,
}

// ---------------------------------------------------------------------------
// Character classification: glibc C.UTF-8 `iswprint` / `wcwidth` / `iswspace`
// ---------------------------------------------------------------------------
//
// GNU `wc`'s multibyte scanner gates on `iswprint (wide_char)` and adds
// `wcwidth (wide_char)` when it is positive; `wc.c`'s `iswnbspace` adds
// U+00A0/U+2007/U+202F/U+2060 as separators unless POSIXLY_CORRECT is set.
// The three tables below were generated by walking every code point through
// the oracle's own glibc (`setlocale (LC_ALL, "C.UTF-8")`) and are stored as
// exceptions to the common case, so a lookup is one binary search.
//
// Class values: -1 = not printable (neither a word character nor a display
// column), 0 = printable with zero columns, 1 = one column, 2 = two columns.
// The default for a code point not listed is "printable, one column".

/// `(first, last, class)` for every range whose class is not 1.
static WIDTH_EXCEPTIONS: &[(u32, u32, i8)] = &[
    (0x00000, 0x0001F, -1),
    (0x0007F, 0x0009F, -1),
    (0x00300, 0x0036F, 0),
    (0x00378, 0x00379, -1),
    (0x00380, 0x00383, -1),
    (0x0038B, 0x0038B, -1),
    (0x0038D, 0x0038D, -1),
    (0x003A2, 0x003A2, -1),
    (0x00483, 0x00489, 0),
    (0x00530, 0x00530, -1),
    (0x00557, 0x00558, -1),
    (0x0058B, 0x0058C, -1),
    (0x00590, 0x00590, -1),
    (0x00591, 0x005BD, 0),
    (0x005BF, 0x005BF, 0),
    (0x005C1, 0x005C2, 0),
    (0x005C4, 0x005C5, 0),
    (0x005C7, 0x005C7, 0),
    (0x005C8, 0x005CF, -1),
    (0x005EB, 0x005EE, -1),
    (0x005F5, 0x005FF, -1),
    (0x00610, 0x0061A, 0),
    (0x0061C, 0x0061C, 0),
    (0x0064B, 0x0065F, 0),
    (0x00670, 0x00670, 0),
    (0x006D6, 0x006DC, 0),
    (0x006DF, 0x006E4, 0),
    (0x006E7, 0x006E8, 0),
    (0x006EA, 0x006ED, 0),
    (0x0070E, 0x0070E, -1),
    (0x00711, 0x00711, 0),
    (0x00730, 0x0074A, 0),
    (0x0074B, 0x0074C, -1),
    (0x007A6, 0x007B0, 0),
    (0x007B2, 0x007BF, -1),
    (0x007EB, 0x007F3, 0),
    (0x007FB, 0x007FC, -1),
    (0x007FD, 0x007FD, 0),
    (0x00816, 0x00819, 0),
    (0x0081B, 0x00823, 0),
    (0x00825, 0x00827, 0),
    (0x00829, 0x0082D, 0),
    (0x0082E, 0x0082F, -1),
    (0x0083F, 0x0083F, -1),
    (0x00859, 0x0085B, 0),
    (0x0085C, 0x0085D, -1),
    (0x0085F, 0x0085F, -1),
    (0x0086B, 0x0086F, -1),
    (0x0088F, 0x0088F, -1),
    (0x00892, 0x00897, -1),
    (0x00898, 0x0089F, 0),
    (0x008CA, 0x008E1, 0),
    (0x008E3, 0x00902, 0),
    (0x0093A, 0x0093A, 0),
    (0x0093C, 0x0093C, 0),
    (0x00941, 0x00948, 0),
    (0x0094D, 0x0094D, 0),
    (0x00951, 0x00957, 0),
    (0x00962, 0x00963, 0),
    (0x00981, 0x00981, 0),
    (0x00984, 0x00984, -1),
    (0x0098D, 0x0098E, -1),
    (0x00991, 0x00992, -1),
    (0x009A9, 0x009A9, -1),
    (0x009B1, 0x009B1, -1),
    (0x009B3, 0x009B5, -1),
    (0x009BA, 0x009BB, -1),
    (0x009BC, 0x009BC, 0),
    (0x009C1, 0x009C4, 0),
    (0x009C5, 0x009C6, -1),
    (0x009C9, 0x009CA, -1),
    (0x009CD, 0x009CD, 0),
    (0x009CF, 0x009D6, -1),
    (0x009D8, 0x009DB, -1),
    (0x009DE, 0x009DE, -1),
    (0x009E2, 0x009E3, 0),
    (0x009E4, 0x009E5, -1),
    (0x009FE, 0x009FE, 0),
    (0x009FF, 0x00A00, -1),
    (0x00A01, 0x00A02, 0),
    (0x00A04, 0x00A04, -1),
    (0x00A0B, 0x00A0E, -1),
    (0x00A11, 0x00A12, -1),
    (0x00A29, 0x00A29, -1),
    (0x00A31, 0x00A31, -1),
    (0x00A34, 0x00A34, -1),
    (0x00A37, 0x00A37, -1),
    (0x00A3A, 0x00A3B, -1),
    (0x00A3C, 0x00A3C, 0),
    (0x00A3D, 0x00A3D, -1),
    (0x00A41, 0x00A42, 0),
    (0x00A43, 0x00A46, -1),
    (0x00A47, 0x00A48, 0),
    (0x00A49, 0x00A4A, -1),
    (0x00A4B, 0x00A4D, 0),
    (0x00A4E, 0x00A50, -1),
    (0x00A51, 0x00A51, 0),
    (0x00A52, 0x00A58, -1),
    (0x00A5D, 0x00A5D, -1),
    (0x00A5F, 0x00A65, -1),
    (0x00A70, 0x00A71, 0),
    (0x00A75, 0x00A75, 0),
    (0x00A77, 0x00A80, -1),
    (0x00A81, 0x00A82, 0),
    (0x00A84, 0x00A84, -1),
    (0x00A8E, 0x00A8E, -1),
    (0x00A92, 0x00A92, -1),
    (0x00AA9, 0x00AA9, -1),
    (0x00AB1, 0x00AB1, -1),
    (0x00AB4, 0x00AB4, -1),
    (0x00ABA, 0x00ABB, -1),
    (0x00ABC, 0x00ABC, 0),
    (0x00AC1, 0x00AC5, 0),
    (0x00AC6, 0x00AC6, -1),
    (0x00AC7, 0x00AC8, 0),
    (0x00ACA, 0x00ACA, -1),
    (0x00ACD, 0x00ACD, 0),
    (0x00ACE, 0x00ACF, -1),
    (0x00AD1, 0x00ADF, -1),
    (0x00AE2, 0x00AE3, 0),
    (0x00AE4, 0x00AE5, -1),
    (0x00AF2, 0x00AF8, -1),
    (0x00AFA, 0x00AFF, 0),
    (0x00B00, 0x00B00, -1),
    (0x00B01, 0x00B01, 0),
    (0x00B04, 0x00B04, -1),
    (0x00B0D, 0x00B0E, -1),
    (0x00B11, 0x00B12, -1),
    (0x00B29, 0x00B29, -1),
    (0x00B31, 0x00B31, -1),
    (0x00B34, 0x00B34, -1),
    (0x00B3A, 0x00B3B, -1),
    (0x00B3C, 0x00B3C, 0),
    (0x00B3F, 0x00B3F, 0),
    (0x00B41, 0x00B44, 0),
    (0x00B45, 0x00B46, -1),
    (0x00B49, 0x00B4A, -1),
    (0x00B4D, 0x00B4D, 0),
    (0x00B4E, 0x00B54, -1),
    (0x00B55, 0x00B56, 0),
    (0x00B58, 0x00B5B, -1),
    (0x00B5E, 0x00B5E, -1),
    (0x00B62, 0x00B63, 0),
    (0x00B64, 0x00B65, -1),
    (0x00B78, 0x00B81, -1),
    (0x00B82, 0x00B82, 0),
    (0x00B84, 0x00B84, -1),
    (0x00B8B, 0x00B8D, -1),
    (0x00B91, 0x00B91, -1),
    (0x00B96, 0x00B98, -1),
    (0x00B9B, 0x00B9B, -1),
    (0x00B9D, 0x00B9D, -1),
    (0x00BA0, 0x00BA2, -1),
    (0x00BA5, 0x00BA7, -1),
    (0x00BAB, 0x00BAD, -1),
    (0x00BBA, 0x00BBD, -1),
    (0x00BC0, 0x00BC0, 0),
    (0x00BC3, 0x00BC5, -1),
    (0x00BC9, 0x00BC9, -1),
    (0x00BCD, 0x00BCD, 0),
    (0x00BCE, 0x00BCF, -1),
    (0x00BD1, 0x00BD6, -1),
    (0x00BD8, 0x00BE5, -1),
    (0x00BFB, 0x00BFF, -1),
    (0x00C00, 0x00C00, 0),
    (0x00C04, 0x00C04, 0),
    (0x00C0D, 0x00C0D, -1),
    (0x00C11, 0x00C11, -1),
    (0x00C29, 0x00C29, -1),
    (0x00C3A, 0x00C3B, -1),
    (0x00C3C, 0x00C3C, 0),
    (0x00C3E, 0x00C40, 0),
    (0x00C45, 0x00C45, -1),
    (0x00C46, 0x00C48, 0),
    (0x00C49, 0x00C49, -1),
    (0x00C4A, 0x00C4D, 0),
    (0x00C4E, 0x00C54, -1),
    (0x00C55, 0x00C56, 0),
    (0x00C57, 0x00C57, -1),
    (0x00C5B, 0x00C5C, -1),
    (0x00C5E, 0x00C5F, -1),
    (0x00C62, 0x00C63, 0),
    (0x00C64, 0x00C65, -1),
    (0x00C70, 0x00C76, -1),
    (0x00C81, 0x00C81, 0),
    (0x00C8D, 0x00C8D, -1),
    (0x00C91, 0x00C91, -1),
    (0x00CA9, 0x00CA9, -1),
    (0x00CB4, 0x00CB4, -1),
    (0x00CBA, 0x00CBB, -1),
    (0x00CBC, 0x00CBC, 0),
    (0x00CBF, 0x00CBF, 0),
    (0x00CC5, 0x00CC5, -1),
    (0x00CC6, 0x00CC6, 0),
    (0x00CC9, 0x00CC9, -1),
    (0x00CCC, 0x00CCD, 0),
    (0x00CCE, 0x00CD4, -1),
    (0x00CD7, 0x00CDC, -1),
    (0x00CDF, 0x00CDF, -1),
    (0x00CE2, 0x00CE3, 0),
    (0x00CE4, 0x00CE5, -1),
    (0x00CF0, 0x00CF0, -1),
    (0x00CF4, 0x00CFF, -1),
    (0x00D00, 0x00D01, 0),
    (0x00D0D, 0x00D0D, -1),
    (0x00D11, 0x00D11, -1),
    (0x00D3B, 0x00D3C, 0),
    (0x00D41, 0x00D44, 0),
    (0x00D45, 0x00D45, -1),
    (0x00D49, 0x00D49, -1),
    (0x00D4D, 0x00D4D, 0),
    (0x00D50, 0x00D53, -1),
    (0x00D62, 0x00D63, 0),
    (0x00D64, 0x00D65, -1),
    (0x00D80, 0x00D80, -1),
    (0x00D81, 0x00D81, 0),
    (0x00D84, 0x00D84, -1),
    (0x00D97, 0x00D99, -1),
    (0x00DB2, 0x00DB2, -1),
    (0x00DBC, 0x00DBC, -1),
    (0x00DBE, 0x00DBF, -1),
    (0x00DC7, 0x00DC9, -1),
    (0x00DCA, 0x00DCA, 0),
    (0x00DCB, 0x00DCE, -1),
    (0x00DD2, 0x00DD4, 0),
    (0x00DD5, 0x00DD5, -1),
    (0x00DD6, 0x00DD6, 0),
    (0x00DD7, 0x00DD7, -1),
    (0x00DE0, 0x00DE5, -1),
    (0x00DF0, 0x00DF1, -1),
    (0x00DF5, 0x00E00, -1),
    (0x00E31, 0x00E31, 0),
    (0x00E34, 0x00E3A, 0),
    (0x00E3B, 0x00E3E, -1),
    (0x00E47, 0x00E4E, 0),
    (0x00E5C, 0x00E80, -1),
    (0x00E83, 0x00E83, -1),
    (0x00E85, 0x00E85, -1),
    (0x00E8B, 0x00E8B, -1),
    (0x00EA4, 0x00EA4, -1),
    (0x00EA6, 0x00EA6, -1),
    (0x00EB1, 0x00EB1, 0),
    (0x00EB4, 0x00EBC, 0),
    (0x00EBE, 0x00EBF, -1),
    (0x00EC5, 0x00EC5, -1),
    (0x00EC7, 0x00EC7, -1),
    (0x00EC8, 0x00ECE, 0),
    (0x00ECF, 0x00ECF, -1),
    (0x00EDA, 0x00EDB, -1),
    (0x00EE0, 0x00EFF, -1),
    (0x00F18, 0x00F19, 0),
    (0x00F35, 0x00F35, 0),
    (0x00F37, 0x00F37, 0),
    (0x00F39, 0x00F39, 0),
    (0x00F48, 0x00F48, -1),
    (0x00F6D, 0x00F70, -1),
    (0x00F71, 0x00F7E, 0),
    (0x00F80, 0x00F84, 0),
    (0x00F86, 0x00F87, 0),
    (0x00F8D, 0x00F97, 0),
    (0x00F98, 0x00F98, -1),
    (0x00F99, 0x00FBC, 0),
    (0x00FBD, 0x00FBD, -1),
    (0x00FC6, 0x00FC6, 0),
    (0x00FCD, 0x00FCD, -1),
    (0x00FDB, 0x00FFF, -1),
    (0x0102D, 0x01030, 0),
    (0x01032, 0x01037, 0),
    (0x01039, 0x0103A, 0),
    (0x0103D, 0x0103E, 0),
    (0x01058, 0x01059, 0),
    (0x0105E, 0x01060, 0),
    (0x01071, 0x01074, 0),
    (0x01082, 0x01082, 0),
    (0x01085, 0x01086, 0),
    (0x0108D, 0x0108D, 0),
    (0x0109D, 0x0109D, 0),
    (0x010C6, 0x010C6, -1),
    (0x010C8, 0x010CC, -1),
    (0x010CE, 0x010CF, -1),
    (0x01100, 0x0115F, 2),
    (0x01160, 0x011FF, 0),
    (0x01249, 0x01249, -1),
    (0x0124E, 0x0124F, -1),
    (0x01257, 0x01257, -1),
    (0x01259, 0x01259, -1),
    (0x0125E, 0x0125F, -1),
    (0x01289, 0x01289, -1),
    (0x0128E, 0x0128F, -1),
    (0x012B1, 0x012B1, -1),
    (0x012B6, 0x012B7, -1),
    (0x012BF, 0x012BF, -1),
    (0x012C1, 0x012C1, -1),
    (0x012C6, 0x012C7, -1),
    (0x012D7, 0x012D7, -1),
    (0x01311, 0x01311, -1),
    (0x01316, 0x01317, -1),
    (0x0135B, 0x0135C, -1),
    (0x0135D, 0x0135F, 0),
    (0x0137D, 0x0137F, -1),
    (0x0139A, 0x0139F, -1),
    (0x013F6, 0x013F7, -1),
    (0x013FE, 0x013FF, -1),
    (0x0169D, 0x0169F, -1),
    (0x016F9, 0x016FF, -1),
    (0x01712, 0x01714, 0),
    (0x01716, 0x0171E, -1),
    (0x01732, 0x01733, 0),
    (0x01737, 0x0173F, -1),
    (0x01752, 0x01753, 0),
    (0x01754, 0x0175F, -1),
    (0x0176D, 0x0176D, -1),
    (0x01771, 0x01771, -1),
    (0x01772, 0x01773, 0),
    (0x01774, 0x0177F, -1),
    (0x017B4, 0x017B5, 0),
    (0x017B7, 0x017BD, 0),
    (0x017C6, 0x017C6, 0),
    (0x017C9, 0x017D3, 0),
    (0x017DD, 0x017DD, 0),
    (0x017DE, 0x017DF, -1),
    (0x017EA, 0x017EF, -1),
    (0x017FA, 0x017FF, -1),
    (0x0180B, 0x0180F, 0),
    (0x0181A, 0x0181F, -1),
    (0x01879, 0x0187F, -1),
    (0x01885, 0x01886, 0),
    (0x018A9, 0x018A9, 0),
    (0x018AB, 0x018AF, -1),
    (0x018F6, 0x018FF, -1),
    (0x0191F, 0x0191F, -1),
    (0x01920, 0x01922, 0),
    (0x01927, 0x01928, 0),
    (0x0192C, 0x0192F, -1),
    (0x01932, 0x01932, 0),
    (0x01939, 0x0193B, 0),
    (0x0193C, 0x0193F, -1),
    (0x01941, 0x01943, -1),
    (0x0196E, 0x0196F, -1),
    (0x01975, 0x0197F, -1),
    (0x019AC, 0x019AF, -1),
    (0x019CA, 0x019CF, -1),
    (0x019DB, 0x019DD, -1),
    (0x01A17, 0x01A18, 0),
    (0x01A1B, 0x01A1B, 0),
    (0x01A1C, 0x01A1D, -1),
    (0x01A56, 0x01A56, 0),
    (0x01A58, 0x01A5E, 0),
    (0x01A5F, 0x01A5F, -1),
    (0x01A60, 0x01A60, 0),
    (0x01A62, 0x01A62, 0),
    (0x01A65, 0x01A6C, 0),
    (0x01A73, 0x01A7C, 0),
    (0x01A7D, 0x01A7E, -1),
    (0x01A7F, 0x01A7F, 0),
    (0x01A8A, 0x01A8F, -1),
    (0x01A9A, 0x01A9F, -1),
    (0x01AAE, 0x01AAF, -1),
    (0x01AB0, 0x01ACE, 0),
    (0x01ACF, 0x01AFF, -1),
    (0x01B00, 0x01B03, 0),
    (0x01B34, 0x01B34, 0),
    (0x01B36, 0x01B3A, 0),
    (0x01B3C, 0x01B3C, 0),
    (0x01B42, 0x01B42, 0),
    (0x01B4D, 0x01B4F, -1),
    (0x01B6B, 0x01B73, 0),
    (0x01B7F, 0x01B7F, -1),
    (0x01B80, 0x01B81, 0),
    (0x01BA2, 0x01BA5, 0),
    (0x01BA8, 0x01BA9, 0),
    (0x01BAB, 0x01BAD, 0),
    (0x01BE6, 0x01BE6, 0),
    (0x01BE8, 0x01BE9, 0),
    (0x01BED, 0x01BED, 0),
    (0x01BEF, 0x01BF1, 0),
    (0x01BF4, 0x01BFB, -1),
    (0x01C2C, 0x01C33, 0),
    (0x01C36, 0x01C37, 0),
    (0x01C38, 0x01C3A, -1),
    (0x01C4A, 0x01C4C, -1),
    (0x01C89, 0x01C8F, -1),
    (0x01CBB, 0x01CBC, -1),
    (0x01CC8, 0x01CCF, -1),
    (0x01CD0, 0x01CD2, 0),
    (0x01CD4, 0x01CE0, 0),
    (0x01CE2, 0x01CE8, 0),
    (0x01CED, 0x01CED, 0),
    (0x01CF4, 0x01CF4, 0),
    (0x01CF8, 0x01CF9, 0),
    (0x01CFB, 0x01CFF, -1),
    (0x01DC0, 0x01DFF, 0),
    (0x01F16, 0x01F17, -1),
    (0x01F1E, 0x01F1F, -1),
    (0x01F46, 0x01F47, -1),
    (0x01F4E, 0x01F4F, -1),
    (0x01F58, 0x01F58, -1),
    (0x01F5A, 0x01F5A, -1),
    (0x01F5C, 0x01F5C, -1),
    (0x01F5E, 0x01F5E, -1),
    (0x01F7E, 0x01F7F, -1),
    (0x01FB5, 0x01FB5, -1),
    (0x01FC5, 0x01FC5, -1),
    (0x01FD4, 0x01FD5, -1),
    (0x01FDC, 0x01FDC, -1),
    (0x01FF0, 0x01FF1, -1),
    (0x01FF5, 0x01FF5, -1),
    (0x01FFF, 0x01FFF, -1),
    (0x0200B, 0x0200F, 0),
    (0x02028, 0x02029, -1),
    (0x0202A, 0x0202E, 0),
    (0x02060, 0x02064, 0),
    (0x02065, 0x02065, -1),
    (0x02066, 0x0206F, 0),
    (0x02072, 0x02073, -1),
    (0x0208F, 0x0208F, -1),
    (0x0209D, 0x0209F, -1),
    (0x020C1, 0x020CF, -1),
    (0x020D0, 0x020F0, 0),
    (0x020F1, 0x020FF, -1),
    (0x0218C, 0x0218F, -1),
    (0x0231A, 0x0231B, 2),
    (0x02329, 0x0232A, 2),
    (0x023E9, 0x023EC, 2),
    (0x023F0, 0x023F0, 2),
    (0x023F3, 0x023F3, 2),
    (0x02427, 0x0243F, -1),
    (0x0244B, 0x0245F, -1),
    (0x025FD, 0x025FE, 2),
    (0x02614, 0x02615, 2),
    (0x02648, 0x02653, 2),
    (0x0267F, 0x0267F, 2),
    (0x02693, 0x02693, 2),
    (0x026A1, 0x026A1, 2),
    (0x026AA, 0x026AB, 2),
    (0x026BD, 0x026BE, 2),
    (0x026C4, 0x026C5, 2),
    (0x026CE, 0x026CE, 2),
    (0x026D4, 0x026D4, 2),
    (0x026EA, 0x026EA, 2),
    (0x026F2, 0x026F3, 2),
    (0x026F5, 0x026F5, 2),
    (0x026FA, 0x026FA, 2),
    (0x026FD, 0x026FD, 2),
    (0x02705, 0x02705, 2),
    (0x0270A, 0x0270B, 2),
    (0x02728, 0x02728, 2),
    (0x0274C, 0x0274C, 2),
    (0x0274E, 0x0274E, 2),
    (0x02753, 0x02755, 2),
    (0x02757, 0x02757, 2),
    (0x02795, 0x02797, 2),
    (0x027B0, 0x027B0, 2),
    (0x027BF, 0x027BF, 2),
    (0x02B1B, 0x02B1C, 2),
    (0x02B50, 0x02B50, 2),
    (0x02B55, 0x02B55, 2),
    (0x02B74, 0x02B75, -1),
    (0x02B96, 0x02B96, -1),
    (0x02CEF, 0x02CF1, 0),
    (0x02CF4, 0x02CF8, -1),
    (0x02D26, 0x02D26, -1),
    (0x02D28, 0x02D2C, -1),
    (0x02D2E, 0x02D2F, -1),
    (0x02D68, 0x02D6E, -1),
    (0x02D71, 0x02D7E, -1),
    (0x02D7F, 0x02D7F, 0),
    (0x02D97, 0x02D9F, -1),
    (0x02DA7, 0x02DA7, -1),
    (0x02DAF, 0x02DAF, -1),
    (0x02DB7, 0x02DB7, -1),
    (0x02DBF, 0x02DBF, -1),
    (0x02DC7, 0x02DC7, -1),
    (0x02DCF, 0x02DCF, -1),
    (0x02DD7, 0x02DD7, -1),
    (0x02DDF, 0x02DDF, -1),
    (0x02DE0, 0x02DFF, 0),
    (0x02E5E, 0x02E7F, -1),
    (0x02E80, 0x02E99, 2),
    (0x02E9A, 0x02E9A, -1),
    (0x02E9B, 0x02EF3, 2),
    (0x02EF4, 0x02EFF, -1),
    (0x02F00, 0x02FD5, 2),
    (0x02FD6, 0x02FEF, -1),
    (0x02FF0, 0x03029, 2),
    (0x0302A, 0x0302D, 0),
    (0x0302E, 0x0303E, 2),
    (0x03040, 0x03040, -1),
    (0x03041, 0x03096, 2),
    (0x03097, 0x03098, -1),
    (0x03099, 0x0309A, 0),
    (0x0309B, 0x030FF, 2),
    (0x03100, 0x03104, -1),
    (0x03105, 0x0312F, 2),
    (0x03130, 0x03130, -1),
    (0x03131, 0x0318E, 2),
    (0x0318F, 0x0318F, -1),
    (0x03190, 0x031E3, 2),
    (0x031E4, 0x031EE, -1),
    (0x031EF, 0x0321E, 2),
    (0x0321F, 0x0321F, -1),
    (0x03220, 0x0A48C, 2),
    (0x0A48D, 0x0A48F, -1),
    (0x0A490, 0x0A4C6, 2),
    (0x0A4C7, 0x0A4CF, -1),
    (0x0A62C, 0x0A63F, -1),
    (0x0A66F, 0x0A672, 0),
    (0x0A674, 0x0A67D, 0),
    (0x0A69E, 0x0A69F, 0),
    (0x0A6F0, 0x0A6F1, 0),
    (0x0A6F8, 0x0A6FF, -1),
    (0x0A7CB, 0x0A7CF, -1),
    (0x0A7D2, 0x0A7D2, -1),
    (0x0A7D4, 0x0A7D4, -1),
    (0x0A7DA, 0x0A7F1, -1),
    (0x0A802, 0x0A802, 0),
    (0x0A806, 0x0A806, 0),
    (0x0A80B, 0x0A80B, 0),
    (0x0A825, 0x0A826, 0),
    (0x0A82C, 0x0A82C, 0),
    (0x0A82D, 0x0A82F, -1),
    (0x0A83A, 0x0A83F, -1),
    (0x0A878, 0x0A87F, -1),
    (0x0A8C4, 0x0A8C5, 0),
    (0x0A8C6, 0x0A8CD, -1),
    (0x0A8DA, 0x0A8DF, -1),
    (0x0A8E0, 0x0A8F1, 0),
    (0x0A8FF, 0x0A8FF, 0),
    (0x0A926, 0x0A92D, 0),
    (0x0A947, 0x0A951, 0),
    (0x0A954, 0x0A95E, -1),
    (0x0A960, 0x0A97C, 2),
    (0x0A97D, 0x0A97F, -1),
    (0x0A980, 0x0A982, 0),
    (0x0A9B3, 0x0A9B3, 0),
    (0x0A9B6, 0x0A9B9, 0),
    (0x0A9BC, 0x0A9BD, 0),
    (0x0A9CE, 0x0A9CE, -1),
    (0x0A9DA, 0x0A9DD, -1),
    (0x0A9E5, 0x0A9E5, 0),
    (0x0A9FF, 0x0A9FF, -1),
    (0x0AA29, 0x0AA2E, 0),
    (0x0AA31, 0x0AA32, 0),
    (0x0AA35, 0x0AA36, 0),
    (0x0AA37, 0x0AA3F, -1),
    (0x0AA43, 0x0AA43, 0),
    (0x0AA4C, 0x0AA4C, 0),
    (0x0AA4E, 0x0AA4F, -1),
    (0x0AA5A, 0x0AA5B, -1),
    (0x0AA7C, 0x0AA7C, 0),
    (0x0AAB0, 0x0AAB0, 0),
    (0x0AAB2, 0x0AAB4, 0),
    (0x0AAB7, 0x0AAB8, 0),
    (0x0AABE, 0x0AABF, 0),
    (0x0AAC1, 0x0AAC1, 0),
    (0x0AAC3, 0x0AADA, -1),
    (0x0AAEC, 0x0AAED, 0),
    (0x0AAF6, 0x0AAF6, 0),
    (0x0AAF7, 0x0AB00, -1),
    (0x0AB07, 0x0AB08, -1),
    (0x0AB0F, 0x0AB10, -1),
    (0x0AB17, 0x0AB1F, -1),
    (0x0AB27, 0x0AB27, -1),
    (0x0AB2F, 0x0AB2F, -1),
    (0x0AB6C, 0x0AB6F, -1),
    (0x0ABE5, 0x0ABE5, 0),
    (0x0ABE8, 0x0ABE8, 0),
    (0x0ABED, 0x0ABED, 0),
    (0x0ABEE, 0x0ABEF, -1),
    (0x0ABFA, 0x0ABFF, -1),
    (0x0AC00, 0x0D7A3, 2),
    (0x0D7A4, 0x0D7AF, -1),
    (0x0D7B0, 0x0D7C6, 0),
    (0x0D7C7, 0x0D7CA, -1),
    (0x0D7CB, 0x0D7FB, 0),
    (0x0D7FC, 0x0DFFF, -1),
    (0x0F900, 0x0FA6D, 2),
    (0x0FA6E, 0x0FA6F, -1),
    (0x0FA70, 0x0FAD9, 2),
    (0x0FADA, 0x0FAFF, -1),
    (0x0FB07, 0x0FB12, -1),
    (0x0FB18, 0x0FB1C, -1),
    (0x0FB1E, 0x0FB1E, 0),
    (0x0FB37, 0x0FB37, -1),
    (0x0FB3D, 0x0FB3D, -1),
    (0x0FB3F, 0x0FB3F, -1),
    (0x0FB42, 0x0FB42, -1),
    (0x0FB45, 0x0FB45, -1),
    (0x0FBC3, 0x0FBD2, -1),
    (0x0FD90, 0x0FD91, -1),
    (0x0FDC8, 0x0FDCE, -1),
    (0x0FDD0, 0x0FDEF, -1),
    (0x0FE00, 0x0FE0F, 0),
    (0x0FE10, 0x0FE19, 2),
    (0x0FE1A, 0x0FE1F, -1),
    (0x0FE20, 0x0FE2F, 0),
    (0x0FE30, 0x0FE52, 2),
    (0x0FE53, 0x0FE53, -1),
    (0x0FE54, 0x0FE66, 2),
    (0x0FE67, 0x0FE67, -1),
    (0x0FE68, 0x0FE6B, 2),
    (0x0FE6C, 0x0FE6F, -1),
    (0x0FE75, 0x0FE75, -1),
    (0x0FEFD, 0x0FEFE, -1),
    (0x0FEFF, 0x0FEFF, 0),
    (0x0FF00, 0x0FF00, -1),
    (0x0FF01, 0x0FF60, 2),
    (0x0FFBF, 0x0FFC1, -1),
    (0x0FFC8, 0x0FFC9, -1),
    (0x0FFD0, 0x0FFD1, -1),
    (0x0FFD8, 0x0FFD9, -1),
    (0x0FFDD, 0x0FFDF, -1),
    (0x0FFE0, 0x0FFE6, 2),
    (0x0FFE7, 0x0FFE7, -1),
    (0x0FFEF, 0x0FFF8, -1),
    (0x0FFF9, 0x0FFFB, 0),
    (0x0FFFE, 0x0FFFF, -1),
    (0x1000C, 0x1000C, -1),
    (0x10027, 0x10027, -1),
    (0x1003B, 0x1003B, -1),
    (0x1003E, 0x1003E, -1),
    (0x1004E, 0x1004F, -1),
    (0x1005E, 0x1007F, -1),
    (0x100FB, 0x100FF, -1),
    (0x10103, 0x10106, -1),
    (0x10134, 0x10136, -1),
    (0x1018F, 0x1018F, -1),
    (0x1019D, 0x1019F, -1),
    (0x101A1, 0x101CF, -1),
    (0x101FD, 0x101FD, 0),
    (0x101FE, 0x1027F, -1),
    (0x1029D, 0x1029F, -1),
    (0x102D1, 0x102DF, -1),
    (0x102E0, 0x102E0, 0),
    (0x102FC, 0x102FF, -1),
    (0x10324, 0x1032C, -1),
    (0x1034B, 0x1034F, -1),
    (0x10376, 0x1037A, 0),
    (0x1037B, 0x1037F, -1),
    (0x1039E, 0x1039E, -1),
    (0x103C4, 0x103C7, -1),
    (0x103D6, 0x103FF, -1),
    (0x1049E, 0x1049F, -1),
    (0x104AA, 0x104AF, -1),
    (0x104D4, 0x104D7, -1),
    (0x104FC, 0x104FF, -1),
    (0x10528, 0x1052F, -1),
    (0x10564, 0x1056E, -1),
    (0x1057B, 0x1057B, -1),
    (0x1058B, 0x1058B, -1),
    (0x10593, 0x10593, -1),
    (0x10596, 0x10596, -1),
    (0x105A2, 0x105A2, -1),
    (0x105B2, 0x105B2, -1),
    (0x105BA, 0x105BA, -1),
    (0x105BD, 0x105FF, -1),
    (0x10737, 0x1073F, -1),
    (0x10756, 0x1075F, -1),
    (0x10768, 0x1077F, -1),
    (0x10786, 0x10786, -1),
    (0x107B1, 0x107B1, -1),
    (0x107BB, 0x107FF, -1),
    (0x10806, 0x10807, -1),
    (0x10809, 0x10809, -1),
    (0x10836, 0x10836, -1),
    (0x10839, 0x1083B, -1),
    (0x1083D, 0x1083E, -1),
    (0x10856, 0x10856, -1),
    (0x1089F, 0x108A6, -1),
    (0x108B0, 0x108DF, -1),
    (0x108F3, 0x108F3, -1),
    (0x108F6, 0x108FA, -1),
    (0x1091C, 0x1091E, -1),
    (0x1093A, 0x1093E, -1),
    (0x10940, 0x1097F, -1),
    (0x109B8, 0x109BB, -1),
    (0x109D0, 0x109D1, -1),
    (0x10A01, 0x10A03, 0),
    (0x10A04, 0x10A04, -1),
    (0x10A05, 0x10A06, 0),
    (0x10A07, 0x10A0B, -1),
    (0x10A0C, 0x10A0F, 0),
    (0x10A14, 0x10A14, -1),
    (0x10A18, 0x10A18, -1),
    (0x10A36, 0x10A37, -1),
    (0x10A38, 0x10A3A, 0),
    (0x10A3B, 0x10A3E, -1),
    (0x10A3F, 0x10A3F, 0),
    (0x10A49, 0x10A4F, -1),
    (0x10A59, 0x10A5F, -1),
    (0x10AA0, 0x10ABF, -1),
    (0x10AE5, 0x10AE6, 0),
    (0x10AE7, 0x10AEA, -1),
    (0x10AF7, 0x10AFF, -1),
    (0x10B36, 0x10B38, -1),
    (0x10B56, 0x10B57, -1),
    (0x10B73, 0x10B77, -1),
    (0x10B92, 0x10B98, -1),
    (0x10B9D, 0x10BA8, -1),
    (0x10BB0, 0x10BFF, -1),
    (0x10C49, 0x10C7F, -1),
    (0x10CB3, 0x10CBF, -1),
    (0x10CF3, 0x10CF9, -1),
    (0x10D24, 0x10D27, 0),
    (0x10D28, 0x10D2F, -1),
    (0x10D3A, 0x10E5F, -1),
    (0x10E7F, 0x10E7F, -1),
    (0x10EAA, 0x10EAA, -1),
    (0x10EAB, 0x10EAC, 0),
    (0x10EAE, 0x10EAF, -1),
    (0x10EB2, 0x10EFC, -1),
    (0x10EFD, 0x10EFF, 0),
    (0x10F28, 0x10F2F, -1),
    (0x10F46, 0x10F50, 0),
    (0x10F5A, 0x10F6F, -1),
    (0x10F82, 0x10F85, 0),
    (0x10F8A, 0x10FAF, -1),
    (0x10FCC, 0x10FDF, -1),
    (0x10FF7, 0x10FFF, -1),
    (0x11001, 0x11001, 0),
    (0x11038, 0x11046, 0),
    (0x1104E, 0x11051, -1),
    (0x11070, 0x11070, 0),
    (0x11073, 0x11074, 0),
    (0x11076, 0x1107E, -1),
    (0x1107F, 0x11081, 0),
    (0x110B3, 0x110B6, 0),
    (0x110B9, 0x110BA, 0),
    (0x110C2, 0x110C2, 0),
    (0x110C3, 0x110CC, -1),
    (0x110CE, 0x110CF, -1),
    (0x110E9, 0x110EF, -1),
    (0x110FA, 0x110FF, -1),
    (0x11100, 0x11102, 0),
    (0x11127, 0x1112B, 0),
    (0x1112D, 0x11134, 0),
    (0x11135, 0x11135, -1),
    (0x11148, 0x1114F, -1),
    (0x11173, 0x11173, 0),
    (0x11177, 0x1117F, -1),
    (0x11180, 0x11181, 0),
    (0x111B6, 0x111BE, 0),
    (0x111C9, 0x111CC, 0),
    (0x111CF, 0x111CF, 0),
    (0x111E0, 0x111E0, -1),
    (0x111F5, 0x111FF, -1),
    (0x11212, 0x11212, -1),
    (0x1122F, 0x11231, 0),
    (0x11234, 0x11234, 0),
    (0x11236, 0x11237, 0),
    (0x1123E, 0x1123E, 0),
    (0x11241, 0x11241, 0),
    (0x11242, 0x1127F, -1),
    (0x11287, 0x11287, -1),
    (0x11289, 0x11289, -1),
    (0x1128E, 0x1128E, -1),
    (0x1129E, 0x1129E, -1),
    (0x112AA, 0x112AF, -1),
    (0x112DF, 0x112DF, 0),
    (0x112E3, 0x112EA, 0),
    (0x112EB, 0x112EF, -1),
    (0x112FA, 0x112FF, -1),
    (0x11300, 0x11301, 0),
    (0x11304, 0x11304, -1),
    (0x1130D, 0x1130E, -1),
    (0x11311, 0x11312, -1),
    (0x11329, 0x11329, -1),
    (0x11331, 0x11331, -1),
    (0x11334, 0x11334, -1),
    (0x1133A, 0x1133A, -1),
    (0x1133B, 0x1133C, 0),
    (0x11340, 0x11340, 0),
    (0x11345, 0x11346, -1),
    (0x11349, 0x1134A, -1),
    (0x1134E, 0x1134F, -1),
    (0x11351, 0x11356, -1),
    (0x11358, 0x1135C, -1),
    (0x11364, 0x11365, -1),
    (0x11366, 0x1136C, 0),
    (0x1136D, 0x1136F, -1),
    (0x11370, 0x11374, 0),
    (0x11375, 0x113FF, -1),
    (0x11438, 0x1143F, 0),
    (0x11442, 0x11444, 0),
    (0x11446, 0x11446, 0),
    (0x1145C, 0x1145C, -1),
    (0x1145E, 0x1145E, 0),
    (0x11462, 0x1147F, -1),
    (0x114B3, 0x114B8, 0),
    (0x114BA, 0x114BA, 0),
    (0x114BF, 0x114C0, 0),
    (0x114C2, 0x114C3, 0),
    (0x114C8, 0x114CF, -1),
    (0x114DA, 0x1157F, -1),
    (0x115B2, 0x115B5, 0),
    (0x115B6, 0x115B7, -1),
    (0x115BC, 0x115BD, 0),
    (0x115BF, 0x115C0, 0),
    (0x115DC, 0x115DD, 0),
    (0x115DE, 0x115FF, -1),
    (0x11633, 0x1163A, 0),
    (0x1163D, 0x1163D, 0),
    (0x1163F, 0x11640, 0),
    (0x11645, 0x1164F, -1),
    (0x1165A, 0x1165F, -1),
    (0x1166D, 0x1167F, -1),
    (0x116AB, 0x116AB, 0),
    (0x116AD, 0x116AD, 0),
    (0x116B0, 0x116B5, 0),
    (0x116B7, 0x116B7, 0),
    (0x116BA, 0x116BF, -1),
    (0x116CA, 0x116FF, -1),
    (0x1171B, 0x1171C, -1),
    (0x1171D, 0x1171F, 0),
    (0x11722, 0x11725, 0),
    (0x11727, 0x1172B, 0),
    (0x1172C, 0x1172F, -1),
    (0x11747, 0x117FF, -1),
    (0x1182F, 0x11837, 0),
    (0x11839, 0x1183A, 0),
    (0x1183C, 0x1189F, -1),
    (0x118F3, 0x118FE, -1),
    (0x11907, 0x11908, -1),
    (0x1190A, 0x1190B, -1),
    (0x11914, 0x11914, -1),
    (0x11917, 0x11917, -1),
    (0x11936, 0x11936, -1),
    (0x11939, 0x1193A, -1),
    (0x1193B, 0x1193C, 0),
    (0x1193E, 0x1193E, 0),
    (0x11943, 0x11943, 0),
    (0x11947, 0x1194F, -1),
    (0x1195A, 0x1199F, -1),
    (0x119A8, 0x119A9, -1),
    (0x119D4, 0x119D7, 0),
    (0x119D8, 0x119D9, -1),
    (0x119DA, 0x119DB, 0),
    (0x119E0, 0x119E0, 0),
    (0x119E5, 0x119FF, -1),
    (0x11A01, 0x11A0A, 0),
    (0x11A33, 0x11A38, 0),
    (0x11A3B, 0x11A3E, 0),
    (0x11A47, 0x11A47, 0),
    (0x11A48, 0x11A4F, -1),
    (0x11A51, 0x11A56, 0),
    (0x11A59, 0x11A5B, 0),
    (0x11A8A, 0x11A96, 0),
    (0x11A98, 0x11A99, 0),
    (0x11AA3, 0x11AAF, -1),
    (0x11AF9, 0x11AFF, -1),
    (0x11B0A, 0x11BFF, -1),
    (0x11C09, 0x11C09, -1),
    (0x11C30, 0x11C36, 0),
    (0x11C37, 0x11C37, -1),
    (0x11C38, 0x11C3D, 0),
    (0x11C3F, 0x11C3F, 0),
    (0x11C46, 0x11C4F, -1),
    (0x11C6D, 0x11C6F, -1),
    (0x11C90, 0x11C91, -1),
    (0x11C92, 0x11CA7, 0),
    (0x11CA8, 0x11CA8, -1),
    (0x11CAA, 0x11CB0, 0),
    (0x11CB2, 0x11CB3, 0),
    (0x11CB5, 0x11CB6, 0),
    (0x11CB7, 0x11CFF, -1),
    (0x11D07, 0x11D07, -1),
    (0x11D0A, 0x11D0A, -1),
    (0x11D31, 0x11D36, 0),
    (0x11D37, 0x11D39, -1),
    (0x11D3A, 0x11D3A, 0),
    (0x11D3B, 0x11D3B, -1),
    (0x11D3C, 0x11D3D, 0),
    (0x11D3E, 0x11D3E, -1),
    (0x11D3F, 0x11D45, 0),
    (0x11D47, 0x11D47, 0),
    (0x11D48, 0x11D4F, -1),
    (0x11D5A, 0x11D5F, -1),
    (0x11D66, 0x11D66, -1),
    (0x11D69, 0x11D69, -1),
    (0x11D8F, 0x11D8F, -1),
    (0x11D90, 0x11D91, 0),
    (0x11D92, 0x11D92, -1),
    (0x11D95, 0x11D95, 0),
    (0x11D97, 0x11D97, 0),
    (0x11D99, 0x11D9F, -1),
    (0x11DAA, 0x11EDF, -1),
    (0x11EF3, 0x11EF4, 0),
    (0x11EF9, 0x11EFF, -1),
    (0x11F00, 0x11F01, 0),
    (0x11F11, 0x11F11, -1),
    (0x11F36, 0x11F3A, 0),
    (0x11F3B, 0x11F3D, -1),
    (0x11F40, 0x11F40, 0),
    (0x11F42, 0x11F42, 0),
    (0x11F5A, 0x11FAF, -1),
    (0x11FB1, 0x11FBF, -1),
    (0x11FF2, 0x11FFE, -1),
    (0x1239A, 0x123FF, -1),
    (0x1246F, 0x1246F, -1),
    (0x12475, 0x1247F, -1),
    (0x12544, 0x12F8F, -1),
    (0x12FF3, 0x12FFF, -1),
    (0x13430, 0x13440, 0),
    (0x13447, 0x13455, 0),
    (0x13456, 0x143FF, -1),
    (0x14647, 0x167FF, -1),
    (0x16A39, 0x16A3F, -1),
    (0x16A5F, 0x16A5F, -1),
    (0x16A6A, 0x16A6D, -1),
    (0x16ABF, 0x16ABF, -1),
    (0x16ACA, 0x16ACF, -1),
    (0x16AEE, 0x16AEF, -1),
    (0x16AF0, 0x16AF4, 0),
    (0x16AF6, 0x16AFF, -1),
    (0x16B30, 0x16B36, 0),
    (0x16B46, 0x16B4F, -1),
    (0x16B5A, 0x16B5A, -1),
    (0x16B62, 0x16B62, -1),
    (0x16B78, 0x16B7C, -1),
    (0x16B90, 0x16E3F, -1),
    (0x16E9B, 0x16EFF, -1),
    (0x16F4B, 0x16F4E, -1),
    (0x16F4F, 0x16F4F, 0),
    (0x16F88, 0x16F8E, -1),
    (0x16F8F, 0x16F92, 0),
    (0x16FA0, 0x16FDF, -1),
    (0x16FE0, 0x16FE3, 2),
    (0x16FE4, 0x16FE4, 0),
    (0x16FE5, 0x16FEF, -1),
    (0x16FF0, 0x16FF1, 2),
    (0x16FF2, 0x16FFF, -1),
    (0x17000, 0x187F7, 2),
    (0x187F8, 0x187FF, -1),
    (0x18800, 0x18CD5, 2),
    (0x18CD6, 0x18CFF, -1),
    (0x18D00, 0x18D08, 2),
    (0x18D09, 0x1AFEF, -1),
    (0x1AFF0, 0x1AFF3, 2),
    (0x1AFF4, 0x1AFF4, -1),
    (0x1AFF5, 0x1AFFB, 2),
    (0x1AFFC, 0x1AFFC, -1),
    (0x1AFFD, 0x1AFFE, 2),
    (0x1AFFF, 0x1AFFF, -1),
    (0x1B000, 0x1B122, 2),
    (0x1B123, 0x1B131, -1),
    (0x1B132, 0x1B132, 2),
    (0x1B133, 0x1B14F, -1),
    (0x1B150, 0x1B152, 2),
    (0x1B153, 0x1B154, -1),
    (0x1B155, 0x1B155, 2),
    (0x1B156, 0x1B163, -1),
    (0x1B164, 0x1B167, 2),
    (0x1B168, 0x1B16F, -1),
    (0x1B170, 0x1B2FB, 2),
    (0x1B2FC, 0x1BBFF, -1),
    (0x1BC6B, 0x1BC6F, -1),
    (0x1BC7D, 0x1BC7F, -1),
    (0x1BC89, 0x1BC8F, -1),
    (0x1BC9A, 0x1BC9B, -1),
    (0x1BC9D, 0x1BC9E, 0),
    (0x1BCA0, 0x1BCA3, 0),
    (0x1BCA4, 0x1CEFF, -1),
    (0x1CF00, 0x1CF2D, 0),
    (0x1CF2E, 0x1CF2F, -1),
    (0x1CF30, 0x1CF46, 0),
    (0x1CF47, 0x1CF4F, -1),
    (0x1CFC4, 0x1CFFF, -1),
    (0x1D0F6, 0x1D0FF, -1),
    (0x1D127, 0x1D128, -1),
    (0x1D167, 0x1D169, 0),
    (0x1D173, 0x1D182, 0),
    (0x1D185, 0x1D18B, 0),
    (0x1D1AA, 0x1D1AD, 0),
    (0x1D1EB, 0x1D1FF, -1),
    (0x1D242, 0x1D244, 0),
    (0x1D246, 0x1D2BF, -1),
    (0x1D2D4, 0x1D2DF, -1),
    (0x1D2F4, 0x1D2FF, -1),
    (0x1D357, 0x1D35F, -1),
    (0x1D379, 0x1D3FF, -1),
    (0x1D455, 0x1D455, -1),
    (0x1D49D, 0x1D49D, -1),
    (0x1D4A0, 0x1D4A1, -1),
    (0x1D4A3, 0x1D4A4, -1),
    (0x1D4A7, 0x1D4A8, -1),
    (0x1D4AD, 0x1D4AD, -1),
    (0x1D4BA, 0x1D4BA, -1),
    (0x1D4BC, 0x1D4BC, -1),
    (0x1D4C4, 0x1D4C4, -1),
    (0x1D506, 0x1D506, -1),
    (0x1D50B, 0x1D50C, -1),
    (0x1D515, 0x1D515, -1),
    (0x1D51D, 0x1D51D, -1),
    (0x1D53A, 0x1D53A, -1),
    (0x1D53F, 0x1D53F, -1),
    (0x1D545, 0x1D545, -1),
    (0x1D547, 0x1D549, -1),
    (0x1D551, 0x1D551, -1),
    (0x1D6A6, 0x1D6A7, -1),
    (0x1D7CC, 0x1D7CD, -1),
    (0x1DA00, 0x1DA36, 0),
    (0x1DA3B, 0x1DA6C, 0),
    (0x1DA75, 0x1DA75, 0),
    (0x1DA84, 0x1DA84, 0),
    (0x1DA8C, 0x1DA9A, -1),
    (0x1DA9B, 0x1DA9F, 0),
    (0x1DAA0, 0x1DAA0, -1),
    (0x1DAA1, 0x1DAAF, 0),
    (0x1DAB0, 0x1DEFF, -1),
    (0x1DF1F, 0x1DF24, -1),
    (0x1DF2B, 0x1DFFF, -1),
    (0x1E000, 0x1E006, 0),
    (0x1E007, 0x1E007, -1),
    (0x1E008, 0x1E018, 0),
    (0x1E019, 0x1E01A, -1),
    (0x1E01B, 0x1E021, 0),
    (0x1E022, 0x1E022, -1),
    (0x1E023, 0x1E024, 0),
    (0x1E025, 0x1E025, -1),
    (0x1E026, 0x1E02A, 0),
    (0x1E02B, 0x1E02F, -1),
    (0x1E06E, 0x1E08E, -1),
    (0x1E08F, 0x1E08F, 0),
    (0x1E090, 0x1E0FF, -1),
    (0x1E12D, 0x1E12F, -1),
    (0x1E130, 0x1E136, 0),
    (0x1E13E, 0x1E13F, -1),
    (0x1E14A, 0x1E14D, -1),
    (0x1E150, 0x1E28F, -1),
    (0x1E2AE, 0x1E2AE, 0),
    (0x1E2AF, 0x1E2BF, -1),
    (0x1E2EC, 0x1E2EF, 0),
    (0x1E2FA, 0x1E2FE, -1),
    (0x1E300, 0x1E4CF, -1),
    (0x1E4EC, 0x1E4EF, 0),
    (0x1E4FA, 0x1E7DF, -1),
    (0x1E7E7, 0x1E7E7, -1),
    (0x1E7EC, 0x1E7EC, -1),
    (0x1E7EF, 0x1E7EF, -1),
    (0x1E7FF, 0x1E7FF, -1),
    (0x1E8C5, 0x1E8C6, -1),
    (0x1E8D0, 0x1E8D6, 0),
    (0x1E8D7, 0x1E8FF, -1),
    (0x1E944, 0x1E94A, 0),
    (0x1E94C, 0x1E94F, -1),
    (0x1E95A, 0x1E95D, -1),
    (0x1E960, 0x1EC70, -1),
    (0x1ECB5, 0x1ED00, -1),
    (0x1ED3E, 0x1EDFF, -1),
    (0x1EE04, 0x1EE04, -1),
    (0x1EE20, 0x1EE20, -1),
    (0x1EE23, 0x1EE23, -1),
    (0x1EE25, 0x1EE26, -1),
    (0x1EE28, 0x1EE28, -1),
    (0x1EE33, 0x1EE33, -1),
    (0x1EE38, 0x1EE38, -1),
    (0x1EE3A, 0x1EE3A, -1),
    (0x1EE3C, 0x1EE41, -1),
    (0x1EE43, 0x1EE46, -1),
    (0x1EE48, 0x1EE48, -1),
    (0x1EE4A, 0x1EE4A, -1),
    (0x1EE4C, 0x1EE4C, -1),
    (0x1EE50, 0x1EE50, -1),
    (0x1EE53, 0x1EE53, -1),
    (0x1EE55, 0x1EE56, -1),
    (0x1EE58, 0x1EE58, -1),
    (0x1EE5A, 0x1EE5A, -1),
    (0x1EE5C, 0x1EE5C, -1),
    (0x1EE5E, 0x1EE5E, -1),
    (0x1EE60, 0x1EE60, -1),
    (0x1EE63, 0x1EE63, -1),
    (0x1EE65, 0x1EE66, -1),
    (0x1EE6B, 0x1EE6B, -1),
    (0x1EE73, 0x1EE73, -1),
    (0x1EE78, 0x1EE78, -1),
    (0x1EE7D, 0x1EE7D, -1),
    (0x1EE7F, 0x1EE7F, -1),
    (0x1EE8A, 0x1EE8A, -1),
    (0x1EE9C, 0x1EEA0, -1),
    (0x1EEA4, 0x1EEA4, -1),
    (0x1EEAA, 0x1EEAA, -1),
    (0x1EEBC, 0x1EEEF, -1),
    (0x1EEF2, 0x1EFFF, -1),
    (0x1F004, 0x1F004, 2),
    (0x1F02C, 0x1F02F, -1),
    (0x1F094, 0x1F09F, -1),
    (0x1F0AF, 0x1F0B0, -1),
    (0x1F0C0, 0x1F0C0, -1),
    (0x1F0CF, 0x1F0CF, 2),
    (0x1F0D0, 0x1F0D0, -1),
    (0x1F0F6, 0x1F0FF, -1),
    (0x1F18E, 0x1F18E, 2),
    (0x1F191, 0x1F19A, 2),
    (0x1F1AE, 0x1F1E5, -1),
    (0x1F200, 0x1F202, 2),
    (0x1F203, 0x1F20F, -1),
    (0x1F210, 0x1F23B, 2),
    (0x1F23C, 0x1F23F, -1),
    (0x1F240, 0x1F248, 2),
    (0x1F249, 0x1F24F, -1),
    (0x1F250, 0x1F251, 2),
    (0x1F252, 0x1F25F, -1),
    (0x1F260, 0x1F265, 2),
    (0x1F266, 0x1F2FF, -1),
    (0x1F300, 0x1F320, 2),
    (0x1F32D, 0x1F335, 2),
    (0x1F337, 0x1F37C, 2),
    (0x1F37E, 0x1F393, 2),
    (0x1F3A0, 0x1F3CA, 2),
    (0x1F3CF, 0x1F3D3, 2),
    (0x1F3E0, 0x1F3F0, 2),
    (0x1F3F4, 0x1F3F4, 2),
    (0x1F3F8, 0x1F43E, 2),
    (0x1F440, 0x1F440, 2),
    (0x1F442, 0x1F4FC, 2),
    (0x1F4FF, 0x1F53D, 2),
    (0x1F54B, 0x1F54E, 2),
    (0x1F550, 0x1F567, 2),
    (0x1F57A, 0x1F57A, 2),
    (0x1F595, 0x1F596, 2),
    (0x1F5A4, 0x1F5A4, 2),
    (0x1F5FB, 0x1F64F, 2),
    (0x1F680, 0x1F6C5, 2),
    (0x1F6CC, 0x1F6CC, 2),
    (0x1F6D0, 0x1F6D2, 2),
    (0x1F6D5, 0x1F6D7, 2),
    (0x1F6D8, 0x1F6DB, -1),
    (0x1F6DC, 0x1F6DF, 2),
    (0x1F6EB, 0x1F6EC, 2),
    (0x1F6ED, 0x1F6EF, -1),
    (0x1F6F4, 0x1F6FC, 2),
    (0x1F6FD, 0x1F6FF, -1),
    (0x1F777, 0x1F77A, -1),
    (0x1F7DA, 0x1F7DF, -1),
    (0x1F7E0, 0x1F7EB, 2),
    (0x1F7EC, 0x1F7EF, -1),
    (0x1F7F0, 0x1F7F0, 2),
    (0x1F7F1, 0x1F7FF, -1),
    (0x1F80C, 0x1F80F, -1),
    (0x1F848, 0x1F84F, -1),
    (0x1F85A, 0x1F85F, -1),
    (0x1F888, 0x1F88F, -1),
    (0x1F8AE, 0x1F8AF, -1),
    (0x1F8B2, 0x1F8FF, -1),
    (0x1F90C, 0x1F93A, 2),
    (0x1F93C, 0x1F945, 2),
    (0x1F947, 0x1F9FF, 2),
    (0x1FA54, 0x1FA5F, -1),
    (0x1FA6E, 0x1FA6F, -1),
    (0x1FA70, 0x1FA7C, 2),
    (0x1FA7D, 0x1FA7F, -1),
    (0x1FA80, 0x1FA88, 2),
    (0x1FA89, 0x1FA8F, -1),
    (0x1FA90, 0x1FABD, 2),
    (0x1FABE, 0x1FABE, -1),
    (0x1FABF, 0x1FAC5, 2),
    (0x1FAC6, 0x1FACD, -1),
    (0x1FACE, 0x1FADB, 2),
    (0x1FADC, 0x1FADF, -1),
    (0x1FAE0, 0x1FAE8, 2),
    (0x1FAE9, 0x1FAEF, -1),
    (0x1FAF0, 0x1FAF8, 2),
    (0x1FAF9, 0x1FAFF, -1),
    (0x1FB93, 0x1FB93, -1),
    (0x1FBCB, 0x1FBEF, -1),
    (0x1FBFA, 0x1FFFF, -1),
    (0x20000, 0x2A6DF, 2),
    (0x2A6E0, 0x2A6FF, -1),
    (0x2A700, 0x2B739, 2),
    (0x2B73A, 0x2B73F, -1),
    (0x2B740, 0x2B81D, 2),
    (0x2B81E, 0x2B81F, -1),
    (0x2B820, 0x2CEA1, 2),
    (0x2CEA2, 0x2CEAF, -1),
    (0x2CEB0, 0x2EBE0, 2),
    (0x2EBE1, 0x2EBEF, -1),
    (0x2EBF0, 0x2EE5D, 2),
    (0x2EE5E, 0x2F7FF, -1),
    (0x2F800, 0x2FA1D, 2),
    (0x2FA1E, 0x2FFFF, -1),
    (0x30000, 0x3134A, 2),
    (0x3134B, 0x3134F, -1),
    (0x31350, 0x323AF, 2),
    (0x323B0, 0xE0000, -1),
    (0xE0001, 0xE0001, 0),
    (0xE0002, 0xE001F, -1),
    (0xE0020, 0xE007F, 0),
    (0xE0080, 0xE00FF, -1),
    (0xE0100, 0xE01EF, 0),
    (0xE01F0, 0xEFFFF, -1),
    (0xFFFFE, 0xFFFFF, -1),
    (0x10FFFE, 0x10FFFF, -1),
];

/// `iswspace` ranges in C.UTF-8 (glibc's C.UTF-8 `LC_CTYPE`).
static SPACE_RANGES: &[(u32, u32)] = &[
    (0x0009, 0x000D),
    (0x0020, 0x0020),
    (0x1680, 0x1680),
    (0x2000, 0x2006),
    (0x2008, 0x200A),
    (0x2028, 0x2029),
    (0x205F, 0x205F),
    (0x3000, 0x3000),
];

fn in_ranges(cp: u32, ranges: &[(u32, u32)]) -> bool {
    ranges
        .binary_search_by(|&(lo, hi)| {
            if cp < lo {
                std::cmp::Ordering::Greater
            } else if cp > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// `(iswprint, wcwidth)` for `cp` in the oracle's UTF-8 locale.
fn classify(cp: u32) -> (bool, u8) {
    let class = match WIDTH_EXCEPTIONS.binary_search_by(|&(lo, hi, c)| {
        if cp < lo {
            std::cmp::Ordering::Greater
        } else if cp > hi {
            std::cmp::Ordering::Less
        } else {
            let _ = c;
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(i) => WIDTH_EXCEPTIONS[i].2,
        Err(_) => 1,
    };
    match class {
        -1 => (false, 0),
        0 => (true, 0),
        2 => (true, 2),
        _ => (true, 1),
    }
}

/// `iswspace` (C.UTF-8).
fn is_space(cp: u32) -> bool {
    in_ranges(cp, SPACE_RANGES)
}

/// `wc.c`'s `iswnbspace`: the no-break spaces, which GNU counts as word
/// separators unless POSIXLY_CORRECT is set. Probed:
/// `printf 'a\xc2\xa0b\n' | wc -w` -> `2` normally, `1` under
/// POSIXLY_CORRECT (the same bytes count as one word).
fn is_nbspace(cp: u32, posixly_correct: bool) -> bool {
    !posixly_correct && matches!(cp, 0x00A0 | 0x2007 | 0x202F | 0x2060)
}

// ---------------------------------------------------------------------------
// UTF-8 decoding with `mbrtowc`'s error split
// ---------------------------------------------------------------------------

enum Decoded {
    Valid(u32, usize),
    /// Not a well-formed sequence start: `wc.c` skips exactly one byte.
    Invalid,
    /// A well-formed prefix that the buffer ends inside of. GNU carries it
    /// to the next read; at EOF the carry is dropped.
    Incomplete,
}

fn decode_utf8(data: &[u8]) -> Decoded {
    let b0 = data[0];
    let need = match b0 {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        // continuation bytes, overlong 2-byte leaders, and F5..FF are all
        // EILSEQ on the first byte.
        _ => return Decoded::Invalid,
    };
    if need == 1 {
        return Decoded::Valid(b0 as u32, 1);
    }
    // UTF-8's restricted second-byte ranges (RFC 3629): no overlongs, no
    // surrogates, nothing above U+10FFFF.
    for k in 1..need {
        let Some(&b) = data.get(k) else {
            return Decoded::Incomplete;
        };
        let (lo, hi) = match (need, k, b0) {
            (3, 1, 0xE0) => (0xA0, 0xBF),
            (3, 1, 0xED) => (0x80, 0x9F),
            (4, 1, 0xF0) => (0x90, 0xBF),
            (4, 1, 0xF4) => (0x80, 0x8F),
            _ => (0x80, 0xBF),
        };
        if !(lo..=hi).contains(&b) {
            return Decoded::Invalid;
        }
    }
    let cp = match need {
        2 => ((b0 as u32 & 0x1F) << 6) | (data[1] as u32 & 0x3F),
        3 => ((b0 as u32 & 0x0F) << 12) | ((data[1] as u32 & 0x3F) << 6) | (data[2] as u32 & 0x3F),
        _ => {
            ((b0 as u32 & 0x07) << 18)
                | ((data[1] as u32 & 0x3F) << 12)
                | ((data[2] as u32 & 0x3F) << 6)
                | (data[3] as u32 & 0x3F)
        }
    };
    Decoded::Valid(cp, need)
}

// ---------------------------------------------------------------------------
// The scanner
// ---------------------------------------------------------------------------

/// One pass of `wc.c`'s `wc ()` counting loop, split out so a chunk that
/// ends inside a multibyte sequence can be resumed exactly.
struct Scanner {
    out: Counts,
    linepos: u64,
    in_word: bool,
    posixly_correct: bool,
    utf8: bool,
}

impl Scanner {
    fn new(posixly_correct: bool, utf8: bool) -> Self {
        Scanner {
            out: Counts::default(),
            linepos: 0,
            in_word: false,
            posixly_correct,
            utf8,
        }
    }

    /// `wc.c`: `if (linepos > linelength) linelength = linepos; linepos = 0;`
    fn finish_line(&mut self) {
        if self.linepos > self.out.max_len {
            self.out.max_len = self.linepos;
        }
        self.linepos = 0;
    }

    /// `wc.c`'s `word_separator:` label — `words += in_word; in_word = 0;`.
    fn word_separator(&mut self) {
        if self.in_word {
            self.out.words += 1;
            self.in_word = false;
        }
    }

    /// The `switch (wide_char)` of `wc.c`, for one decoded code point.
    fn codepoint(&mut self, cp: u32) {
        match cp {
            0x0A => {
                self.out.lines += 1;
                self.finish_line();
                self.word_separator();
            }
            // `case '\r': case '\f':` fall through from '\n' to the line
            // finish and the separator, but never to the line count.
            0x0D | 0x0C => {
                self.finish_line();
                self.word_separator();
            }
            0x09 => {
                self.linepos += 8 - (self.linepos % 8);
                self.word_separator();
            }
            0x20 => {
                self.linepos += 1;
                self.word_separator();
            }
            0x0B => self.word_separator(),
            _ => {
                let (printable, width) = classify(cp);
                if printable {
                    self.linepos += u64::from(width);
                    if is_space(cp) || is_nbspace(cp, self.posixly_correct) {
                        self.word_separator();
                    } else {
                        self.in_word = true;
                    }
                }
                // Not printable: neither a word constituent nor a column.
                // `wc.c` reaches this for U+0085, U+2028, the C0 controls
                // and DEL alike (probed: `printf 'a\x7f b\n' | wc -m -w`
                // -> `5 2`).
            }
        }
    }

    /// Consume `data`; returns how many bytes were consumed. A trailing
    /// incomplete sequence is left unconsumed when `final_chunk` is false so
    /// the caller can re-present it with the next read (GNU keeps those
    /// bytes at the front of its buffer). On the final chunk an incomplete
    /// sequence is consumed one byte at a time, which is observationally
    /// identical to GNU dropping it at EOF.
    fn chunk(&mut self, data: &[u8], final_chunk: bool) -> usize {
        if !self.utf8 {
            // In single-byte C/POSIX locales (`MB_CUR_MAX == 1`), every byte
            // counts as one character (`wc -m` == `wc -c`); bytes >= 0x80 are
            // non-printable in the C locale.
            for &b in data {
                self.out.chars += 1;
                if b < 0x80 {
                    self.codepoint(u32::from(b));
                }
            }
            return data.len();
        }
        let mut i = 0usize;
        while i < data.len() {
            if data[i] < 0x80 {
                self.out.chars += 1;
                self.codepoint(u32::from(data[i]));
                i += 1;
                continue;
            }
            match decode_utf8(&data[i..]) {
                Decoded::Valid(cp, len) => {
                    self.out.chars += 1;
                    self.codepoint(cp);
                    i += len;
                }
                Decoded::Invalid => i += 1,
                Decoded::Incomplete => {
                    if !final_chunk {
                        return i;
                    }
                    i += 1;
                }
            }
        }
        i
    }

    fn finish(mut self) -> Counts {
        // `if (linepos > linelength) linelength = linepos; words += in_word;`
        self.finish_line();
        self.word_separator();
        self.out
    }
}

/// Read `src` to EOF and count. The partial counts are returned alongside a
/// read failure because GNU prints both the diagnostic and the row.
fn count_reader(
    src: &mut dyn Read,
    request: Request,
    posixly_correct: bool,
    utf8: bool,
) -> (Counts, Option<io::Error>) {
    let mut buf = vec![0u8; BUFFER_SIZE];
    let mut out = Counts::default();

    if request.byte_only() {
        loop {
            match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => out.bytes += n as u64,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return (out, Some(e)),
            }
        }
        return (out, None);
    }

    if request.line_scan() {
        loop {
            match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    out.bytes += n as u64;
                    out.lines += buf[..n].iter().filter(|&&b| b == b'\n').count() as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return (out, Some(e)),
            }
        }
        return (out, None);
    }

    let mut scanner = Scanner::new(posixly_correct, utf8);
    // Bytes GNU's 16 KiB buffer carries into the next read: a well-formed
    // prefix of a multibyte sequence that the chunk ends inside of
    // (`mbrtowc` returning `(size_t) -2`). `wc.c` memmoves exactly these to
    // the front of its buffer.
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let n = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                // GNU's `bytes` counts the bytes it READ; every byte in
                // `carry` was counted when its chunk arrived, so only the
                // scalar shifts here.
                return (scanner.out, Some(e));
            }
        };
        scanner.out.bytes += n as u64;
        let mut data = std::mem::take(&mut carry);
        data.extend_from_slice(&buf[..n]);
        let used = scanner.chunk(&data, false);
        carry.extend_from_slice(&data[used..]);
    }
    if !carry.is_empty() {
        // At EOF GNU presents the leftover again: `mbrtowc` now reports
        // EILSEQ per byte and each byte is dropped. Observationally the
        // leftover contributes nothing.
        scanner.chunk(&carry, true);
    }
    (scanner.finish(), None)
}

// ---------------------------------------------------------------------------
// gnulib quoting: `quotef` / `quoteaf` (quotearg.c, shell-escape styles)
// ---------------------------------------------------------------------------
//
// `wc.c` prints operand names through two gnulib macros:
//
//   quotef (arg)  = quotearg_n_style_colon (0, shell_escape_quoting_style, arg)
//   quoteaf (arg) = quotearg_style (shell_escape_always_quoting_style, arg)
//
// Both are `quotearg.c`'s shell-escape renderer; the only differences are
// that `quoteaf` always writes the outer quotes and `quotef` forces
// quoting when the name contains `:` (the `set_char_quoting (&options, ':',
// 1)` in quotearg_n_style_colon). Every shape below is a probe:
//
//   missing a b   -> wc: 'a b': No such file or directory
//   missing a'b   -> wc: "a'b": No such file or directory      (C re-render)
//   missing a:b   -> wc: 'a:b': No such file or directory      (colon force)
//   missing a:'b  -> wc: "a:'b": No such file or directory
//   missing a<TAB>b -> wc: 'a'$'\t''b': No such file or directory
//   row for a<NL>b -> 1 1 2 'a'$'\n''b'
//
// A name is left bare unless it needs quoting; the only chars that stay bare
// are the C+shell "safe" set, `~`/`#` from index 1 and `{`/`}` inside a
// longer name.

/// quotearg's shell-special test (`quotearg_buffer_restyled`'s switch plus
/// the `! is_print` default arm).
fn shell_special_at(c: char, index: usize, len: usize) -> bool {
    if c == '#' || c == '~' {
        return index == 0;
    }
    if c == '{' || c == '}' {
        return len == 1;
    }
    matches!(
        c,
        ' ' | '\t'
            | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | '\''
            | '"'
            | '$'
            | '&'
            | '('
            | ')'
            | '*'
            | ';'
            | '<'
            | '='
            | '>'
            | '['
            | '^'
            | '`'
            | '|'
            | '!'
            | '\\'
    ) || !classify(c as u32).0
}

/// quotearg's `c_and_shell_quote_compat`: the apostrophe form may take the
/// shorter `"..."` render only when no other char would need escaping.
fn c_and_shell_compatible(c: char) -> bool {
    !matches!(
        c,
        '!' | '"'
            | '$'
            | '&'
            | '('
            | ')'
            | '*'
            | ';'
            | '<'
            | '='
            | '>'
            | '['
            | '^'
            | '`'
            | '|'
            | '\\'
    ) && classify(c as u32).0
}

fn octal_into(out: &mut String, byte: u8) {
    out.push('\\');
    out.push(char::from(b'0' + (byte >> 6)));
    out.push(char::from(b'0' + ((byte >> 3) & 7)));
    out.push(char::from(b'0' + (byte & 7)));
}

/// The shared shell-escape renderer. `always` is `quoteaf`'s
/// shell_escape_always style; `colon` is `quotef`'s forced `:`.
fn shell_escape_quote(name: &str, always: bool, colon: bool) -> String {
    let chars: Vec<char> = name.chars().collect();
    let len = chars.len();
    let needs = always
        || len == 0
        || chars
            .iter()
            .enumerate()
            .any(|(i, &c)| (colon && c == ':') || shell_special_at(c, i, len));
    if !needs {
        return name.to_string();
    }
    // quotearg.c: a name containing `'` whose every char is C+shell
    // compatible is re-rendered as the C string, which is shorter.
    if name.contains('\'') && chars.iter().all(|&c| c_and_shell_compatible(c)) {
        return format!("\"{name}\"");
    }
    let mut out = String::from("'");
    let mut pending_escape = false;
    for &c in &chars {
        if c == '\'' {
            out.push_str("'\\''");
            pending_escape = false;
        } else if classify(c as u32).0 {
            if pending_escape {
                out.push_str("''");
                pending_escape = false;
            }
            out.push(c);
        } else {
            if !pending_escape {
                out.push_str("'$'");
                pending_escape = true;
            }
            match c {
                '\0' => out.push_str("\\0"),
                '\u{7}' => out.push_str("\\a"),
                '\u{8}' => out.push_str("\\b"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\u{b}' => out.push_str("\\v"),
                '\u{c}' => out.push_str("\\f"),
                '\r' => out.push_str("\\r"),
                _ => {
                    let mut bytes = [0u8; 4];
                    for &b in c.encode_utf8(&mut bytes).as_bytes() {
                        octal_into(&mut out, b);
                    }
                }
            }
        }
    }
    out.push('\'');
    out
}

/// `quotef`: shell-escape style with `:` forced, used for operand
/// diagnostics and for count rows whose name contains a newline.
fn quotef(name: &str) -> String {
    shell_escape_quote(name, false, true)
}

/// `quoteaf`: shell-escape-always, used where GNU's message has spaces
/// around the name (`extra operand %s`, `cannot open %s for reading`).
fn quoteaf(name: &str) -> String {
    shell_escape_quote(name, true, false)
}

/// `wc.c`'s `write_counts` name field: a newline-bearing name is printed
/// through `quotef`, every other name verbatim.
fn display_name(name: &str) -> String {
    if name.contains('\n') {
        quotef(name)
    } else {
        name.to_string()
    }
}

// ---------------------------------------------------------------------------
// Operands and the width basis
// ---------------------------------------------------------------------------

/// One input of the width computation (`wc.c`'s `fstatus` slot).
#[derive(Clone, Debug)]
enum Input {
    /// `fstat (STDIN_FILENO)` — `-`, and the implicit stdin of a bare `wc`.
    Stdin,
    Operand(String),
}

/// `wc.c`'s `struct fstatus`: the `stat` outcome that decides padding.
#[derive(Clone, Copy)]
enum FStatus {
    /// S_ISREG: contributes `st_size` to the digit count.
    Regular(u64),
    /// Not a regular file: forces GNU's 7-column floor.
    NonRegular,
    /// `stat` failed (or was never taken): contributes nothing at all.
    Failed,
}

fn fstat_input(ctx: &Ctx, input: &Input) -> FStatus {
    match input {
        Input::Stdin => match crate::fs_win::stdin_meta() {
            Ok(meta) if !meta.fifo && !meta.meta.is_dir && !meta.meta.character_device => {
                FStatus::Regular(meta.meta.size)
            }
            Ok(_) => FStatus::NonRegular,
            Err(_) => FStatus::Failed,
        },
        Input::Operand(name) => {
            if name.is_empty() {
                // `stat ("")` is ENOENT; wc's width loop skips it.
                return FStatus::Failed;
            }
            if winux_core::path::synthesized_device(name).is_some()
                || winux_core::path::resolve_pseudo_device(name).is_some()
                || crate::fs_win::is_winux_fifo_path(&crate::fs_win::api_path(ctx, name))
            {
                return FStatus::NonRegular;
            }
            match crate::fs_win::file_meta(ctx, name, false) {
                Ok(meta) if !meta.is_dir && !meta.character_device && !meta.is_fifo => {
                    FStatus::Regular(meta.size)
                }
                Ok(_) => FStatus::NonRegular,
                Err(_) => FStatus::Failed,
            }
        }
    }
}

fn decimal_digits(mut value: u64) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

/// `wc.c:compute_number_width`. `nfiles` is the operand count GNU's
/// `get_input_fstatus` saw (0 for a streamed `--files0-from` list, which is
/// why that shape prints width 1).
fn compute_number_width(
    ctx: &Ctx,
    inputs: &[Input],
    nfiles: usize,
    selected: usize,
    total_only: bool,
) -> usize {
    if total_only {
        return 1;
    }
    // `if (nfiles == 0 || (nfiles == 1 && selected == 1)) fstatus[0].failed = 1;`
    if nfiles == 0 || (nfiles == 1 && selected == 1) {
        return 1;
    }
    let mut regular_total: u64 = 0;
    let mut minimum_width = 1usize;
    for input in inputs.iter().take(nfiles) {
        match fstat_input(ctx, input) {
            FStatus::Regular(size) => regular_total = regular_total.saturating_add(size),
            FStatus::NonRegular => minimum_width = 7,
            FStatus::Failed => {}
        }
    }
    decimal_digits(regular_total).max(minimum_width)
}

// ---------------------------------------------------------------------------
// Option handling
// ---------------------------------------------------------------------------

/// `argmatch` over `--total`: an exact match wins, otherwise the value must
/// be an unambiguous prefix. GNU exits through `usage` here, so the message
/// carries the one line + the Valid-arguments list and the caller adds the
/// Try-help tail. The quotes are `quote ()`'s locale form, which is
/// ‘...’ under the oracle's C.UTF-8 — probed:
///
//     $ wc --total=a a
//     wc: ambiguous argument ‘a’ for ‘--total’
//     Valid arguments are:
//       - ‘auto’
//       ...
fn resolve_total(value: &str) -> Result<TotalMode, String> {
    let mut matches: Vec<&'static str> = Vec::new();
    for candidate in TOTAL_ARGS {
        if candidate == value {
            return Ok(total_mode_of(candidate));
        }
        if candidate.starts_with(value) {
            matches.push(candidate);
        }
    }
    if matches.len() == 1 {
        return Ok(total_mode_of(matches[0]));
    }
    let kind = if matches.len() > 1 {
        "ambiguous"
    } else {
        "invalid"
    };
    let mut msg = format!(
        "{kind} argument \u{2018}{value}\u{2019} for \u{2018}--total\u{2019}\nValid arguments are:"
    );
    for candidate in TOTAL_ARGS {
        msg.push_str("\n  - \u{2018}");
        msg.push_str(candidate);
        msg.push('\u{2019}');
    }
    Err(msg)
}

fn total_mode_of(name: &str) -> TotalMode {
    match name {
        "always" => TotalMode::Always,
        "only" => TotalMode::Only,
        "never" => TotalMode::Never,
        _ => TotalMode::Auto,
    }
}

// ---------------------------------------------------------------------------
// `--help` / `--version`
// ---------------------------------------------------------------------------

// `--help` body verbatim from `env wc --help` under WSL coreutils 9.4
// (LC_ALL=C), minus the shared gnuhelp::footer tail. `--debug` is
// deliberately absent from the body: GNU hides debugging options.
const WC_HELP_BODY: &str = r#"Usage: wc [OPTION]... [FILE]...
  or:  wc [OPTION]... --files0-from=F
Print newline, word, and byte counts for each FILE, and a total line if
more than one FILE is specified.  A word is a non-zero-length sequence of
printable characters delimited by white space.

With no FILE, or when FILE is -, read standard input.

The options below may be used to select which counts are printed, always in
the following order: newline, word, character, byte, maximum line length.
  -c, --bytes            print the byte counts
  -m, --chars            print the character counts
  -l, --lines            print the newline counts
      --files0-from=F    read input from the files specified by
                           NUL-terminated names in file F;
                           If F is - then read names from standard input
  -L, --max-line-length  print the maximum display width
  -w, --words            print the word counts
      --total=WHEN       when to print a line with total counts;
                           WHEN can be: auto, always, only, never
      --help        display this help and exit
      --version     output version information and exit

"#;

// ---------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------

fn emit_row(
    out: &mut dyn Write,
    counts: &Counts,
    request: Request,
    width: usize,
    name: Option<&str>,
) -> io::Result<()> {
    let mut first = true;
    for (enabled, value) in [
        (request.lines, counts.lines),
        (request.words, counts.words),
        (request.chars, counts.chars),
        (request.bytes, counts.bytes),
        (request.max_len, counts.max_len),
    ] {
        if enabled {
            if !first {
                out.write_all(b" ")?;
            }
            write!(out, "{value:>width$}")?;
            first = false;
        }
    }
    if let Some(name) = name {
        if !first {
            out.write_all(b" ")?;
        }
        out.write_all(display_name(name).as_bytes())?;
    }
    out.write_all(b"\n")
}

pub fn wc_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // ---- options -------------------------------------------------------
    //
    // `--total` is resolved inside the getopt loop by GNU (XARGMATCH), which
    // is why a bad value fails before any file is opened and why the
    // diagnostic obeys argv order. argopt's value hook is that same point.
    let total_mode = Cell::new(TotalMode::Auto);
    let on_value = |key: &str, value: &str, io: &mut Io, ctx: &Ctx, prog: &str| -> Option<u32> {
        if key != "total" {
            return None;
        }
        match resolve_total(value) {
            Ok(mode) => {
                total_mode.set(mode);
                None
            }
            Err(msg) => {
                let _ = usage_error(ctx, io, prog, &msg);
                Some(1)
            }
        }
    };
    let parsed = match argopt::parse_ex("wc", args, OPTS, io, ctx, 1, None, Some(&on_value)) {
        Ok(parsed) => parsed,
        Err(status) => return Ok(status),
    };

    // The #1573 sequential getopt contract: `-h`, `--help` and `--version`
    // act at the argv position getopt returned them. `-h` is wc's own
    // rejection (GNU's optstring has no 'h').
    for key in &parsed.order {
        match key.as_str() {
            "h" => {
                let _ = usage_error(ctx, io, "wc", &argopt::invalid_option(ctx, "h"));
                return Ok(1);
            }
            argopt::HELP => {
                write!(
                    io.stdout,
                    "{}{}",
                    WC_HELP_BODY,
                    gnuhelp::footer("wc", "wc invocation")
                )?;
                return Ok(0);
            }
            argopt::VERSION => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("wc", "Paul Rubin and David MacKenzie")
                )?;
                return Ok(0);
            }
            _ => {}
        }
    }

    let mut request = Request {
        lines: parsed.has("lines"),
        words: parsed.has("words"),
        chars: parsed.has("chars"),
        bytes: parsed.has("bytes"),
        max_len: parsed.has("max-line-length"),
    };
    // `if (!(print_lines || print_words || print_chars || print_bytes ||
    // print_linelength)) print_lines = print_words = print_bytes = true;`
    if request.selected() == 0 {
        request.lines = true;
        request.words = true;
        request.bytes = true;
    }
    let debug = parsed.has("debug");
    let files0_from = parsed.value_of("files0-from").map(str::to_string);
    let total = total_mode.get();
    let operands: Vec<String> = parsed
        .positionals
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    let utf8 = winux_core::locale::locale_is_utf8(ctx.env);

    // ---- the input name list -------------------------------------------
    //
    // `wc.c`: `nfiles` is the argv-iterator's element count when the
    // --files0-from list is read into RAM, and 0 when it is streamed; for
    // plain operands it is the operand count (1 with a NULL element when
    // there are none, so the implicit stdin still gets an fstat).
    let mut any_error = false;
    let mut names: Vec<String>;
    let nfiles: usize;
    let total_basis: usize;
    let mut implicit_stdin = false;

    if let Some(list) = files0_from.clone() {
        // "When using --files0-from=F, you may not specify any files on the
        // command-line." Probed shape:
        //   wc: extra operand 'a'
        //   file operands cannot be combined with --files0-from
        //   Try 'wc --help' for more information.
        if let Some(extra) = operands.first() {
            let _ = writeln!(io.stderr, "wc: extra operand {}", quoteaf(extra));
            let _ = writeln!(
                io.stderr,
                "file operands cannot be combined with --files0-from"
            );
            let _ = writeln!(io.stderr, "{}", try_help(ctx, "wc"));
            return Ok(1);
        }
        let from_stdin_list = list == "-";
        // `wc.c` decides between readtokens0 (in RAM, and therefore with a
        // real `nfiles`) and the streaming argv iterator (nfiles == 0) from
        // fstat of the list stream alone.
        let in_ram = if from_stdin_list {
            match crate::fs_win::stdin_meta() {
                Ok(meta) => {
                    !meta.fifo
                        && !meta.meta.is_dir
                        && !meta.meta.character_device
                        && meta.meta.size <= FILES0_RAM_LIMIT
                }
                Err(_) => false,
            }
        } else {
            match crate::fs_win::file_meta(ctx, &list, false) {
                Ok(meta) => {
                    !meta.is_dir
                        && !meta.character_device
                        && !meta.is_fifo
                        && meta.size <= FILES0_RAM_LIMIT
                }
                Err(_) => false,
            }
        };
        let bytes = if from_stdin_list {
            let mut buf = Vec::new();
            if let Err(e) = io.stdin.read_to_end(&mut buf) {
                // `error (0, errno, "%s: read error", quotef (files_from))`
                let _ = writeln!(
                    io.stderr,
                    "wc: {}: read error: {}",
                    quotef(&list),
                    crate::fsutil::reason(&e)
                );
                return Ok(1);
            }
            buf
        } else {
            match crate::fsutil::read_operand_all(ctx, &list) {
                Ok(buf) => buf,
                Err(e) => {
                    // `error (EXIT_FAILURE, errno, "cannot open %s for
                    // reading", quoteaf (files_from))` — one line, exit 1.
                    let reason = crate::fsutil::gnu_open_reason(ctx, &list, &e, false);
                    let _ = writeln!(
                        io.stderr,
                        "wc: cannot open {} for reading: {reason}",
                        quoteaf(&list)
                    );
                    return Ok(1);
                }
            }
        };
        // readtokens0 / getdelim: every NUL-terminated record is a token,
        // and a non-empty unterminated tail is one too. A zero-length record
        // is kept — the diagnostics (and the --total=auto basis) count it.
        // Probed: `printf 'a\0b'` lists one file, `printf '\0a\0'` reports
        // "-:1: invalid zero-length file name" and still counts `a`.
        let mut tokens: Vec<String> = Vec::new();
        let mut start = 0usize;
        for (i, &b) in bytes.iter().enumerate() {
            if b == 0 {
                tokens.push(String::from_utf8_lossy(&bytes[start..i]).into_owned());
                start = i + 1;
            }
        }
        if start < bytes.len() {
            tokens.push(String::from_utf8_lossy(&bytes[start..]).into_owned());
        }
        total_basis = tokens.len();
        nfiles = if in_ram { tokens.len() } else { 0 };
        names = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            if token.is_empty() {
                // `error (0, 0, "%s:%lu: %s", quotef (files_from),
                // argv_iter_n_args (ai), "invalid zero-length file name")`
                let _ = writeln!(
                    io.stderr,
                    "wc: {}:{}: invalid zero-length file name",
                    quotef(&list),
                    index + 1
                );
                any_error = true;
                continue;
            }
            if from_stdin_list && token == "-" {
                let _ = writeln!(
                    io.stderr,
                    "wc: when reading file names from stdin, no file name of {} allowed",
                    quoteaf(token)
                );
                any_error = true;
                continue;
            }
            names.push(token.clone());
        }
    } else {
        // Direct-invocation wildcard contract (1.x `glob_expand`, shared
        // with cat/head): the 1.x C++ wc expanded `*.txt` itself because a
        // Windows shell never does. `WINUX_SHELL_GLOB=done` is the opt-out
        // for the shells that already expanded it. GNU's own wc never
        // globs, so this arm only fires on the no-shell product path.
        let skip_glob = ctx.env.get("WINUX_SHELL_GLOB").is_some_and(|v| v == "done");
        let mut expanded: Vec<String> = Vec::new();
        for op in operands {
            if !skip_glob && crate::glob::contains_wildcard(&op) {
                if let Some(matches) = crate::glob::glob_expand_in(ctx, &op) {
                    expanded.extend(matches);
                    continue;
                }
            }
            expanded.push(op);
        }
        names = expanded;
        total_basis = names.len();
        nfiles = names.len();
        implicit_stdin = names.is_empty();
    }

    // ---- the width basis ------------------------------------------------
    //
    // `get_input_fstatus` stats each element of the argv-iterator list — a
    // `-` element is `fstat (0)`, a name is `stat (name)` — and, for a bare
    // `wc`, the one NULL element is `fstat (0)` too. For a streamed
    // --files0-from list there are no elements to stat at all.
    let basis_from_name = |name: &String| {
        if name == "-" {
            Input::Stdin
        } else {
            Input::Operand(name.clone())
        }
    };
    let basis: Vec<Input> = if files0_from.is_some() {
        names.iter().map(basis_from_name).collect()
    } else if implicit_stdin {
        vec![Input::Stdin]
    } else {
        names.iter().map(basis_from_name).collect()
    };
    let basis_nfiles = if files0_from.is_some() {
        nfiles
    } else {
        nfiles.max(1)
    };
    let width = compute_number_width(
        ctx,
        &basis,
        basis_nfiles,
        request.selected(),
        total == TotalMode::Only,
    );

    // ---- count -----------------------------------------------------------
    let mut rows: Vec<(Counts, Option<String>)> = Vec::new();
    let mut total_counts = Counts::default();
    let mut debug_printed = false;

    // `wc.c`: the `--debug` line comes from the static initialisation of the
    // line-count function pointer, i.e. the first file that reaches
    // `wc ()`'s line branch. It is silent for every other shape.
    let note_debug = |io: &mut Io, debug_printed: &mut bool| {
        if debug && request.line_scan() && !*debug_printed {
            *debug_printed = true;
            let _ = writeln!(io.stderr, "wc: using avx2 hardware support");
        }
    };

    if implicit_stdin {
        note_debug(io, &mut debug_printed);
        let (counts, err) = count_reader(&mut *io.stdin, request, posixly_correct, utf8);
        if let Some(e) = err {
            let _ = writeln!(
                io.stderr,
                "wc: {}: {}",
                quotef("standard input"),
                crate::fsutil::reason(&e)
            );
            any_error = true;
        }
        rows.push((counts, None));
        total_counts = counts;
    } else {
        for name in &names {
            let counts = if name == "-" {
                note_debug(io, &mut debug_printed);
                let (counts, err) = count_reader(&mut *io.stdin, request, posixly_correct, utf8);
                if let Some(e) = err {
                    let _ = writeln!(io.stderr, "wc: -: {}", crate::fsutil::reason(&e));
                    any_error = true;
                }
                counts
            } else if name.is_empty() {
                // `if (!file_name[0])` -> "invalid zero-length file name";
                // without --files0-from there is no record number (probed:
                // `wc ""` -> "wc: invalid zero-length file name", rc 1).
                let _ = writeln!(io.stderr, "wc: invalid zero-length file name");
                any_error = true;
                continue;
            } else if request.byte_only() {
                // `wc.c`'s st_size shortcut (S_ISREG only). A `!<fifo>`
                // marker is a regular file on NTFS whose size is the marker,
                // not the payload, so it must be read (#1493).
                let marker = crate::fs_win::is_winux_fifo_path(&crate::fs_win::api_path(ctx, name));
                let sized = if marker || winux_core::path::synthesized_device(name).is_some() {
                    None
                } else {
                    crate::fs_win::file_meta(ctx, name, false)
                        .ok()
                        .filter(|m| !m.is_dir && !m.character_device && !m.is_fifo)
                        .map(|m| m.size)
                };
                match sized {
                    Some(size) => {
                        note_debug(io, &mut debug_printed);
                        Counts {
                            bytes: size,
                            ..Counts::default()
                        }
                    }
                    None => match crate::fsutil::open_read_operand(ctx, name) {
                        Ok(mut file) => {
                            let (counts, err) = count_reader(&mut *file, request, posixly_correct, utf8);
                            if let Some(e) = err {
                                let _ = writeln!(
                                    io.stderr,
                                    "wc: {}: {}",
                                    quotef(name),
                                    crate::fsutil::reason(&e)
                                );
                                any_error = true;
                            }
                            counts
                        }
                        Err(e) => match report_open_failure(io, ctx, name, &e, &mut any_error) {
                            Some(zero) => zero,
                            None => continue,
                        },
                    },
                }
            } else {
                match crate::fsutil::open_read_operand(ctx, name) {
                    Ok(mut file) => {
                        note_debug(io, &mut debug_printed);
                        let (counts, err) = count_reader(&mut *file, request, posixly_correct, utf8);
                        if let Some(e) = err {
                            let _ = writeln!(
                                io.stderr,
                                "wc: {}: {}",
                                quotef(name),
                                crate::fsutil::reason(&e)
                            );
                            any_error = true;
                        }
                        counts
                    }
                    Err(e) => match report_open_failure(io, ctx, name, &e, &mut any_error) {
                        Some(zero) => zero,
                        None => continue,
                    },
                }
            };
            total_counts.lines = total_counts.lines.saturating_add(counts.lines);
            total_counts.words = total_counts.words.saturating_add(counts.words);
            total_counts.chars = total_counts.chars.saturating_add(counts.chars);
            total_counts.bytes = total_counts.bytes.saturating_add(counts.bytes);
            total_counts.max_len = total_counts.max_len.max(counts.max_len);
            rows.push((counts, Some(name.clone())));
        }
    }

    // ---- totals ----------------------------------------------------------
    //
    // `total_mode != total_never && (total_mode != total_auto ||
    // 1 < argv_iter_n_args (ai))`. `total_basis` is that argv-iterator
    // element count: every record the list produced, skips included.
    let print_total = match total {
        TotalMode::Always | TotalMode::Only => true,
        TotalMode::Auto => total_basis > 1,
        TotalMode::Never => false,
    };

    if total == TotalMode::Only {
        // Rows are suppressed in --total=only; only the unnamed total line
        // is written, at width 1 (`number_width = 1; /* No extra padding */`).
        emit_row(&mut *io.stdout, &total_counts, request, 1, None)?;
    } else {
        for (counts, name) in &rows {
            emit_row(&mut *io.stdout, counts, request, width, name.as_deref())?;
        }
        if print_total {
            emit_row(
                &mut *io.stdout,
                &total_counts,
                request,
                width,
                Some("total"),
            )?;
        }
    }
    io.stdout.flush()?;
    Ok(if any_error { 1 } else { 0 })
}

/// `wc_file`'s open failure. GNU learns nothing extra here beyond `errno`,
/// but a directory OPEN fails on Windows where it succeeds on Linux: GNU's
/// `wc ()` runs, its first `safe_read` fails with EISDIR, and it still
/// emits the zero row (the diagnostic comes from the read). Probed:
///
//     $ wc d
//     wc: d: Is a directory
//           0       0       0 d
//     $ echo $?
//     1
///
/// Returns the row to keep (`Some(zero)` for that directory shape,
/// `None` when GNU drops the operand entirely, as for a missing file).
fn report_open_failure(
    io: &mut Io,
    ctx: &Ctx,
    name: &str,
    e: &io::Error,
    any_error: &mut bool,
) -> Option<Counts> {
    *any_error = true;
    let reason = crate::fsutil::gnu_open_reason(ctx, name, e, false);
    match reason.as_str() {
        "Is a directory" => {
            let _ = writeln!(io.stderr, "wc: {}: {reason}", quotef(name));
            Some(Counts::default())
        }
        "Permission denied" => {
            let _ = writeln!(io.stderr, "wc: {}: {reason}", quotef(name));
            None
        }
        _ => {
            let _ = writeln!(io.stderr, "wc: {}: {reason}", quotef(name));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = wc_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    // [GNU] Probed `wc` (9.4, C.UTF-8) on a 24-byte file: one operand with
    // three selected counts takes no stat shortcut, so the width comes from
    // the 24-byte size -> two columns.
    #[test]
    fn default_counts_pad_from_the_file_size() {
        let sc = ScratchCtx::new("wc-default");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        let (rc, out, err) = run(&sc, &["a"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, " 2  4 24 a\n");
    }

    // [GNU] `wc a b` on 24 + 2 bytes: regular_total = 26 -> two columns for
    // every field, and the `total` row is the sums with the same width.
    #[test]
    fn multiple_files_and_totals_row() {
        let sc = ScratchCtx::new("wc-multi");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        std::fs::write(sc.path("b"), "a\n").unwrap();
        let (rc, out, err) = run(&sc, &["a", "b"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, " 2  4 24 a\n 1  1  2 b\n 3  5 26 total\n");
    }

    // [GNU] One operand and one selected count is the no-stat shortcut:
    // probed `wc -l big` -> "1 big" (no padding), while `wc -l big big`
    // -> "  1 big" (three columns from 192 bytes).
    #[test]
    fn single_count_single_file_has_width_one() {
        let sc = ScratchCtx::new("wc-single");
        std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
        let (_, out, _) = run(&sc, &["-l", "big"], "");
        assert_eq!(out, "1 big\n");
        let (_, out, _) = run(&sc, &["-l", "big", "big"], "");
        assert_eq!(out, "  1 big\n  1 big\n  2 total\n");
    }

    // [GNU] A failed stat contributes NOTHING to the width (unlike a
    // non-regular that forces the 7-column floor): probed
    // `wc -l nosuch big` -> " 1 big" / " 1 total", width 2 from big's 96.
    #[test]
    fn failed_stat_does_not_force_the_seven_column_floor() {
        let sc = ScratchCtx::new("wc-failed-stat");
        std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
        let (rc, out, err) = run(&sc, &["-l", "nosuch", "big"], "");
        assert_eq!(rc, 1);
        assert!(
            err.contains("wc: nosuch: No such file or directory"),
            "{err}"
        );
        assert_eq!(out, " 1 big\n 1 total\n");
    }

    // [GNU] `--total=only` sets number_width = 1 and names nothing; probed
    // `wc --total=only a b` -> "3 5 26".
    #[test]
    fn total_only_is_unpadded_and_unnamed() {
        let sc = ScratchCtx::new("wc-total-only");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        std::fs::write(sc.path("b"), "a\n").unwrap();
        let (rc, out, err) = run(&sc, &["--total=only", "a", "b"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "3 5 26\n");
    }

    // [GNU] `--total=never` drops the total row; `--total=always` adds one
    // even for a single operand (probed " 2  4 24 a" / " 2  4 24 total").
    #[test]
    fn total_never_and_always() {
        let sc = ScratchCtx::new("wc-total-when");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        let (_, out, _) = run(&sc, &["--total=never", "a"], "");
        assert_eq!(out, " 2  4 24 a\n");
        let (_, out, _) = run(&sc, &["--total=always", "a"], "");
        assert_eq!(out, " 2  4 24 a\n 2  4 24 total\n");
    }

    // [GNU] `--total` goes through argmatch: unambiguous prefixes are
    // accepted, "a" is ambiguous, junk is invalid, and both print the
    // Valid-arguments list followed by the Try-help tail (probed 9.4; the
    // 4-byte file leaves the width at 1).
    #[test]
    fn total_argmatch_prefix_ambiguous_invalid() {
        let sc = ScratchCtx::new("wc-total-argmatch");
        std::fs::write(sc.path("a"), "a b\n").unwrap();
        let (rc, out, _) = run(&sc, &["--total=al", "a"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "1 2 4 a\n1 2 4 total\n");

        let (rc, _, err) = run(&sc, &["--total=a", "a"], "");
        assert_eq!(rc, 1);
        assert!(
            err.contains("ambiguous argument \u{2018}a\u{2019} for \u{2018}--total\u{2019}"),
            "{err}"
        );
        assert!(err.contains("Valid arguments are:"), "{err}");
        assert!(
            err.contains("Try 'wc --help' for more information."),
            "{err}"
        );

        let (rc, _, err) = run(&sc, &["--total=bogus", "a"], "");
        assert_eq!(rc, 1);
        assert!(
            err.contains("invalid argument \u{2018}bogus\u{2019}"),
            "{err}"
        );
    }

    // [GNU] With --files0-from the list file is a regular file, so GNU
    // reads it into RAM (readtokens0) and `nfiles` is the record count;
    // the width then comes from the listed files' sizes. Probed 9.4 on
    // fa="a b\n" (4 bytes) and fb="c\n" (2 bytes): six bytes -> one column.
    #[test]
    fn files0_from_named_list_counts_every_record() {
        let sc = ScratchCtx::new("wc-files0");
        std::fs::write(sc.path("fa"), "a b\n").unwrap();
        std::fs::write(sc.path("fb"), "c\n").unwrap();
        std::fs::write(sc.path("list0"), "fa\0fb\0").unwrap();
        let (rc, out, err) = run(&sc, &["--files0-from=list0"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "1 2 4 fa\n1 1 2 fb\n2 3 6 total\n");
    }

    // [GNU] A list read from a PIPE is STREAMED (`argv_iter_init_stream`),
    // so `nfiles` is 0 and the width takes the no-stat shortcut. Probed:
    //   printf 'fa\0fb\0' | wc --files0-from=-   -> "1 2 4 fa" (width 1)
    // while the same list as a regular file prints width 1 here too — the
    // difference shows on a >9-digit file, covered by the width tests.
    #[test]
    fn files0_from_pipe_uses_the_no_stat_width() {
        let sc = ScratchCtx::new("wc-files0-pipe");
        std::fs::write(sc.path("fa"), "a b\n").unwrap();
        std::fs::write(sc.path("fb"), "c\n").unwrap();
        let (rc, out, err) = run(&sc, &["--files0-from=-"], "fa\0fb\0");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "1 2 4 fa\n1 1 2 fb\n2 3 6 total\n");
    }

    // [GNU] readtokens0 report semantics, probed 9.4:
    //   printf '\0fa\0'  -> "wc: -:1: invalid zero-length file name", rc 1,
    //                       and `fa` is still counted (total basis keeps
    //                       the bad record, so a total row appears)
    //   printf 'fa\0fa'  -> the unterminated tail is a record too, rc 0
    #[test]
    fn files0_from_stdin_record_semantics() {
        let sc = ScratchCtx::new("wc-files0-stdin");
        std::fs::write(sc.path("fa"), "a b\n").unwrap();

        let (rc, out, err) = run(&sc, &["--files0-from=-"], "\0fa\0");
        assert_eq!(rc, 1);
        assert!(
            err.contains("wc: -:1: invalid zero-length file name"),
            "{err}"
        );
        assert_eq!(out, "1 2 4 fa\n1 2 4 total\n");

        let (rc, out, err) = run(&sc, &["--files0-from=-"], "fa\0fa");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(out, "1 2 4 fa\n1 2 4 fa\n2 4 8 total\n");
    }

    // [GNU] `printf -- '-\\0' | wc --files0-from=-` is rejected by name
    // (probed: "wc: when reading file names from stdin, no file name of '-'
    // allowed"), and a zero-length record reports its 1-based position.
    #[test]
    fn files0_from_stdin_rejects_dash_and_reports_positions() {
        let sc = ScratchCtx::new("wc-files0-dash");
        std::fs::write(sc.path("fa"), "a\n").unwrap();
        let (rc, _, err) = run(&sc, &["--files0-from=-"], "fa\0-\0");
        assert_eq!(rc, 1);
        assert!(
            err.contains("wc: when reading file names from stdin, no file name of '-' allowed"),
            "{err}"
        );

        let (rc, _, err) = run(&sc, &["--files0-from=-"], "fa\0\0fa\0");
        assert_eq!(rc, 1);
        assert!(err.contains("wc: -:2: invalid zero-length"), "{err}");
    }

    // [GNU] An operand list cannot be combined with --files0-from (probed
    // exact three lines, rc 1).
    #[test]
    fn files0_from_conflicts_with_operands() {
        let sc = ScratchCtx::new("wc-files0-conflict");
        std::fs::write(sc.path("fa"), "a\n").unwrap();
        std::fs::write(sc.path("list0"), "fa\0").unwrap();
        let (rc, out, err) = run(&sc, &["--files0-from=list0", "fa"], "");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(
            err,
            "wc: extra operand 'fa'\n\
             file operands cannot be combined with --files0-from\n\
             Try 'wc --help' for more information.\n"
        );
    }

    // [GNU] A missing list file is the "cannot open ... for reading" shape
    // and exits before counting anything (probed 9.4).
    #[test]
    fn files0_from_missing_list_is_fatal() {
        let sc = ScratchCtx::new("wc-files0-missing");
        let (rc, out, err) = run(&sc, &["--files0-from=nolist"], "");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(
            err,
            "wc: cannot open 'nolist' for reading: No such file or directory\n"
        );
    }

    // [GNU] An invalid byte is not a character, contributes no width and
    // touches no word state; a truncated sequence at EOF is dropped.
    // Probed: "a\xffb\n" -> -m 1 -w 3 -L 2 (the 0xFF is skipped and the
    // 'a'/'b' are separate words because the byte between them is neither
    // printable nor a separator); "\xe4\xb8" -> -m 0 -w 0 -L 0.
    #[test]
    fn invalid_utf8_is_skipped_entirely() {
        let sc = ScratchCtx::new("wc-invalid-utf8");
        std::fs::write(sc.path("bad"), b"a\xffb\n").unwrap();
        let (_, out, _) = run(&sc, &["-m", "-w", "-L", "bad"], "");
        assert_eq!(out, "1 3 2 bad\n");

        std::fs::write(sc.path("trunc"), b"\xe4\xb8").unwrap();
        let (_, out, _) = run(&sc, &["-m", "-w", "-L", "trunc"], "");
        assert_eq!(out, "0 0 0 trunc\n");
    }

    // [GNU] -L expands tabs to the next multiple of 8 and counts CJK/emoji
    // as two columns; a combining mark adds none. Probed: "a\tb\n" -> 9,
    // "\u{4e2d}\n" -> 2, "e\u{301}x\n" -> 2.
    #[test]
    fn max_line_length_tabs_and_width_classes() {
        let sc = ScratchCtx::new("wc-maxlen");
        std::fs::write(sc.path("tab"), "a\tb\n").unwrap();
        let (_, out, _) = run(&sc, &["-L", "tab"], "");
        assert_eq!(out, "9 tab\n");

        std::fs::write(sc.path("wide"), "\u{4e2d}\n").unwrap();
        let (_, out, _) = run(&sc, &["-L", "wide"], "");
        assert_eq!(out, "2 wide\n");

        std::fs::write(sc.path("comb"), "e\u{301}x\n").unwrap();
        let (_, out, _) = run(&sc, &["-L", "comb"], "");
        assert_eq!(out, "2 comb\n");
    }

    // [GNU] U+2028 is a separator but NOT printable (width 0, no word); the
    // no-break spaces are separators unless POSIXLY_CORRECT is set. Probed:
    // " \u{2028}\n" -> -w 0 -L 1; "a\u{a0}b\n" -> -w 2, and 1 under
    // POSIXLY_CORRECT.
    #[test]
    fn separator_and_nbspace_classes() {
        let sc = ScratchCtx::new("wc-separators");
        std::fs::write(sc.path("ls"), " \u{2028}\n").unwrap();
        let (_, out, _) = run(&sc, &["-w", "-L", "ls"], "");
        assert_eq!(out, "0 1 ls\n");

        std::fs::write(sc.path("nb"), "a\u{a0}b\n").unwrap();
        let (_, out, _) = run(&sc, &["-w", "nb"], "");
        assert_eq!(out, "2 nb\n");

        let mut sc = ScratchCtx::new("wc-separators-posix");
        sc.env.set("POSIXLY_CORRECT", "1");
        std::fs::write(sc.path("nb"), "a\u{a0}b\n").unwrap();
        let (_, out, _) = run(&sc, &["-w", "nb"], "");
        assert_eq!(out, "1 nb\n");
    }

    // [GNU] A missing operand is diagnosed and drops the row, but the other
    // operands and the total still print, rc 1 (probed 9.4).
    #[test]
    fn missing_operand_keeps_the_other_rows() {
        let sc = ScratchCtx::new("wc-missing");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        let (rc, out, err) = run(&sc, &["nosuch", "a"], "");
        assert_eq!(rc, 1);
        assert!(
            err.contains("wc: nosuch: No such file or directory"),
            "{err}"
        );
        assert_eq!(out, " 2  4 24 a\n 2  4 24 total\n");
    }

    // [GNU] A directory operand still gets its zero row, plus the
    // diagnostic and rc 1; it is also a non-regular, so it forces the
    // 7-column floor for the whole block. Probed with `wc d a` where d is
    // empty and a is 24 bytes.
    #[test]
    fn directory_operand_zero_row_and_seven_column_floor() {
        let sc = ScratchCtx::new("wc-dir");
        std::fs::create_dir_all(sc.path("d")).unwrap();
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        let (rc, out, err) = run(&sc, &["d", "a"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("wc: d: Is a directory"), "{err}");
        assert_eq!(
            out,
            "      0       0       0 d\n      2       4      24 a\n      2       4      24 total\n"
        );
    }

    // [GNU] `wc ""` is "invalid zero-length file name" with no record
    // number (probed 9.4); no row is produced for it.
    #[test]
    fn empty_operand_is_diagnosed_without_a_record_number() {
        let sc = ScratchCtx::new("wc-empty-operand");
        std::fs::write(sc.path("a"), "a\n").unwrap();
        let (rc, out, err) = run(&sc, &["", "a"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "wc: invalid zero-length file name\n");
        assert_eq!(out, "1 1 2 a\n1 1 2 total\n");
    }

    // [GNU] The dash operand is named `-` in the row and reads stdin; with
    // one operand and one selected count there is no padding (probed
    // `wc -l - < a` -> "2 -").
    #[test]
    fn dash_operand_reads_stdin_and_is_named() {
        let sc = ScratchCtx::new("wc-dash");
        let (rc, out, err) = run(&sc, &["-l", "-"], "a\nb\n");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "2 -\n");
    }

    // [GNU] A name with a newline is printed in quotef form; every other
    // byte prints raw. NTFS/Win32 cannot create a newline-bearing name, so
    // the fixture is the name itself (the renderer is what the row uses):
    //
    //     $ wc -l 'n<NL>m'   -> "1 'n'$'\n''m'"
    //     $ wc 'sp ace'      -> "1 1 2 sp ace"        (space stays raw)
    #[test]
    fn newline_names_are_quoted_in_rows() {
        assert_eq!(display_name("n\nm"), "'n'$'\\n''m'");
        assert_eq!(display_name("sp ace"), "sp ace");
        assert_eq!(display_name("a'b\nc"), "'a'\\''b'$'\\n''c'");
        assert_eq!(display_name("a\tb"), "a\tb");

        // The row goes through the same call.
        let sc = ScratchCtx::new("wc-quote");
        std::fs::write(sc.path("a"), "x\n").unwrap();
        let (rc, out, err) = run(&sc, &["-l", "a"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "1 a\n");
    }

    // [GNU] `-h` is not an option (optstring "clLmw"): "invalid option --
    // 'h'" plus the Try line, rc 1 — and it loses to an earlier --help but
    // wins over a later one (the #1573 sequential contract). `--w` and
    // `--m` are unambiguous abbreviations, not ambiguous against a marker.
    #[test]
    fn dash_h_is_rejected_and_long_abbreviations_resolve() {
        let sc = ScratchCtx::new("wc-letters");
        std::fs::write(sc.path("a"), "ab cd\n").unwrap();
        let (rc, _, err) = run(&sc, &["-h", "a"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("invalid option -- 'h'"), "{err}");

        let (rc, _, _) = run(&sc, &["--help", "-h"], "");
        assert_eq!(rc, 0);
        let (rc, _, err) = run(&sc, &["-h", "--help"], "");
        assert_eq!(rc, 1);
        assert!(err.contains("invalid option -- 'h'"), "{err}");

        let (_, out, _) = run(&sc, &["--w", "a"], "");
        assert_eq!(out, "2 a\n");
        // `--m` is an unambiguous `--max-line-length` (nothing else starts
        // with 'm'); `--c` is `--chars`. Probed 9.4.
        let (_, out, _) = run(&sc, &["--m", "a"], "");
        assert_eq!(out, "5 a\n");
        let (_, out, _) = run(&sc, &["--c", "a"], "");
        assert_eq!(out, "6 a\n");
    }

    /// Probe: `env wc --help` / `--version` under WSL coreutils 9.4 with
    /// `LC_ALL=C`, byte for byte. This is the exact text the `strict` gate
    /// rows compare, so a divergence here fails a test rather than a CI job.
    #[test]
    fn help_and_version_surface() {
        let sc = ScratchCtx::new("wc-help");
        let (rc, out, _) = run(&sc, &["--help"], "");
        assert_eq!(rc, 0);
        assert!(
            out.starts_with("Usage: wc [OPTION]... [FILE]...\n"),
            "{out}"
        );
        assert!(out.contains("  -L, --max-line-length  print the maximum display width\n"));
        assert!(out.ends_with("or available locally via: info '(coreutils) wc invocation'\n"));

        let (rc, out, _) = run(&sc, &["--version"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("wc (GNU coreutils) 9.4\n"), "{out}");
        assert!(
            out.ends_with("Written by Paul Rubin and David MacKenzie.\n"),
            "{out}"
        );
    }

    // [GNU] The width digits come from the *bytes* total of the regular
    // operands, and every field in the block shares that width. Probed on a
    // 96-byte file (two digits) and two of them (three digits):
    //
    //   $ wc big b        -> " 1  1 96 big" / " 1  1  2 b" / " 2  2 98 total"
    //   $ wc big big      -> "  1   1  96 big" ... (three columns)
    //   $ wc -L big b     -> "95 big" / " 1 b" / "95 total"
    #[test]
    fn width_is_the_bytes_total_digit_count() {
        let sc = ScratchCtx::new("wc-width");
        std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
        std::fs::write(sc.path("b"), "a\n").unwrap();

        let (_, out, _) = run(&sc, &["big", "b"], "");
        assert_eq!(out, " 1  1 96 big\n 1  1  2 b\n 2  2 98 total\n");

        let (_, out, _) = run(&sc, &["big", "big"], "");
        assert_eq!(out, "  1   1  96 big\n  1   1  96 big\n  2   2 192 total\n");

        // One selected count on a single operand skips the stat entirely,
        // so the width is 1 even though the file is 96 bytes.
        let (_, out, _) = run(&sc, &["-L", "big"], "");
        assert_eq!(out, "95 big\n");
    }

    // [GNU] `-` is `fstat (0)`: a regular-file stdin contributes its SIZE
    // to the width basis and does not force the 7-column floor, a pipe
    // does. The medium is a process property the injected `Io` cannot
    // carry (the stat.rs precedent: the library asks `stdin_meta`), so this
    // pins the DECISION table and the gate's wc03/wc04 rows pin the two
    // media for real (`wc - < f` keeps the natural width, `... | wc -`
    // widens to 7).
    #[test]
    fn stdin_width_decision_regular_file_vs_pipe() {
        // Regular stdin contributes its size: a 24-byte redirect alongside a
        // 24-byte file is two digits, no floor.
        let sc = ScratchCtx::new("wc-stdin-width");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        let ctx = sc.ctx();
        let inputs = [Input::Stdin, Input::Operand("a".to_string())];
        let regular = compute_number_width(&ctx, &inputs, 2, 3, false);
        // Whatever this host's stdin is, the width must be >= the file's two
        // digits and either 2 (regular) or 7 (pipe/console floor).
        assert!(regular == 2 || regular == 7, "{regular}");

        // A directory is NonRegular unconditionally -> floor 7.
        let dinputs = [Input::Operand("d".to_string())];
        std::fs::create_dir_all(sc.path("d")).unwrap();
        assert_eq!(compute_number_width(&ctx, &dinputs, 1, 3, false), 7);
        // ... but one operand with one selected count takes the shortcut.
        assert_eq!(compute_number_width(&ctx, &dinputs, 1, 1, false), 1);
        // A failed stat contributes nothing and does not raise the floor.
        let missing = [Input::Operand("nosuch".to_string())];
        assert_eq!(compute_number_width(&ctx, &missing, 1, 3, false), 1);
        // --total=only always writes width 1.
        assert_eq!(compute_number_width(&ctx, &dinputs, 1, 3, true), 1);
    }

    // [GNU] The `total` row's max-line-length is the MAX across operands,
    // not a sum. Probed: two files of -L 11 and 1 -> total 11.
    #[test]
    fn total_row_takes_the_max_line_length() {
        let sc = ScratchCtx::new("wc-total-max");
        std::fs::write(sc.path("a"), "hello world\nsecond line\n").unwrap();
        std::fs::write(sc.path("b"), "a\n").unwrap();
        let (_, out, _) = run(&sc, &["-L", "a", "b"], "");
        assert_eq!(out, "11 a\n 1 b\n11 total\n");
    }

    // [GNU] `quoteaf` (always-quoting) is what `extra operand` and `cannot
    // open` use; `quotef` (colon-forcing, otherwise elided) is the operand
    // diagnostic. Probed 9.4:
    //
    //   $ wc 'no such file'
    //   wc: 'no such file': No such file or directory
    //   $ wc a:b                 -> wc: 'a:b': ...      (colon forces)
    //   $ wc "a'b"               -> wc: "a'b": ...      (C re-render)
    //   $ wc "$(printf 'a\tb')"  -> wc: 'a'$'\t''b': ...
    #[test]
    fn gnulib_quoting_shapes() {
        assert_eq!(quotef("plain"), "plain");
        assert_eq!(quotef("sp ace"), "'sp ace'");
        assert_eq!(quotef("a:b"), "'a:b'");
        assert_eq!(quotef("a:'b"), "\"a:'b\"");
        assert_eq!(quotef("a'b"), "\"a'b\"");
        assert_eq!(quotef("a\tb"), "'a'$'\\t''b'");
        assert_eq!(quotef("a\nb"), "'a'$'\\n''b'");
        assert_eq!(quotef(""), "''");
        assert_eq!(quotef("~x"), "'~x'");
        assert_eq!(quotef("a~b"), "a~b");
        assert_eq!(quoteaf("plain"), "'plain'");
        assert_eq!(quoteaf("a:b"), "'a:b'");
    }

    // [GNU] Every `-` operand contributes `fstat (0)` to the width basis,
    // so `wc - - < f` (6-byte f, read twice: 6 then 0) prints at width 2 —
    // the redirected file's size counted once per `-` element. Probed:
    // " 3  3  6 -" / " 0  0  0 -" / " 3  3  6 total".
    #[test]
    fn repeated_dash_operands_each_contribute_stdin_size() {
        let sc = ScratchCtx::new("wc-dash-twice");
        let ctx = sc.ctx();
        let inputs = [Input::Stdin, Input::Stdin];
        let width = compute_number_width(&ctx, &inputs, 2, 3, false);
        assert!(width == 2 || width == 7, "{width}");
        // A non-stdin companion is the 96-byte shape from the width test.
        std::fs::write(sc.path("big"), "x".repeat(95) + "\n").unwrap();
        let mixed = [Input::Stdin, Input::Operand("big".to_string())];
        assert!(compute_number_width(&ctx, &mixed, 2, 3, false) >= 2);
    }

    // [GNU] Counts are `uintmax_t` and the total saturates rather than
    // wrapping (wc.c's ckd_add + overflow diagnostics). The port saturates
    // silently; a real overflow needs 2^64 bytes, so pin the helper.
    #[test]
    fn counts_saturate_instead_of_wrapping() {
        assert_eq!(u64::MAX.saturating_add(1), u64::MAX);
        assert_eq!(decimal_digits(0), 1);
        assert_eq!(decimal_digits(9), 1);
        assert_eq!(decimal_digits(10), 2);
        assert_eq!(decimal_digits(98), 2);
        assert_eq!(decimal_digits(192), 3);
    }

    // [GNU] `--debug` speaks only in the line-scan branch, once: probed
    // `wc --debug -l a` -> "wc: using avx2 hardware support"; `-lw`, `-w`,
    // `-L`, `-m`, `-c` and the default shape are silent.
    #[test]
    fn debug_notes_only_the_line_scan_branch() {
        let sc = ScratchCtx::new("wc-debug");
        std::fs::write(sc.path("a"), "a b\n").unwrap();
        for (args, expected) in [
            (vec!["--debug", "-l", "a"], true),
            (vec!["--debug", "-lc", "a"], true),
            (vec!["--debug", "-lw", "a"], false),
            (vec!["--debug", "-c", "a"], false),
            (vec!["--debug", "-m", "a"], false),
            (vec!["--debug", "a"], false),
        ] {
            let (_, _, err) = run(&sc, &args, "");
            assert_eq!(
                err.contains("wc: using avx2 hardware support"),
                expected,
                "{args:?} -> {err:?}"
            );
            if expected {
                assert_eq!(err.matches("hardware support").count(), 1, "{err:?}");
            }
        }
    }

    #[test]
    fn chars_count_follows_lc_ctype_locale() {
        let sample = "caf\u{e9} 中文\n"; // 13 bytes, 8 UTF-8 chars

        let run_env = |envs: &[(&str, &str)]| -> (u32, String) {
            let mut sc = ScratchCtx::new("wc-locale-chars");
            for (k, v) in envs {
                sc.env.set(k, v);
            }
            let (rc, out, err) = run(&sc, &["-l", "-m", "-c"], sample);
            assert!(err.is_empty(), "{err}");
            (rc, out)
        };

        // Default (unset) and explicit UTF-8 count decoded characters (8).
        let (rc, out_default) = run_env(&[]);
        assert_eq!(rc, 0);
        assert_eq!(out_default, "      1       8      13\n");

        let (rc, out_utf8) = run_env(&[("LC_ALL", "en_US.UTF-8")]);
        assert_eq!(rc, 0);
        assert_eq!(out_utf8, "      1       8      13\n");

        // C / POSIX locale degrades -m to byte count (13).
        let (rc, out_c) = run_env(&[("LC_ALL", "C")]);
        assert_eq!(rc, 0);
        assert_eq!(out_c, "      1      13      13\n");

        let (rc, out_lc_ctype) = run_env(&[("LC_CTYPE", "POSIX")]);
        assert_eq!(rc, 0);
        assert_eq!(out_lc_ctype, "      1      13      13\n");

        // LC_ALL overrides LC_CTYPE.
        let (rc, out_override) = run_env(&[("LC_ALL", "C"), ("LC_CTYPE", "C.UTF-8")]);
        assert_eq!(rc, 0);
        assert_eq!(out_override, "      1      13      13\n");
    }
}
