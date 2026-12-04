//! `comm` — GNU coreutils comm.c (9.4) semantics.

use std::ffi::OsString;
use std::io::Read as _;

use crate::argopt::{self, OptSpec};
use crate::fsutil::resolve;
use crate::gnuhelp;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('1'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('2'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('3'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "check-order",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "nocheck-order",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "zero-terminated",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "output-delimiter",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "total",
        takes_value: false,
    },
    argopt::H_REJECT_SPEC,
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

Note, comparisons honor the rules specified by 'LC_COLLATE'.

"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OrderCheckMode {
    Default,
    Enabled,
    Disabled,
}

struct Config {
    suppress_col1: bool,
    suppress_col2: bool,
    suppress_col3: bool,
    order_check: OrderCheckMode,
    total: bool,
    zero_terminated: bool,
    output_delimiter: Vec<u8>,
}

fn split_records(bytes: &[u8], delim: u8) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == delim {
            lines.push(bytes[start..i].to_vec());
            start = i + 1;
        }
    }
    if start < bytes.len() {
        lines.push(bytes[start..].to_vec());
    }
    lines
}

fn read_records(ctx: &Ctx, io: &mut Io, operand: &str, delim: u8) -> Result<Vec<Vec<u8>>, String> {
    if operand == "-" {
        let mut buf = Vec::new();
        io.stdin
            .read_to_end(&mut buf)
            .map_err(|e| format!("{operand}: {e}"))?;
        return Ok(split_records(&buf, delim));
    }
    let path = resolve(ctx, operand);
    if std::fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(format!("{operand}: Is a directory"));
    }
    match crate::fsutil::open_read_operand(ctx, operand) {
        Ok(mut file) => {
            let mut buf = Vec::new();
            file.read_to_end(&mut buf)
                .map_err(|_| "error reading from file".to_string())?;
            Ok(split_records(&buf, delim))
        }
        Err(e) => {
            let reason = crate::fsutil::gnu_open_reason(ctx, operand, &e, false);
            Err(format!("{operand}: {reason}"))
        }
    }
}

fn append_column_prefix(out: &mut Vec<u8>, cfg: &Config, column: usize) {
    if column >= 2 && !cfg.suppress_col1 {
        out.extend_from_slice(&cfg.output_delimiter);
    }
    if column >= 3 && !cfg.suppress_col2 {
        out.extend_from_slice(&cfg.output_delimiter);
    }
}

fn write_record(io: &mut Io, bytes: &[u8], delim: u8) -> std::io::Result<()> {
    io.stdout.write_all(bytes)?;
    io.stdout.write_all(&[delim])
}

fn report_disorder(ctx: &Ctx, io: &mut Io, file_number: usize) {
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.comm.error.file_not_sorted",
            "comm: file {n} is not in sorted order",
            n = file_number
        )
    );
}

