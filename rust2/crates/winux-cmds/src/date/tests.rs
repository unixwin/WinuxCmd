use super::*;
use winux_core::test_support::{MemIo, ScratchCtx};

fn run(args: &[&str]) -> (u32, String, String) {
    let sc = ScratchCtx::new("date");
    let mut io = MemIo::new("");
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = date_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

fn tz(zone: &str, args: &[&str]) -> (u32, String, String) {
    let mut sc = ScratchCtx::new("date-tz");
    let mut io = MemIo::new("");
    sc.env.set("TZ", zone);
    let ctx = sc.ctx();
    let owned: Vec<OsString> = args.iter().map(Into::into).collect();
    let r = date_cmd(&owned, &mut io.split(), &ctx).unwrap();
    (r, io.out(), io.err())
}

#[test]
fn iso_default_format_and_weekdays() {
    // probed a/r cases: default line shape + %A %B %e %j %U %W %V %G %C %y
    let (r, out, err) = tz("UTC", &["-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(r, 0);
    assert_eq!(out, "Thu Jan  2 03:04:05 UTC 2020\n");
    assert!(err.is_empty());
    let (_, out, _) = tz(
        "UTC",
        &["-d", "2020-01-02", "+%A|%B|%e|%j|%U|%W|%V|%G|%C|%y"],
    );
    assert_eq!(out, "Thursday|January| 2|002|00|00|01|2020|20|20\n");
}

#[test]
fn format_basics_and_am_pm() {
    // probed q: %N newline tab %% %p %P %k %l
    let (_, out, _) = tz(
        "UTC",
        &["-d", "2020-01-02 03:04:05", "+%N|%n|%t|%%|%p|%P|%k|%l"],
    );
    assert_eq!(out, "000000000|\n|\t|%|AM|am| 3| 3\n");
    let (_, out, _) = tz("UTC", &["-d", "2020-01-02", "+%F|%T|%R|%D"]);
    assert_eq!(out, "2020-01-02|00:00:00|00:00|01/02/20\n");
}

#[test]
fn epoch_and_s() {
    // probed d/e/g/w/ae: @epoch round trip and %s
    let (_, out, _) = tz("UTC", &["-d", "@1234567890", "+%s"]);
    assert_eq!(out, "1234567890\n");
    let (_, out, _) = tz("UTC", &["-u", "-d", "@1234567890"]);
    assert_eq!(out, "Fri Feb 13 23:31:30 UTC 2009\n");
    let (_, out, _) = tz("UTC", &["-d", "2020-01-02 03:04:05 UTC", "+%s"]);
    assert_eq!(out, "1577934245\n");
    let (_, out, _) = tz("UTC", &["-u", "-d", "@0", "+%F_%T"]);
    assert_eq!(out, "1970-01-01_00:00:00\n");
    let (_, out, _) = tz("UTC", &["-u", "-d", "@-1", "+%F_%T"]);
    assert_eq!(out, "1969-12-31_23:59:59\n");
    let (_, out, _) = tz("UTC", &["-d", "2020-02-29 12:00:00 UTC", "+%s"]);
    assert_eq!(out, "1582977600\n");
}

#[test]
fn rfc_and_iso_surfaces() {
    // probed h/i/j/l/m/n/o/p
    let (_, out, _) = tz("UTC", &["-R", "-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(out, "Thu, 02 Jan 2020 03:04:05 +0000\n");
    let (_, out, _) = tz(
        "UTC",
        &["--rfc-3339=seconds", "-d", "2020-01-02 03:04:05 UTC"],
    );
    assert_eq!(out, "2020-01-02 03:04:05+00:00\n");
    let (_, out, _) = tz("UTC", &["--rfc-3339=date", "-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(out, "2020-01-02\n");
    let (_, out, _) = tz("UTC", &["--rfc-3339=ns", "-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(out, "2020-01-02 03:04:05.000000000+00:00\n");
    let (_, out, _) = tz("UTC", &["-I", "-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(out, "2020-01-02\n");
    let (_, out, _) = tz("UTC", &["-Iseconds", "-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(out, "2020-01-02T03:04:05+00:00\n");
    let (_, out, _) = tz(
        "UTC",
        &["--iso-8601=minutes", "-u", "-d", "2020-01-02 03:04:05"],
    );
    assert_eq!(out, "2020-01-02T03:04+00:00\n");
    let (_, out, _) = tz("UTC", &["--iso-8601=date", "-d", "2020-01-02 03:04:05"]);
    assert_eq!(out, "2020-01-02\n");
    let (_, out, _) = tz("UTC", &["--rfc-email", "-d", "2020-01-02 03:04:05 UTC"]);
    assert_eq!(out, "Thu, 02 Jan 2020 03:04:05 +0000\n");
}

#[test]
fn relative_adjustments() {
    // probed x/y/z: "+ 1 day", "+ 1 month" (Jan 31 -> Mar 2), "- 1 day"
    let (_, out, _) = tz("UTC", &["-d", "2020-01-31 + 1 day", "+%F"]);
    assert_eq!(out, "2020-02-01\n");
    let (_, out, _) = tz("UTC", &["-d", "2020-01-31 + 1 month", "+%F"]);
    assert_eq!(out, "2020-03-02\n");
    let (_, out, _) = tz("UTC", &["-d", "2020-03-01 - 1 day", "+%F"]);
    assert_eq!(out, "2020-02-29\n");
}

/// Resolve `s` against a pinned now (2020-01-02 03:04:05 UTC) so the
/// assertions are time-independent.
fn fmt_at(s: &str) -> Option<String> {
    let p = parse_date_string(s)?;
    let dt = resolve_parsed(&p, &TimeZone::utc(), 1_577_934_245)?;
    Some(strftime(&dt, "%F_%T"))
}

#[test]
fn relative_anchored_forms() {
    // GNU 9.4 probes 2026-11-17 (TZ=UTC), re-based on the pinned now.
    let cases = [
        ("now", "2020-01-02_03:04:05"),
        ("today", "2020-01-02_03:04:05"),
        ("tomorrow", "2020-01-03_03:04:05"),
        ("yesterday", "2020-01-01_03:04:05"),
        ("+1 day", "2020-01-03_03:04:05"),
        ("-1 day", "2020-01-01_03:04:05"),
        ("1 day", "2020-01-03_03:04:05"),
        ("+1 week", "2020-01-09_03:04:05"),
        ("+1 hour", "2020-01-02_04:04:05"),
        ("+1 minute", "2020-01-02_03:05:05"),
        ("+1 second", "2020-01-02_03:04:06"),
        ("next day", "2020-01-03_03:04:05"),
        ("next week", "2020-01-09_03:04:05"),
        ("last month", "2019-12-02_03:04:05"),
        ("this month", "2020-01-02_03:04:05"),
        ("+1 fortnight", "2020-01-16_03:04:05"),
        ("1 day ago", "2020-01-01_03:04:05"),
        // "ago" negates only the last group (GNU grammar relunit tAGO)
        ("1 day 2 hours ago", "2020-01-03_01:04:05"),
        ("2 days 3 hours ago", "2020-01-04_00:04:05"),
        // chained signed groups
        ("+1 day +2 hours", "2020-01-03_05:04:05"),
        ("+1 day -2 hours", "2020-01-03_01:04:05"),
        ("1 day 2 hours", "2020-01-03_05:04:05"),
        ("now + 1 day", "2020-01-03_03:04:05"),
        ("now - 2 hours", "2020-01-02_01:04:05"),
    ];
    for (input, want) in cases {
        assert_eq!(fmt_at(input).as_deref(), Some(want), "{input}");
    }
    // explicit base with glued or spaced tail (GNU probe)
    assert_eq!(
        fmt_at("2020-01-02 03:04:05 UTC +1 day").as_deref(),
        Some("2020-01-03_03:04:05")
    );
    assert_eq!(
        fmt_at("2020-01-02 03:04:05 UTC + 1 day").as_deref(),
        Some("2020-01-03_03:04:05")
    );
    assert_eq!(
        fmt_at("2020-01-02 1 day").as_deref(),
        Some("2020-01-03_00:00:00")
    );
}

#[test]
fn parse_datetime_issue_1813_families() {
    // Pinned now: 2020-01-02 03:04:05 UTC (Thursday, weekday 4).
    // 1. Weekday names (midnight default, plus optional wall time)
    let weekday_cases = [
        ("thursday", "2020-01-02_00:00:00"),
        ("this thursday", "2020-01-02_00:00:00"),
        ("next thursday", "2020-01-09_00:00:00"),
        ("last thursday", "2019-12-26_00:00:00"),
        ("monday", "2020-01-06_00:00:00"),
        ("next monday", "2020-01-06_00:00:00"),
        ("this monday", "2020-01-06_00:00:00"),
        ("2 monday", "2020-01-13_00:00:00"),
        ("last friday", "2019-12-27_00:00:00"),
        ("friday", "2020-01-03_00:00:00"),
        ("next Fri", "2020-01-03_00:00:00"),
        ("monday 10:00", "2020-01-06_10:00:00"),
        ("10:00 next monday", "2020-01-06_10:00:00"),
        ("next monday +1 hour", "2020-01-06_01:00:00"),
    ];
    for (input, want) in weekday_cases {
        assert_eq!(fmt_at(input).as_deref(), Some(want), "{input}");
    }
    assert_eq!(fmt_at("-1 monday"), None);

    // 2. Month-name dates
    let month_cases = [
        ("Jan 2 2020", "2020-01-02_00:00:00"),
        ("2 Jan 2020", "2020-01-02_00:00:00"),
        ("January 2, 2020", "2020-01-02_00:00:00"),
        ("Jan 2, 2020 03:04:05", "2020-01-02_03:04:05"),
        ("10:00 Jan 2 2020", "2020-01-02_10:00:00"),
        ("2-Jan-2020", "2020-01-02_00:00:00"),
        ("Jan 2", "2020-01-02_00:00:00"),
        ("2 Jan", "2020-01-02_00:00:00"),
        ("Jan 2 2020 +1 day", "2020-01-03_00:00:00"),
    ];
    for (input, want) in month_cases {
        assert_eq!(fmt_at(input).as_deref(), Some(want), "{input}");
    }
    assert_eq!(fmt_at("2020 Jan 2"), None);
    assert_eq!(fmt_at("Feb 30 2020"), None);

    // 2b. Issue #1847: Mon-D-Y hyphenated dates & bare HHMM after weekday/day keywords
    let issue_1847_cases = [
        ("Jan-2-2020", "2020-01-02_00:00:00"),
        ("January-2-2020", "2020-01-02_00:00:00"),
        ("Jan-02-2020", "2020-01-02_00:00:00"),
        ("Jan-2-20", "2020-01-02_00:00:00"),
        ("Jan-2-69", "1969-01-02_00:00:00"),
        ("2-Jan-20", "2020-01-02_00:00:00"),
        ("Feb-29-2020", "2020-02-29_00:00:00"),
        ("Jan-2-2020 12:34:56", "2020-01-02_12:34:56"),
        ("Jan-2-2020 12:34", "2020-01-02_12:34:00"),
        ("Jan-2-2020 +1 day", "2020-01-03_00:00:00"),
        ("monday 0304", "2020-01-06_03:04:00"),
        ("monday 1530", "2020-01-06_15:30:00"),
        ("monday 03", "2020-01-06_03:00:00"),
        ("monday 3", "2020-01-06_03:00:00"),
        ("monday 3am", "2020-01-06_03:00:00"),
        ("next monday 0304", "2020-01-06_03:04:00"),
        ("last monday 0304", "2019-12-30_03:04:00"),
        ("today 0304", "2020-01-02_03:04:00"),
        ("tomorrow 0304", "2020-01-03_03:04:00"),
        ("yesterday 0304", "2020-01-01_03:04:00"),
        ("monday 0304 UTC", "2020-01-06_03:04:00"),
        ("monday 0304 +1 day", "2020-01-07_03:04:00"),
    ];
    for (input, want) in issue_1847_cases {
        assert_eq!(fmt_at(input).as_deref(), Some(want), "{input}");
    }
    for bad in [
        "Feb-29-2021",
        "2020-Jan-2",
        "Jan-2",
        "monday 0304am",
        "monday 2400",
        "monday 0360",
    ] {
        assert_eq!(fmt_at(bad), None, "{bad}");
    }

    // 3. Combined day keyword + wall time
    let day_time_cases = [
        ("today 10:00", "2020-01-02_10:00:00"),
        ("tomorrow 10:00", "2020-01-03_10:00:00"),
        ("yesterday 14:30:00", "2020-01-01_14:30:00"),
        ("10:00 tomorrow", "2020-01-03_10:00:00"),
        ("14:30:00 yesterday", "2020-01-01_14:30:00"),
    ];
    for (input, want) in day_time_cases {
        assert_eq!(fmt_at(input).as_deref(), Some(want), "{input}");
    }

    // 4. TZ="..." prefix (POSIX TZ strings + IANA fallback to UTC)
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", r#"TZ="UTC" 2020-01-02 03:04"#, "+%F_%T"]
        )
        .1,
        "2020-01-02_03:04:00\n"
    );
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", r#"TZ="EST5EDT" 2020-01-02 09:00"#, "+%F_%T"]
        )
        .1,
        "2020-01-02_14:00:00\n"
    );
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", r#"TZ="PST8PDT" 2020-07-02 09:00"#, "+%F_%T"]
        )
        .1,
        "2020-07-02_16:00:00\n"
    );
    // IANA zone falls back to UTC (documented boundary) without failing
    assert_eq!(
        tz(
            "UTC",
            &[
                "-u",
                "-d",
                r#"TZ="America/Los_Angeles" 09:00 next Fri"#,
                "+%H:%M"
            ]
        )
        .0,
        0
    );
    assert_eq!(tz("UTC", &["-u", "-d", "TZ='UTC' 09:00"]).0, 1);
    assert_eq!(tz("UTC", &["-u", "-d", "TZ=UTC 09:00"]).0, 1);

    // 5. @fraction (positive, negative, truncation)
    assert_eq!(
        tz("UTC", &["-u", "-d", "@0.5", "+%F %T.%N %s"]).1,
        "1970-01-01 00:00:00.500000000 0\n"
    );
    assert_eq!(
        tz("UTC", &["-u", "-d", "@-0.5", "+%F %T.%N %s"]).1,
        "1969-12-31 23:59:59.500000000 -1\n"
    );
    assert_eq!(
        tz("UTC", &["-u", "-d", "@-1.25", "+%F %T.%N %s"]).1,
        "1969-12-31 23:59:58.750000000 -2\n"
    );
    assert_eq!(
        tz("UTC", &["-u", "-d", "@1700000000.123456789", "+%s.%N"]).1,
        "1700000000.123456789\n"
    );
    assert_eq!(tz("UTC", &["-u", "-d", "@.5"]).0, 1);
    assert_eq!(tz("UTC", &["-u", "-d", "@0."]).0, 1);

    // 6. RFC 2822 style
    assert_eq!(
        tz("UTC", &["-u", "-d", "Thu, 01 Jan 1970 00:00:00 GMT", "+%s"]).1,
        "0\n"
    );
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", "Thu, 01 Jan 1970 00:00:00 +0200", "+%F_%T %s"]
        )
        .1,
        "1969-12-31_22:00:00 -7200\n"
    );
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", "Mon, 2 Jan 2020 03:04:05 -0500", "+%F_%T"]
        )
        .1,
        "2020-01-02_08:04:05\n"
    );
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", "Fri, 02 Jan 2020 03:04:05 EST", "+%F_%T"]
        )
        .1,
        "2020-01-02_08:04:05\n"
    );
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", "Thu, 01 Jan 1970 00:00:00 +0000 (UTC)", "+%s"]
        )
        .1,
        "0\n"
    );

    // 7. Numeric date + military T + HHMM
    assert_eq!(
        fmt_at("20200102T0304").as_deref(),
        Some("2020-01-02_10:04:00")
    );
    assert_eq!(
        fmt_at("20200102t0304").as_deref(),
        Some("2020-01-02_10:04:00")
    );
    assert_eq!(
        fmt_at("20200102T03:04").as_deref(),
        Some("2020-01-02_10:04:00")
    );
    assert_eq!(
        fmt_at("20200102 0304").as_deref(),
        Some("2020-01-02_03:04:00")
    );
    assert_eq!(fmt_at("20200102T030405"), None);
    assert_eq!(fmt_at("20200102T0304Z"), None);
    assert_eq!(fmt_at("2020-01-02T0304"), None);
}

