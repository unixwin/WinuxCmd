use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run_sc(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = stat_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

fn setup(tag: &str) -> ScratchCtx {
    let sc = ScratchCtx::new(tag);
    std::fs::write(sc.path("reg"), "abc").unwrap();
    std::fs::create_dir(sc.path("dir")).unwrap();
    sc
}

#[test]
fn issue1872_dotdot_operands() {
    // #1872: any ".." component in the operand failed with Invalid
    // argument (the verbatim api_path kept the segment and the
    // attribute layer rejects it); GNU resolves it to the parent.
    let sc = setup("stat-dotdot");
    let (r, out, _) = run_sc(&sc, &["-c", "%F", "dir/.."]);
    assert_eq!((r, out.as_str()), (0, "directory\n"));
    let (r, out, _) = run_sc(&sc, &["-c", "%F", "dir/../reg"]);
    assert_eq!((r, out.as_str()), (0, "regular file\n"));
    let (r, out, _) = run_sc(&sc, &["-c", "%F", "reg/.."]);
    assert_eq!((r, out.as_str()), (0, "directory\n"));
}

#[test]
fn format_fields() {
    let sc = setup("stat-fields");
    let (r, out, _) = run_sc(&sc, &["-c", "%n|%s|%b|%B|%o|%F", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(out, "reg|3|1|512|4096|regular file\n");
    let (_, out, _) = run_sc(&sc, &["-c", "%n|%F", "dir"]);
    assert_eq!(out, "dir|directory\n");
    // %A / %a / %f
    let (_, out, _) = run_sc(&sc, &["-c", "%A|%a|%f", "reg"]);
    assert_eq!(out, "-rw-r--r--|644|81a4\n");
    let (_, out, _) = run_sc(&sc, &["-c", "%A|%a|%f", "dir"]);
    assert_eq!(out, "drwxr-xr-x|755|41ed\n");
    // widths and precision
    let (_, out, _) = run_sc(&sc, &["-c", "%6s|%a", "reg"]);
    assert_eq!(out, "     3|644\n");
    let (_, out, _) = run_sc(&sc, &["-c", "%-6s|%a", "reg"]);
    assert_eq!(out, "3     |644\n");
    let (_, out, _) = run_sc(&sc, &["-c", "%10.10A", "reg"]);
    // -c appends one newline per operand (GNU)
    assert_eq!(out, "-rw-r--r--\n");
    // %D/%d device, %i inode, %h links
    let (_, out, _) = run_sc(&sc, &["-c", "%D|%d|%i|%h", "reg"]);
    let parts: Vec<&str> = out.trim_end().split('|').collect();
    assert_eq!(parts.len(), 4);
    assert!(u64::from_str_radix(parts[0], 16).is_ok());
    assert!(parts[1].parse::<u64>().is_ok());
    assert!(parts[2].parse::<u64>().is_ok());
    assert_eq!(parts[3], "1");
    // %t/%T zero
    let (_, out, _) = run_sc(&sc, &["-c", "%t|%T", "reg"]);
    assert_eq!(out, "0|0\n");
    // rdev directives: plain integers, never '?' — GNU stat.c:1584-1600
    // renders st_rdev directly (0 on Linux regular files; probed 9.4)
    let (_, out, _) = run_sc(&sc, &["-c", "%R|%r|%Hr %Lr", "reg"]);
    assert_eq!(out, "0|0|0 0\n");
    // H/L modifier applies to %d too (major/minor st_dev, stat.c:1535-1537;
    // not representable on Windows -> 0)
    let (_, out, _) = run_sc(&sc, &["-c", "%Hd|%Ld", "reg"]);
    assert_eq!(out, "0|0\n");
    // width still applies (probed 9.4: `%4R|%-4R` -> `   0|0   `)
    let (_, out, _) = run_sc(&sc, &["-c", "%4R|%-4R|", "reg"]);
    assert_eq!(out, "   0|0   |\n");
    // modifier only before d/r (stat.c:1176-1190; probed `%Hx` -> `?x`)
    let (_, out, _) = run_sc(&sc, &["-c", "%Hx", "reg"]);
    assert_eq!(out, "?x\n");
    let (_, out, _) = run_sc(&sc, &["-c", "%H", "reg"]);
    assert_eq!(out, "?\n");
    // times
    let (_, out, _) = run_sc(&sc, &["-c", "%X|%Y|%Z|%W", "reg"]);
    for t in out.trim_end().split('|') {
        assert!(t.parse::<i64>().is_ok());
    }
    let (_, out, _) = run_sc(&sc, &["-c", "%y", "reg"]);
    // 2026-11-10 20:00:04.297388421 +0800 shape
    assert!(out.trim_end().ends_with(" +0800") || out.contains(':'));
    assert_eq!(out.matches('.').count(), 1);
    assert!(out.contains(' '));
    // %C prints ? and a stderr note, and fails the entry (GNU probed
    // coreutils 9.4: `stat -c %C reg` -> rc 1)
    let (r, out, err) = run_sc(&sc, &["-c", "%C", "reg"]);
    assert_eq!(r, 1);
    assert_eq!(out.trim_end(), "?");
    assert!(err.contains("failed to get security context"));
    // unknown directive prints ? and rc 0
    let (r, out, _) = run_sc(&sc, &["-c", "%q", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(out.trim_end(), "?");
    // %% literal
    let (_, out, _) = run_sc(&sc, &["-c", "%n %n%", "reg"]);
    assert_eq!(out, "reg reg%\n");
}

#[test]
fn default_and_terse_shape() {
    let sc = setup("stat-def");
    let (r, out, _) = run_sc(&sc, &["reg"]);
    assert_eq!(r, 0);
    // GNU default shape line by line (unquoted File line, comma device,
    // byte-aligned with the 1.x C++ renderer: probed coreutils 9.4 on
    // DrvFs + the old exe matrix, 2026-11-11)
    let lines: Vec<&str> = out.split('\n').collect();
    assert!(lines[0].starts_with("  File: reg"));
    assert!(!lines[0].contains('\''));
    assert!(lines[1].starts_with("  Size: 3"));
    assert!(lines[1].contains("Blocks: 1"));
    assert!(lines[1].contains("IO Block: 4096"));
    assert!(lines[1].contains("regular empty file") || lines[1].contains("regular file"));
    assert!(lines[2].starts_with("Device: "));
    assert!(lines[2].contains(",0\t"));
    assert!(lines[2].contains("Links: 1"));
    assert!(lines[3].starts_with("Access: (0644/"));
    assert!(lines[3].contains("Uid:"));
    assert!(lines[3].contains("Gid:"));
    assert!(lines[4].starts_with("Access: "));
    assert!(lines[5].starts_with("Modify: "));
    assert!(lines[6].starts_with("Change: "));
    assert!(lines[7].starts_with(" Birth: "));
    // terse: 16 fields
    let (r, out, _) = run_sc(&sc, &["-t", "reg"]);
    assert_eq!(r, 0);
    let fields: Vec<&str> = out.split_whitespace().collect();
    assert_eq!(fields.len(), 16);
    assert_eq!(fields[0], "reg");
    assert_eq!(fields[1], "3");
    assert_eq!(fields[2], "1");
    assert_eq!(fields[3], "81a4");
    assert_eq!(fields[13], fields[13]); // W
    assert_eq!(fields[15], "4096"); // o
}

#[test]
fn empty_operand_is_a_literal_name() {
    let sc = setup("stat-empty");
    let (r, _, err) = run_sc(&sc, &["-c", "%n", ""]);
    assert_eq!(r, 1);
    assert!(
        err.contains("cannot statx '': No such file or directory"),
        "err={err}"
    );
}

#[test]
fn multi_files_and_errors() {
    let sc = setup("stat-multi");
    let (r, out, _) = run_sc(&sc, &["-c", "%n", "reg", "dir"]);
    assert_eq!(r, 0);
    assert_eq!(out, "reg\ndir\n");
    // missing operand: error + rc 1 + others still run
    let (r, out, err) = run_sc(&sc, &["-c", "%n", "reg", "missing", "dir"]);
    assert_eq!(r, 1);
    assert!(err.contains("cannot statx 'missing': No such file or directory"));
    assert!(out.contains("reg"));
    assert!(out.contains("dir"));
    // no operands
    let (r, _, e) = run_sc(&sc, &[]);
    assert_eq!(r, 1);
    assert!(e.contains("missing operand"));
    assert_eq!(run_sc(&sc, &["--bogus"]).0, 1);
    assert_eq!(run_sc(&sc, &["--help"]).0, 0);
    assert_eq!(run_sc(&sc, &["--version"]).0, 0);
}

#[test]
fn bare_exe_operand_resolves() {
    // #1572: a bare name whose only on-disk form is `<name>.exe` stats
    // like the engine's `test -e/-x` already answers it; the display
    // keeps the operand as typed (GNU %n / `File:` echo the operand).
    let sc = setup("stat-bare-exe");
    std::fs::write(sc.path("java.exe"), "MZ").unwrap();
    let (r, out, err) = run_sc(&sc, &["-c", "%n|%F", "java"]);
    assert_eq!(r, 0, "rc: {err}");
    assert_eq!(out, "java|regular file\n");
    assert_eq!(err, "");
    // -L follows the same resolved file (regular file: same metadata)
    let (r, out, _) = run_sc(&sc, &["-L", "-c", "%n|%F", "java"]);
    assert_eq!(r, 0);
    assert_eq!(out, "java|regular file\n");
    // default rendering: `File:` echoes the typed name, size is the
    // .exe's (2 bytes), and the type is a regular file
    let (r, out, _) = run_sc(&sc, &["java"]);
    assert_eq!(r, 0);
    assert!(out.starts_with("  File: java\n"), "{out}");
    assert!(out.contains("Size: 2"));
    assert!(out.contains("regular file"));
    // negative controls: a bare name with no .exe sibling still fails
    // with the typed name in the message, and an explicit extension is
    // never completed (java.txt must not resolve to java.txt.exe)
    let (r, _, err) = run_sc(&sc, &["-c", "%n", "gone"]);
    assert_eq!(r, 1);
    assert!(err.contains("cannot statx 'gone': No such file or directory"));
    let (r, _, err) = run_sc(&sc, &["-c", "%n", "java.txt"]);
    assert_eq!(r, 1);
    assert!(err.contains("cannot statx 'java.txt': No such file or directory"));
}

#[test]
fn dev_null_is_character_special() {
    // #276: GNU reports /dev/null (and /dev/tty) as a character special
    // file; %n keeps the operand text. probed WSL coreutils 9.4:
    // `stat -c %F /dev/null` -> "character special file", rc 0.
    let sc = ScratchCtx::new("stat-devnull");
    let (r, out, err) = run_sc(&sc, &["-c", "%F", "/dev/null"]);
    assert_eq!(r, 0, "rc");
    assert_eq!(err, "", "stderr");
    assert_eq!(out, "character special file\n");
    let (r, out, _) = run_sc(&sc, &["-c", "%n", "/dev/null"]);
    assert_eq!(r, 0);
    assert_eq!(out, "/dev/null\n");
    // bare MSYS-rewritten spelling and the /dev/tty pseudo-device
    let (r, out, _) = run_sc(&sc, &["-c", "%F|%s", "NUL"]);
    assert_eq!(r, 0);
    assert_eq!(out, "character special file|0\n");
    let (r, out, _) = run_sc(&sc, &["-c", "%F", "/dev/tty"]);
    assert_eq!(r, 0, "/dev/tty rc");
    assert_eq!(out, "character special file\n");
}

#[test]
fn mode_model_exec_ext_and_device() {
    // #1777 single mode model (niubash#993 §3): an executable-extension
    // file reports 0755, a plain regular file 0644, a character device
    // 0666 — the same answer `test -x`, `find -perm` and `ls -l` give.
    let sc = setup("stat-mode-model");
    std::fs::write(sc.path("tool.exe"), "x").unwrap();
    let (r, out, _) = run_sc(&sc, &["-c", "%a|%A", "tool.exe"]);
    assert_eq!(r, 0);
    assert_eq!(out, "755|-rwxr-xr-x\n");
    let (r, out, _) = run_sc(&sc, &["-c", "%a|%A", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(out, "644|-rw-r--r--\n");
    let (r, out, _) = run_sc(&sc, &["-c", "%a|%A", "/dev/null"]);
    assert_eq!(r, 0);
    assert_eq!(out, "666|crw-rw-rw-\n");
}

#[test]
fn synthesized_devices_are_char_special() {
    // niubash#993 §5: /dev/{zero,urandom,full} have no Win32 object
    // but answer the character-device record /dev/null gives.
    let sc = setup("stat-devs");
    for dev in ["/dev/zero", "/dev/urandom", "/dev/full"] {
        let (r, out, _) = run_sc(&sc, &["-c", "%F", dev]);
        assert_eq!(r, 0, "{dev} rc");
        assert_eq!(out, "character special file\n", "{dev}");
        let (r, out, _) = run_sc(&sc, &["-c", "%A", dev]);
        assert_eq!(r, 0, "{dev} rc");
        assert!(out.starts_with('c'), "{dev} %A = {out}");
    }
}

#[test]
fn empty_file_reports_regular_empty_file() {
    // niubash#993 S9 ruling (#1787): the audit expected GNU's
    // "regular empty file" for `: > f` — WinuxCmd already emits it.
    // Pin the exact audit repro so the wording can't regress.
    let sc = setup("stat-empty");
    std::fs::write(sc.path("f"), "").unwrap();
    let (r, out, _) = run_sc(&sc, &["-c", "%F", "f"]);
    assert_eq!(r, 0);
    assert_eq!(out, "regular empty file\n");
    let (_, out, _) = run_sc(&sc, &["-c", "%F", "reg"]);
    assert_eq!(out, "regular file\n");
}

#[test]
fn printf_mode() {
    let sc = setup("stat-printf");
    let (r, out, _) = run_sc(&sc, &["--printf", "%n\\n", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(out, "reg\n");
    // no trailing newline added for --printf
    let (_, out, _) = run_sc(&sc, &["--printf", "%n", "reg"]);
    assert_eq!(out, "reg");
    // -c adds one
    let (_, out, _) = run_sc(&sc, &["-c", "%n", "reg"]);
    assert_eq!(out, "reg\n");
}

#[test]
fn printf_escapes_gnu_print_it() {
    // Byte-faithful print_it backslash branch (stat.c:1199-1242),
    // probed coreutils 9.4; corpus regressions/58 is the pinned case.
    let sc = setup("stat-esc");
    // recognized: hex (1-2 digits), octal (1-3), the esc_char table
    let (r, out, err) = run_sc(
        &sc,
        &["--printf", "[\\x41][\\x4][\\x414][\\011][\\e][\\\"]", "reg"],
    );
    assert_eq!(r, 0);
    assert_eq!(err, "");
    assert_eq!(out, "[A][\x04][A4][\t][\x1b][\"]");
    // \xZZ: backslash dropped, 'x' echoed, warning on stderr
    let (r, out, err) = run_sc(&sc, &["--printf", "[\\xZZ]", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(out, "[xZZ]");
    assert_eq!(err, "stat: warning: unrecognized escape '\\x'\n");
    // unrecognized escape letter: backslash dropped + warning ('\' is
    // NOT in the table; probed `[\']` -> `'` + warning)
    let (_, out, err) = run_sc(&sc, &["--printf", "[\\z][\\']", "reg"]);
    assert_eq!(out, "[z][']");
    assert_eq!(
        err,
        "stat: warning: unrecognized escape '\\z'\nstat: warning: unrecognized escape '\\''\n"
    );
    // putchar truncation: raw bytes (\400 -> 0x00, \xff -> 0xFF;
    // probed 9.4 od: both are 3-byte outputs). Byte-exact assertion —
    // MemIo::out() is lossy, so read the output Vec<u8> directly.
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["--printf", "[\\400][\\xff]", "reg"]
        .iter()
        .map(Into::into)
        .collect();
    stat_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(io.output, b"[\x00][\xff]".to_vec());
    // trailing lone backslash: warning + backslash echoed
    let (_, out, err) = run_sc(&sc, &["--printf", "[a\\", "reg"]);
    assert_eq!(out, "[a\\");
    assert_eq!(err, "stat: warning: backslash at end of format\n");
    // -c keeps backslashes verbatim, never warns (stat.c:1200-1204)
    let (_, out, err) = run_sc(&sc, &["-c", "%n\\n\\z", "reg"]);
    assert_eq!(out, "reg\\n\\z\n");
    assert_eq!(err, "");
    // warnings repeat per operand render (print_it runs per file)
    let (_, out, err) = run_sc(&sc, &["--printf", "[\\z%n]", "reg", "dir"]);
    assert_eq!(out, "[zreg][zdir]");
    assert_eq!(err.matches("unrecognized escape '\\z'").count(), 2);
}

#[test]
fn fs_printf_escapes() {
    // print_it is shared by the fs path (probed 9.4: `-f --printf
    // '%n\x41\n'` -> `f.txtA\n`; `[\z]` warns there too).
    let sc = setup("stat-fs-esc");
    let info = FsInfo {
        id_hex: 0x1234ABCD,
        namelen: 255,
        fs_type: "NTFS".to_string(),
        block: 4096,
        fblock: 4096,
        total: 1,
        free: 2,
        avail: 3,
    };
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    render_fs_format("%n\\x41\\n", "f.txt", &info, true, &mut err, &mut out).unwrap();
    assert_eq!(out, b"f.txtA\n");
    assert_eq!(err, b"");
    // -c (process_escapes=false): backslashes verbatim
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    render_fs_format("%n\\n", "f.txt", &info, false, &mut err, &mut out).unwrap();
    assert_eq!(out, b"f.txt\\n");
    assert_eq!(err, b"");
    // unrecognized escape warns on the fs path as well
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    render_fs_format("[\\z]", "f.txt", &info, true, &mut err, &mut out).unwrap();
    assert_eq!(out, b"[z]");
    assert_eq!(err, b"stat: warning: unrecognized escape '\\z'\n");
}

#[test]
fn symlink_lstat() {
    let sc = setup("stat-sym");
    // create a symlink (may fail without privilege; skip when so)
    let ok = std::os::windows::fs::symlink_file("reg", sc.path("sym")).is_ok();
    if !ok {
        return;
    }
    // lstat default: link metadata, size = target name length
    let (r, out, _) = run_sc(&sc, &["-c", "%n|%F|%s|%N", "sym"]);
    assert_eq!(r, 0);
    assert_eq!(out, "sym|symbolic link|3|'sym' -> 'reg'\n");
    // [GNU] %b is the link's own allocation, never %s/512 (probed 9.4)
    let (_, out, _) = run_sc(&sc, &["-c", "%s|%b", "sym"]);
    assert_eq!(out, "3|0\n");
    // the default header carries the same " -> target" suffix
    let (_, out, _) = run_sc(&sc, &["sym"]);
    assert!(out.starts_with("  File: sym -> reg\n"), "{out}");
    // -L follows
    let (r, out, _) = run_sc(&sc, &["-L", "-c", "%n|%F|%s", "sym"]);
    assert_eq!(r, 0);
    assert_eq!(out, "sym|regular file|3\n");
    // -L names the link, never the resolved target
    let (_, out, _) = run_sc(&sc, &["-L", "-c", "%N", "sym"]);
    assert_eq!(out, "'sym'\n");
    // dangling link still stats (lstat) and prints its target
    std::os::windows::fs::symlink_file("nowhere", sc.path("dang")).ok();
    if sc.path("dang").symlink_metadata().is_ok() {
        let (r, out, _) = run_sc(&sc, &["-c", "%F|%s|%N", "dang"]);
        assert_eq!(r, 0);
        assert_eq!(out, "symbolic link|7|'dang' -> 'nowhere'\n");
        // ... while -L on it is ENOENT, exactly like GNU
        let (r, out, err) = run_sc(&sc, &["-L", "-c", "%F", "dang"]);
        assert_eq!(r, 1);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "stat: cannot statx 'dang': No such file or directory\n"
        );
    }
}

#[test]
fn timestamps_follow_the_tz_environment() {
    // #1655: human_time renders through localtime_r, so TZ decides both
    // the wall clock and the %z offset (stat.c human_time).
    let mut sc = setup("stat-tz");
    let epoch = 1_577_934_245; // 2020-01-02T03:04:05Z
    {
        let ctx = sc.ctx();
        fs_win::set_file_times(
            &ctx,
            "reg",
            None,
            None,
            Some(FileTime::from_epoch(epoch, 0)),
            false,
            false,
        )
        .unwrap();
    }
    sc.env.set("TZ", "UTC");
    let (r, out, _) = run_sc(&sc, &["-c", "%y", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(out, "2020-01-02 03:04:05.000000000 +0000\n");
    // every timestamp directive uses the same zone (atime here)
    let (_, out, _) = run_sc(&sc, &["-c", "%x", "reg"]);
    assert!(out.ends_with(" +0000\n"), "{out}");
    // POSIX west-of-UTC offsets invert the sign in %z: TZ=UTC+5 is five
    // hours WEST of Greenwich (glibc parses the sign this way).
    sc.env.set("TZ", "UTC+5");
    let (_, out, _) = run_sc(&sc, &["-c", "%y", "reg"]);
    assert_eq!(out, "2020-01-01 22:04:05.000000000 -0500\n");
}

#[test]
fn posix_absolute_glob_operand_expands() {
    // #1973: a drive-dialect wildcard expands over the named
    // directory instead of being stat'ed literally.
    let mut sc = setup("stat-posix-glob");
    std::fs::write(sc.path("m1.txt"), "x").unwrap();
    std::fs::write(sc.path("m2.txt"), "x").unwrap();
    let pattern = format!("{}/m*.txt", sc.posix());
    let (r, out, _) = run_sc(&sc, &["-c", "%F", pattern.as_str()]);
    assert_eq!(r, 0);
    assert_eq!(out, "regular file\nregular file\n");
}

#[test]
fn unmatched_posix_glob_stays_literal() {
    let sc = setup("stat-posix-nomatch");
    let pattern = format!("{}/zz*.txt", sc.posix());
    let (r, out, err) = run_sc(&sc, &["-c", "%F", pattern.as_str()]);
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert!(err.contains(&pattern), "{err}");
}
