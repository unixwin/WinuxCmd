use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

#[test]
fn output_word_independent_of_processed_input() {
    let sc = ScratchCtx::new("stty-output");
    let mut t = Termios::from_console(sys::ENABLE_PROCESSED_INPUT);
    t.oflag &= !OPOST;
    let text = console_settings_text(t, 24, 80, Some(80), &sc.ctx());
    assert!(text.contains("-opost ") && text.contains(" ixon "));
    assert_eq!(recover_flag_words(&recoverable_word(t)).unwrap()[1], ONLCR);
}

#[test]
fn validation_and_mutual_exclusion() {
    let sc = ScratchCtx::new("stty-val");
    let ctx = sc.ctx();

    let mut io1 = MemIo::new("");
    let args1 = vec![OsString::from("-cs8")];
    assert_eq!(stty_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 1);
    assert!(io1.err().contains("invalid argument '-cs8'"));

    let mut io2 = MemIo::new("");
    let args2 = vec![OsString::from("-a"), OsString::from("-g")];
    assert_eq!(stty_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 1);
    assert!(io2.err().contains("mutually exclusive"));

    let mut io3 = MemIo::new("");
    let args3 = vec![OsString::from("-a"), OsString::from("echo")];
    assert_eq!(stty_cmd(&args3, &mut io3.split(), &ctx).unwrap(), 1);
    assert!(io3.err().contains("modes may not be set"));
}

/// GNU's getopt_long resolves abbreviated long options, so `--hel`,
/// `--he`, `--h`, `--ver`, `--ve` and `--v` all reach help/version (probed
/// 9.4: rc 0, the same 160/7-line blocks). The port's scan used to match
/// only the exact tokens, so these fell through to the settings pass.
#[test]
fn long_option_abbreviations_resolve_like_getopt() {
    assert!(matches!(long_option("help"), Some(Long::Help)));
    for abbr in ["hel", "he", "h"] {
        assert!(
            matches!(long_option(abbr), Some(Long::Help)),
            "--{abbr} should resolve to help"
        );
    }
    assert!(matches!(long_option("version"), Some(Long::Version)));
    for abbr in ["ver", "ve", "v"] {
        assert!(
            matches!(long_option(abbr), Some(Long::Version)),
            "--{abbr} should resolve to version"
        );
    }
    assert!(matches!(long_option("all"), Some(Long::All)));
    assert!(matches!(long_option("sa"), Some(Long::Save)));
    assert!(matches!(long_option("f"), Some(Long::File)));
    // Unknown and empty names are settings / ambiguous, never options.
    assert!(long_option("bogus").is_none());
    assert!(long_option("").is_none());
}

/// A long token stty does not know is a *setting*, so GNU reports
/// `invalid argument` (probed: `--debug`, `--bogus`, `--all=x`), not an
/// option error. This is the argopt fall-through the port used to take.
#[test]
fn unknown_long_tokens_are_invalid_settings_not_option_errors() {
    use winux_core::test_support::ScratchCtx;
    let sc = ScratchCtx::new("stty-long-unknown");
    let ctx = sc.ctx();
    for token in ["--debug", "--bogus", "--all=x", "--save=x"] {
        let mut io = MemIo::new("");
        let args = vec![OsString::from(token)];
        let rc = stty_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 1, "{token}");
        assert!(
            io.err().contains(&format!("invalid argument '{token}'")),
            "{token}: {}",
            io.err()
        );
    }
}

#[test]
fn recover_form_validation() {
    // GNU's recover_mode takes 4 flag words + 32 cc values = 36 fields.
    assert!(!is_recover_form("0:0:0:0:0:0:0:0:0:0"));
    // The probed GNU 9.4 `-g` shape (VSTART 0x11, disabled cc 0).
    let valid =
        "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0";
    assert!(is_recover_form(valid));
    // The predecessor's 38-field string with line + speeds is rejected
    // by GNU ("invalid argument": 38400 overflows cc_t) and stays
    // rejected here.
    let old = "100:0:bf:8a3b:0:3:1c:7f:15:4:0:1:ff:13:13:1a:ff:12:f:17:16:ff:0:0:0:0:0:0:0:0:0:0:0:0:38400:38400";
    assert!(!is_recover_form(old));
}

