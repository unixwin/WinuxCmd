//! WinuxCmd #1907 / #1909 / #1910: multibyte characters are single atoms.
//!
//! The engine used to process pattern and text byte-by-byte outside `.`:
//! bracket classes held byte sets (a multibyte member was split into its
//! UTF-8 bytes and a class consumed ONE byte of a character), case folding
//! was ASCII-only, and a quantifier after a multibyte literal bound to the
//! literal's LAST byte. GNU grep 3.12 / sed 4.9 under a UTF-8 locale treat
//! a character as one unit in all three places; the shapes below are the
//! captain-triaged repros (triage-1907-1911-2026-11-28) at engine level.

use winux_regex::dfa::{InputRequirement, LineDfa, LineMode};
use winux_regex::matcher::{fold_char, fold_variants};
use winux_regex::{CompileOptions, Regex, Syntax};

fn span(re: &Regex, text: &[u8]) -> Option<(usize, usize)> {
    re.find_at_bytes(text, 0).map(|m| (m.begin, m.end))
}

// --- #1907: classes evaluate per character, not per byte -------------------

#[test]
fn negated_class_consumes_a_whole_character() {
    // grep -ao '可[^：]*' on 可开=T: GNU matches 可开=T (8 bytes); the byte
    // engine stopped after 可 + the first byte of 开.
    let re = Regex::compile(Syntax::Basic, "可[^：]*").unwrap();
    assert_eq!(span(&re, "可开=T".as_bytes()), Some((0, 8)));
    // grep -c '可[^：]*=' counts the line.
    let re = Regex::compile(Syntax::Basic, "可[^：]*=").unwrap();
    assert_eq!(span(&re, "可开=T".as_bytes()), Some((0, 7)));
}

#[test]
fn class_member_is_one_character_not_its_bytes() {
    // grep -ao '[：]' on ：: GNU reports ONE match of the whole character;
    // the byte engine reported three one-byte matches (ef, bc, 9a).
    let re = Regex::compile(Syntax::Extended, "[：]").unwrap();
    let all = re.find_all_bytes("：".as_bytes());
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].begin, all[0].end), (0, 3));
}

#[test]
fn negated_class_anchors_count_characters() {
    // grep -c '^[^x]$' on 开 is 1 (one character); '^[^x][^x][^x]$' is 0
    // (the byte engine inverted both by counting bytes).
    let one = Regex::compile(Syntax::Basic, "^[^x]$").unwrap();
    assert!(one.matches_entire_bytes("开".as_bytes()));
    let three = Regex::compile(Syntax::Basic, "^[^x][^x][^x]$").unwrap();
    assert!(!three.matches_entire_bytes("开".as_bytes()));
}

#[test]
fn multibyte_range_matches_whole_characters() {
    // sed 's/[一-龥]/X/g' on a中b gives aXb: the range is over characters.
    let re = Regex::compile(Syntax::Extended, "[一-龥]").unwrap();
    assert_eq!(span(&re, "a中b".as_bytes()), Some((1, 4)));
    let all = re.find_all_bytes("a中b".as_bytes());
    assert_eq!(all.len(), 1);
    let anchored = Regex::compile(Syntax::Extended, "^[一-龥]$").unwrap();
    assert!(anchored.matches_entire_bytes("中".as_bytes()));
    assert!(!anchored.matches_entire_bytes("中中".as_bytes()));
}

#[test]
fn sed_dialect_negated_class_consumes_a_whole_character() {
    // sed 's/[^：]*/X/' on 开：x gives X：x (the whole 开 is one unit).
    let opts = CompileOptions::sed(false, false);
    let re = Regex::compile_with(Syntax::Basic, "[^：]*".as_bytes(), opts).unwrap();
    assert_eq!(span(&re, "开：x".as_bytes()), Some((0, 3)));
}

// --- #1909: -i folds non-ASCII letters (Unicode case fold) -----------------

#[test]
fn ignore_case_folds_latin1_letters() {
    let re = Regex::compile_ignore_case(Syntax::Extended, "é").unwrap();
    assert_eq!(span(&re, "É".as_bytes()), Some((0, 2)));
    let re = Regex::compile_ignore_case(Syntax::Extended, "É").unwrap();
    assert_eq!(span(&re, "é".as_bytes()), Some((0, 2)));
    // ... and inside a class.
    let re = Regex::compile_ignore_case(Syntax::Extended, "[é]").unwrap();
    assert_eq!(span(&re, "É".as_bytes()), Some((0, 2)));
}

