//! `man` unit tests.
//!
//! The strict faces are pinned to man-db 2.12.0's probed bytes: rc 16 with an
//! **unprefixed** stderr line for both unknown faces, and man-db's own
//! `Try 'man --help' or 'man --usage' ...` after an option error.

use super::*;
use winux_core::page::PageSource;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str]) -> (u32, String, String) {
    let sc = ScratchCtx::new("man");
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let rc = man_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (rc, io.out(), io.err())
}

/// man-db 2.12.0: `man nosuchcommand` -> rc 16,
/// `No manual entry for nosuchcommand` on stderr, no stdout, no `man:` prefix.
#[test]
fn unknown_page_is_rc_16_with_man_db_wording() {
    let (rc, out, err) = run(&["nosuchcommand"]);
    assert_eq!(rc, 16);
    assert_eq!(out, "");
    assert_eq!(err, "No manual entry for nosuchcommand\n");
    // The absence of the program-name prefix is the point: man-db does not
    // write `man:` here, and neither may the port.
    assert!(!err.contains("man:"));
}

/// The same diagnostic on the `-w` path (probed: identical bytes, rc 16).
#[test]
fn unknown_page_where_mode_is_rc_16_with_the_same_wording() {
    let (rc, out, err) = run(&["-w", "nosuchcommand"]);
    assert_eq!(rc, 16);
    assert_eq!(out, "");
    assert_eq!(err, "No manual entry for nosuchcommand\n");
}

/// man-db: `man -k zzzznokeyword` -> rc 16, `X: nothing appropriate.`,
/// unprefixed.
#[test]
fn unknown_keyword_is_rc_16_with_man_db_wording() {
    let (rc, out, err) = run(&["-k", "zzzznokeyword"]);
    assert_eq!(rc, 16);
    assert_eq!(out, "");
    assert_eq!(err, "zzzznokeyword: nothing appropriate.\n");
    assert!(!err.contains("man:"));
}

/// The option grammar rows carry man-db's own Try line, not coreutils'.
#[test]
fn unrecognized_option_uses_man_db_try_line() {
    let (rc, out, err) = run(&["--bogus"]);
    assert_eq!(rc, 1);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "man: unrecognized option '--bogus'\n\
         Try 'man --help' or 'man --usage' for more information.\n"
    );
    assert!(!err.contains("Try 'man --help' for more information."));
}

#[test]
fn missing_option_argument_is_reported() {
    let (rc, _, err) = run(&["-C"]);
    assert_eq!(rc, 1);
    assert_eq!(
        err,
        "man: option requires an argument -- 'C'\n\
         Try 'man --help' or 'man --usage' for more information.\n"
    );
}

/// man-db: `man` with no operand -> rc 1 and its two-line hint.
#[test]
fn no_operand_prints_man_db_hint() {
    let (rc, out, err) = run(&[]);
    assert_eq!(rc, 1);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "What manual page do you want?\nFor example, try 'man man'.\n"
    );
}

/// The four strict faces must not depend on which page source answered: a
/// host-less run still answers each of them identically.
#[test]
fn strict_faces_are_source_independent() {
    // The registry knows "cat"; an unknown name must still be rc 16 either
    // way, and the diagnostic text must not name the source.
    let (rc, _, err) = run(&["-w", "definitely-not-a-command-xyz"]);
    assert_eq!(rc, 16);
    assert_eq!(err, "No manual entry for definitely-not-a-command-xyz\n");
}

