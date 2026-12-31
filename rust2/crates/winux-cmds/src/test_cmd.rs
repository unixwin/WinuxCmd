//! `test` / `[` — GNU coreutils semantics (probed against coreutils 9.4).
//!
//! No option parsing at all: the arguments ARE the expression. GNU
//! special-cases 0-3 arguments (deprecated behaviors with distinct error
//! messages) and parses longer expressions with POSIX precedence:
//! `!` binds tightest, then `-a`, then `-o`; parentheses group.
//! Statuses: 0 true, 1 false, 2 syntax error. All diagnostics go to stderr.
//!
//! File-test mapping on Windows is the documented pilot subset
//! (`-r`/`-w` = exists, matching the WSL-root oracle; `-x` = directory or
//! executable extension; Unix-only bits `-u -g -k` = false). DOS device
//! operands (/dev/null, the 24 reserved names, `\\.\` spellings) take the
//! winux-core device probe — the stat #1570/#1579 boundary — instead of
//! the std::fs snapshot that rejects device names: GNU /dev/null is a 666
//! character special (-e/-r/-w/-c true; -b/-s false; device identity
//! decides -ef).
//!
//! `-t FD` is `isatty(FD)`. The library never asks the process for its
//! stdio handles (#1487 red line): the fd classes are the host's answer
//! ([`winux_core::StdioMeta`] through `ctx.host`), composed by the CLI
//! driver from its process side. The default host answers the pipe class,
//! the honest ABI shape (captured stdin/stdout/stderr buffers are not
//! terminals), so `test -t 0/1/2` is false there exactly when the handles
//! are not consoles.

use std::ffi::OsString;

use crate::fsutil::resolve;
use winux_core::{CmdResult, Ctx, Io, StdioMeta};

const UNOPS: &[&str] = &[
    "-n", "-z", "-e", "-f", "-d", "-s", "-r", "-w", "-x", "-L", "-h", "-b", "-c", "-p", "-S", "-t",
    "-u", "-g", "-k", "-N", "-O", "-G",
];

const BINOPS: &[&str] = &[
    "=", "!=", "==", "<", ">", "-eq", "-ne", "-lt", "-le", "-gt", "-ge", "-nt", "-ot", "-ef",
    // [GNU] the AND/OR operators are binops in the 3-argument form
    // (probed 9.4: a -a b -> 0, a -a EMPTY -> 1).
    "-a", "-o",
];

struct TestError {
    msg: String,
}

fn err(msg: String) -> TestError {
    TestError { msg }
}

/// Per-command stable keys for the shared test/`[` diagnostics — each
/// prog gets its own `command.<cmd>.*` keys (the batch-3 convention).
mod tmsg {
    use winux_core::{tr, Ctx};

    pub(super) fn missing_bracket(ctx: &Ctx) -> String {
        tr!(
            ctx,
            "command.test_bracket.error.missing_bracket",
            "missing ']'"
        )
    }

    pub(super) fn extra_argument(ctx: &Ctx, operand: &str) -> String {
        tr!(
            ctx,
            "command.test_bracket.error.extra_argument",
            "extra argument {operand}",
            operand = operand
        )
    }

    pub(super) fn binary_operator_expected(ctx: &Ctx, bracket: bool, operand: &str) -> String {
        if bracket {
            tr!(
                ctx,
                "command.test_bracket.error.binary_operator_expected",
                "{operand}: binary operator expected",
                operand = operand
            )
        } else {
            tr!(
                ctx,
                "command.test.error.binary_operator_expected",
                "{operand}: binary operator expected",
                operand = operand
            )
        }
    }

    pub(super) fn missing_argument_after(ctx: &Ctx, bracket: bool, operand: &str) -> String {
        if bracket {
            tr!(
                ctx,
                "command.test_bracket.error.missing_argument_after",
                "missing argument after {operand}",
                operand = operand
            )
        } else {
            tr!(
                ctx,
                "command.test.error.missing_argument_after",
                "missing argument after {operand}",
                operand = operand
            )
        }
    }

    pub(super) fn unary_operator_expected(ctx: &Ctx, bracket: bool, operand: &str) -> String {
        if bracket {
            tr!(
                ctx,
                "command.test_bracket.error.unary_operator_expected",
                "{operand}: unary operator expected",
                operand = operand
            )
        } else {
            tr!(
                ctx,
                "command.test.error.unary_operator_expected",
                "{operand}: unary operator expected",
                operand = operand
            )
        }
    }

    pub(super) fn paren_expected(ctx: &Ctx, bracket: bool) -> String {
        if bracket {
            tr!(
                ctx,
                "command.test_bracket.error.paren_expected",
                "')' expected"
            )
        } else {
            tr!(ctx, "command.test.error.paren_expected", "')' expected")
        }
    }

    pub(super) fn invalid_integer(ctx: &Ctx, bracket: bool, operand: &str) -> String {
        if bracket {
            tr!(
                ctx,
                "command.test_bracket.error.invalid_integer",
                "invalid integer {operand}",
                operand = operand
            )
        } else {
            tr!(
                ctx,
                "command.test.error.invalid_integer",
                "invalid integer {operand}",
                operand = operand
            )
        }
    }
}