#[test]
fn ignore_case_folds_cyrillic() {
    // grep -oi 'жук' on ЖУК prints ЖУК.
    let re = Regex::compile_ignore_case(Syntax::Extended, "жук").unwrap();
    assert_eq!(span(&re, "ЖУК".as_bytes()), Some((0, 6)));
}

#[test]
fn ignore_case_folds_final_sigma() {
    // grep -ci 'ς' counts Σ lines: ς, σ and Σ are one fold class.
    for pat in ["ς", "σ", "Σ"] {
        let re = Regex::compile_ignore_case(Syntax::Extended, pat).unwrap();
        for text in ["ς", "σ", "Σ"] {
            assert_eq!(
                span(&re, text.as_bytes()),
                Some((0, 2)),
                "pattern {pat} must match {text} under -i"
            );
        }
    }
}

#[test]
fn sed_i_flag_folds_non_ascii() {
    // sed 's/é/X/I' on aÉb gives aXb.
    let opts = CompileOptions::sed(true, false);
    let re = Regex::compile_with(Syntax::Basic, "é".as_bytes(), opts).unwrap();
    assert_eq!(span(&re, "aÉb".as_bytes()), Some((1, 3)));
}

// --- #1910: a quantifier repeats the whole character -----------------------

#[test]
fn quantifier_repeats_the_whole_character() {
    // grep -oE 'é+' on xééy prints ONE match éé; the byte engine printed
    // two one-character matches (the + bound to the last byte c3 a9's a9).
    let re = Regex::compile(Syntax::Extended, "é+").unwrap();
    assert_eq!(span(&re, "xééy".as_bytes()), Some((1, 5)));
    // grep -c 'é\{2\}' counts xééy.
    let re = Regex::compile(Syntax::Basic, "é\\{2\\}").unwrap();
    assert_eq!(span(&re, "xééy".as_bytes()), Some((1, 5)));
    // sed -E 's/é+/X/' on ééx gives Xx.
    let opts = CompileOptions::sed(false, false);
    let re = Regex::compile_with(Syntax::Extended, "é+".as_bytes(), opts).unwrap();
    assert_eq!(span(&re, "ééx".as_bytes()), Some((0, 4)));
}

#[test]
fn quantifier_does_not_absorb_a_trailing_lone_byte() {
    // printf 'é\xa9\n' | grep -aoE 'é+': GNU prints c3 a9 — the + must not
    // repeat the trailing byte a9 into a bogus second é (c3 a9 a9).
    let re = Regex::compile(Syntax::Extended, "é+").unwrap();
    let text: &[u8] = &[0xC3, 0xA9, 0xA9, b'\n'];
    assert_eq!(span(&re, text), Some((0, 2)));
}

#[test]
fn grouped_multibyte_quantifier_still_works() {
    // (é)+ was the reporter's workaround; it must keep working.
    let re = Regex::compile(Syntax::Extended, "(é)+").unwrap();
    assert_eq!(span(&re, "éé".as_bytes()), Some((0, 4)));
}

#[test]
fn class_quantifier_consumes_whole_characters() {
    // [^x]+ over 开开 consumes both characters (6 bytes), not 6 bytes of
    // split sequences counted as six members.
    let re = Regex::compile(Syntax::Extended, "[^x]+").unwrap();
    assert_eq!(span(&re, "开开".as_bytes()), Some((0, 6)));
    let re = Regex::compile(Syntax::Extended, "[é]+").unwrap();
    assert_eq!(span(&re, "éé".as_bytes()), Some((0, 4)));
}

// --- cross-engine agreement on the triage shapes ---------------------------

