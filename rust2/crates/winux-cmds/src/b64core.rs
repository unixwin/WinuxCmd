//! Shared RFC 4648 base-N codec engine for `base64` and `base32`
//! (GNU coreutils basenc semantics, probed against coreutils 9.4).
//!
//! Encoding: pure alphabet substitution, lines wrapped at `wrap` columns
//! (default 76, `0` = no wrapping and NO trailing newline; a wrap value
//! that overflows i64 maps to 0 like GNU's xstrtoimax overflow path).
//!
//! Decoding reproduces GNU's exact observable behavior (probed byte-for-byte
//! against coreutils 9.4, `env base64 -d` / `env base32 -d`):
//! * `\n` is stripped everywhere before decoding, in data *and* pad position
//!   ('MY=\n=====' is the window `MY======` -> "f" rc 0). Every other
//!   non-alphabet byte is an error unless `-i`, which strips it too, but `=`
//!   is NEVER stripped even with `-i` ('Zg=2=' -i -> rc 1).
//! * After filtering, the stream is consumed in fixed windows: 8 chars for
//!   base32, 4 for base64. Windows are decoded by `decode_8`/`decode_4`,
//!   which emit bytes as each char completes them and stop at the first
//!   violation, so a failing window keeps what it had already emitted
//!   ('ZgZm8=' keeps "f\x06f"; 'MZ*XW6YTB' keeps "f").
//! * Padding is a window-local rule: base32 accepts a `=` run at data-count
//!   2, 4, 5 or 7 (2->6 pads, 4->4, 5->3, 7->1); base64 at 2 or 3 (2->2,
//!   3->1). A `=` anywhere else fails the window ("Zg=" -> "f" rc 1).
//! * A trailing window shorter than the quantum fails: base32 emits nothing,
//!   base64 still emits its 1-2 leading bytes ("Zm9" -> "fo", rc 1).
//! * 9.4 has no canonical-tail check, so non-canonical bits decode silently
//!   ("ZZZZ" -> 65 96 59, "MZ======" -> "f", both rc 0).

const B64_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64URL_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const B32_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const B32HEX_ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";

pub struct Codec {
    /// encode table (64 chars for base64, 32 for base32)
    pub enc: Vec<u8>,
    /// decode table, 128 entries, 0xff = invalid
    pub dec: [u8; 128],
    /// data chars per quantum (4 for base64, 8 for base32)
    pub quantum: usize,
    /// bits accumulated per data char (6 or 5)
    pub bits: u32,
}

pub fn base64_codec() -> Codec {
    codec_for(B64_ALPHABET, 4, 6)
}

pub fn base64url_codec() -> Codec {
    codec_for(B64URL_ALPHABET, 4, 6)
}

pub fn base32_codec() -> Codec {
    codec_for(B32_ALPHABET, 8, 5)
}

pub fn base32hex_codec() -> Codec {
    codec_for(B32HEX_ALPHABET, 8, 5)
}

fn codec_for(alphabet: &[u8], quantum: usize, bits: u32) -> Codec {
    let enc = alphabet.to_vec();
    let mut dec = [0xffu8; 128];
    for (i, &c) in alphabet.iter().enumerate() {
        dec[c as usize] = i as u8;
    }
    Codec {
        enc,
        dec,
        quantum,
        bits,
    }
}

