//! `sdiff` — side-by-side merge of file differences (`#1488`).
//!
//! Ported from `src/commands/sdiff.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::childproc::{self, ChildResolve};
use crate::diff_engine as de;
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('o'),
        long: "output",
        takes_value: true,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-case",
        takes_value: false,
    },
    OptSpec {
        short: Some('E'),
        long: "ignore-tab-expansion",
        takes_value: false,
    },
    OptSpec {
        short: Some('Z'),
        long: "ignore-trailing-space",
        takes_value: false,
    },
    OptSpec {
        short: Some('b'),
        long: "ignore-space-change",
        takes_value: false,
    },
    OptSpec {
        short: Some('W'),
        long: "ignore-all-space",
        takes_value: false,
    },
    OptSpec {
        short: Some('B'),
        long: "ignore-blank-lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('I'),
        long: "ignore-matching-lines",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "strip-trailing-cr",
        takes_value: false,
    },
    OptSpec {
        short: Some('a'),
        long: "text",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "width",
        takes_value: true,
    },
    OptSpec {
        short: Some('l'),
        long: "left-column",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "suppress-common-lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "expand-tabs",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "tabsize",
        takes_value: true,
    },
    OptSpec {
        short: Some('d'),
        long: "minimal",
        takes_value: false,
    },
    OptSpec {
        short: Some('H'),
        long: "speed-large-files",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "diff-program",
        takes_value: true,
    },
];

const HELP: &str = "\
Usage: sdiff [OPTION]... FILE1 FILE2
Side-by-side merge of differences between FILE1 and FILE2.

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum MergeCmd {
    Left,
    Right,
    Suppress,
    Verbose,
    Quit,
    EditDecorated,
    EditBoth,
    EditLeft,
    EditRight,
    EditNew,
    EndOfInput,
}

fn read_byte(stdin: &mut dyn Read) -> Option<u8> {
    let mut b = [0u8; 1];
    match stdin.read(&mut b) {
        Ok(1) => Some(b[0]),
        _ => None,
    }
}