#[test]
fn time_only_and_military_zone() {
    // GNU 9.4 probes 2026-11-17 (TZ=UTC): `1024` = 10:24 today,
    // `1024t` = 10:24 in military zone T (UTC-7) = 17:24 UTC.
    let cases = [
        ("1024", "2020-01-02_10:24:00"),
        ("1024t", "2020-01-02_17:24:00"),
        ("1024T", "2020-01-02_17:24:00"),
        ("1024z", "2020-01-02_10:24:00"),
        ("1024n", "2020-01-02_11:24:00"),
        ("10", "2020-01-02_10:00:00"),
        ("3", "2020-01-02_03:00:00"),
        ("03:04", "2020-01-02_03:04:00"),
        ("03:04:05", "2020-01-02_03:04:05"),
        ("17:24:00", "2020-01-02_17:24:00"),
        ("3:04pm", "2020-01-02_15:04:00"),
        ("3:04:05pm", "2020-01-02_15:04:05"),
        ("12:00am", "2020-01-02_00:00:00"),
        ("12:00pm", "2020-01-02_12:00:00"),
        ("2020-01-02T03:04:05", "2020-01-02_03:04:05"),
        ("2020-01-02t03:04:05", "2020-01-02_03:04:05"),
    ];
    for (input, want) in cases {
        assert_eq!(fmt_at(input).as_deref(), Some(want), "{input}");
    }
    // six digits are a date-ish number, not a time (GNU: invalid date)
    assert_eq!(fmt_at("102400"), None);
    // world-readable form: the same shape through date_cmd under TZ=UTC
    let (r, out, _) = tz("UTC", &["-u", "-d", "1024t", "+%H:%M:%S"]);
    assert_eq!(r, 0);
    assert_eq!(out, "17:24:00\n");
}

