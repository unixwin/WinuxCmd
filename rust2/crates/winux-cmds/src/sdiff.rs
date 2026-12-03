//! `sdiff` — side-by-side merge of file differences (#1488; GNU
//! diffutils 3.10 `src/sdiff.c`).
//!
//! GNU sdiff is a front end to `diff`, and so is this one:
//!
//! * Without `-o` it *is* `diff -y`: the options are translated exactly as
//!   GNU's `diffarg` sequence and the comparison runs through
//!   [`crate::diff::diff_with_meta`] in-process, or through the
//!   `--diff-program` child. Directory operands, binary files, `- -`,
//!   `-d`/`-H`, width/tab-size validation and every diagnostic are
//!   therefore diff's own (`diff: invalid width '0'`), like GNU.
//! * With `-o` it runs `diff --sdiff-merge-assist` the same way and drives
//!   the interactive merge from that output (GNU `interact`/`edit`), with
//!   one recorded divergence: end of input at the `%` prompt auto-merges
//!   the remaining hunks (left version, plus any right-only tail) instead
//!   of quitting (WinuxCmd #1127 P1).

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};

use winux_core::{i18n, tr, CmdResult, Ctx, Io, StdioMeta};

use crate::childproc::{self, ChildResolve};
use crate::gnu_getopt::{self as getopt, Getopt, HasArg, LongOpt, Next};
use crate::{fs_win, fsutil, glob};

const PROG: &str = "sdiff";

const HELP: &str = "\
Usage: sdiff [OPTION]... FILE1 FILE2
Side-by-side merge of differences between FILE1 and FILE2.

Mandatory arguments to long options are mandatory for short options too.
  -o, --output=FILE            operate interactively, sending output to FILE

  -i, --ignore-case            consider upper- and lower-case to be the same
  -E, --ignore-tab-expansion   ignore changes due to tab expansion
  -Z, --ignore-trailing-space  ignore white space at line end
  -b, --ignore-space-change    ignore changes in the amount of white space
  -W, --ignore-all-space       ignore all white space
  -B, --ignore-blank-lines     ignore changes whose lines are all blank
  -I, --ignore-matching-lines=RE  ignore changes all whose lines match RE
      --strip-trailing-cr      strip trailing carriage return on input
  -a, --text                   treat all files as text

  -w, --width=NUM              output at most NUM (default 130) print columns
  -l, --left-column            output only the left column of common lines
  -s, --suppress-common-lines  do not output common lines

  -t, --expand-tabs            expand tabs to spaces in output
      --tabsize=NUM            tab stops at every NUM (default 8) print columns

  -d, --minimal                try hard to find a smaller set of changes
  -H, --speed-large-files      assume large files, many scattered small changes
      --diff-program=PROGRAM   use PROGRAM to compare files

      --help                   display this help and exit
  -v, --version                output version information and exit

If a FILE is '-', read standard input.
Exit status is 0 if inputs are the same, 1 if different, 2 if trouble.

Report bugs to: bug-diffutils@gnu.org
GNU diffutils home page: <https://www.gnu.org/software/diffutils/>
General help using GNU software: <https://www.gnu.org/gethelp/>
";

const VERSION: &str = "\
sdiff (GNU diffutils) 3.10
Copyright (C) 2023 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Thomas Lord.
";

const INTERACT_HELP: &str = "\
ed:\tEdit then use both versions, each decorated with a header.
eb:\tEdit then use both versions.
el or e1:\tEdit then use the left version.
er or e2:\tEdit then use the right version.
e:\tDiscard both versions then edit a new one.
l or 1:\tUse the left version.
r or 2:\tUse the right version.
s:\tSilently include common lines.
v:\tVerbosely include common lines.
q:\tQuit.
";

const DIFF_PROGRAM_OPTION: u32 = 0x100;
const HELP_OPTION: u32 = 0x101;
const STRIP_TRAILING_CR_OPTION: u32 = 0x102;
const TABSIZE_OPTION: u32 = 0x103;

const SHORTOPTS: &str = "abBdEHiI:lo:stvw:WZ";

const fn lo(name: &'static str, has_arg: HasArg, val: u32) -> LongOpt {
    LongOpt { name, has_arg, val }
}

