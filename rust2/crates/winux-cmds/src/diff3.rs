//! `diff3` — compare three files line by line (#1488; GNU diffutils 3.10
//! `src/diff3.c`).
//!
//! Like GNU diff3, this builds the three-way comparison from two runs of
//! `diff` in normal format — `[-a] [--strip-trailing-cr]
//! --horizon-lines=100 ---no-directory -- A B`, in-process through
//! [`crate::diff::diff_with_meta`] or through the `--diff-program` child —
//! and parses that output (`process_diff`). Whatever the subsidiary diff
//! says is therefore what diff3 relays: a directory or binary operand
//! makes diff print a report line that is not an edit script, which diff3
//! rejects as `diff3: diff failed: <that line>`; a missing file is diff's
//! own `diff: NAME: No such file or directory` followed by
//! `diff3: subsidiary program 'diff' failed (exit status 2)`.

use std::ffi::OsString;

use winux_core::{i18n, tr, CmdResult, Ctx, Io, StdioMeta};

use crate::gnu_getopt::{self as getopt, Getopt, HasArg, LongOpt, Next};
use crate::{fs_win, fsutil, glob};

const PROG: &str = "diff3";

const HELP: &str = "\
Usage: diff3 [OPTION]... MYFILE OLDFILE YOURFILE
Compare three files line by line.

Mandatory arguments to long options are mandatory for short options too.
  -A, --show-all              output all changes, bracketing conflicts

  -e, --ed                    output ed script incorporating changes
                                from OLDFILE to YOURFILE into MYFILE
  -E, --show-overlap          like -e, but bracket conflicts
  -3, --easy-only             like -e, but incorporate only nonoverlapping changes
  -x, --overlap-only          like -e, but incorporate only overlapping changes
  -X                          like -x, but bracket conflicts
  -i                          append 'w' and 'q' commands to ed scripts

  -m, --merge                 output actual merged file, according to
                                -A if no other options are given

  -a, --text                  treat all files as text
      --strip-trailing-cr     strip trailing carriage return on input
  -T, --initial-tab           make tabs line up by prepending a tab
      --diff-program=PROGRAM  use PROGRAM to compare files
  -L, --label=LABEL           use LABEL instead of file name
                                (can be repeated up to three times)

      --help                  display this help and exit
  -v, --version               output version information and exit

The default output format is a somewhat human-readable representation of
the changes.

The -e, -E, -x, -X (and corresponding long) options cause an ed script
to be output instead of the default.

Finally, the -m (--merge) option causes diff3 to do the merge internally
and output the actual merged file.  For unusual input, this is more
robust than using ed.

If a FILE is '-', read standard input.
Exit status is 0 if successful, 1 if conflicts, 2 if trouble.

Report bugs to: bug-diffutils@gnu.org
GNU diffutils home page: <https://www.gnu.org/software/diffutils/>
General help using GNU software: <https://www.gnu.org/gethelp/>
";

const VERSION: &str = "\
diff3 (GNU diffutils) 3.10
Copyright (C) 2023 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Randy Smith.
";

const DIFF_PROGRAM_OPTION: u32 = 0x100;
const HELP_OPTION: u32 = 0x101;
const STRIP_TRAILING_CR_OPTION: u32 = 0x102;

const SHORTOPTS: &str = "aeimvx3AEL:TX";

const fn lo(name: &'static str, has_arg: HasArg, val: u32) -> LongOpt {
    LongOpt { name, has_arg, val }
}

/// GNU diff3.c `longopts`, in table order.
const LONGOPTS: &[LongOpt] = &[
    lo("diff-program", HasArg::Required, DIFF_PROGRAM_OPTION),
    lo("easy-only", HasArg::No, '3' as u32),
    lo("ed", HasArg::No, 'e' as u32),
    lo("help", HasArg::No, HELP_OPTION),
    lo("initial-tab", HasArg::No, 'T' as u32),
    lo("label", HasArg::Required, 'L' as u32),
    lo("merge", HasArg::No, 'm' as u32),
    lo("overlap-only", HasArg::No, 'x' as u32),
    lo("show-all", HasArg::No, 'A' as u32),
    lo("show-overlap", HasArg::No, 'E' as u32),
    lo("strip-trailing-cr", HasArg::No, STRIP_TRAILING_CR_OPTION),
    lo("text", HasArg::No, 'a' as u32),
    lo("version", HasArg::No, 'v' as u32),
];

/// Files within a three-way diff; FILEC is the common file.
const FILE0: usize = 0;
const FILE1: usize = 1;
const FILE2: usize = 2;
const FILEC: usize = FILE2;
/// Files within a two-way diff: FO the other file, FC the common one.
const FO: usize = 0;
const FC: usize = 1;
const START: usize = 0;
const END: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DiffType {
    Add,
    Change,
    Delete,
}

/// GNU `enum diff_type` for three-way blocks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum D3Type {
    All,
    First,
    Second,
    Third,
}

impl D3Type {
    fn index(self) -> usize {
        match self {
            D3Type::First => 0,
            D3Type::Second => 1,
            D3Type::Third => 2,
            D3Type::All => 3,
        }
    }

    fn from_index(i: usize) -> D3Type {
        match i {
            0 => D3Type::First,
            1 => D3Type::Second,
            _ => D3Type::Third,
        }
    }
}

/// Two-way block (GNU `struct diff_block`); ranges are inclusive.
struct DiffBlock<'b> {
    ranges: [[i64; 2]; 2],
    lines: [Vec<&'b [u8]>; 2],
}