#[test]
fn posix_tz_offsets_and_dst() {
    // probed r: EST5EDT summer -> EDT -0400; winter -> EST +0500 west
    let (_, out, _) = tz(
        "EST5EDT",
        &["-d", "2020-07-01 03:04:05 UTC", "+%F_%T_%z_%Z"],
    );
    assert_eq!(out, "2020-06-30_23:04:05_-0400_EDT\n");
    let (_, out, _) = tz(
        "EST5EDT",
        &["-d", "2020-01-02 03:04:05 UTC", "+%F_%T_%z_%Z"],
    );
    assert_eq!(out, "2020-01-01_22:04:05_-0500_EST\n");
    // probed a: XYZ+5:30 = UTC-5:30
    let (_, out, _) = tz(
        "XYZ+5:30",
        &["-d", "2020-01-02 03:04:05 UTC", "+%F_%T_%z_%Z"],
    );
    assert_eq!(out, "2020-01-01_21:34:05_-0530_XYZ\n");
    // probed b: GMT-8 = UTC+8
    let (_, out, _) = tz("GMT-8", &["-d", "2020-01-02 03:04:05 UTC", "+%T_%z"]);
    assert_eq!(out, "11:04:05_+0800\n");
}

#[test]
fn errors_and_leading_plus() {
    // probed s/t/ag/ah/ac: invalid date, bogus opt, -d missing arg,
    // unknown conversion literal, half-word time
    let (r, out, _) = tz("UTC", &["-d", "not a date", "+%F"]);
    assert_eq!(r, 1);
    assert!(out.is_empty());
    let (r, _, _) = tz("UTC", &["--bogus"]);
    assert_eq!(r, 1);
    let (r, _, _) = tz("UTC", &["-d"]);
    assert_eq!(r, 1);
    let (_, out, _) = tz("UTC", &["-d", "2020-01-02", "+%Q"]);
    assert_eq!(out, "%Q\n");
    let (_, out, _) = tz("UTC", &["-d", "2020-01-02 03:04", "+%F_%T"]);
    assert_eq!(out, "2020-01-02_03:04:00\n");
    let (_, out, _) = tz("UTC", &["--date=2020-01-02 03:04:05", "+%F"]);
    assert_eq!(out, "2020-01-02\n");
}