fn run_both_stdin(ctx: &Ctx, io: &mut Io, cfg: &Config, shared: &[Vec<u8>]) -> CmdResult {
    let delim = if cfg.zero_terminated { b'\0' } else { b'\n' };
    let check_enabled = cfg.order_check == OrderCheckMode::Enabled;
    let check_disabled = cfg.order_check == OrderCheckMode::Disabled;
    let mut seen_unpairable = false;
    let mut issued_disorder = [false, false];
    let mut disorder_seen = [false, false];
    let mut next = 0usize;

    let pull = |next: &mut usize, prev: &mut Option<usize>, cur: &mut Option<usize>| {
        *prev = *cur;
        if *next < shared.len() {
            *cur = Some(*next);
            *next += 1;
        } else {
            *cur = None;
        }
    };

    let mut prev1 = None;
    let mut cur1 = None;
    let mut prev2 = None;
    let mut cur2 = None;
    pull(&mut next, &mut prev1, &mut cur1);
    pull(&mut next, &mut prev2, &mut cur2);

    while cur1.is_some() || cur2.is_some() {
        let cmp = match (cur1, cur2) {
            (None, _) => std::cmp::Ordering::Greater,
            (_, None) => std::cmp::Ordering::Less,
            (Some(i1), Some(i2)) => shared[i1].cmp(&shared[i2]),
        };

        match cmp {
            std::cmp::Ordering::Equal => {
                if !cfg.suppress_col3 {
                    let mut out = Vec::new();
                    append_column_prefix(&mut out, cfg, 3);
                    out.extend_from_slice(&shared[cur1.unwrap()]);
                    write_record(io, &out, delim)?;
                }
            }
            std::cmp::Ordering::Less => {
                seen_unpairable = true;
                if !cfg.suppress_col1 {
                    write_record(io, &shared[cur1.unwrap()], delim)?;
                }
            }
            std::cmp::Ordering::Greater => {
                seen_unpairable = true;
                if !cfg.suppress_col2 {
                    let mut out = Vec::new();
                    append_column_prefix(&mut out, cfg, 2);
                    out.extend_from_slice(&shared[cur2.unwrap()]);
                    write_record(io, &out, delim)?;
                }
            }
        }

        if cmp != std::cmp::Ordering::Greater {
            pull(&mut next, &mut prev1, &mut cur1);
            if let (Some(p), Some(c)) = (prev1, cur1) {
                if shared[p] > shared[c] {
                    disorder_seen[0] = true;
                    if !check_disabled && !issued_disorder[0] {
                        if check_enabled {
                            issued_disorder[0] = true;
                            report_disorder(ctx, io, 1);
                            return Ok(1);
                        } else if seen_unpairable {
                            issued_disorder[0] = true;
                            report_disorder(ctx, io, 1);
                        }
                    }
                }
            }
        }
        if cmp != std::cmp::Ordering::Less {
            pull(&mut next, &mut prev2, &mut cur2);
            if let (Some(p), Some(c)) = (prev2, cur2) {
                if shared[p] > shared[c] {
                    disorder_seen[1] = true;
                    if !check_disabled && !issued_disorder[1] {
                        if check_enabled {
                            issued_disorder[1] = true;
                            report_disorder(ctx, io, 2);
                            return Ok(1);
                        } else if seen_unpairable {
                            issued_disorder[1] = true;
                            report_disorder(ctx, io, 2);
                        }
                    }
                }
            }
        }
    }

    if !check_disabled && !check_enabled && seen_unpairable {
        for (idx, seen) in disorder_seen.iter().enumerate() {
            if *seen && !issued_disorder[idx] {
                issued_disorder[idx] = true;
                report_disorder(ctx, io, idx + 1);
            }
        }
    }

    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.comm.error.bad_file_descriptor",
            "comm: -: Bad file descriptor"
        )
    );
    Ok(1)
}