impl DiffBlock<'_> {
    fn numlines(&self, f: usize) -> i64 {
        self.ranges[f][END] - self.ranges[f][START] + 1
    }
}

/// Three-way block (GNU `struct diff3_block`).
#[derive(Clone)]
struct Diff3Block<'b> {
    correspond: D3Type,
    ranges: [[i64; 2]; 3],
    lines: [Vec<Option<&'b [u8]>>; 3],
}

impl Diff3Block<'_> {
    fn numlines(&self, f: usize) -> i64 {
        self.ranges[f][END] - self.ranges[f][START] + 1
    }

    fn line(&self, f: usize, i: usize) -> &[u8] {
        self.lines[f].get(i).copied().flatten().unwrap_or(&[])
    }
}

/// Why the run stops: the message is already on stderr.
struct Trouble;

fn fatal(io: &mut Io, msg: &str) -> Trouble {
    let _ = writeln!(io.stderr, "{PROG}: {msg}");
    Trouble
}

fn try_help(ctx: &Ctx, io: &mut Io, reason: Option<&str>) -> u32 {
    getopt::try_help(ctx, io, PROG, reason)
}

pub fn diff3_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    Ok(run(args, io, ctx))
}

struct Settings {
    text: bool,
    strip_trailing_cr: bool,
    edscript: bool,
    flagging: bool,
    initial_tab: bool,
    simple_only: bool,
    overlap_only: bool,
    show_2nd: bool,
    finalwrite: bool,
    merge: bool,
    diff_program: Option<String>,
}

fn run(args: &[OsString], io: &mut Io, ctx: &Ctx) -> u32 {
    const OPTION_3: u32 = 1;
    const OPTION_A: u32 = 2;
    const OPTION_E: u32 = 4;
    const OPTION_X: u32 = 8;
    const OPTION_E_LOWER: u32 = 16;
    const OPTION_X_LOWER: u32 = 32;

    let mut g = Getopt::new(args, SHORTOPTS, LONGOPTS, ctx);
    let mut s = Settings {
        text: false,
        strip_trailing_cr: false,
        edscript: false,
        flagging: false,
        initial_tab: false,
        simple_only: false,
        overlap_only: false,
        show_2nd: false,
        finalwrite: false,
        merge: false,
        diff_program: None,
    };
    let mut incompat = 0u32;
    let mut tags: Vec<String> = Vec::new();
    loop {
        let (c, optarg) = match g.next(ctx) {
            Next::Done => break,
            Next::Error(msg) => return try_help(ctx, io, Some(&msg)),
            Next::Opt(c, a) => (c, a),
        };
        match c {
            DIFF_PROGRAM_OPTION => s.diff_program = optarg,
            HELP_OPTION => {
                let _ = io
                    .stdout
                    .write_all(i18n::text(ctx, "command.diff3.usage", HELP).as_bytes());
                return 0;
            }
            STRIP_TRAILING_CR_OPTION => s.strip_trailing_cr = true,
            c => match char::from_u32(c).unwrap_or('\0') {
                'a' => s.text = true,
                'A' => {
                    s.show_2nd = true;
                    s.flagging = true;
                    incompat |= OPTION_A;
                }
                'x' => {
                    s.overlap_only = true;
                    incompat |= OPTION_X_LOWER;
                }
                '3' => {
                    s.simple_only = true;
                    incompat |= OPTION_3;
                }
                'i' => s.finalwrite = true,
                'm' => s.merge = true,
                'X' => {
                    s.overlap_only = true;
                    incompat |= OPTION_X;
                }
                'E' => {
                    s.flagging = true;
                    incompat |= OPTION_E;
                }
                'e' => incompat |= OPTION_E_LOWER,
                'T' => s.initial_tab = true,
                'v' => {
                    let _ = io
                        .stdout
                        .write_all(i18n::text(ctx, "command.diff3.version", VERSION).as_bytes());
                    return 0;
                }
                'L' => {
                    if tags.len() < 3 {
                        tags.push(optarg.unwrap_or_default());
                    } else {
                        let msg = tr!(
                            ctx,
                            "command.diff3.error.too_many_labels",
                            "too many file label options"
                        );
                        return try_help(ctx, io, Some(&msg));
                    }
                }
                _ => return try_help(ctx, io, None),
            },
        }
    }

    // -AeExX3 without -m implies an ed script; -m alone implies -A.
    s.edscript = incompat != 0 && !s.merge;
    s.show_2nd |= incompat == 0 && s.merge;
    s.flagging |= incompat == 0 && s.merge;

    if incompat & incompat.wrapping_sub(1) != 0
        || (s.finalwrite && s.merge)
        || (!tags.is_empty() && !s.flagging)
    {
        let msg = tr!(
            ctx,
            "command.diff3.error.incompatible",
            "incompatible options"
        );
        return try_help(ctx, io, Some(&msg));
    }

    // Operands, with the product's direct-invocation wildcard expansion.
    let mut files: Vec<String> = Vec::new();
    for arg in g.operands() {
        if glob::contains_wildcard(arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg.clone());
    }
    if files.len() != 3 {
        let msg = if files.len() < 3 {
            tr!(
                ctx,
                "command.diff3.error.missing_operand_after",
                "missing operand after '{operand}'",
                operand = g.last_argv(PROG)
            )
        } else {
            tr!(
                ctx,
                "command.diff3.error.extra_operand",
                "extra operand '{operand}'",
                operand = files[3]
            )
        };
        return try_help(ctx, io, Some(&msg));
    }

    let mut tag_strings: [String; 3] = [files[0].clone(), files[1].clone(), files[2].clone()];
    for (i, t) in tags.iter().enumerate() {
        tag_strings[i] = t.clone();
    }

    // Diff file1 against the common file even when it is "-"; with -m or
    // an ed script prefer file1 (OLDFILE) as the common file.
    let mut common = 2 - usize::from(s.edscript || s.merge);
    if files[common] == "-" {
        common = 3 - common;
        if files[0] == "-" || files[common] == "-" {
            let msg = tr!(
                ctx,
                "command.diff3.error.stdin_twice",
                "'-' specified for more than one input file"
            );
            fatal(io, &msg);
            return 2;
        }
    }
    let mapping = [0usize, 3 - common, common];
    let mut rev_mapping = [0usize; 3];
    for (i, &m) in mapping.iter().enumerate() {
        rev_mapping[m] = i;
    }

    // Standard input is read once and handed to whichever diff needs it.
    let stdin_bytes = if files.iter().any(|f| f == "-") {
        let mut v = Vec::new();
        let _ = io.stdin.read_to_end(&mut v);
        Some(v)
    } else {
        None
    };

    let commonname = files[rev_mapping[FILEC]].clone();
    let out1 = match read_diff(
        &s,
        &files[rev_mapping[FILE1]],
        &commonname,
        stdin_bytes.as_deref(),
        ctx,
        io,
    ) {
        Ok(v) => v,
        Err(Trouble) => return 2,
    };
    let thread1 = match process_diff(&out1, s.edscript, io) {
        Ok(t) => t,
        Err(Trouble) => return 2,
    };
    let out0 = match read_diff(
        &s,
        &files[rev_mapping[FILE0]],
        &commonname,
        stdin_bytes.as_deref(),
        ctx,
        io,
    ) {
        Ok(v) => v,
        Err(Trouble) => return 2,
    };
    let thread0 = match process_diff(&out0, s.edscript, io) {
        Ok(t) => t,
        Err(Trouble) => return 2,
    };

    let diff3 = match make_3way_diff(&thread0, &thread1) {
        Some(d) => d,
        None => {
            let msg = tr!(
                ctx,
                "command.diff3.error.screwup",
                "internal error: screwup in format of diff blocks"
            );
            fatal(io, &msg);
            return 2;
        }
    };

    let mut out: Vec<u8> = Vec::new();
    let conflicts_found = if s.edscript {
        output_diff3_edscript(&s, &mut out, &diff3, &mapping, &rev_mapping, &tag_strings)
    } else if s.merge {
        let input = if files[rev_mapping[FILE0]] == "-" {
            stdin_bytes.clone().unwrap_or_default()
        } else {
            match std::fs::read(fs_win::api_path(ctx, &files[rev_mapping[FILE0]])) {
                Ok(v) => v,
                Err(e) => {
                    fatal(
                        io,
                        &format!("{}: {}", files[rev_mapping[FILE0]], fsutil::reason(&e)),
                    );
                    return 2;
                }
            }
        };
        match output_diff3_merge(
            &s,
            &input,
            &mut out,
            &diff3,
            &mapping,
            &rev_mapping,
            &tag_strings,
        ) {
            Ok(c) => c,
            Err(()) => {
                let _ = io.stdout.write_all(&out);
                let msg = tr!(ctx, "command.diff3.error.input_shrank", "input file shrank");
                fatal(io, &msg);
                return 2;
            }
        }
    } else {
        output_diff3(&s, ctx, &mut out, &diff3, &mapping, &rev_mapping);
        false
    };
    let _ = io.stdout.write_all(&out);
    u32::from(conflicts_found)
}