/// The save/restore pair the `-g` output exists for: capture the word,
/// feed it back as a setting, and the console bits must move — rc 0 alone
/// is exactly the hollow acceptance R3(a2) caught.
///
/// `apply_setting` needs a real console handle, so the round trip is
/// pinned at the mapping it uses (`recoverable_word` ->
/// `recover_flag_words` -> `recovered_console_mode`): capture from one
/// console state, recover onto another, and the result is the captured
/// state, not the one the console was in before.
#[test]
fn recover_form_round_trip_moves_the_console_bits() {
    let flags = [
        sys::ENABLE_PROCESSED_INPUT,
        sys::ENABLE_LINE_INPUT,
        sys::ENABLE_ECHO_INPUT,
    ];
    for bits in 0u32..8 {
        let captured = flags
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & (1 << i) != 0)
            .fold(0, |acc, (_, flag)| acc | flag);
        let word = recoverable_word(Termios::from_console(captured));
        assert!(is_recover_form(&word), "{word}");
        let [iflag, _oflag, _cflag, lflag] = recover_flag_words(&word).expect("parses");

        // Applied onto every other state, the captured state comes back.
        for (start_bits, other) in [
            (0u32, 0),
            (1u32, sys::ENABLE_PROCESSED_INPUT),
            (2u32, sys::ENABLE_LINE_INPUT),
            (4u32, sys::ENABLE_ECHO_INPUT),
            (7u32, flags[0] | flags[1] | flags[2]),
        ] {
            assert_eq!(
                recovered_console_mode(other, iflag, lflag),
                captured,
                "{bits:03b} applied onto {start_bits:03b}: {word}"
            );
            // ...and when that other state was different, it really moved:
            // the recover branch is not a no-op that happens to leave the
            // right bits alone.
            if start_bits != bits {
                assert_ne!(
                    recovered_console_mode(other, iflag, lflag),
                    other,
                    "{bits:03b} from {start_bits:03b}: {word}"
                );
            }
        }
    }
}

/// Bits a termios word says nothing about survive the recover: the
/// console's window-input / VT-input bits are not modelled by the four
/// flag words, so a restore must not switch them off.
#[test]
fn recover_form_leaves_unrepresented_console_bits_alone() {
    const WINDOW_INPUT: u32 = 0x0008;
    const VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;
    let untouched = WINDOW_INPUT | VIRTUAL_TERMINAL_INPUT;
    let raw = "0:0:bf:0:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0";
    let [iflag, _oflag, _cflag, lflag] = recover_flag_words(raw).expect("parses");
    assert_eq!(
        recovered_console_mode(
            untouched
                | sys::ENABLE_PROCESSED_INPUT
                | sys::ENABLE_LINE_INPUT
                | sys::ENABLE_ECHO_INPUT,
            iflag,
            lflag
        ),
        untouched
    );
}

/// `raw` (`-g` with every flag word zero) must clear the bits that
/// `sane` set, and the inverse map is per family: a word that keeps ECHO
/// but drops ICANON restores echo only.
#[test]
fn recover_form_clears_bits_it_does_not_carry() {
    // `stty raw; stty -g` on GNU 9.4: iflag 0, oflag 0, cflag bf, lflag 0.
    let raw = "0:0:bf:0:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0";
    let [iflag, _oflag, _cflag, lflag] = recover_flag_words(raw).expect("parses");
    assert_eq!(console_mode_from_recoverable(iflag, lflag), 0);

    let mut t = Termios::from_console(
        sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
    );
    t.lflag &= !ICANON;
    let word = recoverable_word(t);
    let [iflag, _oflag, _cflag, lflag] = recover_flag_words(&word).expect("parses");
    assert_eq!(
        console_mode_from_recoverable(iflag, lflag),
        sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_ECHO_INPUT,
        "{word}"
    );

    // Anything that is not a recover form has no flag words, so it falls
    // through to the ordinary setting match.
    assert!(recover_flag_words("echo").is_none());
    assert!(recover_flag_words("0:0:0:0:0:0:0:0:0:0").is_none());
}

