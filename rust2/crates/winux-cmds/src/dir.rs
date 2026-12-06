//! `dir` and `vdir` — GNU coreutils ls-wrapper semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! `dir` prepends `-C -b` (columns + C-style escapes) and forwards to
//! `ls::run_as("dir", ..)`. `vdir` prepends `-l` (long listing) and forwards
//! to `ls::run_as("vdir", ..)`.
//!
//! GNU builds all three from the same `ls` program with a different
//! `program_name`, so the listing is identical while every diagnostic,
//! `--help` usage line/footer and `--version` line names the invoked
//! program (#1922). Forwarding through `ls::ls_cmd` would stamp `ls:` on
//! `dir`/`vdir` errors, which is what #1922 reports.

use std::ffi::OsString;

use crate::ls;
use winux_core::{CmdResult, Ctx, Io};

pub fn dir_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // GNU's dir_options are {columns, 'C'}, {escape, 'b'} applied BEFORE the
    // user's argv (decode_switches), so those are DEFAULTS, not prepended
    // arguments. ls::run_as applies them for the "dir" program name, which
    // also keeps QUOTING_STYLE able to beat the -b default the way GNU does.
    ls::run_as("dir", args, io, ctx)
}

pub fn vdir_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // `-l` is the DEFAULT, not an override: GNU's vdir_options are
    // {long_format, 'l'}, and decode_switches re-applies them after the
    // user's arguments (ls.c main), so `vdir -1` lists one-per-line while
    // `vdir -C` still forces columns. Prepending "-l" to ls argv cannot
    // express that (every later format flag wins), so vdir is detected in
    // ls::run_as and the default is applied after argument decoding.
    ls::run_as("vdir", args, io, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn dir_and_vdir_list_files_with_expected_defaults() {
        let sc = ScratchCtx::new("dir-vdir-test");
        std::fs::create_dir_all(sc.path("test data")).unwrap();
        std::fs::write(sc.path("plain.txt"), b"hello").unwrap();
        let ctx = sc.ctx();

        let mut io_dir = MemIo::new("");
        let rc_dir = dir_cmd(
            &[OsString::from("-d"), OsString::from("test data")],
            &mut io_dir.split(),
            &ctx,
        )
        .unwrap();
        assert_eq!(rc_dir, 0);
        assert!(io_dir.err().is_empty());
        assert!(io_dir.out().contains("test\\ data"));

        let mut io_vdir = MemIo::new("");
        let rc_vdir = vdir_cmd(&[], &mut io_vdir.split(), &ctx).unwrap();
        assert_eq!(rc_vdir, 0);
        assert!(io_vdir.err().is_empty());
        assert!(io_vdir.out().contains("total "));
        assert!(io_vdir.out().contains("plain.txt"));
    }

    /// #1922: the wrapper entry points themselves must not stamp `ls:` on
    /// a missing operand — they carry the invoked name, like GNU.
    #[test]
    fn issue1922_dir_and_vdir_wrappers_carry_their_own_name() {
        let sc = ScratchCtx::new("issue1922-dirwrappers");
        let ctx = sc.ctx();
        for (prog, run) in [
            (
                "dir",
                dir_cmd as fn(&[OsString], &mut Io, &Ctx) -> CmdResult,
            ),
            (
                "vdir",
                vdir_cmd as fn(&[OsString], &mut Io, &Ctx) -> CmdResult,
            ),
        ] {
            let args = [OsString::from("missing_xyz")];
            let mut io = MemIo::new("");
            let rc = run(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 2, "{prog}: exit status");
            assert_eq!(
                io.err(),
                format!("{prog}: cannot access 'missing_xyz': No such file or directory\n"),
                "{prog}: stderr"
            );
        }
    }

    /// #1922: `-l` is vdir's DEFAULT, not a prepended override. GNU applies
    /// the vdir option table after the user's argv, so `vdir -1` lists one
    /// per line (forwarding "-l" as an argument would keep long format).
    #[test]
    fn issue1922_vdir_long_format_is_a_default_not_an_override() {
        let sc = ScratchCtx::new("issue1922-vdirfmt");
        std::fs::write(sc.path("a.txt"), "x").unwrap();
        std::fs::write(sc.path("b.txt"), "y").unwrap();
        let ctx = sc.ctx();
        let run = |args: &[&str]| {
            let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
            let mut io = MemIo::new("");
            let rc = vdir_cmd(&owned, &mut io.split(), &ctx).unwrap();
            (rc, io.out())
        };

        // No format flag: the default is long.
        let (rc, out) = run(&[]);
        assert_eq!(rc, 0);
        assert!(out.contains("total "), "default must be long: {out:?}");
        assert!(out.contains("a.txt"));

        // -1 must beat the default (GNU: one name per line).
        let (rc, out) = run(&["-1"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "a.txt\nb.txt\n", "-1 must override the default");

        // -C must also beat the default.
        let (rc, out) = run(&["-C"]);
        assert_eq!(rc, 0);
        assert!(!out.contains("total "), "-C must drop long format: {out:?}");
        assert!(out.contains("a.txt  b.txt"), "columns: {out:?}");
    }

    /// #1922: `--zero` alone falls back to one-per-line on vdir (GNU
    /// decode_switches does not let the long default meet --zero).
    #[test]
    fn issue1922_vdir_zero_falls_back_to_one_per_line() {
        let sc = ScratchCtx::new("issue1922-vdirzero");
        std::fs::write(sc.path("a.txt"), "x").unwrap();
        std::fs::write(sc.path("b.txt"), "y").unwrap();
        let ctx = sc.ctx();
        let owned = vec![OsString::from("--zero")];
        let mut io = MemIo::new("");
        let rc = vdir_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "a.txt\0b.txt\0", "stderr: {:?}", io.err());
        assert!(io.err().is_empty());
    }

    /// #1922: `dir` keeps its -C -b defaults and is not touched by the
    /// vdir default logic.
    #[test]
    fn issue1922_dir_default_format_is_unchanged() {
        let sc = ScratchCtx::new("issue1922-dirfmt");
        std::fs::write(sc.path("a.txt"), "x").unwrap();
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = dir_cmd(&[], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        let out = io.out();
        assert!(out.contains("a.txt"));
        assert!(!out.contains("total "), "dir default is not long: {out:?}");
    }

    /// #1922 follow-up: both wrappers carry GNU's `-b` DEFAULT, not just
    /// `vdir`'s `-l`. GNU's option tables are dir={columns,escape} and
    /// vdir={long_format,escape}, so a name with a space renders
    /// `sp\ ace.txt` -- the pre-fix port applied no escape default at all
    /// and printed a raw space (found by the dir.tsv/vdir.tsv gate replay
    /// against WSL coreutils 9.4, 2026-12-05).
    #[test]
    fn dir_and_vdir_default_to_escape_quoting() {
        let sc = ScratchCtx::new("dirvdir-escape-default");
        std::fs::write(sc.path("sp ace.txt"), "x").unwrap();
        let ctx = sc.ctx();
        for (prog, run) in [
            (
                "dir",
                dir_cmd as fn(&[OsString], &mut Io, &Ctx) -> CmdResult,
            ),
            (
                "vdir",
                vdir_cmd as fn(&[OsString], &mut Io, &Ctx) -> CmdResult,
            ),
        ] {
            // -1 keeps the comparison to one name per line (dir would
            // otherwise pad its single column).
            let args = [OsString::from("-1")];
            let mut io = MemIo::new("");
            let rc = run(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 0, "{prog}: exit status");
            assert_eq!(io.out(), "sp\\ ace.txt\n", "{prog}: escape default");
        }
    }

    /// #1922 follow-up: `-N` and an explicit `--quoting-style` still beat the
    /// escape default (GNU probed: `dir -1 -N` prints the raw space, and
    /// `dir --quoting-style=shell` quotes with single quotes).
    #[test]
    fn dir_and_vdir_explicit_quoting_beats_the_escape_default() {
        let sc = ScratchCtx::new("dirvdir-escape-override");
        std::fs::write(sc.path("sp ace.txt"), "x").unwrap();
        let ctx = sc.ctx();
        for (prog, run) in [
            (
                "dir",
                dir_cmd as fn(&[OsString], &mut Io, &Ctx) -> CmdResult,
            ),
            (
                "vdir",
                vdir_cmd as fn(&[OsString], &mut Io, &Ctx) -> CmdResult,
            ),
        ] {
            let cases: [(&str, &[&str], &str); 2] = [
                ("-N", &["-1", "-N"], "sp ace.txt\n"),
                (
                    "--quoting-style=shell",
                    &["-1", "--quoting-style=shell"],
                    "'sp ace.txt'\n",
                ),
            ];
            for (label, argv, want) in cases {
                let owned: Vec<OsString> = argv.iter().map(OsString::from).collect();
                let mut io = MemIo::new("");
                let rc = run(&owned, &mut io.split(), &ctx).unwrap();
                assert_eq!(rc, 0, "{prog} {label}: exit status");
                assert_eq!(io.out(), want, "{prog} {label}: explicit style must win");
            }
        }
    }

    /// #1922: `--help` names the wrapper in the usage line and footer.
    #[test]
    fn issue1922_dir_help_names_the_wrapper() {
        let sc = ScratchCtx::new("issue1922-dirhelp");
        let ctx = sc.ctx();
        let mut io = MemIo::new("");
        let rc = dir_cmd(&[OsString::from("--help")], &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        let out = io.out();
        assert!(
            out.starts_with("Usage: dir [OPTION]... [FILE]...\n"),
            "usage line: {:?}",
            out.lines().next()
        );
        assert!(
            out.contains("info '(coreutils) dir invocation'"),
            "footer info line"
        );
    }
}