/// `test`: `-t FD` asks the host's fd classes (`ctx.host`).
pub fn test_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    eval_args(args, false, io, ctx, &ctx.host.stdio())
}

/// `[`: `-t FD` asks the host's fd classes (`ctx.host`).
pub fn bracket_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    eval_args(args, true, io, ctx, &ctx.host.stdio())
}

fn eval_args(
    args: &[OsString],
    bracket: bool,
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
) -> CmdResult {
    let prog = if bracket { "[" } else { "test" };
    let mut argv: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if bracket {
        match argv.pop() {
            Some(ref s) if s == "]" => {}
            _ => {
                let _ = writeln!(io.stderr, "[: {}", tmsg::missing_bracket(ctx));
                return Ok(2);
            }
        }
    }

    let result = if bracket && argv.is_empty() {
        Ok(false) // `[ ]` -> test of empty string -> false
    } else {
        posix_test(&argv, ctx, bracket, stdio)
    };

    match result {
        Ok(v) => Ok(if v { 0 } else { 1 }),
        Err(e) => {
            let _ = writeln!(io.stderr, "{prog}: {}", e.msg);
            Ok(2)
        }
    }
}

/// GNU-style dispatch: small nargs have dedicated behaviors (distinct error
/// messages), longer expressions use the general and/or grammar.
fn posix_test(
    argv: &[String],
    ctx: &Ctx,
    bracket: bool,
    stdio: &StdioMeta,
) -> Result<bool, TestError> {
    let n = argv.len();
    match n {
        0 => Ok(false),
        1 => Ok(!argv[0].is_empty()),
        2 => two_arguments(argv, ctx, bracket, stdio),
        3 => three_arguments(argv, ctx, bracket, stdio),
        _ => {
            let mut parser = Parser::new(argv, ctx, bracket, stdio);
            let v = parser.parse_expr()?;
            if parser.pos < argv.len() {
                if bracket {
                    Err(err(tmsg::extra_argument(ctx, &q(&argv[parser.pos]))))
                } else {
                    Err(err(tmsg::binary_operator_expected(
                        ctx,
                        bracket,
                        &q(&argv[parser.pos]),
                    )))
                }
            } else {
                Ok(v)
            }
        }
    }
}

fn q(s: &str) -> String {
    winux_core::quoteaf(s)
}

fn two_arguments(
    argv: &[String],
    ctx: &Ctx,
    bracket: bool,
    stdio: &StdioMeta,
) -> Result<bool, TestError> {
    if argv[0] == "!" {
        return Ok(!one_argument(&argv[1]));
    }
    if is_unop(&argv[0]) {
        return unary_operator(&argv[0], &argv[1], ctx, bracket, stdio);
    }
    if is_binop(&argv[1]) {
        // e.g. `test 1 =` -> missing rhs
        return Err(err(tmsg::missing_argument_after(
            ctx,
            bracket,
            &q(&argv[1]),
        )));
    }
    // [GNU] probed 9.4, posixtest case 2: the AND/OR operators "-a"/"-o"
    // in the operator position report "'-a': unary operator expected"
    // (`test -o x`, `test -a x`); every other non-unary first token leaves
    // the SECOND token as the only candidate binary operand — "missing
    // argument after 'x'" for `test --help x`, "--version x", "-eq x",
    // "-nt x", "-zz x" and the bare `test 1 2`.
    if argv[0] == "-a" || argv[0] == "-o" {
        return Err(err(tmsg::unary_operator_expected(
            ctx,
            bracket,
            &q(&argv[0]),
        )));
    }
    Err(err(tmsg::missing_argument_after(
        ctx,
        bracket,
        &q(&argv[1]),
    )))
}

fn three_arguments(
    argv: &[String],
    ctx: &Ctx,
    bracket: bool,
    stdio: &StdioMeta,
) -> Result<bool, TestError> {
    if is_binop(&argv[1]) {
        return binary_operator(&argv[0], &argv[1], &argv[2], ctx, bracket);
    }
    if argv[0] == "(" && argv[2] == ")" {
        return one_argument_value(&argv[1], ctx);
    }
    if argv[0] == "!" {
        // `test ! -z ''` -> negate the two-argument form (GNU probes)
        return Ok(!two_arguments(&argv[1..], ctx, bracket, stdio)?);
    }
    if is_unop(&argv[0]) {
        return unary_operator(&argv[0], &argv[1], ctx, bracket, stdio);
    }
    Err(err(tmsg::binary_operator_expected(
        ctx,
        bracket,
        &q(&argv[1]),
    )))
}

fn one_argument(s: &str) -> bool {
    !s.is_empty()
}

/// `(` expr `)` inner value: 1-arg or a nested expression via posix_test.
fn one_argument_value(s: &str, _ctx: &Ctx) -> Result<bool, TestError> {
    Ok(!s.is_empty())
}

fn is_unop(s: &str) -> bool {
    UNOPS.contains(&s)
}

fn is_binop(s: &str) -> bool {
    BINOPS.contains(&s)
}

// ---------- general recursive grammar for >= 4 args ----------

struct Parser<'a> {
    argv: &'a [String],
    pos: usize,
    ctx: &'a Ctx<'a>,
    bracket: bool,
    stdio: &'a StdioMeta,
}