/// GNU sdiff.c `longopts`, in table order.
const LONGOPTS: &[LongOpt] = &[
    lo("diff-program", HasArg::Required, DIFF_PROGRAM_OPTION),
    lo("expand-tabs", HasArg::No, 't' as u32),
    lo("help", HasArg::No, HELP_OPTION),
    // -W and -w are swapped for historical reasons.
    lo("ignore-all-space", HasArg::No, 'W' as u32),
    lo("ignore-blank-lines", HasArg::No, 'B' as u32),
    lo("ignore-case", HasArg::No, 'i' as u32),
    lo("ignore-matching-lines", HasArg::Required, 'I' as u32),
    lo("ignore-space-change", HasArg::No, 'b' as u32),
    lo("ignore-tab-expansion", HasArg::No, 'E' as u32),
    lo("ignore-trailing-space", HasArg::No, 'Z' as u32),
    lo("left-column", HasArg::No, 'l' as u32),
    lo("minimal", HasArg::No, 'd' as u32),
    lo("output", HasArg::Required, 'o' as u32),
    lo("speed-large-files", HasArg::No, 'H' as u32),
    lo("strip-trailing-cr", HasArg::No, STRIP_TRAILING_CR_OPTION),
    lo("suppress-common-lines", HasArg::No, 's' as u32),
    lo("tabsize", HasArg::Required, TABSIZE_OPTION),
    lo("text", HasArg::No, 'a' as u32),
    lo("version", HasArg::No, 'v' as u32),
    lo("width", HasArg::Required, 'w' as u32),
];

fn try_help(ctx: &Ctx, io: &mut Io, reason: Option<&str>) -> u32 {
    getopt::try_help(ctx, io, PROG, reason)
}

/// GNU sdiff `fatal`/`perror_fatal`: `sdiff: MSG`, status 2.
fn fatal(io: &mut Io, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "{PROG}: {msg}");
    2
}

/// GNU `check_child_status` wording for a subsidiary program status.
fn child_status_message(ctx: &Ctx, program: &str, status: Option<i32>) -> String {
    match status {
        Some(126) => tr!(
            ctx,
            "command.sdiff.error.subsidiary_not_invoked",
            "subsidiary program '{program}' could not be invoked",
            program = program
        ),
        Some(127) => tr!(
            ctx,
            "command.sdiff.error.subsidiary_not_found",
            "subsidiary program '{program}' not found",
            program = program
        ),
        Some(code) => tr!(
            ctx,
            "command.sdiff.error.subsidiary_failed_status",
            "subsidiary program '{program}' failed (exit status {status})",
            program = program,
            status = code
        ),
        None => tr!(
            ctx,
            "command.sdiff.error.subsidiary_failed",
            "subsidiary program '{program}' failed",
            program = program
        ),
    }
}

/// Run a subsidiary program the way GNU's fork/exec does, relaying its
/// stderr. `stdin_data` is handed to the child when an operand is `-`.
/// Returns (stdout bytes, exit status: `None` for a signal-like end,
/// `Some(127)` / `Some(126)` when it cannot be started).
pub(crate) fn run_child(
    program: &str,
    args: &[String],
    stdin_data: Option<Vec<u8>>,
    ctx: &Ctx,
    io: &mut Io,
) -> (Vec<u8>, Option<i32>) {
    let launch = match childproc::resolve_child(program, ctx) {
        ChildResolve::Found(launch) => launch,
        ChildResolve::NotFound => return (Vec::new(), Some(127)),
        _ => return (Vec::new(), Some(126)),
    };
    let mut cmd = childproc::build_child_command(&launch, args, ctx);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd.stdin(if stdin_data.is_some() {
        std::process::Stdio::piped()
    } else {
        std::process::Stdio::null()
    });
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                126
            };
            return (Vec::new(), Some(code));
        }
    };
    let feeder = match (stdin_data, child.stdin.take()) {
        (Some(data), Some(mut pipe)) => Some(std::thread::spawn(move || {
            let _ = pipe.write_all(&data);
        })),
        _ => None,
    };
    let output = child.wait_with_output();
    if let Some(f) = feeder {
        let _ = f.join();
    }
    match output {
        Ok(o) => {
            let _ = io.stderr.write_all(&o.stderr);
            (o.stdout, o.status.code())
        }
        Err(_) => (Vec::new(), None),
    }
}

/// The translated diff argv (GNU `diffargv`) plus the knobs sdiff keeps.
struct Plan {
    diff_program: Option<String>,
    diffargs: Vec<String>,
    output: Option<String>,
    suppress_common_lines: bool,
}

pub fn sdiff_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    sdiff_with_meta(args, io, ctx, &StdioMeta::pipe())
}

pub fn sdiff_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> CmdResult {
    Ok(run(args, io, ctx, stdio))
}