#[test]
fn nonplus_operand_and_empty_format() {
    // probed i-l: %F as operand and '' both lack a leading '+'
    let (r, _, err) = tz(
        "UTC",
        &["-d", "2020-01-02 03:04:05", "%F", "-d", "2020-02-02"],
    );
    assert_eq!(r, 1);
    assert!(err.contains("lacks a leading '+'"));
    let (r, _, err) = tz("UTC", &["-d", "2020-01-02", ""]);
    assert_eq!(r, 1);
    assert!(err.contains("lacks a leading '+'"));
}

#[test]
fn year_9999_and_half_word() {
    // probed ad/ac
    let (_, out, _) = tz("UTC", &["-d", "9999-12-31 23:59:59", "+%F_%T"]);
    assert_eq!(out, "9999-12-31_23:59:59\n");
}

#[test]
fn help_version_surface() {
    let (r, out, err) = run(&["--help"]);
    assert_eq!(r, 0);
    assert!(err.is_empty());
    assert!(out.starts_with("Usage: date [OPTION]... [+FORMAT]\n"));
    assert!(out.contains("  -I[FMT], --iso-8601[=FMT]  output date/time in ISO 8601 format.\n"));
    assert!(out
        .contains("  --resolution               output the available resolution of timestamps\n"));
    assert!(out.contains("All options that specify the date to display are mutually exclusive.\n"));
    assert!(out.contains("  $ date --date='TZ=\"America/Los_Angeles\" 09:00 next Fri'\n"));
    let (r, out, _) = run(&["--version"]);
    assert_eq!(r, 0);
    assert!(out.starts_with("date (GNU coreutils) 9.4\n"));
    assert!(out.ends_with("Written by David MacKenzie.\n"));
}