impl<'a> Parser<'a> {
    fn new(argv: &'a [String], ctx: &'a Ctx<'a>, bracket: bool, stdio: &'a StdioMeta) -> Self {
        Parser {
            argv,
            pos: 0,
            ctx,
            bracket,
            stdio,
        }
    }

    fn cur(&self) -> Option<&str> {
        self.argv.get(self.pos).map(|s| s.as_str())
    }

    /// expr := and_term { '-o' and_term }   (-o binds loosest)
    fn parse_expr(&mut self) -> Result<bool, TestError> {
        let mut v = self.parse_and()?;
        while self.cur() == Some("-o") {
            self.pos += 1;
            let r = self.parse_and()?;
            v = v || r;
        }
        Ok(v)
    }

    /// and_term := primary { '-a' primary }  (-a binds tighter than -o)
    fn parse_and(&mut self) -> Result<bool, TestError> {
        let mut v = self.parse_primary()?;
        while self.cur() == Some("-a") {
            self.pos += 1;
            let r = self.parse_primary()?;
            v = v && r;
        }
        Ok(v)
    }

    /// primary := '!' primary | '(' expr ')' | binary | unary | string
    /// Every branch MUST advance self.pos (single source of truth).
    fn parse_primary(&mut self) -> Result<bool, TestError> {
        let tok = self.argv[self.pos].clone();
        if tok == "!" {
            self.pos += 1;
            let v = self.parse_primary()?;
            return Ok(!v);
        }
        if tok == "(" {
            self.pos += 1;
            let v = self.parse_expr()?;
            if self.cur() != Some(")") {
                return Err(err(tmsg::paren_expected(self.ctx, self.bracket)));
            }
            self.pos += 1;
            return Ok(v);
        }
        // binary operand form: lhs op rhs
        if let Some(next) = self.argv.get(self.pos + 1) {
            // -a/-o are binops but bind at the expr/and levels (parse_expr/
            // parse_and), never here — GNU: -a tighter than -o, both looser
            // than every comparison.
            if is_binop(next) && next != "-a" && next != "-o" {
                let rhs = match self.argv.get(self.pos + 2) {
                    Some(r) => r.clone(),
                    None => {
                        return Err(err(tmsg::missing_argument_after(
                            self.ctx,
                            self.bracket,
                            &q(next),
                        )))
                    }
                };
                let v = binary_operator(&tok, next, &rhs, self.ctx, self.bracket)?;
                self.pos += 3;
                return Ok(v);
            }
        }
        if is_unop(&tok) {
            let arg = match self.argv.get(self.pos + 1) {
                Some(a) => a.clone(),
                None => {
                    return Err(err(tmsg::missing_argument_after(
                        self.ctx,
                        self.bracket,
                        &q(&tok),
                    )))
                }
            };
            let v = unary_operator(&tok, &arg, self.ctx, self.bracket, self.stdio)?;
            self.pos += 2;
            return Ok(v);
        }
        // plain string; a dash-prefixed unknown token at operator position
        // gets GNU's "unary operator expected" wording only in the small-n
        // paths, here it is just a string
        let v = !tok.is_empty();
        self.pos += 1;
        Ok(v)
    }
}

// ---------- operators ----------

fn binary_operator(
    lhs: &str,
    op: &str,
    rhs: &str,
    ctx: &Ctx,
    bracket: bool,
) -> Result<bool, TestError> {
    match op {
        "=" | "==" => Ok(lhs == rhs),
        "!=" => Ok(lhs != rhs),
        // [GNU] expr-level AND/OR over one-argument (non-empty string) tests
        "-a" => Ok(!lhs.is_empty() && !rhs.is_empty()),
        "-o" => Ok(!lhs.is_empty() || !rhs.is_empty()),
        "<" => Ok(lhs < rhs),
        ">" => Ok(lhs > rhs),
        "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge" => {
            let a = parse_integer(ctx, bracket, lhs)?;
            let b = parse_integer(ctx, bracket, rhs)?;
            Ok(match op {
                "-eq" => a == b,
                "-ne" => a != b,
                "-lt" => a < b,
                "-le" => a <= b,
                "-gt" => a > b,
                "-ge" => a >= b,
                _ => unreachable!(),
            })
        }
        "-nt" => Ok(mtime_of(ctx, lhs) > mtime_of(ctx, rhs)),
        "-ot" => Ok(mtime_of(ctx, lhs) < mtime_of(ctx, rhs)),
        "-ef" => Ok(same_file(ctx, lhs, rhs)),
        _ => Err(err(tmsg::missing_argument_after(ctx, bracket, &q(op)))),
    }
}

