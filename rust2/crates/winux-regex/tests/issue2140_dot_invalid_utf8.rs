//! WinuxCmd #2140: `.` (and every other single-atom consumer) must treat an
//! ill-formed UTF-8 byte as ONE unit, exactly as `decode_char_at` does.
//!
//! `utf8_char_width_at` used to accept any lead byte whose following bytes
//! merely *looked* like continuations. Overlong forms (`E0 80 80`), UTF-16
//! surrogates (`ED A0 80`) and out-of-range leads (`F5..`) therefore reported
//! a multi-byte width while `decode_char_at` correctly fell back to width 1.
//! A plain `.` advanced past the whole bogus sequence, so e.g. `^.$`
//! false-matched a 3-byte overlong NUL. GNU grep/sed consume invalid bytes
//! one at a time (no phantom character), which is the behavior pinned here.

use winux_regex::{CompileOptions, Regex, Syntax};

fn grep(pattern: &str) -> Regex {
    Regex::compile(Syntax::Extended, pattern).unwrap_or_else(|e| panic!("{pattern}: {e:?}"))
}

fn sed(pattern: &str) -> Regex {
    Regex::compile_with(
        Syntax::Basic,
        pattern.as_bytes(),
        CompileOptions::sed(false, false),
    )
    .unwrap_or_else(|e| panic!("{pattern}: {e:?}"))
}

/// A single `.` must consume exactly one byte of an ill-formed sequence.
fn dot_consumes_one_invalid_byte(raw: &[u8], label: &str) {
    let re = grep("^.$");
    assert!(
        !re.matches_entire_bytes(raw),
        "{label}: a lone `.` must not swallow the whole invalid sequence"
    );
    // Three `.` atoms cover the three invalid bytes one-by-one.
    let re3 = grep("^...$");
    assert!(
        re3.matches_entire_bytes(raw),
        "{label}: invalid bytes must be consumed per-byte"
    );
    // A literal multibyte character is still one atom (unchanged).
}

#[test]
fn overlong_nul_is_consumed_per_byte() {
    // E0 80 80 is an overlong encoding of U+0000 — three invalid bytes.
    dot_consumes_one_invalid_byte(&[0xE0, 0x80, 0x80], "overlong 3-byte NUL");
}

#[test]
fn overlong_four_byte_form_is_consumed_per_byte() {
    // F0 80 80 80 is an overlong 4-byte form — four invalid bytes.
    let re = grep("^.$");
    assert!(!re.matches_entire_bytes(&[0xF0, 0x80, 0x80, 0x80]));
    let re4 = grep("^....$");
    assert!(re4.matches_entire_bytes(&[0xF0, 0x80, 0x80, 0x80]));
}

#[test]
fn surrogate_and_out_of_range_leads_are_per_byte() {
    // ED A0 80 encodes a UTF-16 surrogate — invalid in UTF-8.
    dot_consumes_one_invalid_byte(&[0xED, 0xA0, 0x80], "surrogate ED A0 80");
    // F5 80 80 80 is beyond U+10FFFF.
    let re = grep("^.$");
    assert!(!re.matches_entire_bytes(&[0xF5, 0x80, 0x80, 0x80]));
}

#[test]
fn truncated_sequence_is_not_swallowed() {
    // E0 80 is truncated (needs a third continuation byte) — two bad bytes.
    let re = grep("^.$");
    assert!(!re.matches_entire_bytes(&[0xE0, 0x80]));
    let re2 = grep("^..$");
    assert!(re2.matches_entire_bytes(&[0xE0, 0x80]));
}

#[test]
fn well_formed_multibyte_is_one_atom_unchanged() {
    // Sanity: valid sequences still advance as a whole character.
    let re = grep("^.$");
    assert!(re.matches_entire_bytes("é".as_bytes()));
    assert!(re.matches_entire_bytes("中".as_bytes()));
    assert!(re.matches_entire_bytes("𝄞".as_bytes()));
    let re3 = grep("^...$");
    assert!(re3.matches_entire_bytes("中文é".as_bytes()));
}

#[test]
fn sed_strict_dot_rejects_overlong_lead() {
    // The sed dialect's strict-UTF-8 dot rejects an invalid byte. With the
    // old width bug an overlong lead looked like a valid 3-byte start and
    // slipped through reject_invalid_utf8 (which triggers only when w == 1).
    let re = sed(".");
    assert_eq!(re.find_at_bytes(&[0xE0, 0x80, 0x80], 0), None);
    assert_eq!(re.find_at_bytes(&[0xED, 0xA0, 0x80], 0), None);
    // A valid multibyte char is still accepted whole.
    let m = re.find_at_bytes("é".as_bytes(), 0).unwrap();
    assert_eq!((m.begin, m.end), (0, 2));
}