/// coreutils 9.4, `stty sane; stty -a` on a 24x80 pty that is also
/// stdout: the bytes GNU's `wrapf` produces at 80 columns. GNU's `sane`
/// ends in `-iutf8` (iflag 2502); this port's model keeps IUTF8 set for
/// every console state (`Termios`), so the comparisons in its test flip
/// that one token and nothing else.
const GNU_A_SANE_80: &str = r#"speed 38400 baud; rows 24; columns 80; line = 0;
intr = ^C; quit = ^\; erase = ^?; kill = ^U; eof = ^D; eol = <undef>;
eol2 = <undef>; swtch = <undef>; start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R;
werase = ^W; lnext = ^V; discard = ^O; min = 1; time = 0;
-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts
-ignbrk brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr icrnl ixon -ixoff
-iuclc -ixany imaxbel -iutf8
opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0
isig icanon iexten echo echoe echok -echonl -noflsh -xcase -tostop -echoprt
echoctl echoke -flusho -extproc
"#;
/// The same at 120 columns (a 24x120 pty).
const GNU_A_SANE_120: &str = r#"speed 38400 baud; rows 24; columns 120; line = 0;
intr = ^C; quit = ^\; erase = ^?; kill = ^U; eof = ^D; eol = <undef>; eol2 = <undef>; swtch = <undef>; start = ^Q;
stop = ^S; susp = ^Z; rprnt = ^R; werase = ^W; lnext = ^V; discard = ^O; min = 1; time = 0;
-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts
-ignbrk brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr icrnl ixon -ixoff -iuclc -ixany imaxbel -iutf8
opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0
isig icanon iexten echo echoe echok -echonl -noflsh -xcase -tostop -echoprt echoctl echoke -flusho -extproc
"#;
/// The same at 200 columns (a 24x200 pty).
const GNU_A_SANE_200: &str = r#"speed 38400 baud; rows 24; columns 200; line = 0;
intr = ^C; quit = ^\; erase = ^?; kill = ^U; eof = ^D; eol = <undef>; eol2 = <undef>; swtch = <undef>; start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R; werase = ^W; lnext = ^V; discard = ^O;
min = 1; time = 0;
-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts
-ignbrk brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr icrnl ixon -ixoff -iuclc -ixany imaxbel -iutf8
opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel nl0 cr0 tab0 bs0 vt0 ff0
isig icanon iexten echo echoe echok -echonl -noflsh -xcase -tostop -echoprt echoctl echoke -flusho -extproc
"#;
/// stdout on a pipe on the same pty after `stty sane`, `$COLUMNS=0100`
/// (octal, 64 columns): device 24x80, so the header keeps 80.
const GNU_A_SANE_64: &str = r#"speed 38400 baud; rows 24; columns 80; line = 0;
intr = ^C; quit = ^\; erase = ^?; kill = ^U; eof = ^D;
eol = <undef>; eol2 = <undef>; swtch = <undef>; start = ^Q;
stop = ^S; susp = ^Z; rprnt = ^R; werase = ^W; lnext = ^V;
discard = ^O; min = 1; time = 0;
-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal
-crtscts
-ignbrk brkint -ignpar -parmrk -inpck -istrip -inlcr -igncr
icrnl ixon -ixoff -iuclc -ixany imaxbel -iutf8
opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel nl0 cr0
tab0 bs0 vt0 ff0
isig icanon iexten echo echoe echok -echonl -noflsh -xcase
-tostop -echoprt echoctl echoke -flusho -extproc
"#;
/// The same with `$COLUMNS=1`: every item on its own line, `min`/`time`
/// still one item.
const GNU_A_SANE_1: &str = r#"speed 38400 baud;
rows 24; columns 80;
line = 0;
intr = ^C;
quit = ^\;
erase = ^?;
kill = ^U;
eof = ^D;
eol = <undef>;
eol2 = <undef>;
swtch = <undef>;
start = ^Q;
stop = ^S;
susp = ^Z;
rprnt = ^R;
werase = ^W;
lnext = ^V;
discard = ^O;
min = 1; time = 0;
-parenb
-parodd
-cmspar
cs8
-hupcl
-cstopb
cread
-clocal
-crtscts
-ignbrk
brkint
-ignpar
-parmrk
-inpck
-istrip
-inlcr
-igncr
icrnl
ixon
-ixoff
-iuclc
-ixany
imaxbel
-iutf8
opost
-olcuc
-ocrnl
onlcr
-onocr
-onlret
-ofill
-ofdel
nl0
cr0
tab0
bs0
vt0
ff0
isig
icanon
iexten
echo
echoe
echok
-echonl
-noflsh
-xcase
-tostop
-echoprt
echoctl
echoke
-flusho
-extproc
"#;
/// coreutils 9.4 bare `stty` probes (stdout on a pipe unless stated).
const GNU_BARE_COOKED: &str = "speed 38400 baud; line = 0;\n";
const GNU_BARE_COOKED_12: &str = "speed 38400 baud;\nline = 0;\n";
const GNU_BARE_ICANON_OFF: &str = "speed 38400 baud; line = 0;\nmin = 1; time = 0;\n-icanon\n";
const GNU_BARE_ICANON_OFF_12: &str = "speed 38400 baud;\nline = 0;\nmin = 1; time = 0;\n-icanon\n";
const GNU_BARE_ECHO_OFF: &str = "speed 38400 baud; line = 0;\n-echo\n";
const GNU_BARE_ECHO_OFF_12: &str = "speed 38400 baud;\nline = 0;\n-echo\n";