fn run(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> u32 {
    let mut g = Getopt::new(args, SHORTOPTS, LONGOPTS, ctx);
    let mut plan = Plan {
        diff_program: None,
        diffargs: Vec::new(),
        output: None,
        suppress_common_lines: false,
    };
    loop {
        let (c, optarg) = match g.next(ctx) {
            Next::Done => break,
            Next::Error(msg) => return try_help(ctx, io, Some(&msg)),
            Next::Opt(c, a) => (c, a),
        };
        let arg = optarg.unwrap_or_default();
        let d = &mut plan.diffargs;
        match c {
            DIFF_PROGRAM_OPTION => plan.diff_program = Some(arg),
            HELP_OPTION => {
                let _ = io
                    .stdout
                    .write_all(i18n::text(ctx, "command.sdiff.usage", HELP).as_bytes());
                return 0;
            }
            STRIP_TRAILING_CR_OPTION => d.push("--strip-trailing-cr".into()),
            TABSIZE_OPTION => {
                d.push("--tabsize".into());
                d.push(arg);
            }
            c => match char::from_u32(c).unwrap_or('\0') {
                'a' => d.push("-a".into()),
                'b' => d.push("-b".into()),
                'B' => d.push("-B".into()),
                'd' => d.push("-d".into()),
                'E' => d.push("-E".into()),
                'H' => d.push("-H".into()),
                'i' => d.push("-i".into()),
                'I' => {
                    d.push("-I".into());
                    d.push(arg);
                }
                'l' => d.push("--left-column".into()),
                'o' => plan.output = Some(arg),
                's' => plan.suppress_common_lines = true,
                't' => d.push("-t".into()),
                'v' => {
                    let _ = io
                        .stdout
                        .write_all(i18n::text(ctx, "command.sdiff.version", VERSION).as_bytes());
                    return 0;
                }
                'w' => {
                    d.push("-W".into());
                    d.push(arg);
                }
                'W' => d.push("-w".into()),
                'Z' => d.push("-Z".into()),
                _ => return try_help(ctx, io, None),
            },
        }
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
    if files.len() != 2 {
        let msg = if files.len() < 2 {
            tr!(
                ctx,
                "command.sdiff.error.missing_operand_after",
                "missing operand after '{operand}'",
                operand = g.last_argv(PROG)
            )
        } else {
            tr!(
                ctx,
                "command.sdiff.error.extra_operand",
                "extra operand '{operand}'",
                operand = files[2]
            )
        };
        return try_help(ctx, io, Some(&msg));
    }

    match plan.output.take() {
        None => {
            // The easy case: diff does everything.
            if plan.suppress_common_lines {
                plan.diffargs.push("--suppress-common-lines".into());
            }
            plan.diffargs.push("-y".into());
            plan.diffargs.push("--".into());
            plan.diffargs.push(files[0].clone());
            plan.diffargs.push(files[1].clone());
            match &plan.diff_program {
                None => {
                    let argv: Vec<OsString> = plan.diffargs.iter().map(OsString::from).collect();
                    crate::diff::diff_with_meta(&argv, io, ctx, stdio).unwrap_or(2)
                }
                Some(program) => {
                    let stdin_data = stdin_if_needed(&files, io);
                    let (out, status) = run_child(program, &plan.diffargs, stdin_data, ctx, io);
                    let _ = io.stdout.write_all(&out);
                    match status {
                        Some(127) | Some(126) => {
                            // execvp failed: GNU perror_fatal (diffargv[0]).
                            let reason = if status == Some(127) {
                                "No such file or directory"
                            } else {
                                "Permission denied"
                            };
                            fatal(io, &format!("{program}: {reason}"))
                        }
                        Some(code) => code.clamp(0, 255) as u32,
                        None => 2,
                    }
                }
            }
        }
        Some(output) => interactive(&mut plan, &files, &output, io, ctx, stdio),
    }
}

/// Stdin bytes for a subsidiary program when an operand is `-`.
fn stdin_if_needed(files: &[String], io: &mut Io) -> Option<Vec<u8>> {
    if files.iter().any(|f| f == "-") {
        let mut v = Vec::new();
        let _ = io.stdin.read_to_end(&mut v);
        Some(v)
    } else {
        None
    }
}

fn is_dir(ctx: &Ctx, name: &str) -> bool {
    fs_win::file_meta(ctx, name, false).is_ok_and(|m| m.is_dir)
}

/// GNU `expand_name`: `-` cannot be merged interactively; a directory
/// operand names DIR/basename(OTHER).
fn expand_name(
    ctx: &Ctx,
    io: &mut Io,
    name: &str,
    is_dir: bool,
    other: &str,
) -> Result<String, u32> {
    if name == "-" {
        let msg = tr!(
            ctx,
            "command.sdiff.error.interactive_stdin",
            "cannot interactively merge standard input"
        );
        return Err(fatal(io, &msg));
    }
    if !is_dir {
        return Ok(name.to_string());
    }
    let base = crate::diff::last_component(other).trim_end_matches(['/', '\\']);
    Ok(crate::diff::file_name_concat(name, base))
}

/// GNU `struct line_filter` over an in-memory input.
struct LineFilter {
    data: Vec<u8>,
    pos: usize,
}

impl LineFilter {
    fn new(data: Vec<u8>) -> Self {
        LineFilter { data, pos: 0 }
    }

    /// Advance LINES lines, returning the bytes passed over.
    fn take(&mut self, mut lines: i64) -> &[u8] {
        let start = self.pos;
        while lines > 0 && self.pos < self.data.len() {
            match self.data[self.pos..].iter().position(|&b| b == b'\n') {
                Some(off) => {
                    self.pos += off + 1;
                    lines -= 1;
                }
                None => self.pos = self.data.len(),
            }
        }
        &self.data[start..self.pos]
    }

    /// `lf_snarf`: the next line without its newline; `None` at EOF.
    fn snarf(&mut self) -> Option<Vec<u8>> {
        if self.pos >= self.data.len() {
            return None;
        }
        let rest = &self.data[self.pos..];
        let (line, adv) = match rest.iter().position(|&b| b == b'\n') {
            Some(off) => (&rest[..off], off + 1),
            None => (rest, rest.len()),
        };
        let line = line.to_vec();
        self.pos += adv;
        Some(line)
    }
}

enum Command {
    Left,
    Right,
    Suppress,
    Verbose,
    Quit,
    Edit(u8),
    EndOfInput,
}

fn read_byte(stdin: &mut dyn Read) -> Option<u8> {
    let mut b = [0u8; 1];
    match stdin.read(&mut b) {
        Ok(1) => Some(b[0]),
        _ => None,
    }
}

/// GNU `skip_white`: the next byte that is not a non-newline space.
fn skip_white(stdin: &mut dyn Read) -> Option<u8> {
    loop {
        let c = read_byte(stdin)?;
        if !crate::diff_engine::c_isspace(c) || c == b'\n' {
            return Some(c);
        }
    }
}

fn flush_line(stdin: &mut dyn Read) {
    while let Some(c) = read_byte(stdin) {
        if c == b'\n' {
            break;
        }
    }
}

/// The command loop of GNU `edit`.
fn read_command(ctx: &Ctx, io: &mut Io) -> Command {
    let give_help = |io: &mut Io| {
        let _ = io
            .stderr
            .write_all(i18n::text(ctx, "command.sdiff.interactive_help", INTERACT_HELP).as_bytes());
    };
    loop {
        let _ = io.stdout.write_all(b"%");
        let _ = io.stdout.flush();
        let cmd0 = match skip_white(io.stdin) {
            None => return Command::EndOfInput,
            Some(c) => c,
        };
        match cmd0 {
            b'1' | b'2' | b'l' | b'r' | b's' | b'v' | b'q' => {
                if skip_white(io.stdin) != Some(b'\n') {
                    give_help(io);
                    flush_line(io.stdin);
                    continue;
                }
                return match cmd0 {
                    b'1' | b'l' => Command::Left,
                    b'2' | b'r' => Command::Right,
                    b's' => Command::Suppress,
                    b'v' => Command::Verbose,
                    _ => Command::Quit,
                };
            }
            b'e' => {
                let cmd1 = skip_white(io.stdin);
                match cmd1 {
                    Some(c @ (b'1' | b'2' | b'b' | b'd' | b'l' | b'r')) => {
                        if skip_white(io.stdin) != Some(b'\n') {
                            give_help(io);
                            flush_line(io.stdin);
                            continue;
                        }
                        return Command::Edit(c);
                    }
                    Some(b'\n') => return Command::Edit(b'\n'),
                    _ => {
                        give_help(io);
                        flush_line(io.stdin);
                        continue;
                    }
                }
            }
            b'\n' => give_help(io),
            _ => {
                flush_line(io.stdin);
                give_help(io);
            }
        }
    }
}

/// A unique temporary file for the editor (GNU `temporary_file`).
fn temporary_file(ctx: &Ctx) -> Option<(std::path::PathBuf, fs::File)> {
    let dir = ["TMPDIR", "TEMP", "TMP"]
        .iter()
        .find_map(|k| ctx.env.get(k).filter(|v| !v.is_empty()))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ctx.cwd.clone());
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0..100u128 {
        let tag =
            (seed.wrapping_add(attempt * 7919) ^ u128::from(std::process::id())) % 2_176_782_336;
        let mut n = tag;
        let mut suffix = String::new();
        for _ in 0..6 {
            let d = (n % 36) as u8;
            suffix.push(if d < 10 {
                (b'0' + d) as char
            } else {
                (b'a' + d - 10) as char
            });
            n /= 36;
        }
        let path = dir.join(format!("sdiff{suffix}"));
        if let Ok(f) = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            return Some((path, f));
        }
    }
    None
}