/// GNU `read_diff`: the normal-format diff of FILEA and FILEB.
fn read_diff(
    s: &Settings,
    filea: &str,
    fileb: &str,
    stdin_bytes: Option<&[u8]>,
    ctx: &Ctx,
    io: &mut Io,
) -> Result<Vec<u8>, Trouble> {
    let mut args: Vec<String> = Vec::new();
    if s.text {
        args.push("-a".into());
    }
    if s.strip_trailing_cr {
        args.push("--strip-trailing-cr".into());
    }
    args.push("--horizon-lines=100".into());
    args.push("---no-directory".into());
    args.push("--".into());
    args.push(filea.into());
    args.push(fileb.into());

    let needs_stdin = filea == "-" || fileb == "-";
    let program = s.diff_program.clone().unwrap_or_else(|| "diff".to_string());
    let (output, status) = match &s.diff_program {
        None => {
            let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
            let mut input = std::io::Cursor::new(if needs_stdin {
                stdin_bytes.unwrap_or_default().to_vec()
            } else {
                Vec::new()
            });
            let mut buf: Vec<u8> = Vec::new();
            let status = {
                let mut sub = Io::new(&mut input, &mut buf, &mut *io.stderr);
                crate::diff::diff_with_meta(&argv, &mut sub, ctx, &StdioMeta::pipe()).unwrap_or(2)
            };
            (buf, Some(status as i32))
        }
        Some(p) => {
            let data = needs_stdin.then(|| stdin_bytes.unwrap_or_default().to_vec());
            crate::sdiff::run_child(p, &args, data, ctx, io)
        }
    };

    if output.last().is_some_and(|&b| b != b'\n') {
        let msg = tr!(
            ctx,
            "command.diff3.error.incomplete_last_line",
            "invalid diff format; incomplete last line"
        );
        return Err(fatal(io, &msg));
    }
    match status {
        Some(code) if code < 2 => Ok(output),
        other => {
            let msg = match other {
                Some(126) => tr!(
                    ctx,
                    "command.diff3.error.subsidiary_not_invoked",
                    "subsidiary program '{program}' could not be invoked",
                    program = program
                ),
                Some(127) => tr!(
                    ctx,
                    "command.diff3.error.subsidiary_not_found",
                    "subsidiary program '{program}' not found",
                    program = program
                ),
                Some(code) => tr!(
                    ctx,
                    "command.diff3.error.subsidiary_failed_status",
                    "subsidiary program '{program}' failed (exit status {status})",
                    program = program,
                    status = code
                ),
                None => tr!(
                    ctx,
                    "command.diff3.error.subsidiary_failed",
                    "subsidiary program '{program}' failed",
                    program = program
                ),
            };
            Err(fatal(io, &msg))
        }
    }
}