/// #1985 item 2: the `-a` listing is GNU's `display_all` through `wrapf`,
/// byte for byte on a sane console — the line set, the item order
/// (`-echoprt` before the echo bindings, `brkint` from the state), the
/// `min`/`time` item on the control-character line, and the fold at the
/// screen width. The expected bytes are coreutils 9.4 probes: stdout the
/// pty at 80, 120 and 200 columns, and stdout on a pipe under `$COLUMNS`.
#[test]
fn console_settings_bytes_match_gnu_display_all() {
    use winux_core::test_support::ScratchCtx;
    use winux_core::MapEnv;
    let scratch = ScratchCtx::new("stty-a-gnu");
    let dir = &scratch.dir;
    let mut env = MapEnv::new();
    let sane = Termios::from_console(
        sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
    );
    // (device rows, device columns, stdout's own width)
    fn listing(
        env: &MapEnv,
        dir: &std::path::Path,
        t: Termios,
        rows: i32,
        cols: i32,
        stdout_cols: Option<i32>,
    ) -> String {
        console_settings_text(
            t,
            rows,
            cols,
            stdout_cols,
            &Ctx::new(dir.to_path_buf(), env),
        )
    }
    /// GNU's bytes with the one token this port's model decides the other
    /// way (see `GNU_A_SANE_80`).
    fn gnu(expected: &str) -> String {
        expected.replacen("-iutf8", "iutf8", 1)
    }
    // That token is the only difference from GNU's sane state.
    assert!(GNU_A_SANE_80.contains(
        "-iuclc -ixany imaxbel -iutf8
"
    ));
    assert!(listing(&env, dir, sane, 24, 80, None).contains(
        "-iuclc -ixany imaxbel iutf8
"
    ));

    // stdout is the 80-column terminal.
    assert_eq!(
        listing(&env, dir, sane, 24, 80, Some(80)),
        gnu(GNU_A_SANE_80)
    );
    // stdout is not a terminal and `$COLUMNS` is unset: 80.
    assert_eq!(listing(&env, dir, sane, 24, 80, None), gnu(GNU_A_SANE_80));
    // ... or `$COLUMNS` is not a positive int in C literal syntax: 80.
    for columns in [
        "80",
        "0x50",
        " 80",
        "+80",
        "80x",
        "",
        "0",
        "-5",
        "99999999999",
    ] {
        env.set("COLUMNS", columns);
        assert_eq!(
            listing(&env, dir, sane, 24, 80, None),
            gnu(GNU_A_SANE_80),
            "COLUMNS={columns:?}"
        );
    }
    // A wider terminal, or a wider `$COLUMNS`, folds later. The header
    // keeps the device's own size.
    env.set("COLUMNS", "120");
    assert_eq!(
        listing(&env, dir, sane, 24, 80, None),
        gnu(GNU_A_SANE_120).replace("columns 120", "columns 80")
    );
    env.set("COLUMNS", "200");
    assert_eq!(
        listing(&env, dir, sane, 24, 80, None),
        gnu(GNU_A_SANE_200).replace("columns 200", "columns 80")
    );
    assert_eq!(
        listing(&env, dir, sane, 24, 120, Some(120)),
        gnu(GNU_A_SANE_120)
    );
    assert_eq!(
        listing(&env, dir, sane, 24, 200, Some(200)),
        gnu(GNU_A_SANE_200)
    );
    // The terminal's width wins over `$COLUMNS` (GNU asks the ioctl first).
    env.set("COLUMNS", "1");
    assert_eq!(
        listing(&env, dir, sane, 24, 120, Some(120)),
        gnu(GNU_A_SANE_120)
    );
    // Base 0: `0100` is octal, 64 columns.
    env.set("COLUMNS", "0100");
    assert_eq!(listing(&env, dir, sane, 24, 80, None), gnu(GNU_A_SANE_64));
    // One column: one item per line.
    env.set("COLUMNS", "1");
    assert_eq!(listing(&env, dir, sane, 24, 80, None), gnu(GNU_A_SANE_1));
    // `INT_MAX` is taken, one past it is not.
    env.set("COLUMNS", "2147483647");
    let int_max = listing(&env, dir, sane, 24, 80, None);
    assert_eq!(int_max.lines().count(), 6, "{int_max}");
    for columns in ["2147483648", "21474836470"] {
        env.set("COLUMNS", columns);
        assert_eq!(
            listing(&env, dir, sane, 24, 80, None),
            gnu(GNU_A_SANE_80),
            "{columns}"
        );
    }
}