struct Merge<'m> {
    left: LineFilter,
    right: LineFilter,
    lname: &'m str,
    rname: &'m str,
    out: fs::File,
    output_name: &'m str,
    suppress_common_lines: bool,
    /// End of input reached: merge the rest without prompting.
    auto: bool,
}

impl Merge<'_> {
    fn write(&mut self, io: &mut Io, bytes: &[u8]) -> Result<(), u32> {
        if let Err(e) = self.out.write_all(bytes) {
            let _ = writeln!(
                io.stderr,
                "{PROG}: {}: {}",
                self.output_name,
                fsutil::reason(&e)
            );
            return Err(2);
        }
        Ok(())
    }

    /// GNU `edit` for one change of LLEN left and RLEN right lines.
    /// `Ok(false)` means quit.
    fn edit(
        &mut self,
        ctx: &Ctx,
        io: &mut Io,
        lline: i64,
        llen: i64,
        rline: i64,
        rlen: i64,
    ) -> Result<bool, u32> {
        loop {
            let cmd = if self.auto {
                Command::EndOfInput
            } else {
                read_command(ctx, io)
            };
            match cmd {
                Command::Left => {
                    let bytes = self.left.take(llen).to_vec();
                    self.write(io, &bytes)?;
                    self.right.take(rlen);
                    return Ok(true);
                }
                Command::Right => {
                    let bytes = self.right.take(rlen).to_vec();
                    self.write(io, &bytes)?;
                    self.left.take(llen);
                    return Ok(true);
                }
                Command::Suppress => self.suppress_common_lines = true,
                Command::Verbose => self.suppress_common_lines = false,
                Command::Quit => return Ok(false),
                Command::EndOfInput => {
                    // WinuxCmd #1127 P1: auto-merge instead of quitting —
                    // the left version, then the right lines beyond the
                    // paired rows.
                    self.auto = true;
                    let left = self.left.take(llen).to_vec();
                    self.write(io, &left)?;
                    let paired = llen.min(rlen);
                    self.right.take(paired);
                    let tail = self.right.take(rlen - paired).to_vec();
                    self.write(io, &tail)?;
                    return Ok(true);
                }
                Command::Edit(cmd1) => {
                    let mut text = Vec::new();
                    if cmd1 == b'd' && llen != 0 {
                        let range = if llen == 1 {
                            format!("{lline}")
                        } else {
                            format!("{lline},{}", lline + llen - 1)
                        };
                        text.extend_from_slice(format!("--- {} {range}\n", self.lname).as_bytes());
                    }
                    let left = self.left.take(llen).to_vec();
                    if matches!(cmd1, b'd' | b'1' | b'b' | b'l') {
                        text.extend_from_slice(&left);
                    }
                    if cmd1 == b'd' && rlen != 0 {
                        let range = if rlen == 1 {
                            format!("{rline}")
                        } else {
                            format!("{rline},{}", rline + rlen - 1)
                        };
                        text.extend_from_slice(format!("+++ {} {range}\n", self.rname).as_bytes());
                    }
                    let right = self.right.take(rlen).to_vec();
                    if matches!(cmd1, b'd' | b'2' | b'b' | b'r') {
                        text.extend_from_slice(&right);
                    }
                    let edited = run_editor(ctx, io, &text)?;
                    self.write(io, &edited)?;
                    return Ok(true);
                }
            }
        }
    }
}