/// The line DFA and the Pike NFA must decide exactly what the interpreter
/// decides on every triage shape (their equivalence contracts).
#[test]
fn engines_agree_on_multibyte_shapes() {
    let cases: &[(&str, Syntax, bool)] = &[
        ("可[^：]*", Syntax::Basic, false),
        ("[：]", Syntax::Extended, false),
        ("^[^x]$", Syntax::Basic, false),
        ("[一-龥]", Syntax::Extended, false),
        ("é", Syntax::Extended, true),
        ("жук", Syntax::Extended, true),
        ("ς", Syntax::Extended, true),
        ("[é]", Syntax::Extended, true),
        ("é+", Syntax::Extended, false),
        ("[^x]+", Syntax::Extended, false),
        ("[é]+", Syntax::Extended, false),
    ];
    let lines: &[&[u8]] = &[
        "可开=T".as_bytes(),
        "：".as_bytes(),
        "开".as_bytes(),
        "a中b".as_bytes(),
        "É".as_bytes(),
        "é".as_bytes(),
        "ЖУК".as_bytes(),
        "Σ".as_bytes(),
        "ς".as_bytes(),
        "xééy".as_bytes(),
        "开开".as_bytes(),
        "plain".as_bytes(),
        &[0xC3, 0xA9, 0xA9],
    ];
    for (pat, syntax, ic) in cases {
        let re = Regex::compile_bytes_ignore_case(*syntax, pat.as_bytes(), *ic).unwrap();
        let mut dfa = LineDfa::new(&[&re], LineMode::Contains, b'\n');
        for line in lines {
            let interp = re.find_at_bytes(line, 0).is_some();
            if let Some(d) = dfa.as_mut() {
                assert_eq!(
                    d.is_match_line(line),
                    interp,
                    "DFA/interpreter disagree: pattern {pat} ic={ic} line {line:?}"
                );
            }
            let mut cache = re.new_cache();
            assert_eq!(
                re.is_match_with(&mut cache, line),
                interp,
                "NFA/interpreter disagree: pattern {pat} ic={ic} line {line:?}"
            );
            // Fast path on/off must not change the answer either.
            let mut bare = re.clone();
            bare.disable_fast_path();
            assert_eq!(
                bare.find_at_bytes(line, 0).is_some(),
                interp,
                "fastpath/interpreter disagree: pattern {pat} ic={ic} line {line:?}"
            );
        }
    }
}

// --- engine agreement outside the triage shapes -----------------------------

/// Every engine (interpreter with and without the fast path, Pike NFA, line
/// DFA where it claims exactness) must answer `want` for `line`.
fn assert_all_engines(syntax: Syntax, pat: &[u8], ic: bool, line: &[u8], want: bool) {
    let re = Regex::compile_bytes_ignore_case(syntax, pat, ic).unwrap();
    let ctx = format!(
        "pattern {:?} ic={ic} line {line:x?}",
        String::from_utf8_lossy(pat)
    );
    let mut bare = re.clone();
    bare.disable_fast_path();
    assert_eq!(bare.find_at_bytes(line, 0).is_some(), want, "interp: {ctx}");
    assert_eq!(re.find_at_bytes(line, 0).is_some(), want, "fast: {ctx}");
    let mut cache = re.new_cache();
    assert_eq!(re.is_match_with(&mut cache, line), want, "nfa: {ctx}");
    if let Some(mut dfa) = LineDfa::new(&[&re], LineMode::Contains, b'\n') {
        let exact = match dfa.input_requirement() {
            InputRequirement::Any => true,
            InputRequirement::ValidUtf8 => std::str::from_utf8(line).is_ok(),
            InputRequirement::Ascii => line.is_ascii(),
        };
        if exact {
            assert_eq!(dfa.is_match_line(line), want, "dfa: {ctx}");
        }
    }
}

#[test]
fn fold_variants_is_the_exact_fold_class() {
    use std::collections::{BTreeSet, HashMap};
    let all = || (0..=0x10_FFFFu32).filter_map(char::from_u32);
    let mut classes: HashMap<char, BTreeSet<char>> = HashMap::new();
    for c in all() {
        classes.entry(fold_char(c)).or_default().insert(c);
    }
    for c in all() {
        let got: BTreeSet<char> = fold_variants(c).into_iter().collect();
        assert_eq!(got, classes[&fold_char(c)], "U+{:04X}", c as u32);
        // stored literals are folded once and compared with a fold
        assert_eq!(fold_char(fold_char(c)), fold_char(c));
    }
}

