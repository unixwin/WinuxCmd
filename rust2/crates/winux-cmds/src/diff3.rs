//! `diff3` — compare three files line by line (`#1488`).
//!
//! Ported from `src/commands/diff3.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs;
use std::io::Write;

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::childproc::{self, ChildResolve};
use crate::diff_engine as de;
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('A'), long: "show-all", takes_value: false },
    OptSpec { short: Some('a'), long: "text", takes_value: false },
    OptSpec { short: Some('e'), long: "ed", takes_value: false },
    OptSpec { short: Some('E'), long: "show-overlap", takes_value: false },
    OptSpec { short: Some('3'), long: "easy-only", takes_value: false },
    OptSpec { short: Some('x'), long: "overlap-only", takes_value: false },
    OptSpec { short: Some('X'), long: "", takes_value: false },
    OptSpec { short: Some('i'), long: "", takes_value: false },
    OptSpec { short: Some('m'), long: "merge", takes_value: false },
    OptSpec { short: None, long: "diff-program", takes_value: true },
    OptSpec { short: None, long: "strip-trailing-cr", takes_value: false },
    OptSpec { short: Some('T'), long: "initial-tab", takes_value: false },
    OptSpec { short: Some('L'), long: "label", takes_value: true },
    OptSpec { short: Some('v'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: diff3 [OPTION]... MYFILE OLDFILE YOURFILE
Compare three files line by line.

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
";

#[derive(Default, Clone)]
struct Diff2Block {
    fo_start: isize,
    fo_end: isize,
    fc_start: isize,
    fc_end: isize,
    fo_lines: Vec<String>,
    fc_lines: Vec<String>,
}

fn build_diff2_blocks(
    edits: &[de::Edit],
    other: &[String],
    common: &[String],
) -> Vec<Diff2Block> {
    let mut blocks = Vec::new();
    let mut k = 0usize;
    while k < edits.len() {
        if edits[k].kind == de::EditType::Keep {
            k += 1;
            continue;
        }
        let run_start = k;
        let mut block = Diff2Block::default();
        let mut have_fo = false;
        let mut have_fc = false;
        while k < edits.len() && edits[k].kind != de::EditType::Keep {
            if edits[k].kind == de::EditType::Del {
                if !have_fo {
                    block.fo_start = edits[k].line1_index as isize + 1;
                    have_fo = true;
                }
                block.fo_end = edits[k].line1_index as isize + 1;
                block.fo_lines.push(other[edits[k].line1_index].clone());
            } else {
                if !have_fc {
                    block.fc_start = edits[k].line2_index as isize + 1;
                    have_fc = true;
                }
                block.fc_end = edits[k].line2_index as isize + 1;
                block.fc_lines.push(common[edits[k].line2_index].clone());
            }
            k += 1;
        }
        if !have_fo {
            let anchor = edits[run_start].line1_index as isize;
            block.fo_start = anchor + 1;
            block.fo_end = anchor;
        }
        if !have_fc {
            let anchor = edits[run_start].line2_index as isize;
            block.fc_start = anchor + 1;
            block.fc_end = anchor;
        }
        blocks.push(block);
    }
    blocks
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Diff3Type {
    All,
    First,
    Second,
    Third,
}

struct Diff3Block {
    kind: Diff3Type,
    range: [[isize; 2]; 3],
    lines: [Vec<String>; 3],
}

const FILE0: usize = 0;
const FILE1: usize = 1;
const FILEC: usize = 2;

fn low_line(b: &Diff2Block, slot: usize) -> isize {
    if slot == 0 { b.fo_start } else { b.fc_start }
}

fn high_line(b: &Diff2Block, slot: usize) -> isize {
    if slot == 0 { b.fo_end } else { b.fc_end }
}

fn using_to_diff3_block(
    t0: &[Diff2Block],
    t1: &[Diff2Block],
    begin0: usize,
    end0: usize,
    begin1: usize,
    end1: usize,
    low_thread: usize,
    high_thread: usize,
    last_high: &[isize; 3],
) -> Diff3Block {
    let threads = [t0, t1];
    let begins = [begin0, begin1];
    let ends = [end0, end1];

    let lowc = low_line(&threads[low_thread][begins[low_thread]], 1);
    let highc = high_line(&threads[high_thread][ends[high_thread] - 1], 1);

    let mut low = [0isize; 2];
    let mut high = [0isize; 2];
    for d in 0..2 {
        if begins[d] < ends[d] {
            let first = &threads[d][begins[d]];
            let last = &threads[d][ends[d] - 1];
            low[d] = lowc - low_line(first, 1) + low_line(first, 0);
            high[d] = highc - high_line(last, 1) + high_line(last, 0);
        } else {
            low[d] = lowc - last_high[FILEC] + last_high[FILE0 + d];
            high[d] = highc - last_high[FILEC] + last_high[FILE0 + d];
        }
    }

    let mut range = [[0isize; 2]; 3];
    range[FILE0] = [low[0], high[0]];
    range[FILE1] = [low[1], high[1]];
    range[FILEC] = [lowc, highc];

    let mut lines: [Vec<String>; 3] = [
        vec![String::new(); (range[0][1] - range[0][0] + 1).max(0) as usize],
        vec![String::new(); (range[1][1] - range[1][0] + 1).max(0) as usize],
        vec![String::new(); (range[2][1] - range[2][0] + 1).max(0) as usize],
    ];

    for d in 0..2 {
        for b in &threads[d][begins[d]..ends[d]] {
            let mut offset = (b.fc_start - lowc) as usize;
            for line in &b.fc_lines {
                lines[FILEC][offset] = line.clone();
                offset += 1;
            }
        }
    }

    for d in 0..2 {
        let lo = low[d];
        let hi = high[d];
        let have_slice = begins[d] < ends[d];
        let fill_end = if have_slice {
            low_line(&threads[d][begins[d]], 0)
        } else {
            hi + 1
        };
        let mut i = 0isize;
        while i + lo < fill_end {
            lines[FILE0 + d][i as usize] = lines[FILEC][i as usize].clone();
            i += 1;
        }
        for idx in begins[d]..ends[d] {
            let b = &threads[d][idx];
            let mut offset = (b.fo_start - lo) as usize;
            for line in &b.fo_lines {
                lines[FILE0 + d][offset] = line.clone();
                offset += 1;
            }
            let gap_end = if idx + 1 < ends[d] {
                low_line(&threads[d][idx + 1], 0)
            } else {
                hi + 1
            };
            let mut linec = b.fc_end + 1 - lowc;
            let mut ii = b.fo_end + 1 - lo;
            while ii < gap_end - lo {
                lines[FILE0 + d][ii as usize] = lines[FILEC][linec as usize].clone();
                linec += 1;
                ii += 1;
            }
        }
    }

    let kind = if begins[0] >= ends[0] {
        Diff3Type::Second
    } else if begins[1] >= ends[1] {
        Diff3Type::First
    } else if lines[FILE0] == lines[FILE1] {
        Diff3Type::Third
    } else {
        Diff3Type::All
    };

    Diff3Block { kind, range, lines }
}

fn make_3way_diff(t0: &[Diff2Block], t1: &[Diff2Block]) -> Vec<Diff3Block> {
    let mut result = Vec::new();
    let mut current = [0usize, 0usize];
    let mut last_high = [0isize; 3];
    let threads = [t0, t1];

    while current[0] < t0.len() || current[1] < t1.len() {
        let mut begin = [0usize, 0usize];
        let mut end = [0usize, 0usize];

        let base_water_thread = if current[0] >= t0.len() {
            1
        } else if current[1] >= t1.len() {
            0
        } else if threads[0][current[0]].fc_start > threads[1][current[1]].fc_start {
            1
        } else {
            0
        };
        let mut high_water_thread = base_water_thread;
        let mut high_water_mark = threads[high_water_thread][current[high_water_thread]].fc_end;

        begin[high_water_thread] = current[high_water_thread];
        end[high_water_thread] = current[high_water_thread] + 1;
        current[high_water_thread] += 1;

        let mut other_thread = high_water_thread ^ 1;
        while current[other_thread] < threads[other_thread].len()
            && threads[other_thread][current[other_thread]].fc_start <= high_water_mark + 1
        {
            if end[other_thread] == 0 {
                begin[other_thread] = current[other_thread];
            }
            end[other_thread] = current[other_thread] + 1;
            current[other_thread] += 1;

            let other_high = threads[other_thread][end[other_thread] - 1].fc_end;
            if high_water_mark < other_high {
                high_water_thread ^= 1;
                high_water_mark = other_high;
            }
            other_thread = high_water_thread ^ 1;
        }

        let block = using_to_diff3_block(
            t0,
            t1,
            begin[0],
            end[0],
            begin[1],
            end[1],
            base_water_thread,
            high_water_thread,
            &last_high,
        );
        for slot in 0..3 {
            last_high[slot] = block.range[slot][1];
        }
        result.push(block);
    }
    result
}

struct Diff3Meta {
    ends_with_newline: [bool; 3],
    file_line_count: [usize; 3],
}

fn emit_block_line(
    block: &Diff3Block,
    slot: usize,
    index: usize,
    meta: &Diff3Meta,
    arg_file: usize,
    out: &mut String,
) {
    out.push_str(&block.lines[slot][index]);
    let is_file_final = block.range[slot][1] == meta.file_line_count[arg_file] as isize;
    if !meta.ends_with_newline[arg_file]
        && is_file_final
        && index + 1 == block.lines[slot].len()
    {
        return;
    }
    out.push('\n');
}

fn output_diff3(
    blocks: &[Diff3Block],
    mapping: &[usize; 3],
    rev_mapping: &[usize; 3],
    initial_tab: bool,
    meta: &Diff3Meta,
    out: &mut String,
) {
    const SKEW_INC: [usize; 3] = [2, 3, 1];
    let line_prefix = if initial_tab { "\t" } else { "  " };

    for block in blocks {
        let (oddoneout, tag) = match block.kind {
            Diff3Type::All => (3usize, String::new()),
            Diff3Type::First => {
                let o = rev_mapping[0];
                (o, ((b'1' + o as u8) as char).to_string())
            }
            Diff3Type::Second => {
                let o = rev_mapping[1];
                (o, ((b'1' + o as u8) as char).to_string())
            }
            Diff3Type::Third => {
                let o = rev_mapping[2];
                (o, ((b'1' + o as u8) as char).to_string())
            }
        };
        out.push_str("====");
        out.push_str(&tag);
        out.push('\n');

        let dont_print_slot = if block.kind == Diff3Type::All {
            3
        } else if oddoneout == 0 {
            1
        } else {
            0
        };

        let mut i = 0usize;
        while i < 3 {
            let realfile = mapping[i];
            let lowt = block.range[realfile][0];
            let hight = block.range[realfile][1];

            out.push_str(&format!("{}:", i + 1));
            if lowt - hight == 1 {
                out.push_str(&format!("{}a\n", lowt - 1));
            } else if lowt == hight {
                out.push_str(&format!("{lowt}c\n"));
            } else {
                out.push_str(&format!("{lowt},{hight}c\n"));
            }

            if i != dont_print_slot && lowt <= hight {
                let count = block.lines[realfile].len();
                for line in 0..count {
                    out.push_str(line_prefix);
                    out.push_str(&block.lines[realfile][line]);
                    let is_file_final = hight == meta.file_line_count[mapping[i]] as isize
                        && !meta.ends_with_newline[mapping[i]];
                    if !(is_file_final && line + 1 == count) {
                        out.push('\n');
                    } else {
                        out.push_str("\n\\ No newline at end of file\n");
                    }
                }
            }

            i = if oddoneout == 1 { SKEW_INC[i] } else { i + 1 };
        }
    }
}

fn dotlines(block: &Diff3Block, slot: usize, out: &mut String) -> bool {
    let mut leading_dot = false;
    for line in &block.lines[slot] {
        if line.starts_with('.') {
            leading_dot = true;
            out.push('.');
        }
        out.push_str(line);
        out.push('\n');
    }
    leading_dot
}

fn undotlines(leading_dot: bool, start: isize, num: isize, out: &mut String) {
    out.push_str(".\n");
    if leading_dot {
        if num == 1 {
            out.push_str(&format!("{start}s/^\\.//\n"));
        } else {
            out.push_str(&format!("{start},{}s/^\\.//\n", start + num - 1));
        }
    }
}

#[derive(Clone, Copy)]
struct RenderPolicy {
    show_2nd: bool,
    simple_only: bool,
    overlap_only: bool,
    flagging: bool,
}

fn classify_block(
    block: &Diff3Block,
    rev_mapping: &[usize; 3],
    policy: RenderPolicy,
) -> Option<(Diff3Type, bool)> {
    let kind = match block.kind {
        Diff3Type::All => Diff3Type::All,
        Diff3Type::First => match rev_mapping[0] {
            0 => Diff3Type::First,
            1 => Diff3Type::Second,
            _ => Diff3Type::Third,
        },
        Diff3Type::Second => match rev_mapping[1] {
            0 => Diff3Type::First,
            1 => Diff3Type::Second,
            _ => Diff3Type::Third,
        },
        Diff3Type::Third => match rev_mapping[2] {
            0 => Diff3Type::First,
            1 => Diff3Type::Second,
            _ => Diff3Type::Third,
        },
    };
    match kind {
        Diff3Type::Second => {
            if !policy.show_2nd {
                None
            } else {
                Some((kind, true))
            }
        }
        Diff3Type::Third => {
            if policy.overlap_only {
                None
            } else {
                Some((kind, false))
            }
        }
        Diff3Type::All => {
            if policy.simple_only {
                None
            } else {
                Some((kind, policy.flagging))
            }
        }
        Diff3Type::First => None,
    }
}

fn output_diff3_edscript(
    blocks: &[Diff3Block],
    mapping: &[usize; 3],
    rev_mapping: &[usize; 3],
    tags: &[String; 3],
    policy: RenderPolicy,
    final_write: bool,
    out: &mut String,
) -> bool {
    let mut conflicts_found = false;
    for block in blocks.iter().rev() {
        let Some((kind, conflict)) = classify_block(block, rev_mapping, policy) else {
            continue;
        };
        let low0 = block.range[mapping[0]][0];
        let high0 = block.range[mapping[0]][1];

        if conflict {
            conflicts_found = true;
            out.push_str(&format!("{high0}a\n"));
            let mut leading_dot = false;
            if kind == Diff3Type::All {
                if policy.show_2nd {
                    out.push_str(&format!("||||||| {}\n", tags[1]));
                    leading_dot = dotlines(block, mapping[1], out);
                }
                out.push_str("=======\n");
                leading_dot = dotlines(block, mapping[2], out) || leading_dot;
            }
            out.push_str(&format!(">>>>>>> {}\n", tags[2]));
            undotlines(
                leading_dot,
                high0 + 2,
                (block.lines[mapping[1]].len() + block.lines[mapping[2]].len() + 1) as isize,
                out,
            );

            let tag0 = if kind == Diff3Type::All { &tags[0] } else { &tags[1] };
            out.push_str(&format!("{}a\n<<<<<<< {tag0}\n", low0 - 1));
            let mut ld2 = false;
            if kind == Diff3Type::Second {
                ld2 = dotlines(block, mapping[1], out);
                out.push_str("=======\n");
            }
            undotlines(ld2, low0 + 1, block.lines[mapping[1]].len() as isize, out);
        } else if block.lines[mapping[2]].is_empty() {
            if low0 == high0 {
                out.push_str(&format!("{low0}d\n"));
            } else {
                out.push_str(&format!("{low0},{high0}d\n"));
            }
        } else {
            match high0 - low0 {
                -1 => out.push_str(&format!("{high0}a\n")),
                0 => out.push_str(&format!("{high0}c\n")),
                _ => out.push_str(&format!("{low0},{high0}c\n")),
            }
            let ld = dotlines(block, mapping[2], out);
            undotlines(ld, low0, block.lines[mapping[2]].len() as isize, out);
        }
    }
    if final_write {
        out.push_str("w\nq\n");
    }
    conflicts_found
}

fn output_diff3_merge(
    blocks: &[Diff3Block],
    mine_lines: &[String],
    mapping: &[usize; 3],
    rev_mapping: &[usize; 3],
    tags: &[String; 3],
    policy: RenderPolicy,
    meta: &Diff3Meta,
    out: &mut String,
) -> bool {
    let mut conflicts_found = false;
    let mut lines_read = 0usize;

    for block in blocks {
        let Some((kind, conflict)) = classify_block(block, rev_mapping, policy) else {
            continue;
        };
        let ahead = (block.range[0][0] - lines_read as isize - 1).max(0) as usize;
        for i in 0..ahead {
            let idx = lines_read + i;
            out.push_str(&mine_lines[idx]);
            let is_file_final = idx + 1 == mine_lines.len() && !meta.ends_with_newline[0];
            if !is_file_final {
                out.push('\n');
            }
        }
        lines_read += ahead;

        if conflict {
            conflicts_found = true;
            if kind == Diff3Type::All {
                out.push_str(&format!("<<<<<<< {}\n", tags[0]));
                for i in 0..block.lines[mapping[0]].len() {
                    emit_block_line(block, mapping[0], i, meta, 0, out);
                }
            }
            if policy.show_2nd {
                let mark = if kind == Diff3Type::All {
                    "||||||| "
                } else {
                    "<<<<<<< "
                };
                out.push_str(&format!("{mark}{}\n", tags[1]));
                for i in 0..block.lines[mapping[1]].len() {
                    emit_block_line(block, mapping[1], i, meta, rev_mapping[1], out);
                }
            }
            out.push_str("=======\n");
        }

        for i in 0..block.lines[mapping[2]].len() {
            emit_block_line(block, mapping[2], i, meta, rev_mapping[2], out);
        }

        if conflict {
            out.push_str(&format!(">>>>>>> {}\n", tags[2]));
        }

        lines_read += block.lines[0].len();
    }

    for idx in lines_read..mine_lines.len() {
        out.push_str(&mine_lines[idx]);
        let is_file_final = idx + 1 == mine_lines.len() && !meta.ends_with_newline[0];
        if !is_file_final {
            out.push('\n');
        }
    }
    conflicts_found
}

fn parse_normal_diff(text: &str) -> Result<Vec<Diff2Block>, ()> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    let read_num = |s: &str, p: &mut usize| -> Result<isize, ()> {
        let bytes = s.as_bytes();
        if *p >= bytes.len() || !bytes[*p].is_ascii_digit() {
            return Err(());
        }
        let mut val = 0isize;
        while *p < bytes.len() && bytes[*p].is_ascii_digit() {
            val = val * 10 + isize::from(bytes[*p] - b'0');
            *p += 1;
        }
        Ok(val)
    };

    while i < lines.len() {
        let header = lines[i];
        let mut p = 0usize;
        let a0 = read_num(header, &mut p)?;
        let a1 = if header.as_bytes().get(p) == Some(&b',') {
            p += 1;
            read_num(header, &mut p)?
        } else {
            a0
        };
        let cmd = *header.as_bytes().get(p).ok_or(())?;
        if !matches!(cmd, b'a' | b'c' | b'd') {
            return Err(());
        }
        p += 1;
        let b0 = read_num(header, &mut p)?;
        let b1 = if header.as_bytes().get(p) == Some(&b',') {
            p += 1;
            read_num(header, &mut p)?
        } else {
            b0
        };
        if p != header.len() {
            return Err(());
        }
        i += 1;

        let mut block = match cmd {
            b'a' => Diff2Block {
                fo_start: a0 + 1,
                fo_end: a0,
                fc_start: b0,
                fc_end: b1,
                ..Default::default()
            },
            b'd' => Diff2Block {
                fo_start: a0,
                fo_end: a1,
                fc_start: b0 + 1,
                fc_end: b0,
                ..Default::default()
            },
            _ => Diff2Block {
                fo_start: a0,
                fo_end: a1,
                fc_start: b0,
                fc_end: b1,
                ..Default::default()
            },
        };

        if cmd != b'a' {
            while i < lines.len() && lines[i].starts_with("< ") {
                block.fo_lines.push(lines[i][2..].to_string());
                i += 1;
            }
        }
        if cmd == b'c' {
            if i >= lines.len() || lines[i] != "---" {
                return Err(());
            }
            i += 1;
        }
        if cmd != b'd' {
            while i < lines.len() && lines[i].starts_with("> ") {
                block.fc_lines.push(lines[i][2..].to_string());
                i += 1;
            }
        }
        blocks.push(block);
    }
    Ok(blocks)
}

fn read_diff_via_program(
    program: &str,
    text_mode: bool,
    strip_cr: bool,
    filea: &str,
    fileb: &str,
    ctx: &Ctx,
    io: &mut Io,
) -> Option<Vec<Diff2Block>> {
    let mut args = Vec::new();
    if text_mode {
        args.push("-a".to_string());
    }
    if strip_cr {
        args.push("--strip-trailing-cr".to_string());
    }
    args.push("--horizon-lines=100".to_string());
    args.push("---no-directory".to_string());
    args.push("--".to_string());
    args.push(filea.to_string());
    args.push(fileb.to_string());

    let output = match childproc::resolve_child(program, ctx) {
        ChildResolve::Found(launch) => {
            let mut cmd = childproc::build_child_command(&launch, &args, ctx);
            match cmd.output() {
                Ok(out) => out,
                Err(_) => {
                    let _ = writeln!(io.stderr, "diff3: subsidiary program '{program}' not found");
                    return None;
                }
            }
        }
        _ => {
            let _ = writeln!(io.stderr, "diff3: subsidiary program '{program}' not found");
            return None;
        }
    };

    let code = output.status.code().unwrap_or(2);
    if code > 1 {
        let _ = writeln!(
            io.stderr,
            "diff3: subsidiary program '{program}' failed (exit status {code})"
        );
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    match parse_normal_diff(&text) {
        Ok(b) => Some(b),
        Err(()) => {
            let _ = writeln!(io.stderr, "diff3: diff failed: invalid diff output");
            None
        }
    }
}

fn try_help(io: &mut Io, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "diff3: {msg}");
    let _ = writeln!(io.stderr, "diff3: Try 'diff3 --help' for more information.");
    2
}

pub fn diff3_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("diff3", args, OPTS, io, ctx, 2) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::diffutils_version("diff3", "Randy Smith")
        );
        return Ok(0);
    }

    let mut incompat = 0u32;
    let mut show_2nd = false;
    let mut flagging = false;
    let mut simple_only = false;
    let mut overlap_only = false;

    if parsed.has("show-all") {
        show_2nd = true;
        flagging = true;
        incompat |= 1;
    }
    if parsed.has("overlap-only") {
        overlap_only = true;
        incompat |= 2;
    }
    if parsed.has("easy-only") {
        simple_only = true;
        incompat |= 4;
    }
    if parsed.has("X") {
        overlap_only = true;
        incompat |= 8;
    }
    if parsed.has("show-overlap") {
        flagging = true;
        incompat |= 16;
    }
    if parsed.has("ed") {
        incompat |= 32;
    }

    let final_write = parsed.has("i");
    let merge = parsed.has("merge");
    let text_mode = parsed.has("text");
    let strip_trailing_cr = parsed.has("strip-trailing-cr");
    let initial_tab = parsed.has("initial-tab");
    let diff_program = parsed.value_of("diff-program").unwrap_or("").to_string();

    let labels: Vec<String> = parsed
        .events
        .iter()
        .filter(|e| e.key == "label")
        .filter_map(|e| e.value.clone())
        .collect();
    if labels.len() > 3 {
        return Ok(try_help(io, "too many file label options"));
    }

    let edscript = incompat != 0 && !merge;
    if incompat == 0 && merge {
        show_2nd = true;
        flagging = true;
    }

    if incompat != 0 && !incompat.is_power_of_two() {
        return Ok(try_help(io, "incompatible options"));
    }
    if final_write && merge {
        return Ok(try_help(io, "incompatible options"));
    }
    if !labels.is_empty() && !flagging {
        return Ok(try_help(io, "incompatible options"));
    }

    let mut files = Vec::new();
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg);
    }

    if files.len() < 3 {
        let last = args
            .last()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_else(|| "diff3".to_string());
        return Ok(try_help(io, &format!("missing operand after '{last}'")));
    }
    if files.len() > 3 {
        return Ok(try_help(io, &format!("extra operand '{}'", files[3])));
    }

    let mut common = 2usize - usize::from(edscript || merge);
    if files[common] == "-" {
        common = 3 - common;
        if files[0] == "-" || files[common] == "-" {
            return Ok(try_help(io, "'-' specified for more than one input file"));
        }
    }
    let mapping = [0usize, 3 - common, common];
    let mut rev_mapping = [0usize; 3];
    for i in 0..3 {
        rev_mapping[mapping[i]] = i;
    }

    let tags: [String; 3] = [
        labels.first().cloned().unwrap_or_else(|| files[0].clone()),
        labels.get(1).cloned().unwrap_or_else(|| files[1].clone()),
        labels.get(2).cloned().unwrap_or_else(|| files[2].clone()),
    ];

    let check_pair = |filea: usize, fileb: usize, io: &mut Io| -> bool {
        let mut missing = false;
        for arg in [filea, fileb] {
            if de::operand_is_stdin(&files[arg]) {
                continue;
            }
            let resolved = fsutil::resolve(ctx, &files[arg]);
            if fs::metadata(&resolved).is_err() {
                let _ = writeln!(io.stderr, "diff: {}: No such file or directory", files[arg]);
                missing = true;
            }
        }
        if missing {
            let _ = writeln!(
                io.stderr,
                "diff3: subsidiary program 'diff' failed (exit status 2)"
            );
            return false;
        }
        let dir_a = !de::operand_is_stdin(&files[filea])
            && fs::metadata(fsutil::resolve(ctx, &files[filea]))
                .map(|m| m.is_dir())
                .unwrap_or(false);
        let dir_b = !de::operand_is_stdin(&files[fileb])
            && fs::metadata(fsutil::resolve(ctx, &files[fileb]))
                .map(|m| m.is_dir())
                .unwrap_or(false);
        if dir_a != dir_b {
            // GNU (#2000): the subsidiary diff runs with
            // ---no-directory and prints this line on its stdout;
            // diff3's parser rejects it and relays it as
            // `diff failed: <line>`. The line preserves pair order —
            // each side is described by its own type (the predecessor
            // transliteration always named the directory first and
            // could call the regular file "a directory").
            let _ = writeln!(
                io.stderr,
                "diff3: diff failed: File {} is {} while file {} is {}",
                files[filea],
                if dir_a { "a directory" } else { "a regular file" },
                files[fileb],
                if dir_b { "a directory" } else { "a regular file" },
            );
            return false;
        }
        true
    };

    if !check_pair(mapping[1], mapping[2], io) || !check_pair(mapping[0], mapping[2], io) {
        return Ok(2);
    }

    // Both pairs passed, so either no operand is a directory or all
    // three are (a both-directories pair diffs empty upstream, and
    // every operand appears in some pair). Three directories produce
    // an empty, successful result (#2000).
    let all_dirs = files.iter().all(|f| {
        !de::operand_is_stdin(f)
            && fs::metadata(fsutil::resolve(ctx, f))
                .map(|m| m.is_dir())
                .unwrap_or(false)
    });
    if all_dirs {
        return Ok(0);
    }

    let mut inputs = Vec::with_capacity(3);
    for f in &files {
        match de::read_file_lines_result(ctx, io, f) {
            Ok(fl) => inputs.push(fl),
            Err(e) => {
                let _ = writeln!(io.stderr, "diff: {e}");
                let _ = writeln!(
                    io.stderr,
                    "diff3: subsidiary program 'diff' failed (exit status 2)"
                );
                return Ok(2);
            }
        }
    }

    let file_texts: [Vec<String>; 3] = [
        if strip_trailing_cr {
            de::strip_trailing_cr_lines(&inputs[0].lines)
        } else {
            inputs[0].lines.clone()
        },
        if strip_trailing_cr {
            de::strip_trailing_cr_lines(&inputs[1].lines)
        } else {
            inputs[1].lines.clone()
        },
        if strip_trailing_cr {
            de::strip_trailing_cr_lines(&inputs[2].lines)
        } else {
            inputs[2].lines.clone()
        },
    ];

    let make_thread = |fa: usize, fb: usize, io: &mut Io| -> Option<Vec<Diff2Block>> {
        if !diff_program.is_empty() {
            return read_diff_via_program(
                &diff_program,
                text_mode,
                strip_trailing_cr,
                &files[fa],
                &files[fb],
                ctx,
                io,
            );
        }
        let mut mo = file_texts[fa].clone();
        let mut ms = file_texts[fb].clone();
        de::mark_incomplete_last_line(&mut mo, inputs[fa].ends_with_newline, false);
        de::mark_incomplete_last_line(&mut ms, inputs[fb].ends_with_newline, false);
        let edits = de::compute_diff(&mo, &ms);
        Some(build_diff2_blocks(&edits, &file_texts[fa], &file_texts[fb]))
    };

    let Some(thread1) = make_thread(mapping[1], mapping[2], io) else {
        return Ok(2);
    };
    let Some(thread0) = make_thread(mapping[0], mapping[2], io) else {
        return Ok(2);
    };

    let blocks = make_3way_diff(&thread0, &thread1);
    let meta = Diff3Meta {
        ends_with_newline: [
            inputs[0].ends_with_newline,
            inputs[1].ends_with_newline,
            inputs[2].ends_with_newline,
        ],
        file_line_count: [file_texts[0].len(), file_texts[1].len(), file_texts[2].len()],
    };
    let policy = RenderPolicy {
        show_2nd,
        simple_only,
        overlap_only,
        flagging,
    };

    let mut out = String::new();
    let rc = if edscript {
        let conflicts = output_diff3_edscript(
            &blocks,
            &mapping,
            &rev_mapping,
            &tags,
            policy,
            final_write,
            &mut out,
        );
        u32::from(conflicts)
    } else if merge {
        let conflicts = output_diff3_merge(
            &blocks,
            &inputs[0].lines,
            &mapping,
            &rev_mapping,
            &tags,
            policy,
            &meta,
            &mut out,
        );
        u32::from(conflicts)
    } else {
        output_diff3(&blocks, &mapping, &rev_mapping, initial_tab, &meta, &mut out);
        0
    };

    let _ = write!(io.stdout, "{out}");
    Ok(rc)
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
        assert!(out.contains("====1"), "out={out}");
        assert!(out.contains("====3"), "out={out}");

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
            &["-m", "-L", "M", "-L", "O", "-L", "Y", "mine", "old", "yours"],
        );
        assert_eq!(rc, 1, "err={err}");
        assert!(out.contains("<<<<<<< M\nmine\n||||||| O\nbase\n=======\nyours\n>>>>>>> Y\n"));
    }

    #[test]
    fn incompatible_options_return_two() {
        let sc = ScratchCtx::new("diff3_incompat");
        let (rc, _, err) = run(&sc, &["-e", "-A", "a", "b", "c"]);
        assert_eq!(rc, 2);
        assert!(err.contains("incompatible options"));
    }

    #[test]
    fn directory_operand_message_matches_gnu() {
        // #2000, GNU diffutils 3.10 (oracle-probed): a directory in
        // any position fails the first pair that contains it (pair
        // order: (older, yours), then (mine, yours)) with the
        // subsidiary's ---no-directory line relayed verbatim, rc 2.
        let sc = ScratchCtx::new("diff3_dir");
        fs::write(sc.path("mine"), b"x\n").unwrap();
        fs::write(sc.path("old"), b"x\n").unwrap();
        fs::write(sc.path("yours"), b"y\n").unwrap();
        fs::create_dir(sc.path("dirx")).unwrap();

        // Directory third: first pair is (old, dirx).
        let (rc, out, err) = run(&sc, &["mine", "old", "dirx"]);
        assert_eq!(rc, 2);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "diff3: diff failed: File old is a regular file while file dirx is a directory\n"
        );

        // Directory first: pair (old, yours) is clean, (dirx, yours)
        // fails with the directory named first.
        let (rc, _, err) = run(&sc, &["dirx", "old", "yours"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff3: diff failed: File dirx is a directory while file yours is a regular file\n"
        );

        // Directory second: first pair is (dirx, yours).
        let (rc, _, err) = run(&sc, &["mine", "dirx", "yours"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff3: diff failed: File dirx is a directory while file yours is a regular file\n"
        );
    }

    #[test]
    fn three_directories_are_an_empty_success() {
        // #2000: upstream diff on a both-directories pair (with
        // ---no-directory) yields an empty diff, so three directory
        // operands merge silently with rc 0.
        let sc = ScratchCtx::new("diff3_3dir");
        fs::create_dir(sc.path("d1")).unwrap();
        fs::create_dir(sc.path("d2")).unwrap();
        fs::create_dir(sc.path("d3")).unwrap();
        let (rc, out, err) = run(&sc, &["d1", "d2", "d3"]);
        assert_eq!(rc, 0, "err={err}");
        assert!(out.is_empty());
        assert!(err.is_empty());
    }
}