/// Write TEXT to a temporary file, run `$EDITOR` (default `ed`) on it and
/// return the edited contents.
fn run_editor(ctx: &Ctx, io: &mut Io, text: &[u8]) -> Result<Vec<u8>, u32> {
    let Some((path, mut file)) = temporary_file(ctx) else {
        return Err(fatal(io, "mkstemp: Permission denied"));
    };
    if file.write_all(text).is_err() {
        let _ = fs::remove_file(&path);
        return Err(fatal(io, "write failed"));
    }
    drop(file);
    let editor = ctx
        .env
        .get("EDITOR")
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ed".to_string());
    let tmp = path.to_string_lossy().into_owned();
    let status = match childproc::resolve_child(&editor, ctx) {
        ChildResolve::Found(launch) => {
            match childproc::build_child_command(&launch, &[tmp], ctx).status() {
                Ok(st) => st.code(),
                Err(_) => Some(126),
            }
        }
        ChildResolve::NotFound => Some(127),
        _ => Some(126),
    };
    if status != Some(0) {
        let _ = fs::remove_file(&path);
        let msg = child_status_message(ctx, &editor, status);
        return Err(fatal(io, &msg));
    }
    let edited = fs::read(&path);
    let _ = fs::remove_file(&path);
    match edited {
        Ok(v) => Ok(v),
        Err(e) => Err(fatal(
            io,
            &format!("{}: {}", path.display(), fsutil::reason(&e)),
        )),
    }
}

