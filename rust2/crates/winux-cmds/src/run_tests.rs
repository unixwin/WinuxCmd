//! The canonical entry (#1998): [`run`] is the one dispatch every host uses
//! (CLI driver, Rust hosts, the C shell), and the host's stream facts reach
//! each command through `ctx.host` — no per-command side doors.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};

use winux_core::host::{HostServices, MapHost};
use winux_core::test_support::{os, MemIo, ScratchCtx};
use winux_core::{Ctx, Io, Outcome, StdinKind, StdinMeta, StdioMeta};

use crate::{lookup, registry, run};

/// One run through the canonical entry with `host` answering for the
/// injected streams: (status, stdout, stderr); status `None` = unknown.
fn run_with(
    host: &dyn HostServices,
    sc: &ScratchCtx,
    name: &str,
    args: &[&str],
    stdin: &str,
) -> (Option<u32>, String, String) {
    let mut io = MemIo::new(stdin);
    let ctx = Ctx::with_host(sc.dir.clone(), &sc.env, host);
    let outcome = run(name, &os(args), &mut io.split(), &ctx);
    (outcome.map(|o| o.status()), io.out(), io.err())
}

fn console(tty: [bool; 3]) -> MapHost {
    MapHost {
        stdio: StdioMeta::with_tty(tty),
        ..MapHost::default()
    }
}

#[test]
fn registry_rows_are_unique_and_resolvable() {
    let mut seen = BTreeSet::new();
    for (name, _) in registry() {
        assert!(seen.insert(*name), "duplicate registry row: {name}");
        assert!(lookup(name).is_some(), "{name} does not resolve");
    }
    assert!(seen.contains("tail") && seen.contains("[") && seen.contains("fgrep"));
    assert!(lookup("no-such-command").is_none());
}

#[test]
fn unknown_name_is_none_and_touches_nothing() {
    let sc = ScratchCtx::new("run-unknown");
    let (status, out, err) = run_with(&MapHost::default(), &sc, "no-such-command", &["x"], "in");
    assert_eq!(status, None);
    assert!(out.is_empty() && err.is_empty());
}

#[test]
fn run_reports_the_command_status_and_output() {
    let sc = ScratchCtx::new("run-status");
    let host = MapHost::default();
    assert_eq!(run_with(&host, &sc, "true", &[], "").0, Some(0));
    assert_eq!(run_with(&host, &sc, "false", &[], "").0, Some(1));
    let (status, out, _) = run_with(&host, &sc, "basename", &["a/b/c"], "");
    assert_eq!((status, out.as_str()), (Some(0), "c\n"));
    // stdin arrives through the injected handle only
    let (status, out, _) = run_with(&host, &sc, "sort", &[], "b\na\n");
    assert_eq!((status, out.as_str()), (Some(0), "a\nb\n"));
    // usage errors are the command's own status, not a boundary failure
    let (status, _, err) = run_with(&host, &sc, "basename", &[], "");
    assert_eq!(status, Some(1));
    assert!(err.contains("basename: missing operand"), "err={err}");
}

/// A stdout whose reader went away.
struct ClosedPipe;