/// GNU integer syntax: optional leading whitespace, optional sign, digits
/// (probed: ' 1', '+1', '01' all valid; '1x' is `invalid integer`).
fn parse_integer(ctx: &Ctx, bracket: bool, s: &str) -> Result<i128, TestError> {
    let t = s.trim_start();
    let mut chars = t.chars();
    let mut cleaned = String::new();
    if let Some(c) = chars.next() {
        if c == '+' || c == '-' {
            cleaned.push(c);
        } else {
            cleaned.push(c);
        }
        cleaned.extend(chars);
    }
    let (sign, digits) = match cleaned.strip_prefix('-') {
        Some(d) => (-1i128, d),
        None => (1i128, cleaned.strip_prefix('+').unwrap_or(&cleaned)),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(err(tmsg::invalid_integer(ctx, bracket, &q(s))));
    }
    let mut v: i128 = 0;
    for c in digits.chars() {
        v = v * 10 + (c as i128 - '0' as i128);
        if v > i64::MAX as i128 + 1 {
            return Err(err(tmsg::invalid_integer(ctx, bracket, &q(s))));
        }
    }
    Ok(sign * v)
}

fn metadata_of(ctx: &Ctx, path: &str, follow: bool) -> Option<std::fs::Metadata> {
    let p = resolve(ctx, std::path::Path::new(path));
    if follow {
        std::fs::metadata(&p).ok()
    } else {
        std::fs::symlink_metadata(&p).ok()
    }
}

fn mtime_of(ctx: &Ctx, path: &str) -> Option<std::time::SystemTime> {
    metadata_of(ctx, path, true).and_then(|m| m.modified().ok())
}

fn same_file(ctx: &Ctx, a: &str, b: &str) -> bool {
    // DOS device operands (GNU probed 9.4: `/dev/null -ef /dev/null` -> 0,
    // `-ef /dev/zero` -> 1): device identity IS the canonical device name
    // — std::fs::canonicalize cannot answer for a device, whose handle
    // answers no GetFinalPathNameByHandleW.
    let (da, db) = (
        winux_core::path::resolve_pseudo_device(a),
        winux_core::path::resolve_pseudo_device(b),
    );
    if da.is_some() || db.is_some() {
        return da.is_some() && da == db;
    }
    // niubash#993 §5: synthesized devices carry no canonical device name —
    // identity is the operand spelling, and random != urandom on Linux.
    let (sa, sb) = (
        winux_core::path::synthesized_device(a).is_some(),
        winux_core::path::synthesized_device(b).is_some(),
    );
    if sa || sb {
        return sa && sb && a == b;
    }
    match (
        std::fs::canonicalize(resolve(ctx, std::path::Path::new(a))),
        std::fs::canonicalize(resolve(ctx, std::path::Path::new(b))),
    ) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn unary_operator(
    op: &str,
    arg: &str,
    ctx: &Ctx,
    bracket: bool,
    stdio: &StdioMeta,
) -> Result<bool, TestError> {
    match op {
        "-n" => Ok(!arg.is_empty()),
        "-z" => Ok(arg.is_empty()),
        "-t" => {
            let fd = parse_integer(ctx, bracket, arg)?; // GNU: `test -t x` -> invalid integer
            Ok(stdio.is_tty(fd))
        }
        // DOS device operands (winux-core device probing, the stat
        // #1570/#1579 precedent, 1.x native_path.cppm #276): /dev/null,
        // the 24 reserved names and the \\.\ device-namespace spellings
        // never answer the std::fs::metadata snapshot (it goes through
        // GetFileAttributesW, which rejects device names outright), so
        // the file tests take the synthesized device record instead.
        // Probed GNU 9.4 (WSL /usr/bin/test + bash builtin): /dev/null is
        // a 666 character special — -e/-r/-w/-c/-O/-G true, -f/-d/-s/-x/
        // -L/-h/-b/-p/-S/-u/-g/-k/-N false.
        _ if is_dos_device_operand(arg) => Ok(dos_device_file_test(op, arg)),
        "-e" => Ok(metadata_of(ctx, arg, false).is_some()),
        // [WinuxCmd] the kFifoMarker emulation is NOT a regular file to
        // the shell layer: -f is false for a marker FIFO (1.x parser).
        // Device operands left above; this arm only sees ordinary paths.
        "-f" => Ok((!cfg!(windows) || !is_fifo(ctx, arg))
            && metadata_of(ctx, arg, true)
                .map(|m| m.is_file())
                .unwrap_or(false)),
        "-d" => Ok(metadata_of(ctx, arg, true)
            .map(|m| m.is_dir())
            .unwrap_or(false)),
        "-s" => Ok(metadata_of(ctx, arg, true)
            .map(|m| m.len() > 0)
            .unwrap_or(false)),
        // WSL-root oracle semantics: root can read/write everything that exists
        "-r" | "-w" => Ok(metadata_of(ctx, arg, true).is_some()),
        "-x" => match metadata_of(ctx, arg, true) {
            Some(m) => {
                if m.is_dir() {
                    Ok(true)
                } else {
                    let p = resolve(ctx, std::path::Path::new(arg));
                    Ok(crate::modemap::EXEC_EXTS.iter().any(|e| {
                        p.extension()
                            .map(|x| x.to_string_lossy().eq_ignore_ascii_case(e))
                            .unwrap_or(false)
                    }))
                }
            }
            None => Ok(false),
        },
        "-L" | "-h" => Ok(metadata_of(ctx, arg, false)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)),
        // Unix permission bits do not exist on Windows
        "-u" | "-g" | "-k" => Ok(false),
        // device types: NTFS has no block devices/sockets; FIFOs exist only
        // as the WinuxCmd kFifoMarker emulation (mkfifo/mknod write
        // "!<fifo>" + FILE_ATTRIBUTE_SYSTEM), which -p must recognize
        // (the 1.x parser did; the mkfifo/mknod unit rows pin it). Real
        // character devices are the DOS reserved device names, handled by
        // the dos_device_file_test branch above — this arm only sees
        // ordinary paths, which are never character/block specials.
        "-b" | "-c" | "-S" => Ok(false),
        "-p" => Ok(is_fifo(ctx, arg)),
        // ownership checks approximate the WSL-root oracle (everything the
        // harness can see is owned by root/euid)
        "-O" | "-G" => Ok(metadata_of(ctx, arg, true).is_some()),
        "-N" => Ok(false),
        _ => Err(err(tmsg::unary_operator_expected(ctx, bracket, &q(op)))),
    }
}