fn skip_white(stdin: &mut dyn Read) -> Option<u8> {
    loop {
        let c = read_byte(stdin)?;
        if !c.is_ascii_whitespace() || c == b'\n' {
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

fn expect_blank_rest(io: &mut Io) -> bool {
    if skip_white(io.stdin) == Some(b'\n') {
        return true;
    }
    let _ = write!(io.stderr, "{INTERACT_HELP}");
    flush_line(io.stdin);
    false
}

fn read_merge_command(io: &mut Io) -> MergeCmd {
    loop {
        let _ = write!(io.stdout, "%");
        let Some(cmd0) = skip_white(io.stdin) else {
            return MergeCmd::EndOfInput;
        };
        match cmd0 {
            b'1' | b'l' | b'2' | b'r' | b's' | b'v' | b'q' => {
                if !expect_blank_rest(io) {
                    continue;
                }
                return match cmd0 {
                    b'1' | b'l' => MergeCmd::Left,
                    b'2' | b'r' => MergeCmd::Right,
                    b's' => MergeCmd::Suppress,
                    b'v' => MergeCmd::Verbose,
                    _ => MergeCmd::Quit,
                };
            }
            b'e' => {
                let Some(cmd1) = skip_white(io.stdin) else {
                    return MergeCmd::EndOfInput;
                };
                match cmd1 {
                    b'1' | b'l' | b'2' | b'r' | b'b' | b'd' => {
                        if !expect_blank_rest(io) {
                            continue;
                        }
                        return match cmd1 {
                            b'1' | b'l' => MergeCmd::EditLeft,
                            b'2' | b'r' => MergeCmd::EditRight,
                            b'b' => MergeCmd::EditBoth,
                            _ => MergeCmd::EditDecorated,
                        };
                    }
                    b'\n' => return MergeCmd::EditNew,
                    _ => {
                        let _ = write!(io.stderr, "{INTERACT_HELP}");
                        flush_line(io.stdin);
                    }
                }
            }
            b'\n' => {
                let _ = write!(io.stderr, "{INTERACT_HELP}");
            }
            _ => {
                flush_line(io.stdin);
                let _ = write!(io.stderr, "{INTERACT_HELP}");
            }
        }
    }
}

fn run_editor_hunk(
    cmd: MergeCmd,
    hunk: &de::SdiffSection,
    lines1: &[String],
    lines2: &[String],
    eol1: bool,
    eol2: bool,
    name1: &str,
    name2: &str,
    ctx: &Ctx,
    io: &mut Io,
) -> Option<String> {
    let mut content = String::new();
    let append_span = |out: &mut String, lines: &[String], begin: usize, end: usize, eol: bool| {
        for i in begin..end {
            out.push_str(&lines[i]);
            if i + 1 < lines.len() || eol {
                out.push('\n');
            }
        }
    };
    let header = |mark: &str, name: &str, begin: usize, end: usize| {
        if end - begin > 1 {
            format!("{mark}{name} {},{}\n", begin + 1, end)
        } else {
            format!("{mark}{name} {}\n", begin + 1)
        }
    };
    match cmd {
        MergeCmd::EditDecorated => {
            if hunk.left_end > hunk.left_begin {
                content.push_str(&header("--- ", name1, hunk.left_begin, hunk.left_end));
            }
            append_span(&mut content, lines1, hunk.left_begin, hunk.left_end, eol1);
            if hunk.right_end > hunk.right_begin {
                content.push_str(&header("+++ ", name2, hunk.right_begin, hunk.right_end));
            }
            append_span(&mut content, lines2, hunk.right_begin, hunk.right_end, eol2);
        }
        MergeCmd::EditBoth => {
            append_span(&mut content, lines1, hunk.left_begin, hunk.left_end, eol1);
            append_span(&mut content, lines2, hunk.right_begin, hunk.right_end, eol2);
        }
        MergeCmd::EditLeft => {
            append_span(&mut content, lines1, hunk.left_begin, hunk.left_end, eol1);
        }
        MergeCmd::EditRight => {
            append_span(&mut content, lines2, hunk.right_begin, hunk.right_end, eol2);
        }
        _ => {}
    }

    let tmp_path = fsutil::resolve(ctx, ".sdiff_edit_tmp");
    if fs::write(&tmp_path, content.as_bytes()).is_err() {
        let _ = writeln!(io.stderr, "sdiff: cannot create temporary file");
        return None;
    }

    let editor = ctx
        .env
        .get("EDITOR")
        .map(|v| v.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ed".to_string());

    let tmp_str = tmp_path.to_string_lossy().into_owned();
    let status = match childproc::resolve_child(&editor, ctx) {
        ChildResolve::Found(launch) => {
            let mut c = childproc::build_child_command(&launch, &[tmp_str], ctx);
            match c.status() {
                Ok(st) => st.code(),
                Err(_) => {
                    let _ = fs::remove_file(&tmp_path);
                    let _ = writeln!(io.stderr, "sdiff: subsidiary program '{editor}' not found");
                    return None;
                }
            }
        }
        _ => {
            let _ = fs::remove_file(&tmp_path);
            let _ = writeln!(io.stderr, "sdiff: subsidiary program '{editor}' not found");
            return None;
        }
    };

    if status != Some(0) {
        let _ = fs::remove_file(&tmp_path);
        let _ = writeln!(
            io.stderr,
            "sdiff: subsidiary program '{editor}' failed (exit status {})",
            status.unwrap_or(1)
        );
        return None;
    }

    let edited = match fs::read_to_string(&tmp_path) {
        Ok(s) => s,
        Err(_) => {
            let _ = fs::remove_file(&tmp_path);
            let _ = writeln!(io.stderr, "sdiff: cannot read temporary file");
            return None;
        }
    };
    let _ = fs::remove_file(&tmp_path);
    Some(edited)
}

fn try_help(io: &mut Io, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "sdiff: {msg}");
    let _ = writeln!(io.stderr, "sdiff: Try 'sdiff --help' for more information.");
    2
}

// Hirschberg LCS: -d retains an exact shortest script without the default
// quadratic matrix. -H can anchor an unchanged middle run to skip the
// quadratic split search on large files with scattered substitutions.
fn selected_edits(a: &[String], b: &[String], fast: bool) -> Vec<de::Edit> {
    use de::EditType::*;
    fn lengths(a: &[String], b: &[String], reverse: bool) -> Vec<usize> {
        let mut row = vec![0; b.len() + 1];
        for i in 0..a.len() {
            let mut diag = 0;
            for j in 0..b.len() {
                let prev = row[j + 1];
                let same = if reverse {
                    a[a.len() - 1 - i] == b[b.len() - 1 - j]
                } else {
                    a[i] == b[j]
                };
                row[j + 1] = if same { diag + 1 } else { prev.max(row[j]) };
                diag = prev;
            }
        }
        row
    }
    fn visit(a: &[String], b: &[String], x: usize, y: usize, fast: bool, out: &mut Vec<de::Edit>) {
        let emit = |kind, i, j| de::Edit {
            kind,
            line1_index: x + i,
            line2_index: y + j,
        };
        let start = a.iter().zip(b).take_while(|(l, r)| l == r).count();
        let end = a[start..]
            .iter()
            .rev()
            .zip(b[start..].iter().rev())
            .take_while(|(l, r)| l == r)
            .count();
        out.extend((0..start).map(|i| emit(Keep, i, i)));
        let l = &a[start..a.len() - end];
        let r = &b[start..b.len() - end];
        if l.len() <= 1 || r.len() <= 1 {
            out.extend(
                de::compute_diff(l, r)
                    .into_iter()
                    .map(|e| emit(e.kind, start + e.line1_index, start + e.line2_index)),
            );
        } else {
            let mid = l.len() / 2;
            let split = if fast
                && l.len() == r.len()
                && mid >= 4
                && l[mid - 4..mid + 4] == r[mid - 4..mid + 4]
            {
                mid
            } else {
                let f = lengths(&l[..mid], r, false);
                let g = lengths(&l[mid..], r, true);
                // max_by_key keeps the last maximum. Prefer the earlier
                // right boundary on ties so deletions precede insertions
                // when repeated lines allow either alignment (GNU 3.10).
                (0..=r.len())
                    .rev()
                    .max_by_key(|&j| f[j] + g[r.len() - j])
                    .unwrap()
            };
            visit(&l[..mid], &r[..split], x + start, y + start, fast, out);
            visit(
                &l[mid..],
                &r[split..],
                x + start + mid,
                y + start + split,
                fast,
                out,
            );
        }
        out.extend((0..end).map(|i| emit(Keep, a.len() - end + i, b.len() - end + i)));
    }
    let mut edits = Vec::new();
    visit(a, b, 0, 0, fast, &mut edits);
    edits
}

fn external_diff(
    program: &str,
    parsed: &argopt::Parsed,
    files: &[String],
    merge: bool,
    ctx: &Ctx,
    io: &mut Io,
) -> Result<std::process::Output, u32> {
    let mut args = Vec::new();
    for event in &parsed.events {
        match event.key.as_str() {
            "diff-program" | "output" => continue,
            "suppress-common-lines" if merge => continue,
            key => args.push(match &event.value {
                Some(v) => format!("--{key}={v}"),
                None => format!("--{key}"),
            }),
        }
    }
    args.push(
        if merge {
            "--sdiff-merge-assist"
        } else {
            "--side-by-side"
        }
        .into(),
    );
    args.push("--".into());
    args.extend_from_slice(files);
    let missing = || format!("sdiff: subsidiary program '{program}' not found");
    let ChildResolve::Found(launch) = childproc::resolve_child(program, ctx) else {
        let _ = writeln!(io.stderr, "{}", missing());
        return Err(2);
    };
    let mut cmd = childproc::build_child_command(&launch, &args, ctx);
    use std::process::Stdio;
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());
    let mut input = Vec::new();
    if files.iter().any(|s| s == "-") {
        io.stdin.read_to_end(&mut input).map_err(|_| 2u32)?;
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|_| {
        let _ = writeln!(io.stderr, "{}", missing());
        2u32
    })?;
    let writer = child
        .stdin
        .take()
        .map(|mut pipe| std::thread::spawn(move || pipe.write_all(&input)));
    let result = child.wait_with_output();
    if let Some(w) = writer {
        match w.join() {
            Ok(Ok(())) => {}
            // The comparator may exit without consuming all input.
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            _ => return Err(2),
        }
    }
    let output = result.map_err(|_| 2u32)?;
    io.stderr.write_all(&output.stderr).map_err(|_| 2u32)?;
    Ok(output)
}

// GNU merge-assist records contain an i/c header and max(left,right)
// display rows. Validate every span before it reaches the merge editor.
fn assist(data: &[u8], m: usize, n: usize) -> Option<de::SdiffScript> {
    let mut lines = data.split_inclusive(|&c| c == b'\n');
    let mut script = de::SdiffScript::default();
    let (mut x, mut y) = (0usize, 0usize);
    while let Some(header) = lines.next() {
        let (&kind, counts) = header.split_first()?;
        if !matches!(kind, b'i' | b'c') {
            return None;
        }
        let (a, b) = std::str::from_utf8(counts)
            .ok()?
            .trim_end()
            .split_once(',')?;
        let (l, r) = (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?);
        if l > m - x || r > n - y || l.max(r) == 0 {
            return None;
        }
        for _ in 0..l.max(r) {
            lines.next()?;
        }
        script.sections.push(de::SdiffSection {
            is_hunk: kind == b'c',
            left_begin: x,
            left_end: x + l,
            right_begin: y,
            right_end: y + r,
        });
        script.differ |= kind == b'c';
        x += l;
        y += r;
    }
    ((x, y) == (m, n)).then_some(script)
}

pub fn sdiff_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("sdiff", args, OPTS, io, ctx, 2) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::diffutils_version("sdiff", "Thomas Lord")
        );
        return Ok(0);
    }

    let output_file = parsed.value_of("output").unwrap_or("").to_string();
    let left_column = parsed.has("left-column");
    let suppress_common = parsed.has("suppress-common-lines");
    let expand_tabs = parsed.has("expand-tabs");
    let ignore_case = parsed.has("ignore-case");
    let ignore_all_space = parsed.has("ignore-all-space");
    let ignore_space_change = parsed.has("ignore-space-change");
    let ignore_blank_lines = parsed.has("ignore-blank-lines");
    let ignore_trailing_space = parsed.has("ignore-trailing-space");
    let ignore_tab_expansion = parsed.has("ignore-tab-expansion");
    let strip_trailing_cr = parsed.has("strip-trailing-cr");
    let treat_as_text = parsed.has("text");

    let program = parsed.value_of("diff-program");
    let tabsize: i32 = match parsed.value_of("tabsize") {
        Some(t) => match t.parse() {
            Ok(v) if v > 0 => v,
            _ => return Ok(try_help(io, &format!("invalid tabsize '{t}'"))),
        },
        None => 8,
    };

    let mut files = Vec::new();
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg);
    }

    if files.len() < 2 {
        let last = args
            .last()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_else(|| "sdiff".to_string());
        return Ok(try_help(io, &format!("missing operand after '{last}'")));
    }
    if files.len() > 2 {
        return Ok(try_help(io, &format!("extra operand '{}'", files[2])));
    }
    // GNU sdiff checks operand count before forwarding widths to diff.
    let mut requested = None;
    let mut width_error = None;
    for (_, w) in parsed.values.iter().filter(|(key, _)| key == "width") {
        // diffutils accepts leading whitespace and saturates at PTRDIFF_MAX.
        let digits = w.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let digits = digits.strip_prefix('+').unwrap_or(digits);
        if !digits.bytes().all(|b| b.is_ascii_digit()) || digits.trim_start_matches('0').is_empty()
        {
            let (l, r) = if winux_core::locale::effective_locale_ci(ctx.env).is_some()
                && winux_core::locale::locale_is_utf8_ci(ctx.env)
            {
                ("‘", "’")
            } else {
                ("'", "'")
            };
            width_error = Some(format!(
                "diff: invalid width {l}{w}{r}\ndiff: Try {l}diff --help{r} for more information."
            ));
            break;
        }
        let value = digits.parse::<i64>().unwrap_or(i64::MAX);
        if requested.replace(value).is_some_and(|prev| prev != value) {
            width_error = Some("diff: conflicting width options".to_string());
            break;
        }
    }
    let width = requested.unwrap_or(130);
    // With -o, sdiff opens the operands and output before invoking diff.
    let interactive = !output_file.is_empty();
    if !interactive {
        if let Some(message) = &width_error {
            let _ = writeln!(io.stderr, "{message}");
            return Ok(2);
        }
    }
    if let Some(program) = program.filter(|_| output_file.is_empty()) {
        let result = match external_diff(program, &parsed, &files, false, ctx, io) {
            Ok(v) => v,
            Err(rc) => return Ok(rc),
        };
        io.stdout.write_all(&result.stdout)?;
        return Ok(match result.status.code() {
            Some(0) => 0,
            Some(1) => 1,
            _ => 2,
        });
    }
    let (file1_owned, file2_owned) = resolve_directory_operands(ctx, &files[0], &files[1]);
    let file1 = file1_owned.as_str();
    let file2 = file2_owned.as_str();

    let ignore_texts: Vec<String> = parsed
        .events
        .iter()
        .filter(|e| e.key == "ignore-matching-lines")
        .filter_map(|e| e.value.clone())
        .collect();
    let ignore_matching = match de::compile_ignore_matching_patterns(&ignore_texts) {
        Ok(p) => p,
        Err((bad, msg)) => {
            // GNU sdiff diagnoses through diff's error() call, which quotes
            // the pattern: `diff: '<pat>': <regerror text>` (diffutils 3.10
            // oracle, 2026-12-07).
            let _ = writeln!(io.stderr, "diff: '{bad}': {msg}");
            return Ok(2);
        }
    };

    let mut read_operand = |file: &str| {
        if interactive && de::operand_is_stdin(file) {
            return Err("sdiff: cannot interactively merge standard input".to_string());
        }
        let reader = if interactive { "sdiff" } else { "diff" };
        de::read_file_raw_result(ctx, io, file).map_err(|e| format!("{reader}: {e}"))
    };
    let raw1 = match read_operand(file1) {
        Ok(v) => v,
        Err(e) => {
            let _ = writeln!(io.stderr, "{e}");
            return Ok(2);
        }
    };
    let raw2 = if de::operand_is_stdin(file1) && de::operand_is_stdin(file2) {
        raw1.clone()
    } else {
        match read_operand(file2) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(io.stderr, "{e}");
                return Ok(2);
            }
        }
    };

    let mut out_file = if !interactive {
        None
    } else {
        let out_path = fsutil::resolve(ctx, &output_file);
        match File::create(&out_path) {
            Ok(f) => Some(f),
            Err(e) => {
                let _ = writeln!(io.stderr, "sdiff: {output_file}: {}", fsutil::reason(&e));
                return Ok(2);
            }
        }
    };

    if let Some(message) = width_error {
        let _ = writeln!(io.stderr, "{message}");
        let _ = writeln!(
            io.stderr,
            "sdiff: subsidiary program 'diff' failed (exit status 2)"
        );
        return Ok(2);
    }

    // GNU diffutils 3.10 (#2001): unless -a/--text is set, any NUL byte
    // classifies the comparison as binary — identical raw bytes exit 0
    // silently, differing bytes print "Binary files X and Y differ" (rc 1).
    if !treat_as_text && (raw1.contains(&0) || raw2.contains(&0)) {
        if raw1 == raw2 {
            return Ok(0);
        }
        let _ = writeln!(io.stdout, "Binary files {file1} and {file2} differ");
        return Ok(1);
    }

    let in1 = de::split_into_lines(&raw1);
    let in2 = de::split_into_lines(&raw2);

    let normalize = |lines: &[String]| -> Vec<String> {
        let mut out = lines.to_vec();
        if strip_trailing_cr {
            out = de::strip_trailing_cr_lines(&out);
        }
        if ignore_trailing_space {
            out = de::strip_trailing_space_lines(&out);
        }
        if ignore_tab_expansion {
            out = de::normalize_tab_expansion_lines(&out, tabsize as usize);
        }
        out = de::normalize_lines_for_compare(&out, ignore_all_space);
        if ignore_space_change {
            out = de::normalize_lines_space_change(&out);
        }
        if ignore_case {
            out = de::normalize_lines_case(&out);
        }
        out
    };

    let mut cmp1 = normalize(&in1.lines);
    let mut cmp2 = normalize(&in2.lines);
    let nl_insens = ignore_trailing_space || ignore_space_change || ignore_all_space;
    de::mark_incomplete_last_line(&mut cmp1, in1.ends_with_newline, nl_insens);
    de::mark_incomplete_last_line(&mut cmp2, in2.ends_with_newline, nl_insens);

    let script = if let Some(program) = program {
        let result = match external_diff(program, &parsed, &files, true, ctx, io) {
            Ok(v) => v,
            Err(rc) => return Ok(rc),
        };
        if !matches!(result.status.code(), Some(0 | 1)) {
            return Ok(2);
        }
        let Some(script) = assist(&result.stdout, in1.lines.len(), in2.lines.len()) else {
            writeln!(
                io.stderr,
                "sdiff: subsidiary program '{program}' failed (exit status {})",
                result.status.code().unwrap_or(2)
            )?;
            return Ok(2);
        };
        script
    } else {
        let edits = if parsed.has("minimal") || parsed.has("speed-large-files") {
            selected_edits(&cmp1, &cmp2, !parsed.has("minimal"))
        } else {
            de::compute_diff(&cmp1, &cmp2)
        };
        let script = de::build_sdiff_script(
            &edits,
            &in1.lines,
            &in2.lines,
            ignore_blank_lines,
            &ignore_matching,
        );
        script
    };

    let shown1 = if strip_trailing_cr {
        de::strip_trailing_cr_lines(&in1.lines)
    } else {
        in1.lines.clone()
    };
    let shown2 = if strip_trailing_cr {
        de::strip_trailing_cr_lines(&in2.lines)
    } else {
        in2.lines.clone()
    };

    let style = de::SdiffStyle {
        tabsize: tabsize as usize,
        expand_tabs,
    };
    let cols = de::sdiff_columns(width, tabsize, expand_tabs);
    let eol1 = in1.ends_with_newline;
    let eol2 = in2.ends_with_newline;

    if output_file.is_empty() {
        let mut out = String::new();
        for section in &script.sections {
            if !section.is_hunk && suppress_common {
                continue;
            }
            de::append_sdiff_section_rows(
                section,
                &shown1,
                &shown2,
                eol1,
                eol2,
                cols,
                style,
                left_column,
                &mut out,
            );
            if !out.is_empty() {
                let _ = write!(io.stdout, "{out}");
                out.clear();
            }
        }
        return Ok(u32::from(script.differ));
    }

    let mut out_file = out_file.expect("output file created when -o is set");

    let append_span =
        |pending: &mut String, lines: &[String], eol: bool, begin: usize, end: usize| {
            for i in begin..end {
                pending.push_str(&lines[i]);
                if i + 1 < lines.len() || eol {
                    pending.push('\n');
                }
            }
        };

    let append_auto_merge = |pending: &mut String, hunk: &de::SdiffSection| {
        append_span(pending, &in1.lines, eol1, hunk.left_begin, hunk.left_end);
        let paired = (hunk.left_end - hunk.left_begin).min(hunk.right_end - hunk.right_begin);
        append_span(
            pending,
            &in2.lines,
            eol2,
            hunk.right_begin + paired,
            hunk.right_end,
        );
    };

    let mut interactive = true;
    let mut suppress = suppress_common;
    let mut aborted = false;

    for section in &script.sections {
        let mut rows = String::new();
        if !section.is_hunk {
            if !suppress {
                de::append_sdiff_section_rows(
                    section,
                    &shown1,
                    &shown2,
                    eol1,
                    eol2,
                    cols,
                    style,
                    left_column,
                    &mut rows,
                );
            }
            if !rows.is_empty() {
                let _ = write!(io.stdout, "{rows}");
            }
            let mut pending = String::new();
            append_span(
                &mut pending,
                &in1.lines,
                eol1,
                section.left_begin,
                section.left_end,
            );
            if out_file.write_all(pending.as_bytes()).is_err() {
                let _ = writeln!(io.stderr, "sdiff: {output_file}: write failed");
                return Ok(2);
            }
            continue;
        }

        de::append_sdiff_section_rows(
            section,
            &shown1,
            &shown2,
            eol1,
            eol2,
            cols,
            style,
            left_column,
            &mut rows,
        );
        if !rows.is_empty() {
            let _ = write!(io.stdout, "{rows}");
        }

        let mut pending = String::new();
        if !interactive {
            append_auto_merge(&mut pending, section);
        } else {
            loop {
                match read_merge_command(io) {
                    MergeCmd::Left => {
                        append_span(
                            &mut pending,
                            &in1.lines,
                            eol1,
                            section.left_begin,
                            section.left_end,
                        );
                        break;
                    }
                    MergeCmd::Right => {
                        append_span(
                            &mut pending,
                            &in2.lines,
                            eol2,
                            section.right_begin,
                            section.right_end,
                        );
                        break;
                    }
                    MergeCmd::Suppress => suppress = true,
                    MergeCmd::Verbose => suppress = false,
                    MergeCmd::Quit => {
                        aborted = true;
                        break;
                    }
                    MergeCmd::EndOfInput => {
                        interactive = false;
                        append_auto_merge(&mut pending, section);
                        break;
                    }
                    cmd @ (MergeCmd::EditDecorated
                    | MergeCmd::EditBoth
                    | MergeCmd::EditLeft
                    | MergeCmd::EditRight
                    | MergeCmd::EditNew) => {
                        let Some(edited) = run_editor_hunk(
                            cmd, section, &in1.lines, &in2.lines, eol1, eol2, file1, file2, ctx, io,
                        ) else {
                            return Ok(2);
                        };
                        pending.push_str(&edited);
                        break;
                    }
                }
            }
        }
        if aborted {
            break;
        }
        if out_file.write_all(pending.as_bytes()).is_err() {
            let _ = writeln!(io.stderr, "sdiff: {output_file}: write failed");
            return Ok(2);
        }
    }

    if aborted {
        return Ok(2);
    }
    Ok(u32::from(script.differ))
}