#[test]
fn ignore_case_fold_class_is_exact_in_every_engine() {
    let e = Syntax::Extended;
    // ß upper-cases to "SS": that must not make `-i ß` match a lone S.
    for pat in ["ß", "[ß]"] {
        assert_all_engines(e, pat.as_bytes(), true, b"S", false);
        assert_all_engines(e, pat.as_bytes(), true, "ẞ".as_bytes(), true);
    }
    // İ lower-cases to i + U+0307: `-i İ` must not match a plain i.
    assert_all_engines(e, "İ".as_bytes(), true, b"i", false);
    // Characters that are neither the upper nor the lower form of their
    // fold partners (final sigma, micro sign, Ohm sign, dotless i).
    for (pat, text) in [
        ("Σ", "ς"),
        ("σ", "ς"),
        ("μ", "µ"),
        ("ω", "\u{2126}"),
        ("i", "ı"),
        ("I", "ı"),
        ("[σ]", "ς"),
        ("[^σ]", "x"),
    ] {
        assert_all_engines(e, pat.as_bytes(), true, text.as_bytes(), true);
    }
    assert_all_engines(e, "[^σ]".as_bytes(), true, "ς".as_bytes(), false);
    // POSIX classes stay C-locale: the Kelvin sign is in none of them.
    assert_all_engines(e, b"[[:alpha:]]", true, "\u{212A}".as_bytes(), false);
}

#[test]
fn ignore_case_range_does_not_fold_its_endpoints() {
    let e = Syntax::Extended;
    // ſ folds to s; folding the endpoint used to shrink [a-ſ] to [a-s].
    for text in ["t", "T", "é", "É"] {
        assert_all_engines(e, "[a-ſ]".as_bytes(), true, text.as_bytes(), true);
    }
    assert_all_engines(e, "[Ā-ſ]".as_bytes(), true, "ā".as_bytes(), true);
    assert_all_engines(e, b"[A-Z]", true, b"q", true);
    // A range spanning the surrogate gap must compile under -i.
    assert_all_engines(e, "[一-！]".as_bytes(), true, "中".as_bytes(), true);
}

#[test]
fn ill_formed_bytes_are_not_latin1_characters() {
    let e = Syntax::Extended;
    // A lone E9 byte is not é, and a pattern byte E9 is not é either.
    for ic in [false, true] {
        assert_all_engines(e, "é".as_bytes(), ic, b"a\xE9b", false);
        assert_all_engines(e, "é.".as_bytes(), ic, b"\xE9b", false);
        assert_all_engines(e, "[é]".as_bytes(), ic, b"a\xE9b", false);
        assert_all_engines(e, b"\xE9", ic, "é".as_bytes(), false);
        assert_all_engines(e, b"\xE9", ic, b"a\xE9b", true);
        assert_all_engines(e, b"[\xE9]", ic, b"a\xE9b", true);
    }
    // A caseless multibyte literal under -i compares its bytes exactly.
    assert_all_engines(e, "中".as_bytes(), true, b"\xC4\xB8\xAD", false);
}

#[test]
fn ignore_case_captures_follow_the_matched_widths() {
    for (pat, text, first_end) in [
        (r"\(s\)\(x\)", "ſx", 2),
        (r"\([a-z]\)\(x\)", "\u{212A}x", 3),
        (r"\(ß\)\(x\)", "ẞx", 3),
    ] {
        let re = Regex::compile_ignore_case(Syntax::Basic, pat).unwrap();
        let mut cache = re.new_cache();
        let m = re
            .find_at_bytes_with(&mut cache, text.as_bytes(), 0)
            .expect("matches");
        assert_eq!(
            (m.captures[1].begin, m.captures[1].end),
            (0, first_end),
            "{pat} on {text}"
        );
    }
}

// --- single-byte locales: every byte is a character --------------------------

/// All engines under `single_byte`; the DFA must be exact on any input
/// except under word assertions.
fn assert_all_engines_bytes(syntax: Syntax, pat: &[u8], ic: bool, line: &[u8], want: bool) {
    let opts = CompileOptions {
        ignore_case: ic,
        single_byte: true,
        ..CompileOptions::default()
    };
    let re = Regex::compile_with(syntax, pat, opts).unwrap();
    let ctx = format!("pattern {pat:x?} ic={ic} line {line:x?}");
    let mut bare = re.clone();
    bare.disable_fast_path();
    assert_eq!(bare.find_at_bytes(line, 0).is_some(), want, "interp: {ctx}");
    assert_eq!(re.find_at_bytes(line, 0).is_some(), want, "fast: {ctx}");
    let mut cache = re.new_cache();
    assert_eq!(re.is_match_with(&mut cache, line), want, "nfa: {ctx}");
    assert_eq!(
        re.find_at_bytes_with(&mut cache, line, 0)
            .map(|m| (m.begin, m.end)),
        bare.find_at_bytes(line, 0).map(|m| (m.begin, m.end)),
        "spans: {ctx}"
    );
    if let Some(mut dfa) = LineDfa::new(&[&re], LineMode::Contains, b'\n') {
        if dfa.input_requirement() != InputRequirement::Ascii || line.is_ascii() {
            assert_eq!(dfa.is_match_line(line), want, "dfa: {ctx}");
        }
    }
}