pub fn comm_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("comm", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(status) = argopt::rejected_short_h(ctx, io, "comm", &p, 1) {
        return Ok(status);
    }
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

    let mut output_delimiter: Option<Vec<u8>> = None;
    for (k, v) in &p.values {
        if k != "output-delimiter" {
            continue;
        }
        let normalized = if v.is_empty() {
            vec![0u8]
        } else {
            v.as_bytes().to_vec()
        };
        if let Some(prev) = &output_delimiter {
            if prev != &normalized {
                let _ = writeln!(
                    io.stderr,
                    "comm: {}",
                    tr!(
                        ctx,
                        "command.comm.error.multiple_output_delimiters",
                        "multiple output delimiters specified"
                    )
                );
                return Ok(1);
            }
        }
        output_delimiter = Some(normalized);
    }

    let order_check = match p.flag_last(&["check-order", "nocheck-order"]) {
        Some("check-order") => OrderCheckMode::Enabled,
        Some("nocheck-order") => OrderCheckMode::Disabled,
        _ => OrderCheckMode::Default,
    };

    let cfg = Config {
        suppress_col1: p.has("1"),
        suppress_col2: p.has("2"),
        suppress_col3: p.has("3"),
        order_check,
        total: p.has("total"),
        zero_terminated: p.has("zero-terminated"),
        output_delimiter: output_delimiter.unwrap_or_else(|| vec![b'\t']),
    };

    if p.positionals.is_empty() {
        let _ = usage_error(ctx, io, "comm", &crate::messages::missing_operand(ctx));
        return Ok(1);
    }
    if p.positionals.len() < 2 {
        let last = p.positionals.last().unwrap().to_string_lossy().into_owned();
        let _ = usage_error(ctx, io, "comm", &crate::messages::missing_after(ctx, &last));
        return Ok(1);
    }
    if p.positionals.len() > 2 {
        let extra = p.positionals[2].to_string_lossy().into_owned();
        let _ = usage_error(ctx, io, "comm", &crate::messages::extra_operand(ctx, &extra));
        return Ok(1);
    }

    let file1 = p.positionals[0].to_string_lossy().into_owned();
    let file2 = p.positionals[1].to_string_lossy().into_owned();
    let delim = if cfg.zero_terminated { b'\0' } else { b'\n' };

    if file1 == "-" && file2 == "-" {
        let shared = match read_records(ctx, io, "-", delim) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(io.stderr, "comm: {e}");
                return Ok(1);
            }
        };
        return run_both_stdin(ctx, io, &cfg, &shared);
    }

    let lines1 = match read_records(ctx, io, &file1, delim) {
        Ok(v) => v,
        Err(e) => {
            let _ = writeln!(io.stderr, "comm: {e}");
            return Ok(1);
        }
    };
    let lines2 = match read_records(ctx, io, &file2, delim) {
        Ok(v) => v,
        Err(e) => {
            let _ = writeln!(io.stderr, "comm: {e}");
            return Ok(1);
        }
    };

    let n1 = lines1.len();
    let n2 = lines2.len();
    let check_enabled = cfg.order_check == OrderCheckMode::Enabled;
    let check_disabled = cfg.order_check == OrderCheckMode::Disabled;
    let mut seen_unpairable = false;
    let mut issued_disorder = [false, false];

    let check_order = |which: usize,
                       current: usize,
                       lines: &[Vec<u8>],
                       seen_unpairable: bool,
                       issued_disorder: &mut [bool; 2],
                       io: &mut Io|
     -> bool {
        if !check_disabled
            && (check_enabled || seen_unpairable)
            && !issued_disorder[which - 1]
            && lines[current - 1] > lines[current]
        {
            issued_disorder[which - 1] = true;
            report_disorder(ctx, io, which);
            return check_enabled;
        }
        false
    };

    let mut i = 0usize;
    let mut j = 0usize;
    let mut count_col1 = 0usize;
    let mut count_col2 = 0usize;
    let mut count_col3 = 0usize;

    while i < n1 || j < n2 {
        let cmp = if i >= n1 {
            std::cmp::Ordering::Greater
        } else if j >= n2 {
            std::cmp::Ordering::Less
        } else {
            lines1[i].cmp(&lines2[j])
        };

        match cmp {
            std::cmp::Ordering::Equal => {
                count_col3 += 1;
                if !cfg.suppress_col3 {
                    let mut out = Vec::new();
                    append_column_prefix(&mut out, &cfg, 3);
                    out.extend_from_slice(&lines1[i]);
                    write_record(io, &out, delim)?;
                }
            }
            std::cmp::Ordering::Less => {
                seen_unpairable = true;
                count_col1 += 1;
                if !cfg.suppress_col1 {
                    write_record(io, &lines1[i], delim)?;
                }
            }
            std::cmp::Ordering::Greater => {
                seen_unpairable = true;
                count_col2 += 1;
                if !cfg.suppress_col2 {
                    let mut out = Vec::new();
                    append_column_prefix(&mut out, &cfg, 2);
                    out.extend_from_slice(&lines2[j]);
                    write_record(io, &out, delim)?;
                }
            }
        }

        if cmp != std::cmp::Ordering::Greater {
            i += 1;
            if i < n1 {
                if check_order(1, i, &lines1, seen_unpairable, &mut issued_disorder, io) {
                    return Ok(1);
                }
            } else if n1 >= 2
                && check_order(1, n1 - 1, &lines1, seen_unpairable, &mut issued_disorder, io)
            {
                return Ok(1);
            }
        }
        if cmp != std::cmp::Ordering::Less {
            j += 1;
            if j < n2 {
                if check_order(2, j, &lines2, seen_unpairable, &mut issued_disorder, io) {
                    return Ok(1);
                }
            } else if n2 >= 2
                && check_order(2, n2 - 1, &lines2, seen_unpairable, &mut issued_disorder, io)
            {
                return Ok(1);
            }
        }
    }

    if cfg.total {
        let mut out = Vec::new();
        out.extend_from_slice(count_col1.to_string().as_bytes());
        out.extend_from_slice(&cfg.output_delimiter);
        out.extend_from_slice(count_col2.to_string().as_bytes());
        out.extend_from_slice(&cfg.output_delimiter);
        out.extend_from_slice(count_col3.to_string().as_bytes());
        out.extend_from_slice(&cfg.output_delimiter);
        out.extend_from_slice(b"total");
        write_record(io, &out, delim)?;
    }

    if issued_disorder[0] || issued_disorder[1] {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.comm.error.not_sorted",
                "comm: input is not in sorted order"
            )
        );
        return Ok(1);
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::io::Cursor;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &[u8]) -> (u32, Vec<u8>, String) {
        let mut io = MemIo {
            input: Cursor::new(stdin.to_vec()),
            output: Vec::new(),
            errout: Vec::new(),
        };
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = comm_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.output.clone(), io.err())
    }

    #[test]
    fn basic_and_suppress_columns() {
        let sc = ScratchCtx::new("comm-basic");
        std::fs::write(sc.path("a"), "apple\nbanana\ncherry\n").unwrap();
        std::fs::write(sc.path("b"), "banana\ndate\n").unwrap();
        let (r, out, err) = run_in(&sc, &["a", "b"], b"");
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "apple\n\t\tbanana\ncherry\n\tdate\n"
        );
        let (r, out, _) = run_in(&sc, &["-12", "a", "b"], b"");
        assert_eq!(r, 0);
        assert_eq!(String::from_utf8(out).unwrap(), "banana\n");
    }

    #[test]
    fn total_and_empty_output_delimiter() {
        let sc = ScratchCtx::new("comm-total");
        std::fs::write(sc.path("a"), "apple\nbanana\ncherry\n").unwrap();
        std::fs::write(sc.path("b"), "banana\ncherry\ndate\n").unwrap();
        let (r, out, _) = run_in(&sc, &["--total", "-123", "a", "b"], b"");
        assert_eq!(r, 0);
        assert_eq!(String::from_utf8(out).unwrap(), "1\t1\t2\ttotal\n");

        let (r, out, _) = run_in(&sc, &["--output-delimiter=", "a", "b"], b"");
        assert_eq!(r, 0);
        assert_eq!(out, b"apple\n\0\0banana\n\0\0cherry\n\0date\n");
    }

    #[test]
    fn order_check_modes() {
        let sc = ScratchCtx::new("comm-order");
        std::fs::write(sc.path("a"), "banana\napple\n").unwrap();
        std::fs::write(sc.path("b"), "carrot\n").unwrap();
        let (r, out, err) = run_in(&sc, &["a", "b"], b"");
        assert_eq!(r, 1);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "banana\napple\n\tcarrot\n"
        );
        assert!(err.contains("comm: file 1 is not in sorted order"));
        assert!(err.contains("comm: input is not in sorted order"));

        let (r, _, err) = run_in(&sc, &["--nocheck-order", "a", "b"], b"");
        assert_eq!(r, 0);
        assert!(err.is_empty());
    }
}