#[test]
fn set_boundary_refuses() {
    // The port refuses honestly: a compat layer must not mutate the
    // machine clock (the 1.x C++ applet refuses too, rc 1). Note the
    // gate oracle nuance: the WSL host runs as root, so GNU ACCEPTS
    // -s there — dt38 is a recorded note, not a strict row.
    let (r, _, _) = run(&["-s", "2020-01-02 03:04:05"]);
    assert_eq!(r, 1);
}

#[test]
fn corpus_regressions_fixed() {
    // 12-hour AM/PM with and without space, midnight/noon, dotted P.M., invalid >12
    assert_eq!(
        tz("UTC", &["-d", "2026-01-02 03:04:05 PM", "+%F_%H:%M"]).1,
        "2026-01-02_15:04\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "2026-01-02 03:04:05PM", "+%H:%M"]).1,
        "15:04\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "2026-01-02 12:00:00 AM", "+%H:%M"]).1,
        "00:00\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "2026-01-02 12:00:00 PM", "+%H:%M"]).1,
        "12:00\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "2026-01-02 03:04:05 P.M.", "+%H:%M"]).1,
        "15:04\n"
    );
    assert_eq!(tz("UTC", &["-d", "2026-01-02 13:04:05 PM", "+%H:%M"]).0, 1);

    // slash date & word order
    assert_eq!(
        tz("UTC", &["-d", "2026/1/2 10:00", "+%F_%H:%M"]).1,
        "2026-01-02_10:00\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "10:00 2026-01-01", "+%F_%H:%M"]).1,
        "2026-01-01_10:00\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "10:00 PM 2026-01-01", "+%F_%H:%M"]).1,
        "2026-01-01_22:00\n"
    );

    // summed relative months and leap year rollover
    assert_eq!(
        tz("UTC", &["-d", "2026-01-31 +1 month +1 month", "+%F"]).1,
        "2026-03-31\n"
    );
    assert_eq!(
        tz("UTC", &["-d", "2024-02-29 +1 year", "+%F"]).1,
        "2025-03-01\n"
    );

    // military J/j (local zone)
    assert_eq!(tz("UTC", &["-u", "-d", "1024j", "+%H:%M"]).1, "10:24\n");
    assert_eq!(tz("UTC", &["-u", "-d", "1024J", "+%H:%M"]).1, "10:24\n");
    {
        // Pin to January (standard time) so DST does not turn EST into EDT.
        let est = TimeZone::parse("EST5EDT");
        let parsed = parse_date_string("1024j").unwrap();
        let dt = resolve_parsed(&parsed, &est, 1_577_934_245).unwrap();
        assert_eq!(strftime(&dt, "%H:%M %Z"), "10:24 EST");
    }

    // zone colons
    assert_eq!(
        tz("UTC", &["-u", "-d", "@0", "+%::z %:::z %:z"]).1,
        "+00:00:00 +00 +00:00\n"
    );
    assert_eq!(
        tz("XYZ+5:30", &["-d", "@0", "+%::z|%:::z|%:z"]).1,
        "-05:30:00|-05:30|-05:30\n"
    );

    // format conflict
    let (rc, _, err) = run(&["-R", "-Iseconds"]);
    assert_eq!(rc, 1);
    assert!(err.contains("multiple output formats specified"));
    let (rc, _, err) = run(&["-R", "+%Y"]);
    assert_eq!(rc, 1);
    assert!(err.contains("multiple output formats specified"));

    // resolution + format
    assert_eq!(run(&["--resolution"]).1, "0.000000100\n");
    assert_eq!(run(&["--resolution", "+%s"]).1, "0\n");

    // iso prefix & nanoseconds rejected & -Ins comma
    assert_eq!(
        tz("UTC", &["-u", "-d", "@0", "-Isec"]).1,
        "1970-01-01T00:00:00+00:00\n"
    );
    assert_eq!(
        tz("UTC", &["-u", "-d", "@0", "-Ins"]).1,
        "1970-01-01T00:00:00,000000000+00:00\n"
    );
    let (rc, _, err) = run(&["-Inanoseconds"]);
    assert_eq!(rc, 1);
    assert!(err.contains("invalid argument 'nanoseconds' for '--iso-8601'"));
    assert!(err.contains("  - 'hours'"));

    // missing reference file quotes as bare name
    let (rc, _, err) = run(&["-r", "nofile.txt", "+%s"]);
    assert_eq!(rc, 1);
    assert_eq!(err, "date: nofile.txt: No such file or directory\n");

    // case flags & E/O & aliases
    assert_eq!(
        tz(
            "UTC",
            &["-u", "-d", "@0", "+%a|%#a|%^a|%p|%#p|%^p|%Z|%#Z|%^Z"]
        )
        .1,
        "Thu|THU|THU|AM|am|AM|UTC|utc|UTC\n"
    );
    assert_eq!(
        tz("UTC", &["-u", "-d", "@0", "+%c|%#c|%^c|%r|%x|%q"]).1,
        "Thu Jan  1 00:00:00 1970|Thu Jan  1 00:00:00 1970|THU JAN  1 00:00:00 1970|12:00:00 AM|01/01/70|1\n"
    );
    assert_eq!(
        tz("UTC", &["-u", "-d", "@0", "+%EY|%Oy|%Ec"]).1,
        "1970|70|Thu Jan  1 00:00:00 1970\n"
    );
    assert_eq!(run(&["--uct", "-d", "@0", "+%s"]).1, "0\n");
    assert_eq!(
        run(&["--rfc-822", "-d", "@0"]).1,
        run(&["-R", "-d", "@0"]).1
    );
}