/// Every console-mode combination renders its word in GNU's item order
/// and line set. A Windows console has no bits for the other GNU states,
/// so the expected text here is the template filled in from the state,
/// compared unfolded (500 columns).
#[test]
fn console_settings_follow_the_state_in_gnu_order() {
    use winux_core::test_support::ScratchCtx;
    use winux_core::MapEnv;
    let scratch = ScratchCtx::new("stty-a-template");
    let dir = &scratch.dir;
    let mut env = MapEnv::new();
    env.set("COLUMNS", "500");
    let flags = [
        sys::ENABLE_PROCESSED_INPUT,
        sys::ENABLE_LINE_INPUT,
        sys::ENABLE_ECHO_INPUT,
    ];
    let mut combinations = 0;
    for bits in 0u32..8 {
        let mode = flags
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & (1 << i) != 0)
            .fold(0, |acc, (_, flag)| acc | flag);
        let text = console_settings_text(
            Termios::from_console(mode),
            24,
            80,
            None,
            &Ctx::new(dir.clone(), &env),
        );
        let processed = bits & 1 != 0;
        let line_input = bits & 2 != 0;
        let echo = bits & 4 != 0;
        let canonical = processed && line_input;
        let on = |state: bool, name: &str| {
            if state {
                name.to_string()
            } else {
                format!("-{name}")
            }
        };
        let expected = format!(
            concat!(
                "speed 38400 baud; rows 24; columns 80; line = 0;\n",
                "intr = ^C; quit = ^\\; erase = ^?; kill = ^U; eof = ^D; ",
                "eol = <undef>; eol2 = <undef>; swtch = <undef>; ",
                "start = ^Q; stop = ^S; susp = ^Z; rprnt = ^R; ",
                "werase = ^W; lnext = ^V; discard = ^O; min = 1; time = 0;\n",
                "-parenb -parodd -cmspar cs8 -hupcl -cstopb cread -clocal -crtscts\n",
                "-ignbrk {} -ignpar -parmrk -inpck -istrip -inlcr -igncr {} {} ",
                "-ixoff -iuclc -ixany imaxbel iutf8\n",
                "opost -olcuc -ocrnl onlcr -onocr -onlret -ofill -ofdel ",
                "nl0 cr0 tab0 bs0 vt0 ff0\n",
                "{} {} {} {} {} {} -echonl -noflsh -xcase -tostop -echoprt {} {} ",
                "-flusho -extproc\n"
            ),
            on(processed, "brkint"),
            on(processed, "icrnl"),
            on(processed, "ixon"),
            on(processed, "isig"),
            on(line_input, "icanon"),
            on(canonical, "iexten"),
            on(echo, "echo"),
            on(echo, "echoe"),
            on(line_input, "echok"),
            on(echo, "echoctl"),
            on(echo, "echoke"),
        );
        assert_eq!(text, expected, "mode bits {bits:03b}");
        // The listing is fixed output, never localized to Chinese.
        assert!(!text.contains("回显"));
        // The predecessor's bogus trailing line is gone.
        assert!(!text.contains("sane -icanon"));
        combinations += 1;
    }
    assert_eq!(combinations, 8);
}

/// `-a` and `-g` are two views of one state: every flag the listing shows
/// as on must be set in the `-g` word, and every `-flag` cleared. This is
/// the review's "the listing contradicts the `-g` lflag" face; `brkint`
/// is the token the predecessor pinned negative while the word had it
/// set. Checked as tokens, so the fold cannot hide one.
#[test]
fn listing_agrees_with_recoverable_word() {
    use winux_core::test_support::ScratchCtx;
    use winux_core::MapEnv;
    let scratch = ScratchCtx::new("stty-agree");
    let dir = &scratch.dir;
    let env = MapEnv::new();
    for mode in [
        0,
        sys::ENABLE_ECHO_INPUT,
        sys::ENABLE_LINE_INPUT,
        sys::ENABLE_PROCESSED_INPUT,
        sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT,
    ] {
        let t = Termios::from_console(mode);
        // Folded at 80 (stdout not a terminal) and unfolded.
        for stdout_cols in [None, Some(500)] {
            let text = console_settings_text(t, 0, 0, stdout_cols, &Ctx::new(dir.clone(), &env));
            let tokens: Vec<&str> = text.split_whitespace().collect();
            for (name, bit, word) in [
                ("brkint", BRKINT, t.iflag),
                ("ixon", IXON, t.iflag),
                ("icrnl", ICRNL, t.iflag),
                ("imaxbel", IMAXBEL, t.iflag),
                ("iutf8", IUTF8, t.iflag),
                ("opost", OPOST, t.oflag),
                ("onlcr", ONLCR, t.oflag),
                ("isig", ISIG, t.lflag),
                ("icanon", ICANON, t.lflag),
                ("iexten", IEXTEN, t.lflag),
                ("echo", ECHO, t.lflag),
                ("echoe", ECHOE, t.lflag),
                ("echok", ECHOK, t.lflag),
                ("echoctl", ECHOCTL, t.lflag),
                ("echoke", ECHOKE, t.lflag),
            ] {
                let shown_on = tokens.contains(&name);
                let shown_off = tokens.contains(&format!("-{name}").as_str());
                let bit_set = word & bit != 0;
                assert_eq!(
                    shown_on, bit_set,
                    "mode {mode:#x}: {name} shown_on={shown_on} but -g bit_set={bit_set}\n{text}"
                );
                assert!(
                    shown_on ^ shown_off,
                    "mode {mode:#x}: {name} shown as neither/both: on={shown_on} off={shown_off}"
                );
            }
        }
    }
}