#[test]
fn single_byte_locale_works_on_raw_bytes() {
    let e = Syntax::Extended;
    let text = "a中é".as_bytes(); // 61 e4 b8 ad c3 a9
    for (pat, want) in [
        (&b"[\x80-\xff]"[..], true),
        (b"\xa9", true), // a continuation byte is its own character
        (b"\xb8\xad", true),
        (b"^a...", true),
        (b"^a.....$", true),
        (b"^a..$", false), // six bytes, not three characters
        (b"[^\x01-\x7f]{5}", true),
        ("[é]{2}".as_bytes(), true), // the class holds the bytes c3, a9
        ("é+".as_bytes(), true),
        (b"a\\b", true), // no byte >= 0x80 is a word constituent
        (b"\\w\\W", true),
    ] {
        assert_all_engines_bytes(e, pat, false, text, want);
    }
    // -i folds ASCII only: no É/é, no dotless i, long s or Kelvin sign
    assert_all_engines_bytes(e, "é".as_bytes(), true, "É".as_bytes(), false);
    assert_all_engines_bytes(e, b"i", true, "ı".as_bytes(), false);
    assert_all_engines_bytes(e, b"[a-z]", true, "ſ\u{212A}".as_bytes(), false);
    assert_all_engines_bytes(e, b"[{-\xff]", true, b"s", false);
    assert_all_engines_bytes(e, b"[A-Z]x", true, b"qX", true);
    assert_all_engines_bytes(e, b"kis", true, b"KIS", true);
}

#[test]
fn single_byte_ranges_replace_every_byte() {
    // sed 's/[\x80-\xff]//g' strips each byte of a multibyte character.
    let mut opts = CompileOptions::sed(false, false);
    opts.single_byte = true;
    let re = Regex::compile_with(Syntax::Basic, b"[\x80-\xff]", opts).unwrap();
    assert_eq!(re.find_all_bytes("a中é".as_bytes()).len(), 5);
    let mut cache = re.new_cache();
    let mid = re.find_at_bytes_with(&mut cache, "中".as_bytes(), 1);
    assert_eq!(mid.map(|m| (m.begin, m.end)), Some((1, 2)));
    // back-reference capture offsets are byte offsets
    let re = Regex::compile_with(Syntax::Basic, b"\\(.\\)\\(.\\)", opts).unwrap();
    let m = re
        .find_at_bytes_with(&mut cache, "é".as_bytes(), 0)
        .expect("two bytes");
    assert_eq!((m.captures[1].end, m.captures[2].end), (1, 2));
}

#[test]
fn utf8_locale_ranges_keep_character_semantics() {
    // the same pattern in the default (UTF-8) mode matches lone bytes only
    let e = Syntax::Extended;
    assert_all_engines(e, b"[\x80-\xff]", false, "a中é".as_bytes(), false);
    assert_all_engines(e, b"[\x80-\xff]", false, b"a\xE9", true);
    assert_all_engines(e, b"^a..$", false, "a中é".as_bytes(), true);
}

#[test]
fn find_all_does_not_split_multibyte_char_on_empty_match() {
    // After a zero-width match at '：' (3 bytes), advancing must step over
    // the whole character rather than landing on a continuation byte.
    let re = Regex::compile(Syntax::Basic, "[^：]*").unwrap();
    let spans: Vec<(usize, usize)> = re
        .find_all("开：x")
        .into_iter()
        .map(|m| (m.begin, m.end))
        .collect();
    assert_eq!(spans, vec![(0, 3), (3, 3), (6, 7), (7, 7)]);
}