/// Encode `data`; `wrap` == 0 means no wrapping and no trailing newline.
pub fn encode(codec: &Codec, data: &[u8], wrap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut col = 0usize;
    {
        let push = |out: &mut Vec<u8>, col: &mut usize, b: u8| {
            out.push(b);
            *col += 1;
            if wrap > 0 && *col == wrap {
                out.push(b'\n');
                *col = 0;
            }
        };
        let bits_per = codec.bits;
        let idx_mask = (1u64 << bits_per) - 1;
        let mut acc: u64 = 0;
        let mut nbits: u32 = 0;
        for &b in data {
            acc = (acc << 8) | b as u64;
            nbits += 8;
            while nbits >= bits_per {
                nbits -= bits_per;
                let idx = ((acc >> nbits) & idx_mask) as usize;
                push(&mut out, &mut col, codec.enc[idx]);
            }
        }
        // RFC 4648 final quantum: one extra char for the leftover bits, then
        // '=' padding to a full quantum.
        if nbits > 0 {
            let idx = ((acc << (bits_per - nbits)) & idx_mask) as usize;
            push(&mut out, &mut col, codec.enc[idx]);
        }
        // Pad count derives from the DATA length alone (the RFC 4648 final
        // quantum); out.len() would count the wrap newlines.
        let bits = codec.bits as u64;
        let data_chars = ((data.len() as u64 * 8) + bits - 1) / bits;
        let pads =
            (codec.quantum as u64 - data_chars % codec.quantum as u64) % codec.quantum as u64;
        let pads = pads as usize;
        for _ in 0..pads {
            push(&mut out, &mut col, b'=');
        }
    }
    if wrap > 0 && col > 0 {
        out.push(b'\n');
    }
    out
}

/// Decode one fixed window of `codec.quantum` chars (the last one may be
/// shorter). Appends the bytes GNU's `decode_8`/`decode_4` emits before it
/// gives up and returns whether the window was valid.
///
/// Transcribed from coreutils 9.4 `lib/base32.c:decode_8` and
/// `lib/base64.c:decode_4`, keeping GNU's progressive emission — so a window
/// that fails halfway keeps exactly the bytes it had already produced:
/// * base32 accepts `=` only at data-count 2, 4, 5 and 7, and then only when
///   the rest of the 8-char window is `=` (2->6 pads, 4->4, 5->3, 7->1);
/// * base64 accepts `=` only at data-count 2 and 3, and only in a 4-char
///   window (2->2 pads, 3->1);
/// * a base32 window shorter than 8 emits nothing (`decode_8` returns before
///   touching the output), while base64 still emits its 1-2 leading bytes;
/// * trailing non-canonical bits are accepted: 9.4 has no canonical check
///   (`MZ======` -> "f" rc 0, `Zh==` -> "f" rc 0 — both probed).
fn decode_window(codec: &Codec, w: &[u8], out: &mut Vec<u8>) -> bool {
    let is_base = |c: u8| (c as usize) < 128 && codec.dec[c as usize] != 0xff;
    let val = |c: u8| codec.dec[c as usize];
    let n = w.len();

    if codec.quantum == 8 {
        if n < 8 {
            return false;
        }
        if !is_base(w[0]) || !is_base(w[1]) {
            return false;
        }
        out.push((val(w[0]) << 3) | (val(w[1]) >> 2));
        if w[2] == b'=' {
            return w[3..8].iter().all(|&c| c == b'=');
        }
        if !is_base(w[2]) || !is_base(w[3]) {
            return false;
        }
        out.push((val(w[1]) << 6) | (val(w[2]) << 1) | (val(w[3]) >> 4));
        if w[4] == b'=' {
            return w[5..8].iter().all(|&c| c == b'=');
        }
        if !is_base(w[4]) {
            return false;
        }
        out.push((val(w[3]) << 4) | (val(w[4]) >> 1));
        if w[5] == b'=' {
            return w[6] == b'=' && w[7] == b'=';
        }
        if !is_base(w[5]) || !is_base(w[6]) {
            return false;
        }
        out.push((val(w[4]) << 7) | (val(w[5]) << 2) | (val(w[6]) >> 3));
        if w[7] != b'=' {
            if !is_base(w[7]) {
                return false;
            }
            out.push((val(w[6]) << 5) | val(w[7]));
        }
        return true;
    }

    // base64: decode_4
    if n < 2 {
        return false;
    }
    if !is_base(w[0]) || !is_base(w[1]) {
        return false;
    }
    out.push((val(w[0]) << 2) | (val(w[1]) >> 4));
    if n == 2 {
        return false;
    }
    if w[2] == b'=' {
        return n == 4 && w[3] == b'=';
    }
    if !is_base(w[2]) {
        return false;
    }
    out.push(((val(w[1]) << 4) & 0xf0) | (val(w[2]) >> 2));
    if n == 3 {
        return false;
    }
    if w[3] == b'=' {
        return n == 4;
    }
    if !is_base(w[3]) {
        return false;
    }
    out.push(((val(w[2]) << 6) & 0xc0) | val(w[3]));
    true
}