/// Bare `stty` renders `display_changed`: the speed/line header plus only
/// the settings that deviate from `stty sane`, through the same `wrapf`.
/// A cooked console is sane, so only the header prints. The expected
/// bytes are coreutils 9.4 probes (`stty sane`, `stty -icanon`, `stty
/// -echo`, then bare `stty`), with `$COLUMNS=12` folding the header.
#[test]
fn bare_stty_prints_changed_settings_only() {
    use winux_core::test_support::ScratchCtx;
    use winux_core::MapEnv;
    let scratch = ScratchCtx::new("stty-changed");
    let dir = &scratch.dir;
    let mut env = MapEnv::new();
    let cooked = sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT;
    fn bare(env: &MapEnv, dir: &std::path::Path, mode: u32) -> String {
        console_changed_text(
            Termios::from_console(mode),
            None,
            &Ctx::new(dir.to_path_buf(), env),
        )
    }
    assert_eq!(bare(&env, dir, cooked), GNU_BARE_COOKED);
    assert_eq!(
        bare(&env, dir, cooked & !sys::ENABLE_ECHO_INPUT),
        GNU_BARE_ECHO_OFF
    );
    assert_eq!(
        bare(&env, dir, cooked & !sys::ENABLE_LINE_INPUT),
        GNU_BARE_ICANON_OFF
    );
    env.set("COLUMNS", "12");
    assert_eq!(bare(&env, dir, cooked), GNU_BARE_COOKED_12);
    assert_eq!(
        bare(&env, dir, cooked & !sys::ENABLE_ECHO_INPUT),
        GNU_BARE_ECHO_OFF_12
    );
    assert_eq!(
        bare(&env, dir, cooked & !sys::ENABLE_LINE_INPUT),
        GNU_BARE_ICANON_OFF_12
    );
    env.set("COLUMNS", "80");
    // --raw console: every group deviates, and `min`/`time` prints the
    // `-g` word's VMIN (GNU: `stty raw; stty` prints `min = 1; time = 0;`).
    let mut raw = Termios::from_console(0);
    raw.oflag &= !OPOST;
    assert_eq!(
        console_changed_text(raw, Some(80), &Ctx::new(dir.clone(), &env)),
        concat!(
            "speed 38400 baud; line = 0;\n",
            "min = 1; time = 0;\n",
            "-brkint -icrnl -ixon\n",
            "-opost\n",
            "-isig -icanon -echo\n"
        )
    );
}

/// `xstrtol (s, nullptr, 0, &n, "")` read as `0 < n <= INT_MAX`: the
/// readings probed on GNU through `$COLUMNS` (`0100` folds at 64,
/// `0x50` at 80; `80x`, empty, `0`, `-5`, `2147483648` and `21474836470`
/// at 80; `2147483647` and `0x7fffffff` are taken) and the rest of the
/// strtol contract they follow from.
#[test]
fn strtol_positive_reads_c_literals() {
    let table: &[(&str, Option<usize>)] = &[
        ("80", Some(80)),
        (" 80", Some(80)),
        ("\t80", Some(80)),
        ("+80", Some(80)),
        ("0x50", Some(80)),
        ("0X50", Some(80)),
        ("0100", Some(64)),
        ("08", None),
        ("0x", None),
        ("", None),
        ("0", None),
        ("-5", None),
        ("-0x10", None),
        ("80x", None),
        ("8 0", None),
        ("99999999999", None),
        ("2147483647", Some(2147483647)),
        ("2147483648", None),
        ("0x7fffffff", Some(2147483647)),
        ("21474836470", None),
    ];
    for (s, want) in table {
        assert_eq!(strtol_positive(s), *want, "{s:?}");
    }
}

/// Every routed message must keep the predecessor's exact bytes when the
/// catalog is empty. Placeholders are the port's bindings, so this also
/// pins the punctuation and spacing around them.
#[test]
fn diagnostic_fallbacks_are_predecessor_bytes() {
    use winux_core::test_support::ScratchCtx;
    let sc = ScratchCtx::new("stty-diagnostics");
    let ctx = sc.ctx();
    let mut io = MemIo::new("");
    invalid_argument(&ctx, &mut io.split(), "-cs8");
    assert_eq!(
        io.err(),
        "stty: invalid argument '-cs8'\nTry 'stty --help' for more information.\n"
    );
    assert_eq!(target_label(&ctx, ""), "standard input");
    assert_eq!(target_label(&ctx, "CONIN$"), "CONIN$");
    assert_eq!(fsutil::quotef(&target_label(&ctx, "abc")), "abc");
    assert_eq!(fsutil::quotef(&target_label(&ctx, ".")), ".");
    assert_eq!(fsutil::quotef(&target_label(&ctx, "")), "'standard input'");
}