#[test]
fn zone_from_tzi_resolves_offset_for_requested_instant() {
    // US Pacific Time while currently observing DST (rc = 2).
    let pacific = zone_from_tzi(
        2,
        480,
        "Pacific Standard Time".to_string(),
        [0, 11, 0, 1, 2, 0, 0, 0], // first Sunday in November, 02:00 PDT
        0,
        "Pacific Daylight Time".to_string(),
        [0, 3, 0, 2, 2, 0, 0, 0], // second Sunday in March, 02:00 PST
        -60,
    );
    // 2026-01-01 00:00:00 UTC -> standard time (-0800)
    assert_eq!(
        pacific.at(1_767_225_600),
        (-28_800, "Pacific Standard Time".to_string())
    );
    // 2026-07-01 00:00:00 UTC -> daylight time (-0700)
    assert_eq!(
        pacific.at(1_782_864_000),
        (-25_200, "Pacific Daylight Time".to_string())
    );

    // Non-recurring / fixed-offset zone falls back to rc-selected bias.
    let fixed = zone_from_tzi(
        1,
        -60,
        "Romance Standard Time".to_string(),
        [0; 8],
        0,
        String::new(),
        [0; 8],
        0,
    );
    assert_eq!(
        fixed.at(1_767_225_600),
        (3_600, "Romance Standard Time".to_string())
    );

    // Pacific DST spring-forward 2026: 2026-03-08 10:00:00 UTC (1_772_964_000).
    // Verify 2026-03-08 01:00:00 UTC is still standard (-0800) and transition flips at 10:00 UTC.
    assert_eq!(pacific.at(1_772_931_600).0, -28_800);
    assert_eq!(pacific.at(1_772_963_999).0, -28_800);
    assert_eq!(pacific.at(1_772_964_000).0, -25_200);
    // Pacific DST fall-back 2026: 2026-11-01 09:00:00 UTC (1_793_523_600).
    assert_eq!(pacific.at(1_793_523_599).0, -25_200);
    assert_eq!(pacific.at(1_793_523_600).0, -28_800);

    // Wrapped DST rule whose end shifts to Dec 31 23:00 of the previous year, with empty names.
    let wrapped = zone_from_tzi(
        2,
        0,
        String::new(),
        [0, 1, 3, 1, 0, 0, 0, 0], // first Wednesday in Jan (2026-01-07), shifted -1h -> 2026-01-06 23:00
        0,
        String::new(),
        [0, 10, 4, 1, 2, 0, 0, 0], // first Thursday in Oct
        -60,
    );
    // Both empty names fall back to "UTC".
    assert_eq!(wrapped.at(1_782_864_000), (0, "UTC".to_string()));
    assert_eq!(wrapped.at(1_767_225_600), (3_600, "UTC".to_string()));
    // Boundary around Dec 31 23:30 UTC when end is Jan 1 00:00 DST (shifted -1h -> Dec 31 23:00).
    let jan1_end = TimeZone {
        std_name: "STD".to_string(),
        std_offset: 0,
        dst_name: Some("DST".to_string()),
        dst_offset: Some(-3600),
        start: Some(TzRule {
            kind: RuleKind::ZeroDay(274), // Oct 2
            time: 2 * 3600,
        }),
        end: Some(TzRule {
            kind: RuleKind::ZeroDay(0), // Jan 1, shifted -1h -> Dec 31 23:00 prev year
            time: -3600,
        }),
    };
    // 2025-12-31 22:30:00 UTC -> DST; 2025-12-31 23:30:00 UTC -> STD.
    let dec31_2230 = days_from_civil(2025, 12, 31) * 86400 + 22 * 3600 + 30 * 60;
    assert_eq!(jan1_end.at(dec31_2230), (3_600, "DST".to_string()));
    assert_eq!(jan1_end.at(dec31_2230 + 3600), (0, "STD".to_string()));
}
