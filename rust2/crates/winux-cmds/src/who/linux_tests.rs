// C119 (d824d9b7), rust2/gate/who-selection-probe.py, fixtures()["mixed"].
// Expected bytes from GNU coreutils 9.4 under LC_ALL=C TZ=UTC.
use std::ffi::OsString;
use winux_core::test_support::{MemIo, ScratchCtx};

const MIXED: &[u8] = include_bytes!("../../tests/data/ut-mixed");
const BOOT: &str = "           system boot  Jan  1 00:00\n           run-level 5  Jan  1 00:01                   last=3\n";
const ALL: &str = concat!(
    "           system boot  Jan  1 00:00\n",
    "           run-level 5  Jan  1 00:01                   last=3\n",
    "           ttyX1        Jan  1 00:02               101 id=i1\n",
    "LOGIN      ttyX2        Jan  1 00:03               102 id=l2\n",
    "alice    ? pts/995      Jan  1 00:04   ?           103 (one.test)\n",
    "           ttyX4        Jan  1 00:05               104 id=d4    term=9 exit=3\n",
    "bob      ? ttyX5        Jan  1 00:06   ?           105\n",
);

fn check(data: &[u8], option: &str, expected: &str) {
    let mut sc = ScratchCtx::new("who-utmp");
    sc.env.set("LC_ALL", "C");
    sc.env.set("TZ", "UTC");
    std::fs::write(sc.path("utmp"), data).unwrap();
    let mut args: Vec<OsString> = option.split_whitespace().map(Into::into).collect();
    args.push("utmp".into());
    let mut io = MemIo::new("");
    let status = super::who_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
    assert_eq!((status, io.err().as_str()), (0, ""), "{option}");
    assert_eq!(io.out(), expected, "{option}");
}

#[test]
fn mixed_users_and_mesg_aliases() {
    check(
        MIXED,
        "",
        "alice    pts/995      Jan  1 00:04 (one.test)\nbob      ttyX5        Jan  1 00:06\n",
    );
    for opt in ["-T", "-w", "--mesg", "--message", "--writable"] {
        check(MIXED, opt, "alice    ? pts/995      Jan  1 00:04 (one.test)\nbob      ? ttyX5        Jan  1 00:06\n");
    }
    check(MIXED, "-qa", "alice bob\n# users=2\n");
}

#[test]
fn all_and_expanded_selectors() {
    for opt in [
        "-a",
        "-bdlprtTu",
        "--all",
        "-as",
        "--boot --dead --login --process --runlevel --time --mesg --users",
    ] {
        check(MIXED, opt, ALL);
    }
    check(
        MIXED,
        "-aH",
        &format!("NAME       LINE         TIME         IDLE          PID COMMENT  EXIT\n{ALL}"),
    );
}

#[test]
fn selector_specific_columns() {
    check(MIXED, "-pH", "NAME     LINE         TIME                PID COMMENT\n         ttyX1        Jan  1 00:02        101 id=i1\n");
    check(
        MIXED,
        "--dead",
        "         ttyX4        Jan  1 00:05               104 id=d4    term=9 exit=3\n",
    );
    check(MIXED, "-ls", "LOGIN    ttyX2        Jan  1 00:03 id=l2\n");
    check(
        MIXED,
        "--runlevel",
        "         run-level 5  Jan  1 00:01                   last=3\n",
    );
    check(MIXED, "--users", "alice    pts/995      Jan  1 00:04   ?           103 (one.test)\nbob      ttyX5        Jan  1 00:06   ?           105\n");
    let mut clock = MIXED[..768].to_vec();
    clock[0] = 4; // OLD_TIME
    clock[384] = 3; // NEW_TIME
    check(&clock, "-t", "         clock change Jan  1 00:01\n");
}

#[test]
fn empty_partial_tail_and_system_only() {
    for bytes in [&[][..], &MIXED[..383]] {
        check(bytes, "-a", "");
        check(bytes, "-q", "\n# users=0\n");
    }
    check(&MIXED[..768], "", "");
    check(&MIXED[..768], "-a", BOOT);
    check(
        &MIXED[..MIXED.len() - 1],
        "-a",
        ALL.rsplit_once("bob").unwrap().0,
    );
}

#[test]
fn my_line_uses_injected_terminal_and_locale() {
    struct Terminal;
    impl winux_core::host::HostServices for Terminal {
        fn stdin_terminal(&self) -> Option<std::path::PathBuf> {
            Some("/dev/ttyX5".into())
        }
    }
    let mut sc = ScratchCtx::new("who-my-line");
    sc.env.set("LC_TIME", "C.UTF-8");
    sc.env.set("TZ", "UTC");
    std::fs::write(sc.path("utmp"), MIXED).unwrap();
    let ctx = winux_core::Ctx::with_host(sc.dir.clone(), &sc.env, &Terminal);
    let mut io = MemIo::new("");
    let status = super::who_cmd(&["-m".into(), "utmp".into()], &mut io.split(), &ctx).unwrap();
    assert_eq!((status, io.err().as_str()), (0, ""));
    assert_eq!(io.out(), "bob      ttyX5        2024-01-01 00:06\n");
}