fn skipwhite(b: &[u8], mut p: usize) -> usize {
    while p < b.len() && (b[p] == b' ' || b[p] == b'\t') {
        p += 1;
    }
    p
}

fn readnum(b: &[u8], mut p: usize) -> Option<(i64, usize)> {
    if p >= b.len() || !b[p].is_ascii_digit() {
        return None;
    }
    let mut num: i64 = 0;
    while p < b.len() && b[p].is_ascii_digit() {
        num = num.wrapping_mul(10).wrapping_add(i64::from(b[p] - b'0'));
        p += 1;
    }
    Some((num, p))
}

/// GNU `process_diff_control`: parse `A[,B]{a,c,d}C[,D]` at `p`.
/// Returns the type, the ranges and the position after the control.
fn process_diff_control(b: &[u8], p: usize) -> Option<(DiffType, [[i64; 2]; 2], usize)> {
    let mut ranges = [[0i64; 2]; 2];
    let (n, mut s) = readnum(b, skipwhite(b, p))?;
    ranges[0][START] = n;
    s = skipwhite(b, s);
    if b.get(s) == Some(&b',') {
        let (n, ns) = readnum(b, s + 1)?;
        ranges[0][END] = n;
        s = ns;
    } else {
        ranges[0][END] = ranges[0][START];
    }
    s = skipwhite(b, s);
    let dt = match b.get(s) {
        Some(b'a') => DiffType::Add,
        Some(b'c') => DiffType::Change,
        Some(b'd') => DiffType::Delete,
        _ => return None,
    };
    s += 1;
    let (n, ns) = readnum(b, skipwhite(b, s))?;
    ranges[1][START] = n;
    s = skipwhite(b, ns);
    if b.get(s) == Some(&b',') {
        let (n, ns) = readnum(b, s + 1)?;
        ranges[1][END] = n;
        s = skipwhite(b, ns);
    } else {
        ranges[1][END] = ranges[1][START];
    }
    Some((dt, ranges, s))
}

/// GNU `scan_diff_line`: one `< ` / `> ` line, including its newline
/// unless a `\ No newline at end of file` marker follows (outside ed-script
/// mode); in ed-script mode the marker is copied to stderr.
fn scan_diff_line<'b>(
    b: &'b [u8],
    p: usize,
    leading: u8,
    edscript: bool,
    io: &mut Io,
) -> Result<(&'b [u8], usize), Trouble> {
    if !(b.get(p) == Some(&leading) && b.get(p + 1) == Some(&b' ')) {
        return Err(fatal(
            io,
            "invalid diff format; incorrect leading line chars",
        ));
    }
    let start = p + 2;
    let mut q = start;
    while q < b.len() && b[q] != b'\n' {
        q += 1;
    }
    let mut end = (q + 1).min(b.len());
    let mut next = end;
    if next < b.len() && b[next] == b'\\' {
        let mut r = next + 1;
        while r < b.len() && b[r] != b'\n' {
            r += 1;
        }
        let r_end = (r + 1).min(b.len());
        if edscript {
            let _ = write!(io.stderr, "{PROG}:");
            let _ = io.stderr.write_all(&b[next + 1..r_end]);
        } else {
            end -= 1;
        }
        next = r_end;
    }
    Ok((&b[start..end], next))
}

/// GNU `process_diff`: parse normal-format diff output into blocks.
fn process_diff<'b>(
    b: &'b [u8],
    edscript: bool,
    io: &mut Io,
) -> Result<Vec<DiffBlock<'b>>, Trouble> {
    let mut blocks = Vec::new();
    let mut p = 0usize;
    while p < b.len() {
        let parsed = process_diff_control(b, p);
        let (dt, mut ranges, after) = match parsed {
            Some((dt, ranges, after)) if b.get(after) == Some(&b'\n') => (dt, ranges, after),
            other => {
                // Relay the rest of the offending line.
                let from = match other {
                    Some((_, _, after)) => after,
                    None => p,
                };
                let mut to = from;
                while to < b.len() && b[to] != b'\n' {
                    to += 1;
                }
                let _ = write!(io.stderr, "{PROG}: diff failed: ");
                let _ = io.stderr.write_all(&b[from..(to + 1).min(b.len())]);
                return Err(Trouble);
            }
        };
        p = after + 1;
        match dt {
            DiffType::Add => ranges[0][START] += 1,
            DiffType::Delete => ranges[1][START] += 1,
            DiffType::Change => {}
        }
        let mut block = DiffBlock {
            ranges,
            lines: [Vec::new(), Vec::new()],
        };
        if dt != DiffType::Add {
            let n = block.numlines(0);
            if n < 0 {
                return Err(fatal(
                    io,
                    "invalid diff format; incorrect leading line chars",
                ));
            }
            for _ in 0..n {
                let (line, next) = scan_diff_line(b, p, b'<', edscript, io)?;
                block.lines[0].push(line);
                p = next;
            }
        }
        if dt == DiffType::Change {
            if !b[p.min(b.len())..].starts_with(b"---\n") {
                return Err(fatal(io, "invalid diff format; invalid change separator"));
            }
            p += 4;
        }
        if dt != DiffType::Delete {
            let n = block.numlines(1);
            if n < 0 {
                return Err(fatal(
                    io,
                    "invalid diff format; incorrect leading line chars",
                ));
            }
            for _ in 0..n {
                let (line, next) = scan_diff_line(b, p, b'>', edscript, io)?;
                block.lines[1].push(line);
                p = next;
            }
        }
        blocks.push(block);
    }
    Ok(blocks)
}