/// Whole-operand DOS-device recognition for the file tests — the
/// winux-core device table is the single source (1.x native_path.cppm
/// resolve_pseudo_device_w + is_dos_device_name_w; stat's dos_device_meta
/// consumes the same predicates): POSIX pseudo-device spellings
/// (/dev/null -> NUL, /dev/tty -> CONIN$, the std streams), the 24
/// reserved names case-insensitively, and explicit `\\.\` device-namespace
/// spellings. Whole operand only: "dir/NUL" names an ordinary file.
fn is_dos_device_operand(arg: &str) -> bool {
    winux_core::path::resolve_pseudo_device(arg).is_some()
        || winux_core::path::is_dos_device_name(arg)
        // niubash#993 §5: kernel-synthesized devices have no Win32 object
        // either, so the same synthesized record answers their file tests.
        || winux_core::path::synthesized_device(arg).is_some()
}

/// CreateFileW open-probe for a device operand (winux-core
/// imp::probe_dos_device, the existence gate that replaces the
/// CRT/GetFileAttributesW path — both reject device names outright; the
/// probe is shared with stat's dos_device_meta).
fn dos_device_exists(arg: &str) -> bool {
    // /dev/{zero,random,urandom,full} exist on Linux without a Win32
    // object to probe (niubash#993 §5) — the operand itself is the
    // existence proof.
    if winux_core::path::synthesized_device(arg).is_some() {
        return true;
    }
    let probe = winux_core::path::resolve_pseudo_device(arg).unwrap_or(arg);
    winux_core::path::imp::probe_dos_device(probe)
}

/// The synthesized device record for the file-test family (GNU probed
/// 9.4: /dev/null is a 666 character special — exists, readable, writable;
/// `-c` true; `-b`/`-s` false because it reads empty; `-f`/`-d`/`-x`/
/// `-L`/`-p`/`-S` and the Unix permission bits all false; `-O`/`-G`
/// follow the same exists-approximation the ordinary operands use).
fn dos_device_file_test(op: &str, arg: &str) -> bool {
    let exists = dos_device_exists(arg);
    match op {
        "-e" | "-r" | "-w" | "-c" | "-O" | "-G" => exists,
        "-f" | "-d" | "-s" | "-x" | "-L" | "-h" | "-b" | "-p" | "-S" | "-u" | "-g" | "-k"
        | "-N" => false,
        _ => false,
    }
}

// A Unix FIFO must never be opened to inspect its contents: that can
// wait indefinitely for a writer. Like -f, -p follows the final symlink.
#[cfg(unix)]
fn is_fifo(ctx: &Ctx, name: &str) -> bool {
    use std::os::unix::fs::FileTypeExt;
    metadata_of(ctx, name, true).is_some_and(|m| m.file_type().is_fifo())
}

#[cfg(not(any(unix, windows)))]
fn is_fifo(_ctx: &Ctx, _name: &str) -> bool {
    false
}