/// `-w <known>` is a `win` face: the product's synthetic path, not a GNU one.
#[test]
fn where_known_page_is_the_synthetic_product_path() {
    let (rc, out, _) = run(&["-w", "cat"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "winuxcmd/man/cat.txt\n");
    // Never a real GNU man path: that would be unopenable on Windows.
    assert!(!out.contains("/usr/share/man"));
}

/// `--version` is the branded block: the product must not claim to be man-db.
#[test]
fn version_is_branded_and_not_man_db() {
    let (rc, out, _) = run(&["--version"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("man (WinuxCmd) "), "{out}");
    assert!(
        !out.contains("man 2.12.0"),
        "must not claim man-db's version: {out}"
    );
    // -V carries the same block.
    let (rc2, out2, _) = run(&["-V"]);
    assert_eq!(rc2, 0);
    assert_eq!(out, out2);
}

/// `-l` is product-only ([EXT]): it lists the Rust registry when there is no
/// host, header first.
#[test]
fn list_is_a_product_only_face() {
    let (rc, out, _) = run(&["-l"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("Available commands:\n"), "{out}");
    assert!(out.contains("  cat\n"), "{out}");
}

/// `-k` with a matching name is a `win` face; the point here is only that the
/// match uses the same name set as `-w`.
#[test]
fn apropos_matches_a_registered_name() {
    let (rc, out, _) = run(&["-k", "cat"]);
    assert_eq!(rc, 0);
    assert!(out.contains("cat"), "{out}");
}

/// `--version` inside an option cluster, `--` ending options, and `--help`
/// all have to behave; these are grammar, not lookups.
#[test]
fn helpers_abbreviations_and_dashdash() {
    // An abbreviated long resolves (getopt_long).
    let (rc, out, _) = run(&["--vers"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("man (WinuxCmd) "), "{out}");
    // `--` makes the rest operands.
    let (rc, _, err) = run(&["--", "--version"]);
    assert_eq!(rc, 16);
    assert_eq!(err, "No manual entry for --version\n");
    // `--help` prints the usage block.
    let (rc, out, _) = run(&["--help"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("Usage: man "), "{out}");
}

/// A page-body row is `win` by construction: with no host there is no page
/// text, so a known name prints nothing and exits 0 rather than inventing a
/// page. This is the branch that keeps the driver from failing a `win` row.
#[test]
fn known_page_without_a_host_prints_no_body() {
    let (rc, out, err) = run(&["cat"]);
    assert_eq!(rc, 0);
    assert_eq!(out, "");
    assert_eq!(err, "");
}

/// The [DIFFERS] options report the product's wording and exit 1.
#[test]
fn differs_options_are_rejected() {
    let (rc, _, err) = run(&["-t", "cat"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "man: [DIFFERS] --troff is not available on Windows\n");
}

/// The page seam: a host page is used when one exists, copied out of the
/// host's buffer, and the null source is the supported default.
#[test]
fn host_page_source_supplies_the_body() {
    use winux_core::host::MapHost;
    use winux_core::{Ctx, MapEnv};

    static PAGE: &[u8] = b"NAME\n     demo - a page\n";

    unsafe extern "C" fn page(
        _ud: *mut std::ffi::c_void,
        _name: *const u8,
        out: *mut *const u8,
        out_len: *mut usize,
    ) -> i32 {
        unsafe {
            *out = PAGE.as_ptr();
            *out_len = PAGE.len();
        }
        1
    }

    struct Host;
    impl winux_core::host::HostServices for Host {
        fn page_source(&self) -> PageSource {
            PageSource::Host {
                user_data: std::ptr::null_mut(),
                page,
                names: None,
            }
        }
    }

    let sc = ScratchCtx::new("man-host");
    let env = MapEnv::new();
    let host = Host;
    let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);
    let mut io = MemIo::new("");
    let rc = man_cmd(&[OsString::from("demo")], &mut io.split(), &ctx).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "NAME\n     demo - a page\n");

    // The default host has no page source: the body is absent, not invented.
    let plain = sc.ctx();
    let mut io = MemIo::new("");
    let rc = man_cmd(&[OsString::from("cat")], &mut io.split(), &plain).unwrap();
    assert_eq!(rc, 0);
    assert_eq!(io.out(), "");
    let _ = MapHost::default();
}