/// GNU `copy_stringlist`: fill unset slots; a set slot must match.
fn copy_stringlist<'b>(from: &[&'b [u8]], to: &mut [Option<&'b [u8]>], offset: i64) -> bool {
    for (k, line) in from.iter().enumerate() {
        let idx = offset + k as i64;
        if idx < 0 || idx as usize >= to.len() {
            return false;
        }
        let slot = &mut to[idx as usize];
        match slot {
            Some(existing) => {
                if existing != line {
                    return false;
                }
            }
            None => *slot = Some(line),
        }
    }
    true
}

/// GNU `using_to_diff3_block`.
fn using_to_diff3_block<'b>(
    using: [&[DiffBlock<'b>]; 2],
    low_thread: usize,
    high_thread: usize,
    last: &[[i64; 2]; 3],
) -> Option<Diff3Block<'b>> {
    let lowc = using[low_thread].first()?.ranges[FC][START];
    let highc = using[high_thread].last()?.ranges[FC][END];

    let mut low = [0i64; 2];
    let mut high = [0i64; 2];
    for d in 0..2 {
        match (using[d].first(), using[d].last()) {
            (Some(first), Some(lastb)) => {
                low[d] = lowc - first.ranges[FC][START] + first.ranges[FO][START];
                high[d] = highc - lastb.ranges[FC][END] + lastb.ranges[FO][END];
            }
            _ => {
                low[d] = lowc - last[FILEC][END] + last[FILE0 + d][END];
                high[d] = highc - last[FILEC][END] + last[FILE0 + d][END];
            }
        }
    }

    let ranges = [[low[0], high[0]], [low[1], high[1]], [lowc, highc]];
    let size = |f: usize| (ranges[f][END] - ranges[f][START] + 1).max(0) as usize;
    let mut lines: [Vec<Option<&'b [u8]>>; 3] = [
        vec![None; size(0)],
        vec![None; size(1)],
        vec![None; size(2)],
    ];

    // The common file.
    for blocks in using {
        for ptr in blocks {
            if !copy_stringlist(
                &ptr.lines[FC],
                &mut lines[FILEC],
                ptr.ranges[FC][START] - lowc,
            ) {
                return None;
            }
        }
    }

    // The other files: identical to the common file between blocks.
    for d in 0..2 {
        let u = using[d];
        let (lo, hi) = (low[d], high[d]);
        let first_lo = u.first().map(|b| b.ranges[FO][START]).unwrap_or(hi + 1);
        let mut i: i64 = 0;
        while i + lo < first_lo {
            let v = *lines[FILEC].get(i as usize)?;
            *lines[FILE0 + d].get_mut(i as usize)? = v;
            i += 1;
        }
        for (k, ptr) in u.iter().enumerate() {
            if !copy_stringlist(
                &ptr.lines[FO],
                &mut lines[FILE0 + d],
                ptr.ranges[FO][START] - lo,
            ) {
                return None;
            }
            let mut linec = ptr.ranges[FC][END] + 1 - lowc;
            let next_lo = u.get(k + 1).map(|n| n.ranges[FO][START]).unwrap_or(hi + 1);
            let mut i = ptr.ranges[FO][END] + 1 - lo;
            while i < next_lo - lo {
                let v = *lines[FILEC].get(usize::try_from(linec).ok()?)?;
                *lines[FILE0 + d].get_mut(usize::try_from(i).ok()?)? = v;
                linec += 1;
                i += 1;
            }
        }
    }

    let correspond = if using[0].is_empty() {
        D3Type::Second
    } else if using[1].is_empty() {
        D3Type::First
    } else {
        let same = lines[FILE0].len() == lines[FILE1].len()
            && lines[FILE0]
                .iter()
                .zip(lines[FILE1].iter())
                .all(|(a, b)| a.is_some() && b.is_some() && a == b);
        if same {
            D3Type::Third
        } else {
            D3Type::All
        }
    };
    Some(Diff3Block {
        correspond,
        ranges,
        lines,
    })
}