/// The WinuxCmd FIFO emulation: a regular file whose first bytes are
/// kFifoMarker ("!<fifo>") carrying FILE_ATTRIBUTE_SYSTEM (see
/// native_path.cppm is_winux_fifo_w; mkfifo/mknod create it).
#[cfg(windows)]
fn is_fifo(ctx: &Ctx, name: &str) -> bool {
    use std::os::windows::fs::MetadataExt;

    let path = {
        let p = std::path::Path::new(name);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            ctx.cwd.join(p)
        }
    };
    let md = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if md.file_attributes() & 0x4 == 0 {
        // FILE_ATTRIBUTE_SYSTEM
        return false;
    }
    let mut head = [0u8; 7];
    match std::fs::File::open(&path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
    {
        Ok(()) => head == *b"!<fifo>",
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(args: &[&str], sc: &ScratchCtx) -> (u32, String, String) {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(|s| s.into()).collect();
        let r = eval_args(&owned, false, &mut io.split(), &ctx, &StdioMeta::pipe()).unwrap();
        (r, io.out(), io.err())
    }

    fn runb(args: &[&str], sc: &ScratchCtx) -> (u32, String, String) {
        let mut v: Vec<OsString> = args.iter().map(|s| s.into()).collect();
        v.push("]".into());
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let r = eval_args(&v, true, &mut io.split(), &ctx, &StdioMeta::pipe()).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn gnu_statuses() {
        let sc = ScratchCtx::new("test");
        assert_eq!(run(&[], &sc).0, 1);
        assert_eq!(run(&["x"], &sc).0, 0);
        assert_eq!(run(&[""], &sc).0, 1);
        assert_eq!(run(&["!", ""], &sc).0, 0);
        assert_eq!(run(&["!", "-z", ""], &sc).0, 1);
        assert_eq!(run(&["1", "-eq", "1"], &sc).0, 0);
        assert_eq!(run(&["1", "-lt", "2", "-a", "2", "-lt", "3"], &sc).0, 0);
        assert_eq!(run(&["1", "-eq", "1", "-o", "x", "=", "y"], &sc).0, 0);
        assert_eq!(run(&["(", "1", "-eq", "1", ")"], &sc).0, 0);
        assert_eq!(run(&["(", "x", ")"], &sc).0, 0);
        assert_eq!(run(&["-1", "-eq", "-1"], &sc).0, 0);
        assert_eq!(run(&["1x", "-eq", "1"], &sc).0, 2);
        assert_eq!(run(&["a", "b", "c"], &sc).0, 2);
        assert_eq!(run(&["!", "a", "=", "b"], &sc).0, 0);
        assert_eq!(run(&["0"], &sc).0, 0);
        assert_eq!(run(&["!", "!", "x"], &sc).0, 0);
        assert_eq!(run(&["-n", ""], &sc).0, 1);
        assert_eq!(run(&["=", "="], &sc).0, 2);
        assert_eq!(run(&["a", "!=", "b"], &sc).0, 0);
        assert_eq!(run(&["(", "1", "-eq", "1"], &sc).0, 2);
        assert_eq!(run(&[")"], &sc).0, 0);
        assert_eq!(run(&["a", "b"], &sc).0, 2);
        assert_eq!(run(&["-q", "x"], &sc).0, 2);
        assert_eq!(run(&["1", "="], &sc).0, 2);
        assert_eq!(run(&["0", "-o", "1", "-a", ""], &sc).0, 0);
        assert_eq!(run(&["!", "x", "-a", "x"], &sc).0, 1);
        assert_eq!(run(&["1", "-eq", "1", "-a", "1", "-eq", "2"], &sc).0, 1);
    }

    #[test]
    fn bracket_statuses() {
        let sc = ScratchCtx::new("bracket");
        assert_eq!(runb(&["1"], &sc).0, 0);
        assert_eq!(runb(&[], &sc).0, 1);
        assert_eq!(runb(&["x", "=", "x"], &sc).0, 0);
        assert_eq!(runb(&["x", "=", "x", "y"], &sc).0, 2);
        assert_eq!(runb(&["!", "1", "-eq", "2"], &sc).0, 0);
        assert_eq!(runb(&["(", "x", ")"], &sc).0, 0);
        // missing ']' -> rc 2
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = vec!["1".into()];
        let r = eval_args(&owned, true, &mut io.split(), &ctx, &StdioMeta::pipe()).unwrap();
        assert_eq!(r, 2);
    }

    fn run_t_meta(args: &[&str], meta: &StdioMeta, bracket: bool) -> u32 {
        let sc = ScratchCtx::new("test-t");
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let mut owned: Vec<OsString> = args.iter().map(Into::into).collect();
        if bracket {
            owned.push("]".into());
        }
        eval_args(&owned, bracket, &mut io.split(), &ctx, meta).unwrap()
    }

    #[test]
    fn t_test_reads_injected_fd_classes() {
        // GNU `test -t FD` is isatty(FD). The classes are injected, never
        // read from the process (the #1487 red line).
        let none = StdioMeta::pipe();
        for fd in ["0", "1", "2"] {
            assert_eq!(run_t_meta(&["-t", fd], &none, false), 1, "fd {fd} pipe");
        }
        let all = StdioMeta::with_tty([true, true, true]);
        for fd in ["0", "1", "2"] {
            assert_eq!(run_t_meta(&["-t", fd], &all, false), 0, "fd {fd} console");
            assert_eq!(run_t_meta(&["-t", fd], &all, true), 0, "[ fd {fd} console");
        }
        // fd-selective class: only fd 1 is a terminal.
        let out_only = StdioMeta::with_tty([false, true, false]);
        assert_eq!(run_t_meta(&["-t", "0"], &out_only, false), 1);
        assert_eq!(run_t_meta(&["-t", "1"], &out_only, false), 0);
        assert_eq!(run_t_meta(&["-t", "2"], &out_only, false), 1);
        // out-of-range fds are never terminals.
        assert_eq!(run_t_meta(&["-t", "3"], &all, false), 1);
        assert_eq!(run_t_meta(&["-t", "-1"], &all, false), 1);
        assert_eq!(run_t_meta(&["-t", "99"], &all, false), 1);
        // GNU integer diagnostics are unaffected by the class.
        assert_eq!(run_t_meta(&["-t", "x"], &all, false), 2);
    }

    #[test]
    fn t_test_injected_class_reaches_the_general_parser() {
        // The 5-argument form takes Parser::parse_primary, not the small-n
        // shortcut: the class must reach every unary_operator call.
        let all = StdioMeta::with_tty([true, true, true]);
        assert_eq!(run_t_meta(&["-t", "0", "-a", "-t", "1"], &all, false), 0);
        assert_eq!(run_t_meta(&["-t", "0", "-o", "-t", "9"], &all, false), 0);
        let none = StdioMeta::pipe();
        assert_eq!(run_t_meta(&["-t", "0", "-a", "-t", "1"], &none, false), 1);
        assert_eq!(run_t_meta(&["!", "-t", "0"], &none, false), 0);
        assert_eq!(run_t_meta(&["(", "-t", "1", ")"], &all, false), 0);
    }

    #[test]
    fn numeric_formats() {
        let sc = ScratchCtx::new("testnum");
        assert_eq!(run(&[" 1", "-eq", "1"], &sc).0, 0);
        assert_eq!(run(&["1", "-eq", "01"], &sc).0, 0);
        assert_eq!(run(&["1", "-eq", "+1"], &sc).0, 0);
        assert_eq!(run(&["2", "-lt", "10"], &sc).0, 0); // numeric not lexical
        assert_eq!(run(&["2", "-gt", "10"], &sc).0, 1);
    }

    #[cfg(unix)]
    #[test]
    fn native_fifo_and_marker_lookalike() {
        let sc = ScratchCtx::new("test-native-fifo");
        #[cfg(target_os = "linux")]
        {
            let mut io = MemIo::new("");
            let rc =
                crate::mkfifo::mkfifo_cmd(&["pipe".into()], &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{}", io.err());
        }
        #[cfg(not(target_os = "linux"))]
        assert!(std::process::Command::new("mkfifo")
            .arg(sc.path("pipe"))
            .status()
            .unwrap()
            .success());
        std::os::unix::fs::symlink("pipe", sc.path("alias")).unwrap();
        for name in ["pipe", "alias"] {
            assert_eq!(run(&["-p", name], &sc).0, 0);
            assert_eq!(runb(&["-f", name], &sc).0, 1);
        }
        std::fs::write(sc.path("plain"), b"!<fifo>").unwrap();
        assert_eq!(runb(&["-p", "plain"], &sc).0, 1);
        assert_eq!(run(&["-f", "plain"], &sc).0, 0);
        assert_eq!(run(&["-p", "absent"], &sc).0, 1);
    }

    #[test]
    fn file_tests() {
        let sc = ScratchCtx::new("testfile");
        std::fs::write(sc.path("f"), "data").unwrap();
        std::fs::create_dir(sc.path("d")).unwrap();
        assert_eq!(run(&["-e", "f"], &sc).0, 0);
        assert_eq!(run(&["-f", "f"], &sc).0, 0);
        assert_eq!(run(&["-d", "d"], &sc).0, 0);
        assert_eq!(run(&["-s", "f"], &sc).0, 0);
        assert_eq!(run(&["-s", "/nonexistent-xyz"], &sc).0, 1);
        assert_eq!(run(&["-e", "/nonexistent-xyz"], &sc).0, 1);
        assert_eq!(run(&["f", "-nt", "f"], &sc).0, 1);
        assert_eq!(run(&["f", "-ef", "f"], &sc).0, 0);
        assert_eq!(run(&["-x", "d"], &sc).0, 0);
        assert_eq!(run(&["-r", "f"], &sc).0, 0);
        assert_eq!(run(&["-w", "f"], &sc).0, 0);
    }
}

#[cfg(test)]
mod two_arg_tests {
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(args: &[&str]) -> (u32, String, String) {
        let owned: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("test2");
        let ctx = sc.ctx();
        let r = super::test_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn two_arg_non_operator_second_token_gnu_wording() {
        // Probed GNU 9.4: `test --help x` -> "missing argument after 'x'"
        // rc 2; the pilot said "'--help': unary operator expected".
        let (r, _o, e) = run(&["--help", "x"]);
        assert_eq!(r, 2);
        assert!(e.contains("missing argument after 'x'"), "err={e}");

        let (r, _o, e) = run(&["--version", "x"]);
        assert_eq!(r, 2);
        assert!(e.contains("missing argument after 'x'"), "err={e}");

        // first-token shapes keep their GNU wordings
        let (r, _o, e) = run(&["x", "--help"]);
        assert_eq!(r, 2);
        assert!(e.contains("missing argument after '--help'"), "err={e}");

        // `test --foo` is a single non-empty STRING (rc 0)
        let (r, _o, e) = run(&["--foo"]);
        assert_eq!(r, 0);
        assert!(e.is_empty());
    }
}

#[cfg(all(test, windows))]
mod fifo_marker_tests {
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn unary_p_recognizes_the_winuxcmd_fifo_marker() {
        // mkfifo's emulation: "!<fifo>" + FILE_ATTRIBUTE_SYSTEM. The 1.x
        // parser reported it via -p (mkfifo/mknod unit rows pin the shape).
        let sc = ScratchCtx::new("test-fifo");
        let ctx = sc.ctx();
        std::fs::write(sc.path("pipe1"), "!<fifo>payload").unwrap();
        let md = std::fs::metadata(sc.path("pipe1")).unwrap();
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_SYSTEM = 0x4
        let attrs = md.file_attributes();
        std::fs::write(sc.path("pipe1"), "!<fifo>payload").unwrap();
        std::fs::set_permissions(sc.path("pipe1"), {
            let mut perms = std::fs::metadata(sc.path("pipe1")).unwrap().permissions();
            perms.set_readonly(false);
            perms
        })
        .unwrap();
        let _ = attrs;
        // set the SYSTEM attribute via the win32 call the C++ suite uses
        #[link(name = "kernel32")]
        extern "system" {
            fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
        }
        let wide: Vec<u16> = sc
            .path("pipe1")
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let ok = unsafe { SetFileAttributesW(wide.as_ptr(), attrs | 0x4) };
        assert!(ok != 0, "SetFileAttributesW failed");
        let mut io = MemIo::new("");
        let args = ["-p".into(), "pipe1".into()];
        let r = super::test_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0, "-p must recognize the marker FIFO");

        // -f on the FIFO is false (it is not a regular file to the shell)
        let mut io = MemIo::new("");
        let args = ["-f".into(), "pipe1".into()];
        let r = super::test_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 1);
    }
}

// The DOS-device file-test matrix (probe_dos_device is Windows FFI).
#[cfg(windows)]
mod dev_null_device_tests {
    use winux_core::test_support::{MemIo, ScratchCtx};

    /// Run `test` and return its rc for the given argv.
    fn rc(args: &[&str]) -> u32 {
        let owned: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("test-devnull");
        let ctx = sc.ctx();
        super::test_cmd(&owned, &mut io.split(), &ctx).unwrap()
    }

    /// GNU matrix, probed coreutils 9.4 `test` + bash builtin `[` on WSL
    /// (target/probe/gnu-test-devnull.sh): /dev/null is a 666 character
    /// special. Both spellings the product receives — the POSIX spelling
    /// (rubash hands /dev/null verbatim, niubash#346) and the MSYS-rewritten
    /// bare device name (nul/NUL) — must answer identically; the winux-core
    /// device table (winux_core::path, the stat #1570/#1579 boundary) maps
    /// them onto the same NUL record.
    #[test]
    fn gnu_dev_null_matrix() {
        let true_ops = ["-e", "-r", "-w", "-c", "-O", "-G"];
        let false_ops = [
            "-f", "-d", "-s", "-x", "-L", "-h", "-b", "-p", "-S", "-u", "-g", "-k", "-N",
        ];
        for operand in ["/dev/null", "NUL", "nul"] {
            for op in true_ops {
                assert_eq!(rc(&[op, operand]), 0, "{op} {operand} must be true");
            }
            for op in false_ops {
                assert_eq!(rc(&[op, operand]), 1, "{op} {operand} must be false");
            }
        }
    }

    /// The bracket form takes the same operand path.
    #[test]
    fn bracket_form_dev_null() {
        let owned: Vec<std::ffi::OsString> = ["-e", "/dev/null", "]"]
            .iter()
            .map(std::ffi::OsString::from)
            .collect();
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("test-devnull-br");
        let ctx = sc.ctx();
        let r = super::bracket_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
    }

    /// -ef device identity (GNU: /dev/null -ef /dev/null -> 0, -ef
    /// /dev/zero -> 1; corpus test 12-ef-distinct-devices / 13-ef-same-device).
    #[test]
    fn ef_device_identity() {
        assert_eq!(rc(&["NUL", "-ef", "NUL"]), 0);
        assert_eq!(rc(&["nul", "-ef", "NUL"]), 0);
        assert_eq!(rc(&["NUL", "-ef", "CON"]), 1);
        assert_eq!(rc(&["NUL", "-ef", "LPT1"]), 1);
        // device vs ordinary operand is never the same file
        let sc = ScratchCtx::new("test-devnull-ef");
        std::fs::write(sc.path("f"), "x").unwrap();
        assert_eq!(rc2(&sc, &["NUL", "-ef", "f"]), 1);
        assert_eq!(rc2(&sc, &["f", "-ef", "NUL"]), 1);
    }

    /// rc against an explicit scratch dir (shared with the -ef file rows).
    fn rc2(sc: &ScratchCtx, args: &[&str]) -> u32 {
        let owned: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        super::test_cmd(&owned, &mut io.split(), &ctx).unwrap()
    }

    /// Whole-operand rule: a device name under a directory is an ordinary
    /// (missing) file (1.x is_dos_device_name_w), and a device-stem leaf
    /// with an extension is an on-disk name (#1333), never the device.
    #[test]
    fn device_lookalikes_stay_ordinary_files() {
        assert_eq!(rc(&["-e", "dir/NUL"]), 1);
        assert_eq!(rc(&["-c", "dir/NUL"]), 1);
        assert_eq!(rc(&["-e", "NUL.txt"]), 1);
        assert_eq!(rc(&["-e", "NULX"]), 1);
        assert_eq!(rc(&["-e", "COM0"]), 1);
        assert_eq!(rc(&["-e", "COM10"]), 1);
    }

    /// -t never takes the device branch: its argument is an fd number
    /// (GNU: `test -t COM1` -> invalid integer, rc 2).
    #[test]
    fn t_test_stays_fd_test() {
        assert_eq!(rc(&["-t", "NUL"]), 2);
        assert_eq!(rc(&["-t", "99"]), 1);
    }
}