/// GNU sdiff's `-o` path: open both inputs and the output, run
/// `diff --sdiff-merge-assist`, then `interact`.
fn interactive(
    plan: &mut Plan,
    files: &[String],
    output: &str,
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
) -> u32 {
    let leftdir = is_dir(ctx, &files[0]);
    let rightdir = is_dir(ctx, &files[1]);
    if leftdir && rightdir {
        let msg = tr!(
            ctx,
            "command.sdiff.error.both_directories",
            "both files to be compared are directories"
        );
        return fatal(io, &msg);
    }
    let lname = match expand_name(ctx, io, &files[0], leftdir, &files[1]) {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let left = match fs::read(fs_win::api_path(ctx, &lname)) {
        Ok(v) => v,
        Err(e) => return fatal(io, &format!("{lname}: {}", fsutil::reason(&e))),
    };
    let rname = match expand_name(ctx, io, &files[1], rightdir, &files[0]) {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let right = match fs::read(fs_win::api_path(ctx, &rname)) {
        Ok(v) => v,
        Err(e) => return fatal(io, &format!("{rname}: {}", fsutil::reason(&e))),
    };
    let out = match fs::File::create(fsutil::resolve(ctx, output)) {
        Ok(f) => f,
        Err(e) => return fatal(io, &format!("{output}: {}", fsutil::reason(&e))),
    };

    plan.diffargs.push("--sdiff-merge-assist".into());
    plan.diffargs.push("--".into());
    plan.diffargs.push(files[0].clone());
    plan.diffargs.push(files[1].clone());

    let program = plan
        .diff_program
        .clone()
        .unwrap_or_else(|| "diff".to_string());
    let (diff_out, diff_status) = match &plan.diff_program {
        None => {
            let argv: Vec<OsString> = plan.diffargs.iter().map(OsString::from).collect();
            let mut buf: Vec<u8> = Vec::new();
            let status = {
                let mut sub = Io::new(&mut *io.stdin, &mut buf, &mut *io.stderr);
                crate::diff::diff_with_meta(&argv, &mut sub, ctx, stdio).unwrap_or(2)
            };
            (buf, Some(status as i32))
        }
        Some(p) => run_child(p, &plan.diffargs, None, ctx, io),
    };

    let mut merge = Merge {
        left: LineFilter::new(left),
        right: LineFilter::new(right),
        lname: &lname,
        rname: &rname,
        out,
        output_name: output,
        suppress_common_lines: plan.suppress_common_lines,
        auto: false,
    };
    let interact_ok = match interact(&mut merge, &diff_out, ctx, io) {
        Ok(ok) => ok,
        Err(rc) => return rc,
    };
    drop(merge);

    if !interact_ok {
        return 2;
    }
    match diff_status {
        Some(code) if (0..=1).contains(&code) => code as u32,
        other => {
            let msg = child_status_message(ctx, &program, other);
            fatal(io, &msg)
        }
    }
}

/// GNU `interact`: replay the merge-assist protocol (`i` common blocks,
/// `c` change blocks, ` `-prefixed messages).
fn interact(m: &mut Merge<'_>, diff_out: &[u8], ctx: &Ctx, io: &mut Io) -> Result<bool, u32> {
    let mut diff = LineFilter::new(diff_out.to_vec());
    let mut lline: i64 = 1;
    let mut rline: i64 = 1;
    while let Some(help) = diff.snarf() {
        if help.len() >= 256 {
            return Ok(false);
        }
        if help.first() == Some(&b' ') {
            let _ = io.stdout.write_all(&help[1..]);
            let _ = io.stdout.write_all(b"\n");
            continue;
        }
        let text = String::from_utf8_lossy(&help).into_owned();
        let parsed = (|| {
            let body = text.get(1..)?;
            let (a, b) = body.split_once(',')?;
            let (llen, whole_a) = getopt::strtoimax(a);
            let (rlen, whole_b) = getopt::strtoimax(b);
            (whole_a && whole_b && llen >= 0 && rlen >= 0).then_some((llen, rlen))
        })();
        let Some((llen, rlen)) = parsed else {
            return Err(fatal(io, &text));
        };
        let lenmax = llen.max(rlen);
        match help.first() {
            Some(b'i') => {
                let rows = diff.take(lenmax).to_vec();
                if !m.suppress_common_lines {
                    let _ = io.stdout.write_all(&rows);
                }
                let left = m.left.take(llen).to_vec();
                m.write(io, &left)?;
                m.right.take(rlen);
            }
            Some(b'c') => {
                let rows = diff.take(lenmax).to_vec();
                let _ = io.stdout.write_all(&rows);
                if !m.edit(ctx, io, lline, llen, rline, rlen)? {
                    return Ok(false);
                }
            }
            _ => return Err(fatal(io, &text)),
        }
        lline += llen;
        rline += rlen;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::sdiff_cmd;
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str], stdin_data: &str) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(stdin_data);
        let rc = sdiff_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn side_by_side_and_suppress_common() {
        let sc = ScratchCtx::new("sdiff_basic");
        fs::write(sc.path("a.txt"), b"same\nleft\n").unwrap();
        fs::write(sc.path("b.txt"), b"same\nright\n").unwrap();
        let (rc, out, err) = run(&sc, &["-w", "40", "-s", "a.txt", "b.txt"], "");
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(out, "left\t\t   |\tright\n");
    }

    #[test]
    fn interactive_merge_and_eof_automerge() {
        let sc = ScratchCtx::new("sdiff_merge");
        fs::write(sc.path("l.txt"), b"common\nold1\nold2\n").unwrap();
        fs::write(sc.path("r.txt"), b"common\nnew1\nnew2\n").unwrap();
        let (rc, _out, err) = run(&sc, &["-o", "merged.txt", "l.txt", "r.txt"], "r\n");
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(
            fs::read_to_string(sc.path("merged.txt")).unwrap(),
            "common\nnew1\nnew2\n"
        );

        // #1127 P1: end of input auto-merges (left, then any right tail).
        fs::write(sc.path("a.txt"), b"a\nleft\nkeep\n").unwrap();
        fs::write(sc.path("b.txt"), b"a\nright\nkeep\nmore\n").unwrap();
        let (rc, _out, err) = run(&sc, &["-o", "m2.txt", "a.txt", "b.txt"], "");
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(
            fs::read_to_string(sc.path("m2.txt")).unwrap(),
            "a\nleft\nkeep\nmore\n"
        );
    }

    #[test]
    fn interactive_quit_is_trouble() {
        let sc = ScratchCtx::new("sdiff_quit");
        fs::write(sc.path("a.txt"), b"1\nA\n2\nB\n3\n").unwrap();
        fs::write(sc.path("b.txt"), b"1\nX\n2\nY\n3\n").unwrap();
        let (rc, _out, _err) = run(&sc, &["-o", "m.txt", "a.txt", "b.txt"], "l\nq\n");
        assert_eq!(rc, 2);
        assert_eq!(fs::read_to_string(sc.path("m.txt")).unwrap(), "1\nA\n2\n");
    }

    #[test]
    fn ignore_blank_lines_returns_zero() {
        let sc = ScratchCtx::new("sdiff_blank");
        fs::write(sc.path("a.txt"), b"x\n\ny\n").unwrap();
        fs::write(sc.path("b.txt"), b"x\ny\n").unwrap();
        let (rc, _out, err) = run(&sc, &["-B", "a.txt", "b.txt"], "");
        assert_eq!(rc, 0, "err={err}");
    }

    /// #2001.6: widths are validated by the subsidiary diff, with diff's
    /// program name in the diagnostic (GNU: `diff: invalid width '0'`).
    #[test]
    fn width_errors_come_from_diff() {
        let sc = ScratchCtx::new("sdiff_width");
        fs::write(sc.path("a.txt"), b"x\n").unwrap();
        fs::write(sc.path("b.txt"), b"y\n").unwrap();
        for w in ["0", "-5", "abc"] {
            let (rc, out, err) = run(&sc, &["-w", w, "a.txt", "b.txt"], "");
            assert_eq!(rc, 2);
            assert!(out.is_empty());
            assert_eq!(
                err,
                format!(
                    "diff: invalid width '{w}'\ndiff: Try 'diff --help' for more information.\n"
                )
            );
        }
        let (rc, _, err) = run(&sc, &["--tabsize=0", "a.txt", "b.txt"], "");
        assert_eq!(rc, 2);
        assert!(err.starts_with("diff: invalid tabsize '0'\n"), "{err}");
    }

    /// #2001.3: a directory operand resolves to DIR/basename(FILE).
    #[test]
    fn directory_operand_uses_basename() {
        let sc = ScratchCtx::new("sdiff_dir");
        fs::create_dir(sc.path("d1")).unwrap();
        fs::write(sc.path("d1").join("f1"), b"a\nb\n").unwrap();
        fs::write(sc.path("f1"), b"a\nb\n").unwrap();
        let (rc, out, err) = run(&sc, &["d1", "f1"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "a\t\t\t\t\t\t\t\ta\nb\t\t\t\t\t\t\t\tb\n");
        let (rc, out, _) = run(&sc, &["f1", "d1"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "a\t\t\t\t\t\t\t\ta\nb\t\t\t\t\t\t\t\tb\n");
    }

    /// #2001.4: binary files are reported, `-a` forces text.
    #[test]
    fn binary_detection_and_text_flag() {
        let sc = ScratchCtx::new("sdiff_bin");
        fs::write(sc.path("bin1"), b"x\0y\n").unwrap();
        fs::write(sc.path("bin2"), b"x\0z\n").unwrap();
        let (rc, out, _) = run(&sc, &["bin1", "bin2"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "Binary files bin1 and bin2 differ\n");
        let (rc, out, _) = run(&sc, &["-a", "-w", "40", "bin1", "bin2"], "");
        assert_eq!(rc, 1);
        assert_eq!(out.as_bytes(), b"x\0y\t\t   |\tx\0z\n");
    }

    /// #2001.5: `- -` reads standard input once, shared by both sides.
    #[test]
    fn double_stdin_is_read_once() {
        let sc = ScratchCtx::new("sdiff_stdin");
        let (rc, out, err) = run(&sc, &["-", "-"], "p\nq\n");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "p\t\t\t\t\t\t\t\tp\nq\t\t\t\t\t\t\t\tq\n");
    }

    /// #2001.2: -d / -H reach diff (accepted, same result on small input).
    #[test]
    fn minimal_and_speed_large_files_reach_diff() {
        let sc = ScratchCtx::new("sdiff_dh");
        fs::write(sc.path("a.txt"), b"a\nb\n").unwrap();
        fs::write(sc.path("b.txt"), b"a\nc\n").unwrap();
        for flag in ["-d", "-H", "--minimal", "--speed-large-files"] {
            let (rc, out, err) = run(&sc, &[flag, "-w", "20", "a.txt", "b.txt"], "");
            assert_eq!(rc, 1, "{flag}: {err}");
            assert_eq!(out, "a\ta\nb     |\tc\n", "{flag}");
        }
    }

    /// #2001.1: --diff-program is used (a missing program is reported the
    /// way GNU's failed exec is).
    #[test]
    fn diff_program_is_used() {
        let sc = ScratchCtx::new("sdiff_prog");
        fs::write(sc.path("a.txt"), b"x\n").unwrap();
        fs::write(sc.path("b.txt"), b"y\n").unwrap();
        let (rc, out, err) = run(
            &sc,
            &["--diff-program=no-such-diff-prog", "a.txt", "b.txt"],
            "",
        );
        assert_eq!(rc, 2);
        assert!(out.is_empty());
        assert_eq!(err, "sdiff: no-such-diff-prog: No such file or directory\n");
    }

    #[test]
    fn operand_errors_use_last_argv() {
        let sc = ScratchCtx::new("sdiff_ops");
        let (rc, _, err) = run(&sc, &[], "");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "sdiff: missing operand after 'sdiff'\nsdiff: Try 'sdiff --help' for more information.\n"
        );
        let (rc, _, err) = run(&sc, &["a", "b", "c"], "");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "sdiff: extra operand 'c'\nsdiff: Try 'sdiff --help' for more information.\n"
        );
    }
}