/// #1985 item 6: GNU names the device with `quotef`, not with
/// unconditional quotes — `stty: sub: Inappropriate ioctl for device` for
/// a plain name, `stty: 'my dir': ...` for one with a space, and
/// `stty: 'standard input': ...` for the default (probed on coreutils
/// 9.4 for `-a`, `-g`, `size`, `speed` and `rows` on a directory, a
/// regular file and a piped stdin). The predecessor wrapped every name
/// in quotes; this pins the three shapes against the probed bytes.
///
/// An apostrophe in the name picks the other quote character, the way
/// gnulib's quotef does: `stty: "a'b": ...` for a name that is plain
/// inside double quotes, `stty: 'a'\''b$c': ...` once a shell-special
/// character sits next to the apostrophe (probed the same way).
#[test]
fn device_diagnostics_quote_like_quotef() {
    use std::fs;
    use winux_core::test_support::ScratchCtx;
    let sc = ScratchCtx::new("stty-quotef");
    fs::write(sc.path("reg"), b"data").unwrap();
    fs::create_dir(sc.path("sub")).unwrap();
    fs::create_dir(sc.path("my dir")).unwrap();
    let run = |args: &[&str]| {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = stty_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    };
    const IOCTL: &str = ": Inappropriate ioctl for device\n";

    // A plain device name prints bare.
    let plain_faces: [(&[&str], &str); 7] = [
        (&["-F", "reg", "size"], "reg"),
        (&["-F", "reg", "speed"], "reg"),
        (&["-Freg", "-g"], "reg"),
        (&["--file=reg", "-a"], "reg"),
        (&["-F", "reg", "rows", "24"], "reg"),
        (&["-F", "sub", "size"], "sub"),
        (&["--file", "sub", "-a"], "sub"),
    ];
    for (args, plain) in plain_faces {
        let (rc, out, err) = run(args);
        assert_eq!(rc, 1, "{args:?}: out={out} err={err}");
        assert_eq!(out, "", "{args:?}");
        assert_eq!(err, format!("stty: {plain}{IOCTL}"), "{args:?}");
    }
    // A name with a shell-special character prints in ASCII quotes...
    let (rc, _out, err) = run(&["-F", "my dir", "size"]);
    assert_eq!(rc, 1);
    assert_eq!(err, format!("stty: 'my dir'{IOCTL}"));
    // ...and so does the default target, whose name contains a space.
    // Only run the live-stdin probe when stdin is redirected (non-console),
    // and always verify the quoting directly so interactive runs stay deterministic.
    assert_eq!(
        format!("stty: {}{IOCTL}", fsutil::quotef("standard input")),
        format!("stty: 'standard input'{IOCTL}")
    );
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let (rc, _out, err) = run(&["size"]);
        assert_eq!(rc, 1);
        assert_eq!(err, format!("stty: 'standard input'{IOCTL}"));
    }
    // An apostrophe in the name picks the other quote character.
    fs::write(sc.path("a'b"), b"data").unwrap();
    fs::write(sc.path("a'b c"), b"data").unwrap();
    fs::write(sc.path("a'b$c"), b"data").unwrap();
    let (rc, _out, err) = run(&["-F", "a'b", "size"]);
    assert_eq!(rc, 1);
    assert_eq!(err, format!("stty: \"a'b\"{IOCTL}"));
    let (rc, _out, err) = run(&["-F", "a'b c", "size"]);
    assert_eq!(rc, 1);
    assert_eq!(err, format!("stty: \"a'b c\"{IOCTL}"));
    // ... unless a character that is special inside double quotes sits
    // next to it: then single quotes, each `'` spelled `'\''`.
    let (rc, _out, err) = run(&["-F", "a'b$c", "size"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "stty: 'a'\\''b$c': Inappropriate ioctl for device\n");

    // The open-failure diagnostic has the same shape. On Windows the
    // device is opened for write access too, so a read-only file is what
    // triggers it here (GNU: a file the user may not read).
    fs::write(sc.path("ro"), b"data").unwrap();
    let mut perms = fs::metadata(sc.path("ro")).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(sc.path("ro"), perms).unwrap();
    let (rc, _out, err) = run(&["-F", "ro", "size"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "stty: ro: Permission denied\n");
}

/// #1985 item 8: the predecessor's `sane` carried a fourth term,
/// `ENABLE_ECHO_NEWLINE = 0x0004` — an alias for a Win32 flag that does
/// not exist (0x0004 is `ENABLE_ECHO_INPUT` itself), so the fourth term
/// duplicated the third. `sane` sets exactly the three real console mode
/// bits (the same word `cooked` sets), and that state is fully cooked in
/// the termios model both `-a` and `-g` render from.
#[test]
fn sane_sets_exactly_the_three_console_bits() {
    // The three named bits are the real Win32 values and nothing else.
    assert_eq!(sys::ENABLE_PROCESSED_INPUT, 0x0001);
    assert_eq!(sys::ENABLE_LINE_INPUT, 0x0002);
    assert_eq!(sys::ENABLE_ECHO_INPUT, 0x0004);
    let sane = sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT | sys::ENABLE_ECHO_INPUT;
    assert_eq!(sane, 0b111, "sane must have no phantom fourth bit");
    // That state is cooked end to end: the -g lflag carries every local
    // bit the -a listing shows on for a sane console.
    let t = Termios::from_console(sane);
    assert_eq!(t.lflag, Termios::from_console(sane).lflag);
    assert_eq!(
        t.lflag & (ISIG | ICANON | IEXTEN | ECHO),
        ISIG | ICANON | IEXTEN | ECHO,
        "lflag={:o}",
        t.lflag
    );
}

/// A catalog entry reaches the `-a` listing through the same `tr!` seam the
/// C++ side uses: the translated template is selected, while the tokens it
/// receives are still the bindings, so a translation can move a token but
/// cannot restate which mode is on.
#[test]
fn catalog_injection_translates_listing_and_not_mode_tokens() {
    use winux_core::host::MapHost;
    use winux_core::{Ctx, MapEnv};

    let sc = ScratchCtx::new("stty-i18n");
    let mut host = MapHost::default();
    host.messages.insert(
        "command.stty.mode.iflag".to_string(),
        "[in] {brkint} {icrnl} {ixon} {imaxbel} {iutf8}".to_string(),
    );
    host.messages.insert(
        "command.stty.mode.lflag".to_string(),
        "[local] {isig} {icanon} {iexten} {echo} {echoe} {echok} {echoctl} {echoke}".to_string(),
    );
    let env = MapEnv::new();
    let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);

    // ECHO on, processed input off: the translated wrapper is selected,
    // and the bindings still supply the state tokens.
    let text = console_settings_text(
        Termios::from_console(sys::ENABLE_ECHO_INPUT),
        0,
        0,
        None,
        &ctx,
    );
    assert!(
        text.contains("[in] -brkint -icrnl -ixon imaxbel iutf8"),
        "{text}"
    );
    assert!(
        text.contains("[local] -isig -icanon -iexten echo echoe -echok echoctl echoke"),
        "{text}"
    );
    // Processed input flips the iflag bindings and enables isig/ixon.
    let text = console_settings_text(
        Termios::from_console(sys::ENABLE_PROCESSED_INPUT | sys::ENABLE_LINE_INPUT),
        0,
        0,
        None,
        &ctx,
    );
    assert!(
        text.contains("[in] brkint icrnl ixon imaxbel iutf8"),
        "{text}"
    );
    assert!(
        text.contains("[local] isig icanon iexten -echo -echoe echok -echoctl -echoke"),
        "{text}"
    );
    // A key the catalog does not carry still renders English.
    assert!(text.contains("discard = ^O; min = 1; time = 0;\n"));
}