#[test]
fn ignore_case_backreference_matches_cross_width_fold_partners() {
    for (pat, text, expected_end) in [
        (r"\(s\)\1", "sſ", 3),
        (r"\(s\)\1", "ſs", 3),
        (r"\(k\)\1", "k\u{212A}", 4),
        (r"\(ß\)\1", "ßẞ", 5),
    ] {
        let re = Regex::compile_ignore_case(Syntax::Basic, pat).unwrap();
        let m = re
            .find_at(text, 0)
            .unwrap_or_else(|| panic!("{pat} must match {text} under -i"));
        assert_eq!((m.begin, m.end), (0, expected_end), "{pat} on {text}");
    }
    // An ill-formed raw byte must still not match a 4-byte plane-16 PUA char.
    let re = Regex::compile_ignore_case(Syntax::Basic, r"\(.\)\1").unwrap();
    let pua = "\u{10FFE9}".as_bytes();
    let mut mixed = vec![0xE9];
    mixed.extend_from_slice(pua);
    assert!(re.find_at_bytes(&mixed, 0).is_none());
}

#[test]
fn ignore_case_backreference_cross_width_fold_matrix() {
    // #2142: the backref comparison must be fold-aware per DECODED character,
    // never per byte slice — every cross-width fold class in the engine's
    // table matches its partner in BOTH directions (capture vs backref), and
    // the negatives stay rejected. `(pattern, text, ignore_case, expected)`:
    // `None` = must not match; Some(n) = the match must end at byte n.
    let cases: &[(&str, &str, bool, Option<usize>)] = &[
        // capture = the wide partner, backref = the narrow one (the reverse
        // of the rows pinned above)
        ("\\(\u{17F}\\)\\1", "\u{17F}s", true, Some(3)),
        ("\\(\u{212A}\\)\\1", "\u{212A}k", true, Some(4)),
        ("\\(\u{1E9E}\\)\\1", "\u{1E9E}\u{DF}", true, Some(5)),
        // the remaining straggler fold classes whose partners differ in
        // UTF-8 width: ohm/ω, Angstrom/å, prosgegrammeni/ι, dotless i/i
        ("\\(\u{2126}\\)\\1", "\u{2126}\u{3C9}", true, Some(5)),
        ("\\(\u{3C9}\\)\\1", "\u{3C9}\u{2126}", true, Some(5)),
        ("\\(\u{212B}\\)\\1", "\u{212B}\u{E5}", true, Some(5)),
        ("\\(\u{E5}\\)\\1", "\u{E5}\u{212B}", true, Some(5)),
        ("\\(\u{1FBE}\\)\\1", "\u{1FBE}\u{3B9}", true, Some(5)),
        ("\\(\u{3B9}\\)\\1", "\u{3B9}\u{1FBE}", true, Some(5)),
        ("\\(\u{131}\\)\\1", "\u{131}i", true, Some(3)),
        ("\\(i\\)\\1", "i\u{131}", true, Some(3)),
        // a captured SPAN with interleaved widths re-encodes against the
        // subject unit by unit: span "sſ" (3 bytes) re-matches "ss" (2) and
        // "ſs" (3) — the end offsets differ per direction
        ("\\(\\(s\\)\u{17F}\\)\\1", "s\u{17F}ss", true, Some(5)),
        ("\\(\\(s\\)\u{17F}\\)\\1", "s\u{17F}\u{17F}s", true, Some(6)),
        // class captures: the subject char enters via the fold, the backref
        // compares decoded folds
        ("\\([[:upper:]]\\)\\1", "S\u{17F}", true, Some(3)),
        ("\\([s-z]\\)\\1", "s\u{17F}", true, Some(3)),
        // negatives: a non-partner and the case-sensitive mode
        ("\\(w\\)\\1", "w\u{17F}", true, None),
        ("\\(s\\)\\1", "s\u{17F}", false, None),
    ];
    for (pat, text, ignore_case, expected) in cases {
        let opts = CompileOptions {
            ignore_case: *ignore_case,
            ..CompileOptions::default()
        };
        let re = Regex::compile_with(Syntax::Basic, pat.as_bytes(), opts).unwrap();
        let m = re.find_at(text, 0);
        match expected {
            Some(end) => {
                let m = m.unwrap_or_else(|| panic!("{pat} must match {text}"));
                assert_eq!((m.begin, m.end), (0, *end), "{pat} on {text}");
            }
            None => assert!(m.is_none(), "{pat} must not match {text}"),
        }
    }
}
