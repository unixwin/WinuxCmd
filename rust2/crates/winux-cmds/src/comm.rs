//! `comm` — compare two sorted files line by line (GNU coreutils 9.4 semantics, #1488).
//!
//! Byte-oriented, explicit `Io`/`Ctx`, zero globals.

use std::ffi::OsString;
use std::io::{Read, Write};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use crate::messages;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('1'), long: "", takes_value: false },
    OptSpec { short: Some('2'), long: "", takes_value: false },
    OptSpec { short: Some('3'), long: "", takes_value: false },
    OptSpec { short: None, long: "check-order", takes_value: false },
    OptSpec { short: None, long: "nocheck-order", takes_value: false },
    OptSpec { short: Some('z'), long: "zero-terminated", takes_value: false },
    OptSpec { short: None, long: "output-delimiter", takes_value: true },
    OptSpec { short: None, long: "total", takes_value: false },
];

const COMM_HELP_BODY: &str = r#"Usage: comm [OPTION]... FILE1 FILE2
Compare sorted files FILE1 and FILE2 line by line.

When FILE1 or FILE2 (not both) is -, read standard input.

With no options, produce three-column output.  Column one contains
lines unique to FILE1, column two contains lines unique to FILE2,
and column three contains lines common to both files.

  -1                      suppress column 1 (lines unique to FILE1)
  -2                      suppress column 2 (lines unique to FILE2)
  -3                      suppress column 3 (lines that appear in both files)

      --check-order       check that the input is correctly sorted, even
                            if all input lines are pairable
      --nocheck-order     do not check that the input is correctly sorted
      --output-delimiter=STR  separate columns with STR
      --total             output a summary
  -z, --zero-terminated   line delimiter is NUL, not newline
      --help        display this help and exit
      --version     output version information and exit

"#;

#[derive(Copy, Clone, PartialEq, Eq)]
enum OrderCheck {
    Default,
    Enabled,
    Disabled,
}

fn split_records(data: &[u8], delim: u8) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for (i, &b) in data.iter().enumerate() {
        if b == delim {
            out.push(data[start..i].to_vec());
            start = i + 1;
        }
    }
    if start < data.len() {
        out.push(data[start..].to_vec());
    }
    out
}

fn read_records(operand: &str, delim: u8, io: &mut Io, ctx: &Ctx) -> Result<Vec<Vec<u8>>, String> {
    if operand == "-" {
        let mut buf = Vec::new();
        if let Err(e) = io.stdin.read_to_end(&mut buf) {
            return Err(format!("comm: -: {}", fsutil::reason(&e)));
        }
        return Ok(split_records(&buf, delim));
    }
    match fsutil::read_operand_all(ctx, operand) {
        Ok(buf) => Ok(split_records(&buf, delim)),
        Err(e) => Err(format!("comm: {operand}: {}", fsutil::reason(&e))),
    }
}

fn append_prefix(out: &mut Vec<u8>, s1: bool, s2: bool, delim: &[u8], col: u8) {
    if col >= 2 && !s1 {
        out.extend_from_slice(delim);
    }
    if col >= 3 && !s2 {
        out.extend_from_slice(delim);
    }
}