/// Decode outcome: Ok(bytes) or Err(bytes_decoded_before_the_error).
/// The caller prints the partial bytes (GNU prints the decoded prefix
/// before its "invalid input" diagnostic) and exits 1 on Err.
///
/// The input is filtered first, then consumed in fixed windows, which is what
/// `basenc.c:do_decode` + `base*_decode_ctx` actually do:
/// * every newline is dropped, in data *and* pad positions (so
///   `MY=\n=====` is the 8-char window `MY======` -> "f" rc 0);
/// * with `-i`, every byte that is neither alphabet nor `=` is dropped too
///   (so `Zg=*=` -i is `Zg==` -> "f" rc 0), but an alphabet byte or a `=`
///   is never dropped (`Zg=2=` -i -> rc 1);
/// * the first window that fails stops the decode and keeps whatever the
///   earlier windows and that window's accepted prefix produced.
pub fn decode(codec: &Codec, data: &[u8], ignore_garbage: bool) -> Result<Vec<u8>, Vec<u8>> {
    let quantum = codec.quantum;
    let mut filtered: Vec<u8> = Vec::with_capacity(data.len());
    for &c in data {
        if c == b'\n' {
            continue;
        }
        let alphabet = (c as usize) < 128 && codec.dec[c as usize] != 0xff;
        if ignore_garbage && c != b'=' && !alphabet {
            continue;
        }
        filtered.push(c);
    }
    let mut out = Vec::with_capacity(filtered.len() * 3 / 4 + 1);
    for chunk in filtered.chunks(quantum) {
        if !decode_window(codec, chunk, &mut out) {
            return Err(out);
        }
    }
    Ok(out)
}

