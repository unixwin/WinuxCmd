use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str]) -> (u32, String, String) {
    let sc = ScratchCtx::new("touch");
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn issue1872_dotdot_operands() {
    // #1872: touch shared stat's api_path face — any ".." component
    // failed Invalid argument. Creating through a mid ".." and
    // retiming the parent through a trailing ".." both work in GNU.
    let sc = ScratchCtx::new("touch-dotdot");
    std::fs::create_dir(sc.path("dir")).unwrap();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["dir/../newfile"].iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
    assert!(sc.path("newfile").exists());
    let mut io = MemIo::new("");
    let owned: Vec<OsString> = ["dir/.."].iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 0);
}

fn mtime_epoch(sc: &ScratchCtx, name: &str) -> i64 {
    let m = fs_win::file_meta(&sc.ctx(), name, true).unwrap();
    m.mtime.to_epoch().0
}

/// Scripted `touch -` host: records each retime call.
#[derive(Default)]
struct RecordingStdout {
    calls: std::cell::RefCell<Vec<(Option<u64>, Option<u64>)>>,
    result: Option<u32>,
}

impl winux_core::host::HostServices for RecordingStdout {
    fn set_stdout_times(&self, atime: Option<u64>, mtime: Option<u64>) -> Result<(), u32> {
        self.calls.borrow_mut().push((atime, mtime));
        match self.result {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// `touch_cmd` with `host` answering for stdout.
fn run_host(sc: &ScratchCtx, host: &RecordingStdout, args: &[&str]) -> (u32, String, String) {
    let mut io = MemIo::new("");
    let ctx = Ctx::with_host(sc.dir.clone(), &sc.env, host);
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn dash_operand_retimes_injected_stdout() {
    // GNU touch.c:127-128: `-` targets fd 1. The library asks the
    // host through ctx, never GetStdHandle (the #1487 red line).
    let sc = ScratchCtx::new("touch-dash");
    let host = RecordingStdout::default();
    let (r, out, err) = run_host(&sc, &host, &["-d", "@1000000000", "-m", "-"]);
    assert_eq!(r, 0);
    assert!(out.is_empty());
    assert!(err.is_empty());
    assert_eq!(host.calls.borrow().len(), 1);
    let (a, m) = host.calls.borrow()[0];
    // -m selects only the modification time; the access field is
    // untouched (None maps to SetFileTime's NULL).
    assert_eq!(a, None);
    let want = FileTime::from_epoch(1_000_000_000, 0).as_u64();
    assert_eq!(m, Some(want));
    // -a is the mirror image.
    let host = RecordingStdout::default();
    let (r, _, _) = run_host(&sc, &host, &["-d", "@1000000000", "-a", "-"]);
    assert_eq!(r, 0);
    assert_eq!(host.calls.borrow()[0], (Some(want), None));
}

#[test]
fn dash_operand_without_host_stdout_is_einval() {
    // The ABI capture buffer has no settable times: GNU on a pipe
    // reports "setting times of '-': Invalid argument", rc 1.
    let (r, out, err) = run(&["-"]);
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert!(
        err.contains("touch: setting times of '-': Invalid argument"),
        "err={err}"
    );
}

#[test]
fn dash_host_failure_propagates_and_later_operands_run() {
    let sc = ScratchCtx::new("touch-dash-err");
    let host = RecordingStdout {
        result: Some(5), // ERROR_ACCESS_DENIED -> "Permission denied"
        ..RecordingStdout::default()
    };
    let (r, _, err) = run_host(&sc, &host, &["-", "later"]);
    assert_eq!(r, 1);
    assert!(err.contains("setting times of '-': Permission denied"));
    assert_eq!(host.calls.borrow().len(), 1);
    // touch processes every operand (rc is the worst outcome).
    assert!(sc.path("later").exists());
}

#[test]
fn creates_and_updates() {
    let sc = ScratchCtx::new("touch-basic");
    {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["new1"].iter().map(Into::into).collect();
        assert_eq!(touch_cmd(&owned, &mut io.split(), &ctx).unwrap(), 0);
    }
    assert!(sc.path("new1").exists());
    let e1 = mtime_epoch(&sc, "new1");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!((e1 - now).abs() < 5);
    // -c does not create
    let (r, _, _) = run(&["-c", "never1"]);
    assert_eq!(r, 0);
    assert!(!sc.path("never1").exists());
    // missing operand
    let (r, _, e) = run(&[]);
    assert_eq!(r, 1);
    assert!(e.contains("missing file operand"));
}

#[test]
fn date_forms() {
    let sc = ScratchCtx::new("touch-date");
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    let (r, e) = set(&["-d", "2004-02-29 16:21:42", "reg"]);
    assert_eq!((r, e.as_str()), (0, ""));
    // local +0800 epoch (probed GNU: 1078042902); the wall time itself
    // is zone independent: 16:21:42 local
    let m = fs_win::file_meta(&sc.ctx(), "reg", true).unwrap();
    let (secs, _) = m.mtime.to_epoch();
    let local = fs_win::to_local(m.mtime.as_u64() as i64).unwrap().0;
    assert_eq!(
        (
            local.hour,
            local.minute,
            local.second,
            local.year,
            local.month,
            local.day
        ),
        (16, 21, 42, 2004, 2, 29)
    );
    let _ = secs;
    // explicit offset +0100: 16:21:42+01 == 15:21:42 UTC
    let (r, _) = set(&["-d", "2004-02-29 16:21:42 +0100", "reg"]);
    assert_eq!(r, 0);
    let m = fs_win::file_meta(&sc.ctx(), "reg", true).unwrap();
    let (secs, _) = m.mtime.to_epoch();
    assert_eq!(secs, 1078068102);
    // @epoch
    let (r, _) = set(&["-d", "@1000000000", "reg"]);
    assert_eq!(r, 0);
    assert_eq!(mtime_epoch(&sc, "reg"), 1000000000);
    // T separator
    let (r, _) = set(&["-d", "2004-02-29T16:21:42", "reg"]);
    assert_eq!(r, 0);
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "reg", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    assert_eq!((local.hour, local.minute), (16, 21));
    // date-only
    let (r, _) = set(&["-d", "2004-02-29", "reg"]);
    assert_eq!(r, 0);
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "reg", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    assert_eq!((local.year, local.month, local.day), (2004, 2, 29));
    // errors
    let (r, e) = set(&["-d", "garbage-date", "reg"]);
    assert_eq!(r, 1);
    assert!(e.contains("invalid date format 'garbage-date'"));
    // GNU probed: empty -d is today at local midnight, rc 0
    let (r, e) = set(&["-d", "", "reg"]);
    assert_eq!((r, e.as_str()), (0, ""));
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "reg", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    let today = local_today().unwrap();
    assert_eq!(
        (
            local.year as i64,
            local.month as u32,
            local.day as u32,
            local.hour,
            local.minute
        ),
        (today.0, today.1, today.2, 0, 0)
    );
}

#[test]
fn stamp_forms() {
    let sc = ScratchCtx::new("touch-stamp");
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    let (r, e) = set(&["-t", "200402291621", "reg"]);
    assert_eq!((r, e.as_str()), (0, ""));
    let m = fs_win::file_meta(&sc.ctx(), "reg", true).unwrap();
    let (secs, _) = m.mtime.to_epoch();
    // probed GNU local +0800 value; wall-clock check is zone independent
    assert_eq!(secs % 60, 0);
    let local = fs_win::to_local(m.mtime.as_u64() as i64).unwrap().0;
    assert_eq!((local.hour, local.minute), (16, 21));
    let (r, _) = set(&["-t", "200402291621.30", "reg"]);
    assert_eq!(r, 0);
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "reg", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    assert_eq!(local.second, 30);
    // errors: 6 digits, .99, 3-digit fraction
    let (r, e) = set(&["-t", "021621", "reg"]);
    assert_eq!(r, 1);
    assert!(e.contains("invalid date format '021621'"));
    let (r, e) = set(&["-t", "200402291621.99", "reg"]);
    assert_eq!(r, 1);
    assert!(e.contains("invalid date format"));
    let (r, _) = set(&["-t", "200402291621.100", "reg"]);
    assert_eq!(r, 1);
    // 1999 is not a leap year: Feb 29 is rejected like GNU (probed)
    let (r, e) = set(&["-t", "9902291621", "reg"]);
    assert_eq!(r, 1);
    assert!(e.contains("invalid date format '9902291621'"));
    // 10-digit short year: 69-99 -> 19xx
    let (r, _) = set(&["-t", "9904291621", "reg"]);
    assert_eq!(r, 0);
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "reg", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    assert_eq!(local.year, 1999);
    // 12-digit is CCYY literal (GNU: 9904 stays 9904)
    let (r, _) = set(&["-t", "990402291621", "reg"]);
    assert_eq!(r, 0);
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "reg", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    assert_eq!(local.year, 9904);
}

#[test]
fn reference_and_select() {
    let sc = ScratchCtx::new("touch-ref");
    std::fs::write(sc.path("ref"), "x").unwrap();
    {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["-d", "@500000000", "ref"].iter().map(Into::into).collect();
        assert_eq!(touch_cmd(&owned, &mut io.split(), &ctx).unwrap(), 0);
    }
    {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["-r", "ref", "out1"].iter().map(Into::into).collect();
        assert_eq!(touch_cmd(&owned, &mut io.split(), &ctx).unwrap(), 0);
    }
    assert_eq!(mtime_epoch(&sc, "out1"), 500000000);
    // -r missing reference
    let (r, _, e) = run(&["-r", "missing3", "out1"]);
    assert_eq!(r, 1);
    assert!(e.contains("failed to get attributes of 'missing3'"));
    // --time=bogus
    let (r, _, e) = run(&["--time=bogus", "x"]);
    assert_eq!(r, 1);
    assert!(e.contains("invalid argument 'bogus' for '--time'"));
    assert!(e.contains("Valid arguments are:"));
    // unrecognized long option
    let (r, _, e) = run(&["--refile=reg"]);
    assert_eq!(r, 1);
    assert!(e.contains("unrecognized option '--refile=reg'"));
    assert_eq!(run(&["--help"]).0, 0);
    assert_eq!(run(&["--version"]).0, 0);
}

#[test]
fn multi_operands_continue_on_error() {
    let sc = ScratchCtx::new("touch-multi");
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["nodir/f", "ok1"].iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(sc.path("ok1").exists());
    assert!(io.err().contains("cannot touch 'nodir/f'"));
}

#[test]
fn gnu_grammar_extensions() {
    // compact YYYYMMDD[HHMM[SS]] (probed rc 0); loose fields; slash date
    assert_eq!(run(&["-d", "20250102030405", "compact"]).0, 0);
    assert_eq!(run(&["-d", "2026-6-7 8:30", "loose"]).0, 0);
    assert_eq!(run(&["-d", "2026/05/06 07:08", "slash"]).0, 0);
    assert_eq!(run(&["-d", "T1430", "basic"]).0, 0);
    // relative items: fortnight (issue #1382), ago, plus-sign
    assert_eq!(run(&["-d", "1 fortnight", "fort1"]).0, 0);
    assert_eq!(run(&["-d", "2 fortnights", "fort2"]).0, 0);
    assert_eq!(run(&["-d", "3 days ago", "ago3"]).0, 0);
    assert_eq!(run(&["-d", "+2 hours", "plus2"]).0, 0);
    // weekday items
    assert_eq!(run(&["-d", "next monday", "nmon"]).0, 0);
    assert_eq!(run(&["-d", "last friday", "lfri"]).0, 0);
    assert_eq!(run(&["-d", "monday", "bmon"]).0, 0);
    // combined: fixed base + relative item. [GNU] month arithmetic is
    // calendar-position arithmetic with forward day roll (1.x, probed
    // coreutils 9.4): Mar 31 minus one month = Mar 3, NOT Feb 28.
    let sc = ScratchCtx::new("touch-combined");
    {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["-d", "2026-03-31 1 month ago", "clamped"]
            .iter()
            .map(Into::into)
            .collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        assert_eq!(r, 0);
    }
    let local = fs_win::to_local(
        fs_win::file_meta(&sc.ctx(), "clamped", true)
            .unwrap()
            .mtime
            .as_u64() as i64,
    )
    .unwrap()
    .0;
    assert_eq!(
        (local.year, local.month, local.day),
        (2026, 3, 3),
        "Mar 31 minus one month rolls the overflow days forward (GNU)"
    );
}

#[test]
fn reference_anchors_relative_date() {
    // [GNU] touch.c:354-360 (probed): -r + -d evaluates the string
    // against the reference atime/mtime per field, so "+1 day" lands a
    // day past each reference stamp.
    let sc = ScratchCtx::new("touch-refanchor");
    {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["-d", "@1500000000", "ref"]
            .iter()
            .map(Into::into)
            .collect();
        assert_eq!(touch_cmd(&owned, &mut io.split(), &ctx).unwrap(), 0);
    }
    {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["-r", "ref", "-d", "+1 day", "target"]
            .iter()
            .map(Into::into)
            .collect();
        assert_eq!(touch_cmd(&owned, &mut io.split(), &ctx).unwrap(), 0);
    }
    assert_eq!(mtime_epoch(&sc, "target"), 1500000000 + 86_400);
}

#[test]
fn trailing_separator_and_glob() {
    let sc = ScratchCtx::new("touch-sep-glob");
    std::fs::write(sc.path("file.txt"), "payload").unwrap();
    std::fs::create_dir(sc.path("sub")).unwrap();
    std::fs::write(sc.path("aa1.txt"), "1").unwrap();
    std::fs::write(sc.path("aa2.txt"), "2").unwrap();
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    // existing regular file + trailing separator: GNU probed wording
    let (r, e) = set(&["file.txt/"]);
    assert_eq!(r, 1);
    assert!(e.contains("setting times of 'file.txt/': Not a directory"));
    // missing path + separator: same wording, ENOENT reason
    let (r, e) = set(&["nope/"]);
    assert_eq!(r, 1);
    assert!(e.contains("setting times of 'nope/': No such file or directory"));
    // directory + separator succeeds
    let (r, e) = set(&["sub/"]);
    assert_eq!((r, e.as_str()), (0, ""));
    // glob expansion (direct-invocation contract): both matches touched
    let (r, e) = set(&["aa*.txt"]);
    assert_eq!((r, e.as_str()), (0, ""));
    assert!(sc.path("aa1.txt").exists());
    assert!(sc.path("aa2.txt").exists());
    // unmatched pattern stays literal (GNU glob default). On Windows a
    // literal '*'-name cannot be created (ERROR_INVALID_NAME), the same
    // rc 1 the 1.x build reports for `touch 'zz*.txt'`; -c stays silent.
    let (r, _) = set(&["-c", "zz*.txt"]);
    assert_eq!(r, 0);
    assert!(!sc.path("zz*.txt").exists());
    let (r, e) = set(&["zz*.txt"]);
    assert_eq!(r, 1);
    assert!(e.contains("cannot touch 'zz*.txt'"));
}

#[test]
fn both_time_flags_update_both() {
    // #1704 / GNU touch.c:284-336: -a and -m accumulate into the
    // change_times mask; both set = both fields written (probed
    // `touch -a -m -d @0` -> atime AND mtime 0).
    let sc = ScratchCtx::new("touch-am");
    let host = RecordingStdout::default();
    for argv in [
        vec!["-d", "@1000000000", "-a", "-m", "-"],
        vec!["-d", "@1000000000", "-m", "-a", "-"],
        vec!["-d", "@1000000000", "-am", "-"],
        vec!["-d", "@1000000000", "--time=atime", "--time=mtime", "-"],
    ] {
        let (r, _, _) = run_host(&sc, &host, &argv);
        assert_eq!(r, 0, "argv={argv:?}");
    }
    let want = FileTime::from_epoch(1_000_000_000, 0).as_u64();
    let calls = host.calls.borrow();
    assert_eq!(calls.len(), 4);
    for (a, m) in calls.iter() {
        assert_eq!((*a, *m), (Some(want), Some(want)));
    }
}

#[test]
fn empty_operand_is_cannot_touch() {
    // #1706 / GNU touch.c:127-129,196 (probed `touch ''` ->
    // "cannot touch '': No such file or directory", rc 1): an
    // explicit empty operand is a FILE argument, not "no operand".
    let (r, out, err) = run(&[""]);
    assert_eq!(r, 1);
    assert!(out.is_empty());
    assert_eq!(err, "touch: cannot touch '': No such file or directory\n");
    // ...and it does not retime the cwd or swallow other operands.
    let sc = ScratchCtx::new("touch-empty-mix");
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = ["", "later"].iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(sc.path("later").exists());
    // still zero operands -> missing file operand, not cannot-touch
    let (r, _, e) = run(&[]);
    assert_eq!(r, 1);
    assert!(e.contains("missing file operand"));
    // ...and an empty OPTION value stays legal (-d '' = today 00:00)
    let (r, e) = {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = ["-d", "", "reg"].iter().map(Into::into).collect();
        (touch_cmd(&owned, &mut io.split(), &ctx).unwrap(), io.err())
    };
    assert_eq!((r, e.as_str()), (0, ""));
}

#[test]
fn gnu_grammar_residuals_1705() {
    let sc = ScratchCtx::new("touch-1705");
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    let delta = |name: &str| -> i64 {
        let m = fs_win::file_meta(&sc.ctx(), name, true).unwrap();
        let (secs, _) = m.mtime.to_epoch();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        secs - now
    };
    // bare unit = amount 1 (probed `touch -d fortnight` rc 0 = +14d)
    assert_eq!(set(&["-d", "fortnight", "f1"]).0, 0);
    assert!((delta("f1") - 14 * 86_400).abs() < 30);
    assert_eq!(set(&["-d", "day ago", "f2"]).0, 0);
    assert!((delta("f2") + 86_400).abs() < 30);
    assert_eq!(set(&["-d", "hours", "f3"]).0, 0);
    assert!((delta("f3") - 3600).abs() < 30);
    // 'a fortnight': 'a' is military zone A = UTC+1 -> +14d -3600s
    // (probed GNU quirk, parse-datetime.y military_table)
    assert_eq!(set(&["-d", "a fortnight", "f4"]).0, 0);
    assert!((delta("f4") - (14 * 86_400 - 3600)).abs() < 30);
    // 'x fortnight': X = UTC-11 -> +14d +39600s
    assert_eq!(set(&["-d", "x fortnight", "f5"]).0, 0);
    assert!((delta("f5") - (14 * 86_400 + 39600)).abs() < 30);
    // items accumulate; 'second day' = +1s +1d (SECOND is the unit,
    // not the ordinal — commented out in relative_time_table)
    assert_eq!(set(&["-d", "day day", "f6"]).0, 0);
    assert!((delta("f6") - 2 * 86_400).abs() < 30);
    assert_eq!(set(&["-d", "second day", "f7"]).0, 0);
    assert!((delta("f7") - 86_401).abs() < 30);
    // 'hence' is the forward 'ago'
    assert_eq!(set(&["-d", "1 fortnight hence", "f8"]).0, 0);
    assert!((delta("f8") - 14 * 86_400).abs() < 30);
    // neighbors GNU rejects (probed): an/the/one, bare ago/hence
    for bad in [
        "an fortnight",
        "the fortnight",
        "one fortnight",
        "ago",
        "ago fortnight",
        "hence fortnight",
        "pm fortnight",
    ] {
        let (r, e) = set(&["-d", bad, "bad"]);
        assert_eq!(r, 1, "spec={bad:?}");
        assert!(e.contains("invalid date format"), "spec={bad:?} err={e}");
    }
}

#[test]
fn gnu_named_zones_1705() {
    // named zone table (parse-datetime.y :1133-1191), word boundary
    let sc = ScratchCtx::new("touch-zone");
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    // trailing named zone: 03:04:05 EST = 08:04:05 UTC (EST = -300)
    let (r, _) = set(&["-d", "2020-01-02 03:04:05 EST", "z1"]);
    assert_eq!(r, 0);
    assert_eq!(mtime_epoch(&sc, "z1"), 1577934245 + 5 * 3600);
    // military letter trailing a clock ("a" = UTC+1)
    let (r, _) = set(&["-d", "2020-01-02 03:04:05 a", "z2"]);
    assert_eq!(r, 0);
    assert_eq!(mtime_epoch(&sc, "z2"), 1577934245 - 3600);
    // a bare named zone = today 00:00 in that zone (probed `touch -d
    // EST` rc 0); XXX/EST5EDT are not zones (probed invalid)
    assert_eq!(set(&["-d", "EST", "z3"]).0, 0);
    for bad in ["XXX", "EST5EDT"] {
        let (r, e) = set(&["-d", bad, "z4"]);
        assert_eq!(r, 1, "spec={bad:?}");
        assert!(e.contains("invalid date format"), "spec={bad:?} err={e}");
    }
    // GNU rejects a :60 seconds field in -d strings (probed); the -t
    // stamp path is the one that accepts the leap second.
    for bad in ["2020-01-02 03:04:60", "2020-01-02 23:59:60"] {
        assert_eq!(set(&["-d", bad, "z5"]).0, 1, "spec={bad:?}");
    }
}

#[test]
fn gnu_stamp_leap_and_year0_1705() {
    // posixtm.c:201-207 leap-second normalization and mktime's
    // year-0 acceptance; the filesystem floor pins out-of-range
    // results (GNU's ext4 floor INT32_MIN, NTFS's earliest writable
    // FILETIME — FILETIME 0 is SetFileTime's no-change sentinel).
    let sc = ScratchCtx::new("touch-leap");
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    // .60 rolls into the next minute (probed -t 201612312359.60 ->
    // 2017-01-01 00:00:00)
    let (r, _) = set(&["-t", "201612312359.60", "lp1"]);
    assert_eq!(r, 0);
    let m = fs_win::file_meta(&sc.ctx(), "lp1", true).unwrap();
    let local = fs_win::to_local(m.mtime.as_u64() as i64).unwrap().0;
    assert_eq!(
        (
            local.year,
            local.month,
            local.day,
            local.hour,
            local.minute,
            local.second
        ),
        (2017, 1, 1, 0, 0, 0)
    );
    // .61 stays invalid (probed)
    let (r, e) = set(&["-t", "202001010000.61", "lp2"]);
    assert_eq!(r, 1);
    assert!(e.contains("invalid date format"));
    // year 0000 (and the pre-1601 range generally) parses and clamps
    // to the earliest writable stamp (probed rc 0); invalid days are
    // still rejected (mktime verify, posixtm.c:179-194).
    assert_eq!(set(&["-t", "000001010000", "lp3"]).0, 0);
    let m = fs_win::file_meta(&sc.ctx(), "lp3", true).unwrap();
    let (secs, _) = m.mtime.to_epoch();
    assert_eq!(secs, -11644473600); // FILETIME 1 = the writable floor
    let (r, _) = set(&["-t", "202002302359", "lp4"]);
    assert_eq!(r, 1);
    let (r, _) = set(&["-t", "202013010000", "lp5"]);
    assert_eq!(r, 1);
}

#[test]
fn gnu_wordy_dates_1705() {
    let sc = ScratchCtx::new("touch-wordy");
    let set = |args: &[&str]| {
        let mut io = MemIo::new("");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.err())
    };
    let local_of = |name: &str| {
        fs_win::to_local(
            fs_win::file_meta(&sc.ctx(), name, true)
                .unwrap()
                .mtime
                .as_u64() as i64,
        )
        .unwrap()
        .0
    };
    // the audit's headline form
    let (r, _) = set(&["-d", "Thu Jan 2 03:04:05 UTC 2020", "w1"]);
    assert_eq!(r, 0);
    assert_eq!(mtime_epoch(&sc, "w1"), 1577934245);
    // month-name shapes (all probed rc 0)
    for (spec, name) in [
        ("Jan 2 2020", "w2"),
        ("January 2, 2020", "w3"),
        ("jan 2, 69", "w4"),
        ("2 jan 70", "w5"),
        ("17-JUN-1992", "w6"),
        ("JUN-17-1992", "w7"),
        ("jan 2 2020 3pm", "w8"),
        ("mon jan 2 2020", "w9"),
    ] {
        assert_eq!(set(&["-d", spec, name]).0, 0, "spec={spec:?}");
    }
    assert_eq!(
        {
            let l = local_of("w4");
            (l.year, l.month, l.day)
        },
        (1969, 1, 2),
        "jan 2, 69 -> 1969 (comma binds the year, to_tm_year 69->19xx)"
    );
    assert_eq!(
        {
            let l = local_of("w5");
            (l.year, l.month, l.day)
        },
        (1970, 1, 2),
        "2 jan 70 -> 1970 (tUNUMBER tMONTH tUNUMBER)"
    );
    assert_eq!(
        {
            let l = local_of("w6");
            (l.year, l.month, l.day)
        },
        (1992, 6, 17)
    );
    assert_eq!((local_of("w8").hour, local_of("w8").minute), (15, 0));
    // 'jan 2 20' reads the 2-digit number as a clock hour (probed)
    let (r, _) = set(&["-d", "jan 2 20", "w10"]);
    assert_eq!(r, 0);
    assert_eq!(local_of("w10").hour, 20);
    // a weekday next to a definite date is ignored (probed "Sat
    // 2020-01-02" -> the ISO date unchanged)
    let (r, _) = set(&["-d", "Sat 2020-01-02", "w11"]);
    assert_eq!(r, 0);
    assert_eq!(
        {
            let l = local_of("w11");
            (l.year, l.month, l.day)
        },
        (2020, 1, 2)
    );
    // 'est 5' = today 05:00 EST (zone + bare number, probed)
    assert_eq!(set(&["-d", "est 5", "w12"]).0, 0);
    // neighbors GNU rejects (probed): no-comma 2-digit year slot,
    // month+number alone, comma before a non-number, '2nd', day>dim,
    // unabbreviated 2-letter 'se'.
    for bad in [
        "jan 2 69",
        "jan 2020",
        "dec 25, 03:04:05 2020",
        "2nd jan 2020",
        "feb 30 2020",
        "se 1 2020",
    ] {
        let (r, e) = set(&["-d", bad, "wbad"]);
        assert_eq!(r, 1, "spec={bad:?}");
        assert!(e.contains("invalid date format"), "spec={bad:?} err={e}");
    }
    // year-0 wordy/ISO forms clamp to the writable floor like the
    // -t stamp path (probed `-d 0000-01-02` rc 0 on GNU)
    assert_eq!(set(&["-d", "0000-01-02", "w13"]).0, 0);
    assert_eq!(set(&["-d", "jan 2, 5", "w14"]).0, 0);
}

#[test]
fn posix_absolute_glob_operand_expands() {
    // #1973: a drive-dialect wildcard touches the match instead of
    // trying to create a literal '*'-name (ERROR_INVALID_NAME).
    let sc = ScratchCtx::new("touch-posix-glob");
    std::fs::write(sc.path("g1.txt"), "1").unwrap();
    std::fs::write(sc.path("g2.txt"), "2").unwrap();
    let pattern = format!("{}/g*.txt", sc.posix());
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = [pattern.as_str()].iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!((r, io.err().as_str()), (0, ""));
    assert!(sc.path("g1.txt").exists());
    assert!(sc.path("g2.txt").exists());
}

#[test]
fn unmatched_posix_glob_stays_literal() {
    // The literal fallback keeps GNU's create-a-literal-name attempt,
    // which fails on Windows exactly like `touch 'zz*.txt'`.
    let sc = ScratchCtx::new("touch-posix-nomatch");
    let pattern = format!("{}/zz*.txt", sc.posix());
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = [pattern.as_str()].iter().map(Into::into).collect();
    let r = touch_cmd(&owned, &mut io.split(), &ctx).unwrap();
    assert_eq!(r, 1);
    assert!(io.err().contains(&pattern), "{}", io.err());
}

#[cfg(windows)]
#[test]
fn touch_no_dereference_dangling_symlink_does_not_create_target() {
    let sc = ScratchCtx::new("touch-dangling-h");
    let link = sc.path("dangling");
    let missing_target = sc.path("missing_target");
    if std::os::windows::fs::symlink_file(&missing_target, &link).is_err() {
        return;
    }
    let mut io = MemIo::new("");
    let args = [OsString::from("-h"), OsString::from("dangling")];
    let rc = touch_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!(rc, 0, "stderr={}", io.err());
    assert!(
        !missing_target.exists(),
        "touch -h must not create dangling symlink target"
    );
}

/// touch_fn over the scratch context with the tracked shell umask.
#[cfg(windows)]
fn run_touch_env(sc: &ScratchCtx, args: &[&str]) -> u32 {
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    touch_cmd(&owned, &mut io.split(), &ctx).unwrap()
}

// ==================================================================
// Creation umask (#2143, FS-D1): missing operands are created with
// 0666 & ~umask. The shell's umask reaches the spawned command
// through the rubash `__RUBASH_UMASK` export; the full 9-bit shape
// lands on the creation DACL and answers from stat / current_mode.
// ==================================================================

#[cfg(windows)]
#[test]
fn umask_077_lands_600_and_round_trips() {
    let mut sc = ScratchCtx::new("touch2143a");
    let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
    sc.env.set("__RUBASH_UMASK", "0077");
    assert_eq!(run_touch_env(&sc, &["b.txt"]), 0);
    if !strict {
        // Volume cannot persist the creation DACL: degrade to the
        // read-only attribute model (owner write present -> 644).
        assert_eq!(crate::fs_win::acl_mode_path(&sc.path("b.txt")), None);
        assert_eq!(crate::modemap::current_mode(&sc.path("b.txt")), 0o644);
        return;
    }
    assert_eq!(
        crate::fs_win::acl_mode_path(&sc.path("b.txt")),
        Some(0o600),
        "the creation DACL carries the exact umask-filtered mode"
    );
    assert_eq!(crate::modemap::current_mode(&sc.path("b.txt")), 0o600);
    // The stat face: stat -c %a answers from the recognized DACL.
    let owned: Vec<OsString> = ["-c", "%a", "b.txt"].iter().map(Into::into).collect();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    assert_eq!(
        crate::stat::stat_cmd(&owned, &mut io.split(), &ctx).unwrap(),
        0
    );
    assert_eq!(io.out(), "600\n");
}

#[cfg(windows)]
#[test]
fn umask_027_lands_640() {
    let mut sc = ScratchCtx::new("touch2143b");
    let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
    sc.env.set("__RUBASH_UMASK", "0027");
    assert_eq!(run_touch_env(&sc, &["c.txt"]), 0);
    if !strict {
        assert_eq!(crate::fs_win::acl_mode_path(&sc.path("c.txt")), None);
        assert_eq!(crate::modemap::current_mode(&sc.path("c.txt")), 0o644);
        return;
    }
    assert_eq!(crate::fs_win::acl_mode_path(&sc.path("c.txt")), Some(0o640));
    assert_eq!(crate::modemap::current_mode(&sc.path("c.txt")), 0o640);
}

#[cfg(windows)]
#[test]
fn umask_022_keeps_the_synthesized_default_shape() {
    // 0666 & ~022 = 644 — the shape the attribute model already
    // reports — so no DACL is written and plain creations keep their
    // inherited ACLs (the FS-D1 note: umask 022 matched before).
    let mut sc = ScratchCtx::new("touch2143c");
    sc.env.set("__RUBASH_UMASK", "0022");
    assert_eq!(run_touch_env(&sc, &["n.txt"]), 0);
    assert_eq!(crate::fs_win::acl_mode_path(&sc.path("n.txt")), None);
    assert_eq!(crate::modemap::current_mode(&sc.path("n.txt")), 0o644);
}

#[cfg(windows)]
#[test]
fn umask_owner_write_denied_sets_readonly_and_400() {
    // 0666 & ~0277 = 0400: the owner-write bit is denied, so the
    // creation keeps the 1.x read-only attribute mapping AND lands
    // the exact mode on the DACL.
    let mut sc = ScratchCtx::new("touch2143d");
    let strict = crate::modemap::creation_dacl_round_trip(&sc.dir);
    sc.env.set("__RUBASH_UMASK", "0277");
    assert_eq!(run_touch_env(&sc, &["r.txt"]), 0);
    if !strict {
        // Degraded volume: the read-only attribute mapping survives
        // (0400 reports 444 from the attribute model).
        assert_eq!(crate::fs_win::acl_mode_path(&sc.path("r.txt")), None);
        assert_eq!(crate::modemap::current_mode(&sc.path("r.txt")), 0o444);
        assert!(std::fs::symlink_metadata(sc.path("r.txt"))
            .unwrap()
            .permissions()
            .readonly());
        return;
    }
    assert_eq!(crate::fs_win::acl_mode_path(&sc.path("r.txt")), Some(0o400));
    assert_eq!(crate::modemap::current_mode(&sc.path("r.txt")), 0o400);
    assert!(std::fs::symlink_metadata(sc.path("r.txt"))
        .unwrap()
        .permissions()
        .readonly());
}

#[cfg(windows)]
#[test]
fn existing_file_is_not_rechmodded() {
    // GNU touch only shapes the creation; an existing file keeps its
    // mode (touch -c aside, retimes never chmod).
    let mut sc = ScratchCtx::new("touch2143e");
    sc.env.set("__RUBASH_UMASK", "0077");
    std::fs::write(sc.path("e.txt"), "x").unwrap();
    assert_eq!(run_touch_env(&sc, &["e.txt"]), 0);
    assert_eq!(crate::fs_win::acl_mode_path(&sc.path("e.txt")), None);
    assert_eq!(crate::modemap::current_mode(&sc.path("e.txt")), 0o644);
}