/// GNU `make_3way_diff`: combine the two-way diffs against the common file.
fn make_3way_diff<'b>(
    thread0: &[DiffBlock<'b>],
    thread1: &[DiffBlock<'b>],
) -> Option<Vec<Diff3Block<'b>>> {
    let threads = [thread0, thread1];
    let mut current = [0usize, 0usize];
    let mut last = [[0i64; 2]; 3];
    let mut result = Vec::new();
    while current[0] < threads[0].len() || current[1] < threads[1].len() {
        let mut using: [(usize, usize); 2] = [(0, 0), (0, 0)];
        let base_water_thread = if current[0] >= threads[0].len() {
            1
        } else if current[1] >= threads[1].len() {
            0
        } else {
            usize::from(
                threads[0][current[0]].ranges[FC][START] > threads[1][current[1]].ranges[FC][START],
            )
        };
        let mut high_water_thread = base_water_thread;
        let mut high_water_mark =
            threads[high_water_thread][current[high_water_thread]].ranges[FC][END];
        using[high_water_thread] = (current[high_water_thread], current[high_water_thread] + 1);
        current[high_water_thread] += 1;

        let mut other_thread = high_water_thread ^ 1;
        while current[other_thread] < threads[other_thread].len()
            && threads[other_thread][current[other_thread]].ranges[FC][START] <= high_water_mark + 1
        {
            let idx = current[other_thread];
            if using[other_thread].0 == using[other_thread].1 {
                using[other_thread] = (idx, idx + 1);
            } else {
                using[other_thread].1 = idx + 1;
            }
            current[other_thread] += 1;
            let other_high = threads[other_thread][idx].ranges[FC][END];
            if high_water_mark < other_high {
                high_water_thread ^= 1;
                high_water_mark = other_high;
            }
            other_thread = high_water_thread ^ 1;
        }

        let slices = [
            &threads[0][using[0].0..using[0].1],
            &threads[1][using[1].0..using[1].1],
        ];
        let block = using_to_diff3_block(slices, base_water_thread, high_water_thread, &last)?;
        last = block.ranges;
        result.push(block);
    }
    Some(result)
}