impl Write for ClosedPipe {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(ErrorKind::BrokenPipe, "reader gone"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A stdout whose write fails with a non-pipe IO error.
struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("injected write failure"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_broken_pipe_handle_is_outcome_io_141() {
    let sc = ScratchCtx::new("run-broken-pipe");
    let ctx = sc.ctx();
    let mut stdin: &[u8] = &[];
    let mut stdout = ClosedPipe;
    let mut stderr: Vec<u8> = Vec::new();
    let mut io = Io::new(&mut stdin, &mut stdout, &mut stderr);
    let outcome = run("basename", &os(&["a/b"]), &mut io, &ctx).expect("registered");
    assert!(
        matches!(&outcome, Outcome::Io(e) if e.kind() == ErrorKind::BrokenPipe),
        "{outcome:?}"
    );
    assert_eq!(outcome.status(), winux_core::SIGPIPE_STATUS);
}

#[test]
fn a_non_pipe_io_error_is_outcome_io_125() {
    let sc = ScratchCtx::new("run-broken-other");
    let ctx = sc.ctx();
    let mut stdin: &[u8] = &[];
    let mut stdout = FailingWriter;
    let mut stderr: Vec<u8> = Vec::new();
    let mut io = Io::new(&mut stdin, &mut stdout, &mut stderr);
    let outcome = run("basename", &os(&["a/b"]), &mut io, &ctx).expect("registered");
    assert!(
        matches!(&outcome, Outcome::Io(e) if e.kind() == ErrorKind::Other),
        "{outcome:?}"
    );
    assert_eq!(outcome.status(), winux_core::ABI_FAILURE_STATUS);
}

#[test]
fn host_stdio_classes_reach_tty_and_test() {
    let sc = ScratchCtx::new("run-stdio");
    let pipe = MapHost::default();
    let tty_in_out = console([true, true, false]);
    let (status, out, _) = run_with(&pipe, &sc, "tty", &[], "");
    assert_eq!((status, out.as_str()), (Some(1), "not a tty\n"));
    let (status, out, _) = run_with(&tty_in_out, &sc, "tty", &[], "");
    assert_eq!((status, out.as_str()), (Some(0), "con\n"));
    assert_eq!(run_with(&pipe, &sc, "test", &["-t", "1"], "").0, Some(1));
    assert_eq!(
        run_with(&tty_in_out, &sc, "test", &["-t", "1"], "").0,
        Some(0)
    );
    assert_eq!(
        run_with(&tty_in_out, &sc, "[", &["-t", "0", "]"], "").0,
        Some(0)
    );
    assert_eq!(
        run_with(&tty_in_out, &sc, "[", &["-t", "2", "]"], "").0,
        Some(1)
    );
}

#[test]
fn host_stdin_tty_gates_the_rm_write_protect_prompt() {
    // rm's default RMI_SOMETIMES mode prompts for a write-protected file
    // only when stdin is a terminal (rm.c:198-199): the host's fd-0 class.
    let sc = ScratchCtx::new("run-rm-tty");
    let read_only = |name: &str| {
        let p = sc.path(name);
        std::fs::write(&p, "x").unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&p, perms).unwrap();
    };
    read_only("kept");
    let (status, _, err) = run_with(&console([true, false, false]), &sc, "rm", &["kept"], "n\n");
    assert_eq!(status, Some(0));
    assert_eq!(err, "rm: remove write-protected regular file 'kept'? ");
    assert!(sc.path("kept").exists());
    read_only("gone");
    let (status, _, err) = run_with(&MapHost::default(), &sc, "rm", &["gone"], "");
    assert_eq!((status, err.as_str()), (Some(0), ""));
    assert!(!sc.path("gone").exists());
}

#[test]
fn host_stdin_class_reaches_tail() {
    // `tail -f -` follows a Disk-class stdin by descriptor (tail.c S_ISREG):
    // the host-named file is empty while the injected stream carried three
    // lines, so the follow check reports GNU's truncation notice. The same
    // run with the default pipe class ignores -f (ignore_fifo_and_pipe).
    let sc = ScratchCtx::new("run-tail-stdin");
    let file = sc.path("in");
    std::fs::write(&file, "").unwrap();
    let disk = MapHost {
        stdin: StdinMeta {
            kind: StdinKind::Disk,
            follow_path: Some(file),
        },
        ..MapHost::default()
    };
    let args = ["-f", "--pid=2147483647", "-"];
    let (status, out, err) = run_with(&disk, &sc, "tail", &args, "1\n2\n3\n");
    assert_eq!(
        (status, out.as_str(), err.as_str()),
        (
            Some(0),
            "1\n2\n3\n",
            "tail: 'standard input': file truncated\n"
        )
    );
    let (status, out, err) = run_with(&MapHost::default(), &sc, "tail", &args, "1\n2\n3\n");
    assert_eq!(
        (status, out.as_str(), err.as_str()),
        (Some(0), "1\n2\n3\n", "")
    );
}

#[test]
fn host_stdio_classes_reach_newer_commands() {
    let sc = ScratchCtx::new("run-new-stdio");
    let tty = console([true, true, false]);
    let pipe = MapHost::default();
    // less speaks GNU's missing-filename line since #1999 item 12;
    // more keeps its own wording.
    for (name, needle) in [
        ("less", "Missing filename (\"less --help\" for help)"),
        ("more", "missing filename or piped input"),
    ] {
        let (status, _, err) = run_with(&tty, &sc, name, &[], "");
        assert_eq!(status, Some(1), "{name}");
        assert!(err.contains(needle), "{name}: {err}");
        assert_eq!(run_with(&pipe, &sc, name, &[], "").0, Some(0));
    }
    std::fs::create_dir(sc.path("subdir")).unwrap();
    let (_, colored, _) = run_with(&tty, &sc, "tree", &["-C"], "");
    let (_, plain, _) = run_with(&pipe, &sc, "tree", &["-C"], "");
    assert!(colored.contains('\x1b'));
    assert!(!plain.contains('\x1b'));

    std::fs::write(sc.path("one"), "one\n").unwrap();
    std::fs::write(sc.path("two"), "two\n").unwrap();
    let args = ["-u", "--color=auto", "one", "two"];
    let (status, colored, _) = run_with(&tty, &sc, "diff", &args, "");
    assert_eq!(status, Some(1));
    assert!(colored.contains('\x1b'));
    assert!(!run_with(&pipe, &sc, "diff", &args, "").1.contains('\x1b'));

    std::fs::write(sc.path("tool.exe"), "").unwrap();
    let args = ["--tty-only", "tool"];
    let (status, out, _) = run_with(&tty, &sc, "which", &args, "");
    assert_eq!(status, Some(0));
    assert!(out.contains("tool.exe"));
    assert!(run_with(&pipe, &sc, "which", &args, "").1.is_empty());
}

struct PagerHost(winux_core::ConsoleSize);

impl HostServices for PagerHost {
    fn stdio(&self) -> StdioMeta {
        StdioMeta::with_tty([true, true, false])
    }

    fn console_size(&self) -> winux_core::ConsoleSize {
        self.0
    }
}

#[test]
fn host_console_geometry_reaches_less() {
    let sc = ScratchCtx::new("run-less-size");
    std::fs::write(sc.path("four.txt"), "l1\nl2\nl3\nl4\n").unwrap();
    let tall = PagerHost(winux_core::ConsoleSize::new(80, 5));
    let short = PagerHost(winux_core::ConsoleSize::new(80, 3));
    let args = ["-F", "four.txt"];
    assert_eq!(
        run_with(&tall, &sc, "less", &args, "q").1,
        "l1\nl2\nl3\nl4\n"
    );
    let (status, out, _) = run_with(&short, &sc, "less", &args, "q");
    assert_eq!(status, Some(0));
    assert!(out.starts_with("l1\nl2\n"));
    assert!(out.contains("four.txt"));
}

/// A host whose stdout can be retimed; records every request.
#[derive(Default)]
struct RetimeHost {
    calls: RefCell<Vec<(Option<u64>, Option<u64>)>>,
}

impl HostServices for RetimeHost {
    fn set_stdout_times(&self, atime: Option<u64>, mtime: Option<u64>) -> Result<(), u32> {
        self.calls.borrow_mut().push((atime, mtime));
        Ok(())
    }
}

#[test]
fn host_stdout_retiming_reaches_touch_dash() {
    let sc = ScratchCtx::new("run-touch-dash");
    let host = RetimeHost::default();
    let (status, out, err) = run_with(&host, &sc, "touch", &["-d", "@1000000000", "-m", "-"], "");
    assert_eq!((status, out.as_str(), err.as_str()), (Some(0), "", ""));
    // FILETIME ticks of the epoch second 1e9; -m leaves the atime alone.
    let want = 1_000_000_000u64 * 10_000_000 + 116_444_736_000_000_000;
    assert_eq!(*host.calls.borrow(), vec![(None, Some(want))]);
    // A capture-buffer stdout (the default host) cannot be retimed.
    let (status, _, err) = run_with(&MapHost::default(), &sc, "touch", &["-"], "");
    assert_eq!(status, Some(1));
    assert_eq!(err, "touch: setting times of '-': Invalid argument\n");
}

#[test]
fn host_expand_wildcards_opt_out_stops_secondary_globbing() {
    let mut sc = ScratchCtx::new("run-no-secondary-glob");
    std::fs::write(sc.path("a1.txt"), "one\n").unwrap();
    std::fs::write(sc.path("a2.txt"), "two\n").unwrap();
    // Even if WINUX_SHELL_GLOB=native is present in env, the host-level
    // opt-out must prevent secondary wildcard expansion in commands.
    sc.env.set("WINUX_SHELL_GLOB", "native");

    let no_glob = MapHost {
        expand_wildcards: false,
        ..MapHost::default()
    };

    for cmd in ["cat", "head", "ls"] {
        let (status_default, out_default, err_default) =
            run_with(&MapHost::default(), &sc, cmd, &["a*.txt"], "");
        assert_eq!(
            status_default,
            Some(0),
            "{cmd} default should expand: err={err_default}"
        );
        assert!(!out_default.is_empty(), "{cmd} default should emit output");

        let (status_off, out_off, err_off) = run_with(&no_glob, &sc, cmd, &["a*.txt"], "");
        assert_ne!(
            status_off,
            Some(0),
            "{cmd} with expand_wildcards=false must not expand a*.txt"
        );
        assert!(
            out_off.is_empty(),
            "{cmd} with expand_wildcards=false wrote stdout: {out_off:?}"
        );
        assert!(
            err_off.contains("a*.txt"),
            "{cmd} diagnostic should name literal operand: {err_off:?}"
        );
    }
}

#[test]
fn path_applets_keep_gnu_operands_at_the_rust_boundary() {
    // Hosts may interpret drive and UNC names differently. At run() only
    // '/' separates components, even when the host is Windows.
    let sc = ScratchCtx::new("run-path-applets");
    let host = MapHost::default();
    let cases: &[(&str, &[&str], &str)] = &[
        ("dirname", &["C:/", "C:foo", "C:/a/b///"], ".\n.\nC:/a\n"),
        (
            "basename",
            &["-a", "C:/", "C:foo", "C:/a/b///"],
            "C:\nC:foo\nb\n",
        ),
        (
            "dirname",
            &["//", "//server", "//server/share"],
            "/\n/\n//server\n",
        ),
        ("dirname", &[r"\\server\share\file", r"a\b"], ".\n.\n"),
        (
            "basename",
            &[r"\\server\share\file"],
            "\\\\server\\share\\file\n",
        ),
        ("basename", &[r"a\b.txt", ".txt"], "a\\b\n"),
        ("dirname", &["-z", "--", "", "-z/file"], ".\0-z\0"),
        ("basename", &["-az", "--", "", "-z"], "\0-z\0"),
    ];
    for &(name, args, expected) in cases {
        let (status, out, err) = run_with(&host, &sc, name, args, "");
        assert_eq!(
            (status, out.as_str(), err.as_str()),
            (Some(0), expected, ""),
            "{name} {args:?}"
        );
    }
}