pub fn comm_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("comm", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    COMM_HELP_BODY,
                    gnuhelp::footer("comm", "comm invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("comm", "Richard M. Stallman and David MacKenzie")
                )?;
                0
            }
        });
    }

    let mut out_delim: Option<Vec<u8>> = None;
    for (k, v) in &p.values {
        if k == "output-delimiter" {
            let norm = if v.is_empty() {
                vec![0u8]
            } else {
                v.as_bytes().to_vec()
            };
            if let Some(ref prev) = out_delim {
                if *prev != norm {
                    writeln!(io.stderr, "comm: multiple output delimiters specified")?;
                    return Ok(1);
                }
            }
            out_delim = Some(norm);
        }
    }
    let output_delimiter = out_delim.unwrap_or_else(|| b"\t".to_vec());

    let s1 = p.has("1");
    let s2 = p.has("2");
    let s3 = p.has("3");
    let total = p.has("total");
    let zero_term = p.has("zero-terminated");
    let order_check = match p.flag_last(&["check-order", "nocheck-order"]) {
        Some("check-order") => OrderCheck::Enabled,
        Some("nocheck-order") => OrderCheck::Disabled,
        _ => OrderCheck::Default,
    };

    if p.positionals.is_empty() {
        let _ = usage_error(ctx, io, "comm", &messages::missing_operand(ctx));
        return Ok(1);
    }
    if p.positionals.len() == 1 {
        let last = p.positionals[0].to_string_lossy();
        let _ = usage_error(ctx, io, "comm", &messages::missing_after(ctx, &last));
        return Ok(1);
    }
    if p.positionals.len() > 2 {
        let extra = p.positionals[2].to_string_lossy();
        let _ = usage_error(ctx, io, "comm", &messages::extra_operand(ctx, &extra));
        return Ok(1);
    }

    let file1 = p.positionals[0].to_string_lossy().into_owned();
    let file2 = p.positionals[1].to_string_lossy().into_owned();
    let rec_delim = if zero_term { b'\0' } else { b'\n' };

    let check_enabled = order_check == OrderCheck::Enabled;
    let check_disabled = order_check == OrderCheck::Disabled;

    if file1 == "-" && file2 == "-" {
        let shared = match read_records("-", rec_delim, io, ctx) {
            Ok(v) => v,
            Err(e) => {
                writeln!(io.stderr, "{e}")?;
                return Ok(1);
            }
        };
        let mut next = 0usize;
        let mut pull = |prev: &mut Option<Vec<u8>>, cur: &mut Option<Vec<u8>>| {
            *prev = cur.take();
            if next < shared.len() {
                *cur = Some(shared[next].clone());
                next += 1;
            }
        };
        let (mut p1, mut c1) = (None, None);
        let (mut p2, mut c2) = (None, None);
        pull(&mut p1, &mut c1);
        pull(&mut p2, &mut c2);

        let mut seen_unpairable = false;
        let mut issued = [false, false];
        let mut disorder = [false, false];

        while c1.is_some() || c2.is_some() {
            let cmp = match (&c1, &c2) {
                (None, _) => std::cmp::Ordering::Greater,
                (_, None) => std::cmp::Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            };
            let mut line_out = Vec::new();
            match cmp {
                std::cmp::Ordering::Equal => {
                    if !s3 {
                        append_prefix(&mut line_out, s1, s2, &output_delimiter, 3);
                        line_out.extend_from_slice(c1.as_ref().unwrap());
                        line_out.push(rec_delim);
                        io.stdout.write_all(&line_out)?;
                    }
                }
                std::cmp::Ordering::Less => {
                    seen_unpairable = true;
                    if !s1 {
                        line_out.extend_from_slice(c1.as_ref().unwrap());
                        line_out.push(rec_delim);
                        io.stdout.write_all(&line_out)?;
                    }
                }
                std::cmp::Ordering::Greater => {
                    seen_unpairable = true;
                    if !s2 {
                        append_prefix(&mut line_out, s1, s2, &output_delimiter, 2);
                        line_out.extend_from_slice(c2.as_ref().unwrap());
                        line_out.push(rec_delim);
                        io.stdout.write_all(&line_out)?;
                    }
                }
            }
            if cmp != std::cmp::Ordering::Greater {
                pull(&mut p1, &mut c1);
                if let (Some(pr), Some(cu)) = (&p1, &c1) {
                    if pr > cu {
                        disorder[0] = true;
                        if !check_disabled && !issued[0] && (check_enabled || seen_unpairable) {
                            issued[0] = true;
                            writeln!(io.stderr, "comm: file 1 is not in sorted order")?;
                            if check_enabled {
                                return Ok(1);
                            }
                        }
                    }
                }
            }
            if cmp != std::cmp::Ordering::Less {
                pull(&mut p2, &mut c2);
                if let (Some(pr), Some(cu)) = (&p2, &c2) {
                    if pr > cu {
                        disorder[1] = true;
                        if !check_disabled && !issued[1] && (check_enabled || seen_unpairable) {
                            issued[1] = true;
                            writeln!(io.stderr, "comm: file 2 is not in sorted order")?;
                            if check_enabled {
                                return Ok(1);
                            }
                        }
                    }
                }
            }
        }
        if !check_disabled && !check_enabled && seen_unpairable {
            for w in 0..2 {
                if disorder[w] && !issued[w] {
                    writeln!(io.stderr, "comm: file {} is not in sorted order", w + 1)?;
                }
            }
        }
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.comm.error.bad_file_descriptor",
                "comm: -: Bad file descriptor"
            )
        )?;
        return Ok(1);
    }

    let lines1 = match read_records(&file1, rec_delim, io, ctx) {
        Ok(v) => v,
        Err(e) => {
            writeln!(io.stderr, "{e}")?;
            return Ok(1);
        }
    };
    let lines2 = match read_records(&file2, rec_delim, io, ctx) {
        Ok(v) => v,
        Err(e) => {
            writeln!(io.stderr, "{e}")?;
            return Ok(1);
        }
    };

    let mut i = 0usize;
    let mut j = 0usize;
    let mut c1 = 0usize;
    let mut c2 = 0usize;
    let mut c3 = 0usize;
    let mut seen_unpairable = false;
    let mut issued = [false, false];

    let check_order = |which: usize,
                       cur: usize,
                       lines: &[Vec<u8>],
                       seen_unpairable: bool,
                       issued: &mut [bool; 2],
                       io: &mut Io|
     -> bool {
        if !check_disabled
            && (check_enabled || seen_unpairable)
            && !issued[which - 1]
            && lines[cur - 1] > lines[cur]
        {
            issued[which - 1] = true;
            let _ = writeln!(io.stderr, "comm: file {which} is not in sorted order");
            return check_enabled;
        }
        false
    };

    while i < lines1.len() || j < lines2.len() {
        let cmp = if i >= lines1.len() {
            std::cmp::Ordering::Greater
        } else if j >= lines2.len() {
            std::cmp::Ordering::Less
        } else {
            lines1[i].cmp(&lines2[j])
        };

        let mut line_out = Vec::new();
        match cmp {
            std::cmp::Ordering::Equal => {
                c3 += 1;
                if !s3 {
                    append_prefix(&mut line_out, s1, s2, &output_delimiter, 3);
                    line_out.extend_from_slice(&lines1[i]);
                    line_out.push(rec_delim);
                    io.stdout.write_all(&line_out)?;
                }
            }
            std::cmp::Ordering::Less => {
                seen_unpairable = true;
                c1 += 1;
                if !s1 {
                    line_out.extend_from_slice(&lines1[i]);
                    line_out.push(rec_delim);
                    io.stdout.write_all(&line_out)?;
                }
            }
            std::cmp::Ordering::Greater => {
                seen_unpairable = true;
                c2 += 1;
                if !s2 {
                    append_prefix(&mut line_out, s1, s2, &output_delimiter, 2);
                    line_out.extend_from_slice(&lines2[j]);
                    line_out.push(rec_delim);
                    io.stdout.write_all(&line_out)?;
                }
            }
        }

        if cmp != std::cmp::Ordering::Greater {
            i += 1;
            let idx = if i < lines1.len() {
                Some(i)
            } else if lines1.len() >= 2 {
                Some(lines1.len() - 1)
            } else {
                None
            };
            if let Some(pos) = idx {
                if check_order(1, pos, &lines1, seen_unpairable, &mut issued, io) {
                    return Ok(1);
                }
            }
        }
        if cmp != std::cmp::Ordering::Less {
            j += 1;
            let idx = if j < lines2.len() {
                Some(j)
            } else if lines2.len() >= 2 {
                Some(lines2.len() - 1)
            } else {
                None
            };
            if let Some(pos) = idx {
                if check_order(2, pos, &lines2, seen_unpairable, &mut issued, io) {
                    return Ok(1);
                }
            }
        }
    }

    if total {
        let mut out = Vec::new();
        out.extend_from_slice(c1.to_string().as_bytes());
        out.extend_from_slice(&output_delimiter);
        out.extend_from_slice(c2.to_string().as_bytes());
        out.extend_from_slice(&output_delimiter);
        out.extend_from_slice(c3.to_string().as_bytes());
        out.extend_from_slice(&output_delimiter);
        out.extend_from_slice(b"total");
        out.push(rec_delim);
        io.stdout.write_all(&out)?;
    }

    if issued[0] || issued[1] {
        writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.comm.error.not_sorted",
                "comm: input is not in sorted order"
            )
        )?;
        return Ok(1);
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn three_column_and_total() {
        let sc = ScratchCtx::new("comm-test");
        std::fs::write(sc.path("a.txt"), b"a\nb\nc\n").unwrap();
        std::fs::write(sc.path("b.txt"), b"b\nd\n").unwrap();

        let mut io = MemIo::new("");
        let rc = comm_cmd(
            &[
                OsString::from("--total"),
                OsString::from("a.txt"),
                OsString::from("b.txt"),
            ],
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "a\n\t\tb\nc\n\td\n2\t1\t1\ttotal\n");
    }
}