/// GNU `output_diff3`: the default report.
fn output_diff3(
    s: &Settings,
    ctx: &Ctx,
    out: &mut Vec<u8>,
    diff: &[Diff3Block<'_>],
    mapping: &[usize; 3],
    rev_mapping: &[usize; 3],
) {
    const SKEW_INCREMENT: [usize; 3] = [2, 3, 1];
    let line_prefix: &[u8] = if s.initial_tab { b"\t" } else { b"  " };
    for ptr in diff {
        let (tag, dontprint, oddoneout) = match ptr.correspond {
            D3Type::All => (String::new(), 3usize, 3usize),
            c => {
                let odd = rev_mapping[c.index()];
                (
                    ((b'1' + odd as u8) as char).to_string(),
                    usize::from(odd == 0),
                    odd,
                )
            }
        };
        out.extend_from_slice(format!("===={tag}\n").as_bytes());
        let mut i = 0usize;
        while i < 3 {
            let realfile = mapping[i];
            let lowt = ptr.ranges[realfile][START];
            let hight = ptr.ranges[realfile][END];
            let header = match lowt - hight {
                1 => format!("{}:{}a\n", i + 1, lowt - 1),
                0 => format!("{}:{}c\n", i + 1, lowt),
                _ => format!("{}:{},{}c\n", i + 1, lowt, hight),
            };
            out.extend_from_slice(header.as_bytes());
            if i != dontprint && lowt <= hight {
                let count = (hight - lowt + 1) as usize;
                let mut last: &[u8] = &[];
                for line in 0..count {
                    out.extend_from_slice(line_prefix);
                    last = ptr.line(realfile, line);
                    out.extend_from_slice(last);
                }
                if last.last() != Some(&b'\n') {
                    let msg = tr!(ctx, "command.diff.no_newline", "No newline at end of file");
                    out.extend_from_slice(format!("\n\\ {msg}\n").as_bytes());
                }
            }
            i = if oddoneout == 1 {
                SKEW_INCREMENT[i]
            } else {
                i + 1
            };
        }
    }
}

/// GNU `dotlines`: lines of file FILENUM, doubling initial dots.
fn dotlines(out: &mut Vec<u8>, b: &Diff3Block<'_>, filenum: usize) -> bool {
    let mut leading_dot = false;
    for i in 0..b.numlines(filenum).max(0) as usize {
        let line = b.line(filenum, i);
        if line.first() == Some(&b'.') {
            leading_dot = true;
            out.push(b'.');
        }
        out.extend_from_slice(line);
    }
    leading_dot
}

/// GNU `undotlines`.
fn undotlines(out: &mut Vec<u8>, leading_dot: bool, start: i64, num: i64) {
    out.extend_from_slice(b".\n");
    if leading_dot {
        if num == 1 {
            out.extend_from_slice(format!("{start}s/^\\.//\n").as_bytes());
        } else {
            out.extend_from_slice(format!("{start},{}s/^\\.//\n", start + num - 1).as_bytes());
        }
    }
}

/// The block type as numbered by the argument list.
fn mapped_type(b: &Diff3Block<'_>, rev_mapping: &[usize; 3]) -> D3Type {
    match b.correspond {
        D3Type::All => D3Type::All,
        c => D3Type::from_index(rev_mapping[c.index()]),
    }
}

/// GNU `output_diff3_edscript`.
fn output_diff3_edscript(
    s: &Settings,
    out: &mut Vec<u8>,
    diff: &[Diff3Block<'_>],
    mapping: &[usize; 3],
    rev_mapping: &[usize; 3],
    names: &[String; 3],
) -> bool {
    let mut conflicts_found = false;
    for b in diff.iter().rev() {
        let kind = mapped_type(b, rev_mapping);
        let conflict = match kind {
            D3Type::Second => {
                if !s.show_2nd {
                    continue;
                }
                true
            }
            D3Type::Third => {
                if s.overlap_only {
                    continue;
                }
                false
            }
            D3Type::All => {
                if s.simple_only {
                    continue;
                }
                s.flagging
            }
            D3Type::First => continue,
        };
        let low0 = b.ranges[mapping[FILE0]][START];
        let high0 = b.ranges[mapping[FILE0]][END];
        if conflict {
            conflicts_found = true;
            // Mark the end of the conflict.
            out.extend_from_slice(format!("{high0}a\n").as_bytes());
            let mut leading_dot = false;
            if kind == D3Type::All {
                if s.show_2nd {
                    out.extend_from_slice(format!("||||||| {}\n", names[1]).as_bytes());
                    leading_dot = dotlines(out, b, mapping[FILE1]);
                }
                out.extend_from_slice(b"=======\n");
                leading_dot |= dotlines(out, b, mapping[FILE2]);
            }
            out.extend_from_slice(format!(">>>>>>> {}\n", names[2]).as_bytes());
            undotlines(
                out,
                leading_dot,
                high0 + 2,
                b.numlines(mapping[FILE1]) + b.numlines(mapping[FILE2]) + 1,
            );
            // Mark the start of the conflict.
            let first = if kind == D3Type::All {
                &names[0]
            } else {
                &names[1]
            };
            out.extend_from_slice(format!("{}a\n<<<<<<< {first}\n", low0 - 1).as_bytes());
            let mut leading_dot = false;
            if kind == D3Type::Second {
                leading_dot = dotlines(out, b, mapping[FILE1]);
                out.extend_from_slice(b"=======\n");
            }
            undotlines(out, leading_dot, low0 + 1, b.numlines(mapping[FILE1]));
        } else if b.numlines(mapping[FILE2]) == 0 {
            if low0 == high0 {
                out.extend_from_slice(format!("{low0}d\n").as_bytes());
            } else {
                out.extend_from_slice(format!("{low0},{high0}d\n").as_bytes());
            }
        } else {
            match high0 - low0 {
                -1 => out.extend_from_slice(format!("{high0}a\n").as_bytes()),
                0 => out.extend_from_slice(format!("{high0}c\n").as_bytes()),
                _ => out.extend_from_slice(format!("{low0},{high0}c\n").as_bytes()),
            }
            let leading_dot = dotlines(out, b, mapping[FILE2]);
            undotlines(out, leading_dot, low0, b.numlines(mapping[FILE2]));
        }
    }
    if s.finalwrite {
        out.extend_from_slice(b"w\nq\n");
    }
    conflicts_found
}

/// GNU `output_diff3_merge`: the merged file, copying unchanged regions
/// from FILE0's bytes. `Err` is "input file shrank".
fn output_diff3_merge(
    s: &Settings,
    input: &[u8],
    out: &mut Vec<u8>,
    diff: &[Diff3Block<'_>],
    mapping: &[usize; 3],
    rev_mapping: &[usize; 3],
    names: &[String; 3],
) -> Result<bool, ()> {
    let mut conflicts_found = false;
    let mut pos = 0usize;
    let mut linesread: i64 = 0;
    for (bi, b) in diff.iter().enumerate() {
        let kind = mapped_type(b, rev_mapping);
        let mut format_2nd = "<<<<<<< ";
        let conflict = match kind {
            D3Type::Second => {
                if !s.show_2nd {
                    continue;
                }
                true
            }
            D3Type::Third => {
                if s.overlap_only {
                    continue;
                }
                false
            }
            D3Type::All => {
                if s.simple_only {
                    continue;
                }
                format_2nd = "||||||| ";
                s.flagging
            }
            D3Type::First => continue,
        };

        // Copy the lines of file 0 before this block.
        let mut i = b.ranges[FILE0][START] - linesread - 1;
        linesread += i;
        while i > 0 {
            i -= 1;
            loop {
                let Some(&c) = input.get(pos) else {
                    return Err(());
                };
                pos += 1;
                out.push(c);
                if c == b'\n' {
                    break;
                }
            }
        }

        if conflict {
            conflicts_found = true;
            if kind == D3Type::All {
                out.extend_from_slice(format!("<<<<<<< {}\n", names[0]).as_bytes());
                for i in 0..b.numlines(mapping[FILE0]).max(0) as usize {
                    out.extend_from_slice(b.line(mapping[FILE0], i));
                }
            }
            if s.show_2nd {
                out.extend_from_slice(format!("{format_2nd}{}\n", names[1]).as_bytes());
                for i in 0..b.numlines(mapping[FILE1]).max(0) as usize {
                    out.extend_from_slice(b.line(mapping[FILE1], i));
                }
            }
            out.extend_from_slice(b"=======\n");
        }

        for i in 0..b.numlines(mapping[FILE2]).max(0) as usize {
            out.extend_from_slice(b.line(mapping[FILE2], i));
        }

        if conflict {
            out.extend_from_slice(format!(">>>>>>> {}\n", names[2]).as_bytes());
        }

        // Skip the lines of file 0 the block replaced.
        let mut i = b.numlines(FILE0);
        linesread += i;
        while i > 0 {
            i -= 1;
            loop {
                match input.get(pos) {
                    None => {
                        if i != 0 || bi + 1 < diff.len() {
                            return Err(());
                        }
                        return Ok(conflicts_found);
                    }
                    Some(&c) => {
                        pos += 1;
                        if c == b'\n' {
                            break;
                        }
                    }
                }
            }
        }
    }
    // The rest of the common file.
    out.extend_from_slice(&input[pos.min(input.len())..]);
    Ok(conflicts_found)
}

#[cfg(test)]
mod tests {
    use super::diff3_cmd;
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = diff3_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn default_report_and_merge_clean() {
        let sc = ScratchCtx::new("diff3_clean");
        fs::write(sc.path("mine"), b"a\nb_mine\nmid\nc\n").unwrap();
        fs::write(sc.path("old"), b"a\nb\nmid\nc\n").unwrap();
        fs::write(sc.path("yours"), b"a\nb\nmid\nc_yours\n").unwrap();

        let (rc, out, err) = run(&sc, &["mine", "old", "yours"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "====1\n1:2c\n  b_mine\n2:2c\n3:2c\n  b\n====3\n1:4c\n2:4c\n  c\n3:4c\n  c_yours\n"
        );

        let (rc_m, out_m, err_m) = run(&sc, &["-m", "mine", "old", "yours"]);
        assert_eq!(rc_m, 0, "err={err_m}");
        assert_eq!(out_m, "a\nb_mine\nmid\nc_yours\n");
    }

    #[test]
    fn merge_conflict_with_labels() {
        let sc = ScratchCtx::new("diff3_conflict");
        fs::write(sc.path("mine"), b"x\nmine\nz\n").unwrap();
        fs::write(sc.path("old"), b"x\nbase\nz\n").unwrap();
        fs::write(sc.path("yours"), b"x\nyours\nz\n").unwrap();
        let (rc, out, err) = run(
            &sc,
            &[
                "-m", "-L", "M", "-L", "O", "-L", "Y", "mine", "old", "yours",
            ],
        );
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(
            out,
            "x\n<<<<<<< M\nmine\n||||||| O\nbase\n=======\nyours\n>>>>>>> Y\nz\n"
        );
    }

    #[test]
    fn incompatible_options_return_two() {
        let sc = ScratchCtx::new("diff3_incompat");
        let (rc, _, err) = run(&sc, &["-e", "-A", "a", "b", "c"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff3: incompatible options\ndiff3: Try 'diff3 --help' for more information.\n"
        );
    }

    /// #2000.1: a directory operand is reported through the subsidiary
    /// diff's own line, in file order, like GNU 3.10.
    #[test]
    fn directory_operand_reports_subsidiary_diff_line() {
        let sc = ScratchCtx::new("diff3_dir");
        fs::create_dir(sc.path("d1")).unwrap();
        fs::write(sc.path("f1"), b"a\nb\nc\n").unwrap();
        fs::write(sc.path("f2"), b"a\nB\nc\n").unwrap();
        fs::write(sc.path("f3"), b"a\nb\nC\n").unwrap();
        let (rc, out, err) = run(&sc, &["d1", "f2", "f3"]);
        assert_eq!(rc, 2);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "diff3: diff failed: File d1 is a directory while file f3 is a regular file\n"
        );
        let (rc, _, err) = run(&sc, &["f1", "f2", "d1"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff3: diff failed: File f2 is a regular file while file d1 is a directory\n"
        );
        let (rc, _, err) = run(&sc, &["-m", "d1", "f2", "f3"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff3: diff failed: File d1 is a directory while file f2 is a regular file\n"
        );
    }

    #[test]
    fn missing_file_is_subsidiary_failure() {
        let sc = ScratchCtx::new("diff3_missing");
        fs::write(sc.path("f1"), b"a\n").unwrap();
        fs::write(sc.path("f2"), b"a\n").unwrap();
        let (rc, _, err) = run(&sc, &["f1", "f2", "nonexist"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff: nonexist: No such file or directory\ndiff3: subsidiary program 'diff' failed (exit status 2)\n"
        );
    }

    #[test]
    fn binary_operand_and_text_flag() {
        let sc = ScratchCtx::new("diff3_bin");
        fs::write(sc.path("bin1"), b"x\0y\n").unwrap();
        fs::write(sc.path("bin2"), b"x\0z\n").unwrap();
        fs::write(sc.path("f1"), b"a\nb\nc\n").unwrap();
        let (rc, _, err) = run(&sc, &["bin1", "bin2", "f1"]);
        assert_eq!(rc, 2);
        assert_eq!(err, "diff3: diff failed: Binary files bin2 and f1 differ\n");
        let (rc, out, _) = run(&sc, &["-a", "bin1", "bin2", "f1"]);
        assert_eq!(rc, 0);
        assert_eq!(
            out.as_bytes(),
            b"====\n1:1c\n  x\0y\n2:1c\n  x\0z\n3:1,3c\n  a\n  b\n  c\n"
        );
    }

    #[test]
    fn missing_newline_markers() {
        let sc = ScratchCtx::new("diff3_nl");
        fs::write(sc.path("nn1"), b"a\nb").unwrap();
        fs::write(sc.path("f3"), b"a\nb\nc\n").unwrap();
        fs::write(sc.path("nn2"), b"a\nc").unwrap();
        let (rc, out, _) = run(&sc, &["nn1", "f3", "nn2"]);
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "====\n1:2c\n  b\n\\ No newline at end of file\n2:2,3c\n  b\n  c\n3:2c\n  c\n\\ No newline at end of file\n"
        );
        let (rc, out, _) = run(&sc, &["-m", "nn1", "f3", "nn2"]);
        assert_eq!(rc, 1);
        assert_eq!(
            out,
            "a\n<<<<<<< nn1\nb||||||| f3\nb\nc\n=======\nc>>>>>>> nn2\n"
        );
        let (rc, out, err) = run(&sc, &["-e", "nn1", "f3", "nn2"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "2c\nc\n.\n");
        assert_eq!(
            err,
            "diff3: No newline at end of file\ndiff3: No newline at end of file\n"
        );
    }

    #[test]
    fn version_names_diffutils_and_author() {
        let sc = ScratchCtx::new("diff3_ver");
        let (rc, out, _) = run(&sc, &["--version"]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("diff3 (GNU diffutils) 3.10\n"));
        assert!(out.ends_with("Written by Randy Smith.\n"));
    }

    #[test]
    fn operand_errors_use_last_argv() {
        let sc = ScratchCtx::new("diff3_ops");
        let (rc, _, err) = run(&sc, &["a", "b"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff3: missing operand after 'b'\ndiff3: Try 'diff3 --help' for more information.\n"
        );
    }
}