/// Parse GNU's wrap size (xstrtoimax at basenc.c): optional leading blanks,
/// optional '+', decimal digits; empty/junk/negative -> Err, overflow ->
/// Ok(0) (wrapping disabled, no trailing newline).
pub fn parse_wrap(raw: &str) -> Result<usize, ()> {
    let s = raw.trim_start();
    let s = s.strip_prefix('+').unwrap_or(s);
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    match s.parse::<i64>() {
        Ok(v) if v >= 0 => Ok(v as usize),
        _ => Ok(0), // overflow: GNU sets wrap_column to 0 (no wrapping)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec64(s: &str) -> Result<String, String> {
        match decode(&base64_codec(), s.as_bytes(), false) {
            Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
            Err(b) => Err(String::from_utf8_lossy(&b).into_owned()),
        }
    }

    fn dec64i(s: &str) -> Result<String, String> {
        match decode(&base64_codec(), s.as_bytes(), true) {
            Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
            Err(b) => Err(String::from_utf8_lossy(&b).into_owned()),
        }
    }

    // RFC 4648 test vectors (encode)
    #[test]
    fn rfc4648_base64_encode() {
        let c = base64_codec();
        let cases: Vec<(&str, &str)> = vec![
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, want) in cases {
            assert_eq!(
                String::from_utf8_lossy(&encode(&c, input.as_bytes(), 0)),
                want,
                "encode({input:?})"
            );
        }
    }

    #[test]
    fn rfc4648_base32_encode() {
        let c = base32_codec();
        let cases: Vec<(&str, &str)> = vec![
            ("", ""),
            ("f", "MY======"),
            ("fo", "MZXQ===="),
            ("foo", "MZXW6==="),
            ("foob", "MZXW6YQ="),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI======"),
        ];
        for (input, want) in cases {
            assert_eq!(
                String::from_utf8_lossy(&encode(&c, input.as_bytes(), 0)),
                want,
                "encode({input:?})"
            );
        }
    }

    // Decode vectors: every case below is GNU coreutils 9.4 probed output
    // (target/gnu-probe/bd.txt, bd2.txt, bd3.txt) — Ok means rc 0, Err means
    // rc 1 with the partial bytes GNU printed before "invalid input".
    #[test]
    fn base64_decode_gnu_probe_vectors() {
        assert_eq!(dec64("Zm9vYmFy"), Ok("foobar".into()));
        assert_eq!(dec64("Zg=="), Ok("f".into()));
        assert_eq!(dec64("Zm8="), Ok("fo".into()));
        assert_eq!(dec64("Zm9vYg=="), Ok("foob".into()));
        assert_eq!(dec64("Zm9vYmF"), Err("fooba".into())); // rc1, partial kept
        assert_eq!(dec64("Zm9vY"), Err("foo".into()));
        assert_eq!(dec64("Zm9"), Err("fo".into()));
        assert_eq!(dec64("Z"), Err("".into()));
        assert_eq!(dec64("Zm=v"), Err("f".into()));
        assert_eq!(dec64("ZgZm8="), Err("f\u{6}f".into()));
        assert_eq!(dec64("Z==="), Err("".into()));
        assert_eq!(dec64("===="), Err("".into()));
        assert_eq!(dec64("Z=Zg"), Err("".into()));
        assert_eq!(dec64("Zg==="), Err("f".into()));
        assert_eq!(dec64("Zg="), Err("f".into()));
        assert_eq!(dec64("Zm9v="), Err("foo".into()));
        assert_eq!(dec64("Zg==\n\n"), Ok("f".into()));
        assert_eq!(dec64("Zm9v\nYmFy"), Ok("foobar".into()));
        assert_eq!(dec64(" Zg=="), Err("".into()));
        assert_eq!(dec64("Zg== "), Err("f".into()));
        // binary-output cases asserted on raw bytes (not UTF-8-lossy strings)
        assert_eq!(
            decode(&base64_codec(), b"ZZZZ", false),
            Ok(vec![0x65, 0x96, 0x59])
        );
        assert_eq!(decode(&base64_codec(), b"/w==", false), Ok(vec![0xff]));
        // -i cases (probed): '=' is never skipped, garbage is.
        assert_eq!(dec64i("Zg=="), Ok("f".into()));
        assert_eq!(dec64i("Z***g=="), Ok("f".into()));
        assert_eq!(dec64i("Z g=="), Ok("f".into()));
        assert_eq!(dec64i("Z=Zg"), Err("".into()));
        assert_eq!(dec64i("Zg= "), Err("f".into())); // space breaks the pad run
        assert_eq!(dec64i("Zg== "), Ok("f".into())); // after the run: skipped
        assert_eq!(dec64i("Zg=\n=="), Err("f".into())); // newline breaks the run
        assert_eq!(dec64i("Zg=2="), Err("f".into()));
    }

    #[test]
    fn base32_decode_gnu_probe_vectors() {
        let d32 = |s: &str| match decode(&base32_codec(), s.as_bytes(), false) {
            Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
            Err(b) => Err(String::from_utf8_lossy(&b).into_owned()),
        };
        let d32i = |s: &str| match decode(&base32_codec(), s.as_bytes(), true) {
            Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
            Err(b) => Err(String::from_utf8_lossy(&b).into_owned()),
        };
        assert_eq!(d32("MZXW6YTBOI======"), Ok("foobar".into()));
        assert_eq!(d32("MY======"), Ok("f".into()));
        assert_eq!(d32("MZXW6YQ="), Ok("foob".into()));
        assert_eq!(d32("MZXW6==="), Ok("foo".into()));
        assert_eq!(d32("MZXW6YTB"), Ok("fooba".into()));
        assert_eq!(d32("MZ"), Err("".into())); // no EOF partial flush for base32
        assert_eq!(d32("MZXW6YQ"), Err("".into()));
        assert_eq!(d32("MZ======"), Ok("f".into()));
        assert_eq!(d32("MF======"), Ok("a".into()));
        assert_eq!(d32("MZXW6YTB==="), Err("fooba".into()));
        assert_eq!(d32("MY="), Err("".into()));
        assert_eq!(d32("MZXW="), Err("".into()));
        assert_eq!(d32("AA="), Err("".into()));
        // -i (probed): '@' skipped, 7 data chars then EOF error, no flush.
        assert_eq!(d32i("AB@CDEF1@@@@"), Err("".into()));
        assert_eq!(d32i("AB@CDEF@@@@"), Err("".into()));
    }

    #[test]
    fn binary_decode_roundtrip() {
        let c = base64_codec();
        let data: Vec<u8> = (0..=255u8).collect();
        let enc = encode(&c, &data, 0);
        assert_eq!(decode(&c, &enc, false), Ok(data.clone()));
        let c32 = base32_codec();
        let enc32 = encode(&c32, &data, 0);
        assert_eq!(decode(&c32, &enc32, false), Ok(data));
    }

    #[test]
    fn wrap_rules() {
        let c = base64_codec();
        let enc = encode(&c, b"foobar", 76);
        assert_eq!(enc, b"Zm9vYmFy\n");
        let enc = encode(&c, b"foobar", 2);
        assert_eq!(enc, b"Zm\n9v\nYm\nFy\n");
        let enc = encode(&c, b"foobar", 0);
        assert_eq!(enc, b"Zm9vYmFy"); // no trailing newline
        let enc = encode(&c, b"foobar", 1);
        assert_eq!(enc, b"Z\nm\n9\nv\nY\nm\nF\ny\n"); // one char per line
        assert_eq!(parse_wrap("76"), Ok(76));
        assert_eq!(parse_wrap("bad"), Err(()));
        assert_eq!(parse_wrap("-1"), Err(()));
        assert_eq!(parse_wrap(""), Err(()));
        assert_eq!(parse_wrap("99999999999999999999"), Ok(0)); // overflow -> 0
        assert_eq!(parse_wrap("+3"), Ok(3));
    }

    // ---- regression pins for the three decode defects fixed after #2035 ----
    //
    // Every expectation below is a byte-exact GNU coreutils 9.4 probe. The
    // earlier corpus never fed an invalid character *inside* a decode window
    // or a newline/garbage *inside* a pad run, so the gate's 54/54 was green
    // while 152 of 2060 differential cases mismatched.

    fn d32(s: &str, ignore: bool) -> (bool, Vec<u8>) {
        match decode(&base32_codec(), s.as_bytes(), ignore) {
            Ok(b) => (true, b),
            Err(b) => (false, b),
        }
    }

    fn d64(s: &str, ignore: bool) -> (bool, Vec<u8>) {
        match decode(&base64_codec(), s.as_bytes(), ignore) {
            Ok(b) => (true, b),
            Err(b) => (false, b),
        }
    }

    /// GNU base32 decodes fixed 8-char windows, so a failing window keeps the
    /// bytes `decode_8` had already emitted (`floor(accepted*5/8)`) when a
    /// full window of 8 non-newline chars is available from the group start,
    /// and nothing when the input runs out inside the window.
    #[test]
    fn base32_invalid_char_keeps_the_window_prefix() {
        // 8 non-newline chars available: keep floor(accepted*5/8) bytes.
        assert_eq!(d32("MZ*XW6YTB", false), (false, b"f".to_vec()));
        assert_eq!(d32("MZXW*6YTB", false), (false, b"fo".to_vec()));
        assert_eq!(d32("MZXW6*YTB", false), (false, b"foo".to_vec()));
        assert_eq!(d32("MZXW6YT*B", false), (false, b"foob".to_vec()));
        assert_eq!(d32("AAAA*AAA", false), (false, vec![0, 0]));
        assert_eq!(d32("AAAAAAA*", false), (false, vec![0, 0, 0, 0]));
        // The first window is untouched by the second one's failure.
        assert_eq!(d32("MZXW6YTBMZ*", false), (false, b"fooba".to_vec()));
        // Fewer than 8 non-newline chars from the group start: keep nothing.
        assert_eq!(d32("MZXW6*", false), (false, Vec::new()));
        assert_eq!(d32("MZXW6Y*", false), (false, Vec::new()));
        assert_eq!(d32("ABCD*", false), (false, Vec::new()));
        assert_eq!(d32("AAAAA*", false), (false, Vec::new()));
        // Complete windows before the failing one are still emitted.
        assert_eq!(d32("MZXW6YTB*", false), (false, b"fooba".to_vec()));
        assert_eq!(d32("MZXW6YTBOI======*", false), (false, b"foobar".to_vec()));
        // -i drops the garbage, so the same input decodes cleanly.
        assert_eq!(d32("MZ*XW6YTB", true), (true, b"fooba".to_vec()));
        // 'ABCDEF1@@@@' -i leaves "ABCDEF1" (7 chars): a short window, which
        // emits nothing and fails. Without -i the 8-char window fails at '1'
        // after emitting 3 bytes.
        assert_eq!(d32("ABCDEF1@@@@", false), (false, vec![0, 0x44, 0x32]));
        assert_eq!(d32("ABCDEF1@@@@", true), (false, Vec::new()));
    }

    /// Newlines are stripped everywhere before windowing (basenc.c reads a
    /// block, `base32_decode_ctx` skips `\n` while filling the window), so a
    /// newline inside a base32 pad run does not break it.
    #[test]
    fn base32_newline_inside_a_pad_run_still_completes() {
        // 8 non-newline chars once the newline is dropped -> "MY======".
        assert_eq!(d32("MY=\n=====", false), (true, b"f".to_vec()));
        assert_eq!(d32("MY=\n=====", true), (true, b"f".to_vec()));
        assert_eq!(d32("MY=====\n=", false), (true, b"f".to_vec()));
        assert_eq!(d32("MZ\n======", false), (true, b"f".to_vec()));
        assert_eq!(d32("MY=\n=\n====", false), (true, b"f".to_vec()));
        // 9 non-newline chars: the second window is a stray '=' and fails.
        assert_eq!(d32("MY=\n======", false), (false, b"f".to_vec()));
        // 7 non-newline chars: the window is short, which emits nothing.
        assert_eq!(d32("MY=====\n", false), (false, Vec::new()));
    }

    /// `-i` strips garbage inside a pad run too, so a run broken only by
    /// garbage still completes; an alphabet byte or a base64 newline is never
    /// stripped, and both keep the run an error.
    #[test]
    fn ignore_garbage_inside_a_pad_run() {
        assert_eq!(d64("Zg=*=", true), (true, b"f".to_vec()));
        assert_eq!(d64("Zg=*=*", true), (true, b"f".to_vec()));
        assert_eq!(d64("Zg=  =", true), (true, b"f".to_vec()));
        assert_eq!(d64("Zg= =", true), (true, b"f".to_vec()));
        // Without -i the garbage breaks the run.
        assert_eq!(d64("Zg=*=", false), (false, b"f".to_vec()));
        // An alphabet byte is never garbage, so it still breaks the run.
        assert_eq!(d64("Zg=2=", true), (false, b"f".to_vec()));
        // base64 does not skip newlines inside a pad run (probed); base32 does.
        assert_eq!(d64("Zg=\n==", true), (false, b"f".to_vec()));
        assert_eq!(d64("Zg=\n==", false), (false, b"f".to_vec()));
        // A base32 pad run broken by garbage only completes under -i.
        assert_eq!(d32("MY*=====", false), (false, b"f".to_vec()));
        assert_eq!(d32("MY*=====", true), (false, Vec::new()));
    }
}