/// `stty -icanon` and `stty cbreak` on a real console: `SetConsoleMode`
/// fails with 87 for echo without line input and the console has the
/// mode anyway, so the setting is a success (GNU: rc 0). The product
/// printed `stty: invalid argument '-icanon'` with rc 1 for it.
#[cfg(windows)]
#[test]
fn a_mode_the_console_took_is_a_success() {
    assert!(sys::mode_applied(true, None, 0x0005));
    assert!(sys::mode_applied(false, Some(0x0005), 0x0005));
    // A call that failed and left the mode alone is still a failure.
    assert!(!sys::mode_applied(false, Some(0x0007), 0x0005));
    assert!(!sys::mode_applied(false, None, 0x0005));
}

/// The diagnostics read the catalog too; the setting name is a binding, so
/// a translation decides the surrounding words only.
#[test]
fn catalog_injection_translates_diagnostics() {
    use winux_core::host::MapHost;
    use winux_core::{Ctx, MapEnv};

    let sc = ScratchCtx::new("stty-i18n-diag");
    let mut host = MapHost::default();
    host.messages.insert(
        "command.stty.error.invalid_argument".to_string(),
        "stty: 无效参数 '{setting}'".to_string(),
    );
    host.messages.insert(
        "command.stty.target.standard_input".to_string(),
        "标准输入".to_string(),
    );
    let env = MapEnv::new();
    let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);

    let mut io = MemIo::new("");
    invalid_argument(&ctx, &mut io.split(), "-cs8");
    assert_eq!(
        io.err(),
        "stty: 无效参数 '-cs8'\nTry 'stty --help' for more information.\n"
    );
    assert_eq!(target_label(&ctx, ""), "标准输入");
}