/// GNU diffutils 3.10 (#2001): when one operand is a directory and the other
/// is a non-directory file (not stdin), resolve the directory operand by
/// appending the other operand's basename.
fn resolve_directory_operands(ctx: &Ctx, left: &str, right: &str) -> (String, String) {
    let is_dir = |operand: &str| -> bool {
        !de::operand_is_stdin(operand)
            && fs::metadata(fsutil::resolve(ctx, operand))
                .map(|m| m.is_dir())
                .unwrap_or(false)
    };
    let join_basename = |dir: &str, other: &str| -> String {
        let Some(base) = std::path::Path::new(other).file_name() else {
            return dir.to_string();
        };
        std::path::Path::new(dir)
            .join(base)
            .to_string_lossy()
            .into_owned()
    };
    let left_dir = is_dir(left);
    let right_dir = is_dir(right);
    if left_dir && !right_dir && !de::operand_is_stdin(right) {
        (join_basename(left, right), right.to_string())
    } else if right_dir && !left_dir && !de::operand_is_stdin(left) {
        (left.to_string(), join_basename(right, left))
    } else {
        (left.to_string(), right.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::{assist, de, sdiff_cmd, selected_edits};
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
        assert!(!out.contains("same"));
        assert!(out.contains("left") && out.contains('|') && out.contains("right"));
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
    }

    #[test]
    fn ignore_blank_lines_returns_zero() {
        let sc = ScratchCtx::new("sdiff_blank");
        fs::write(sc.path("a.txt"), b"x\n\ny\n").unwrap();
        fs::write(sc.path("b.txt"), b"x\ny\n").unwrap();
        let (rc, _out, err) = run(&sc, &["-B", "a.txt", "b.txt"], "");
        assert_eq!(rc, 0, "err={err}");
    }

    // GNU diffutils compiles -I as a basic regular expression
    // (RE_SYNTAX_GREP): `\+` repeats, a bare `+` is a literal (#1449).
    #[test]
    fn ignore_matching_lines_uses_the_bre_dialect() {
        let sc = ScratchCtx::new("sdiff_ignore_bre");
        fs::write(sc.path("a.txt"), b"keep\nab-1\nend\n").unwrap();
        fs::write(sc.path("b.txt"), b"keep\nab-2\nend\n").unwrap();

        let (rc, _out, err) = run(&sc, &["-I", r"^ab\+", "a.txt", "b.txt"], "");
        assert_eq!(rc, 0, "escaped plus: err={err}");

        let (rc, _out, err) = run(&sc, &["-I", "^ab+", "a.txt", "b.txt"], "");
        assert_eq!(rc, 1, "bare plus must stay literal: err={err}");
    }

    // #2078 rework: sdiff's bad -I diagnostic uses diff's progname with the
    // pattern single-quoted, and the regerror text follows the failure
    // class (diffutils 3.10 oracle, 2026-12-07).
    #[test]
    fn bad_ignore_regex_diagnostic_is_quoted() {
        let sc = ScratchCtx::new("sdiff_bad_regex_diag");
        fs::write(sc.path("a.txt"), b"x\n").unwrap();
        fs::write(sc.path("b.txt"), b"y\n").unwrap();

        for (pat, want) in [
            ("[", "diff: '[': Invalid regular expression\n"),
            (
                "[unclosed",
                "diff: '[unclosed': Unmatched [, [^, [:, [., or [=\n",
            ),
        ] {
            let (rc, _out, err) = run(&sc, &["-I", pat, "a.txt", "b.txt"], "");
            assert_eq!(rc, 2, "{pat}: err={err}");
            assert_eq!(err, want, "{pat}");
        }
    }

    #[test]
    fn repeated_lines_prefer_deletion_on_equal_length_splits() {
        let sc = ScratchCtx::new("sdiff_ties");
        fs::write(sc.path("a"), b"a\nb\na\n").unwrap();
        fs::write(sc.path("b"), b"b\na\nb\n").unwrap();
        for mode in ["-d", "-H"] {
            let (rc, out, err) = run(&sc, &[mode, "-t", "-w", "15", "a", "b"], "");
            assert_eq!(rc, 1, "{err}");
            assert_eq!(out, "a      <\nb        b\na        a\n       > b\n");
        }
    }

    #[test]
    fn exact_and_fast_scripts() {
        for i in 0..32 {
            for j in 0..32 {
                let lines = |bits: i32| {
                    (0..5)
                        .map(|k| ((bits >> k) & 1).to_string())
                        .collect::<Vec<_>>()
                };
                let (a, b) = (lines(i), lines(j));
                let count = |edits: Vec<de::Edit>| {
                    edits
                        .iter()
                        .filter(|e| e.kind != de::EditType::Keep)
                        .count()
                };
                assert_eq!(
                    count(selected_edits(&a, &b, false)),
                    count(de::compute_diff(&a, &b))
                );
            }
        }
        let a = vec![String::from("same"); 10000];
        let mut b = a.clone();
        b[0] = "first".into();
        b[9999] = "last".into();
        assert_eq!(selected_edits(&a, &b, true).len(), 10002);
    }

    #[test]
    fn merge_protocol_and_missing_program() {
        let script = assist(b"i1,1\ncommon\nc0,1\n> added\n", 1, 2).unwrap();
        assert!(script.differ);
        assert_eq!(script.sections[1].right_begin, 1);
        assert!(assist(b"c0,2\nrow\n", 0, 1).is_none());
        assert!(assist(b"c0,1\n", 0, 1).is_none());
        let sc = ScratchCtx::new("sdiff-external");
        let (rc, _, err) = run(&sc, &["--diff-program=missing-tool-2001", "a", "b"], "");
        assert_eq!(rc, 2);
        assert!(err.contains("missing-tool-2001"));
    }

    #[cfg(windows)]
    #[test]
    fn external_program_receives_options_and_controls_merge() {
        let sc = ScratchCtx::new("sdiff-child");
        fs::write(sc.path("a"), "left\n").unwrap();
        fs::write(sc.path("b"), "right\n").unwrap();
        fs::write(
            sc.path("compare.cmd"),
            concat!(
                "@echo off\r\n",
                "if not \"%1\"==\"--minimal\" exit /b 2\r\n",
                "if \"%2\"==\"--side-by-side\" (echo custom& exit /b 1)\r\n",
                "if not \"%2\"==\"--sdiff-merge-assist\" exit /b 2\r\n",
                "echo c1,1\r\necho changed\r\nexit /b 1\r\n"
            ),
        )
        .unwrap();
        let program = format!("--diff-program={}", sc.path("compare.cmd").display());
        let (rc, out, err) = run(&sc, &[&program, "-d", "a", "b"], "");
        assert_eq!(rc, 1, "{err}");
        assert_eq!(out.trim(), "custom");
        let (rc, _, err) = run(&sc, &[&program, "-d", "-o", "merged", "a", "b"], "r\n");
        assert_eq!(rc, 1, "{err}");
        assert_eq!(fs::read(sc.path("merged")).unwrap(), b"right\n");
    }

    #[test]
    fn width_rejects_zero_and_negative() {
        let sc = ScratchCtx::new("sdiff_bad_w");
        std::fs::write(sc.path("a.txt"), "one\n").unwrap();
        std::fs::write(sc.path("b.txt"), "one\n").unwrap();
        for bad in ["0", "-5"] {
            let (rc, out, err) = run(&sc, &["-w", bad, "a.txt", "b.txt"], "");
            assert_eq!(rc, 2, "width={bad}");
            assert!(out.is_empty());
            assert_eq!(
                err,
                format!(
                    "diff: invalid width '{bad}'\ndiff: Try 'diff --help' for more information.\n"
                )
            );
        }
    }

    #[test]
    fn invalid_width_preserves_diagnostic_order() {
        let sc = ScratchCtx::new("sdiff_width_order");
        let expected = "diff: invalid width '0'\ndiff: Try 'diff --help' for more information.\n";
        let (rc, out, err) = run(&sc, &["--width=0", "-w", "5", "a", "b"], "");
        assert_eq!((rc, out.as_str(), err.as_str()), (2, "", expected));
        let (_, _, err) = run(&sc, &["-w", "0", "a"], "");
        assert!(err.starts_with("sdiff: missing operand after 'a'"));
        let (_, _, err) = run(&sc, &["-w5", "-w6", "a", "b"], "");
        assert_eq!(err, "diff: conflicting width options\n");
        let (_, _, err) = run(&sc, &["-o", "out", "-w0", "a", "b"], "");
        assert_eq!(err, "sdiff: a: No such file or directory\n");
        assert!(!sc.path("out").exists());
        for name in ["a", "b", "out"] {
            std::fs::write(sc.path(name), "text\n").unwrap();
        }
        let (rc, _, _) = run(&sc, &["-w", " +5", "-w05", "a", "b"], "");
        assert_eq!(rc, 0);
        let (rc, _, _) = run(&sc, &["-w2147483648", "-s", "a", "b"], "");
        assert_eq!(rc, 0);
        let (_, _, err) = run(&sc, &["-o", "out", "-w", "0", "a", "b"], "");
        assert_eq!(std::fs::metadata(sc.path("out")).unwrap().len(), 0);
        assert_eq!(
            err,
            format!("{expected}sdiff: subsidiary program 'diff' failed (exit status 2)\n")
        );
    }

    #[test]
    fn width_is_checked_in_order_and_quotes_follow_locale() {
        let mut sc = ScratchCtx::new("sdiff-width-order");
        sc.env.set("LC_ALL", "en_US.UTF-8");
        let (rc, _, err) = run(&sc, &["-w0", "-w20", "-", "-"], "");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "diff: invalid width ‘0’\ndiff: Try ‘diff --help’ for more information.\n"
        );
        assert_eq!(run(&sc, &["-w", " +20", "-", "-"], "").0, 0);
    }

    #[test]
    fn double_stdin_reads_once_and_compares_equal() {
        let sc = ScratchCtx::new("sdiff_double_stdin");
        let (rc, out, err) = run(&sc, &["-", "-"], "alpha\nbeta\n");
        assert_eq!(rc, 0, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert!(out.contains("alpha") && out.contains("beta"), "out={out:?}");
        assert!(!out.contains('<') && !out.contains('>'), "out={out:?}");
    }

    #[test]
    fn directory_operand_resolves_by_other_basename() {
        let sc = ScratchCtx::new("sdiff_dir_operand");
        fs::create_dir(sc.path("dir")).unwrap();
        fs::write(sc.path("a.txt"), b"hello\n").unwrap();
        fs::write(sc.path("dir/a.txt"), b"hello\n").unwrap();
        fs::write(sc.path("b.txt"), b"left\n").unwrap();
        fs::write(sc.path("dir/b.txt"), b"right\n").unwrap();

        let (rc, out, err) = run(&sc, &["a.txt", "dir"], "");
        assert_eq!(rc, 0, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert!(out.contains("hello"), "out={out:?}");

        let (rc, out, err) = run(&sc, &["dir", "a.txt"], "");
        assert_eq!(rc, 0, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert!(out.contains("hello"), "out={out:?}");

        let (rc, out, err) = run(&sc, &["b.txt", "dir/"], "");
        assert_eq!(rc, 1, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert!(out.contains("left") && out.contains("right"), "out={out:?}");
    }

    #[test]
    fn binary_files_detected_unless_text_flag_is_set() {
        let sc = ScratchCtx::new("sdiff_binary");
        fs::write(sc.path("b1.bin"), b"abc\x00def\n").unwrap();
        fs::write(sc.path("b2.bin"), b"abc\x00xyz\n").unwrap();
        fs::write(sc.path("b3.bin"), b"abc\x00def\n").unwrap();

        let (rc, out, err) = run(&sc, &["b1.bin", "b2.bin"], "");
        assert_eq!(rc, 1, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert_eq!(out, "Binary files b1.bin and b2.bin differ\n");

        let (rc, out, err) = run(&sc, &["b1.bin", "b3.bin"], "");
        assert_eq!(rc, 0, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert!(out.is_empty(), "out={out:?}");

        let (rc, out, err) = run(&sc, &["-a", "b1.bin", "b2.bin"], "");
        assert_eq!(rc, 1, "err={err}");
        assert!(err.is_empty(), "err={err:?}");
        assert!(!out.contains("Binary files"), "out={out:?}");
        assert!(out.contains('|'), "out={out:?}");
    }

    #[test]
    fn binary_with_output_rejects_stdin_and_truncates_output() {
        let sc = ScratchCtx::new("sdiff_bin_out");
        fs::write(sc.path("a.bin"), b"hi\0\x01").unwrap();
        fs::write(sc.path("b.bin"), b"hi\0\x01").unwrap();
        fs::write(sc.path("merged.txt"), b"stale").unwrap();
        let ctx = sc.ctx();

        // Matching binary inputs with -o still create/truncate the output file.
        let mut io = MemIo::new("");
        let args = [
            OsString::from("-o"),
            OsString::from("merged.txt"),
            OsString::from("a.bin"),
            OsString::from("b.bin"),
        ];
        assert_eq!(sdiff_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(fs::read(sc.path("merged.txt")).unwrap(), b"");

        // Stdin operand with -o is rejected even for matching binary input.
        let mut io = MemIo::new("hi\0\x01");
        let args = [
            OsString::from("-o"),
            OsString::from("merged2.txt"),
            OsString::from("-"),
            OsString::from("b.bin"),
        ];
        assert_eq!(sdiff_cmd(&args, &mut io.split(), &ctx).unwrap(), 2);
        assert!(
            io.err()
                .contains("cannot interactively merge standard input"),
            "err={:?}",
            io.err()
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn directory_operand_preserves_unix_backslash_filename() {
        let sc = ScratchCtx::new("sdiff_dir_bs");
        fs::create_dir(sc.path("dir")).unwrap();
        fs::write(sc.path("weird\\name"), "alpha\n").unwrap();
        fs::write(sc.path("dir/weird\\name"), "alpha\n").unwrap();
        fs::write(sc.path("dir/name"), "WRONG\n").unwrap();
        let ctx = sc.ctx();

        let mut io = MemIo::new("");
        let args = [OsString::from("dir"), OsString::from("weird\\name")];
        assert_eq!(sdiff_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
    }
}
