//! libmagic's builtin text tests (#1984): `encoding.c` (character-set
//! detection), the line-terminator half of `ascmagic.c`, `is_json.c`,
//! `is_csv.c` and `is_tar.c`, ported rule for rule.

/// encoding.c text_chars: F never in text, T plain ASCII text, I ISO-8859
/// text, X non-ISO extended ASCII (Mac, IBM PC).
const F: u8 = 0;
const T: u8 = 1;
const I: u8 = 2;
const X: u8 = 3;

#[rustfmt::skip]
const TEXT_CHARS: [u8; 256] = [
    F, F, F, F, F, F, F, T, T, T, T, T, T, T, F, F, // 0x0X
    F, F, F, F, F, F, F, F, F, F, F, T, F, F, F, F, // 0x1X
    T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, // 0x2X
    T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, // 0x3X
    T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, // 0x4X
    T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, // 0x5X
    T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, // 0x6X
    T, T, T, T, T, T, T, T, T, T, T, T, T, T, T, F, // 0x7X
    X, X, X, X, X, T, X, X, X, X, X, X, X, X, X, X, // 0x8X
    X, X, X, X, X, X, X, X, X, X, X, X, X, X, X, X, // 0x9X
    I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, // 0xaX
    I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, // 0xbX
    I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, // 0xcX
    I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, // 0xdX
    I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, // 0xeX
    I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, I, // 0xfX
];

/// The dd(1) EBCDIC -> ASCII table from encoding.c.
#[rustfmt::skip]
const EBCDIC_TO_ASCII: [u8; 256] = [
      0,   1,   2,   3, 156,   9, 134, 127, 151, 141, 142,  11,  12,  13,  14,  15,
     16,  17,  18,  19, 157, 133,   8, 135,  24,  25, 146, 143,  28,  29,  30,  31,
    128, 129, 130, 131, 132,  10,  23,  27, 136, 137, 138, 139, 140,   5,   6,   7,
    144, 145,  22, 147, 148, 149, 150,   4, 152, 153, 154, 155,  20,  21, 158,  26,
    b' ', 160, 161, 162, 163, 164, 165, 166, 167, 168, 213, b'.', b'<', b'(', b'+', b'|',
    b'&', 169, 170, 171, 172, 173, 174, 175, 176, 177, b'!', b'$', b'*', b')', b';', b'~',
    b'-', b'/', 178, 179, 180, 181, 182, 183, 184, 185, 203, b',', b'%', b'_', b'>', b'?',
    186, 187, 188, 189, 190, 191, 192, 193, 194, b'`', b':', b'#', b'@', b'\'', b'=', b'"',
    195, b'a', b'b', b'c', b'd', b'e', b'f', b'g', b'h', b'i', 196, 197, 198, 199, 200, 201,
    202, b'j', b'k', b'l', b'm', b'n', b'o', b'p', b'q', b'r', b'^', 204, 205, 206, 207, 208,
    209, 229, b's', b't', b'u', b'v', b'w', b'x', b'y', b'z', 210, 211, 212, b'[', 214, 215,
    216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227, 228, b']', 230, 231,
    b'{', b'A', b'B', b'C', b'D', b'E', b'F', b'G', b'H', b'I', 232, 233, 234, 235, 236, 237,
    b'}', b'J', b'K', b'L', b'M', b'N', b'O', b'P', b'Q', b'R', 238, 239, 240, 241, 242, 243,
    b'\\', 159, b'S', b'T', b'U', b'V', b'W', b'X', b'Y', b'Z', 244, 245, 246, 247, 248, 249,
    b'0', b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', 250, 251, 252, 253, 254, 255,
];

/// file_encoding()'s verdict on one buffer.
pub(super) struct Encoding {
    /// rv: 1 when the buffer looks like some text encoding.
    pub looks_text: bool,
    /// `code`, e.g. "ASCII" or "Unicode text, UTF-8".
    pub code: &'static str,
    /// `code_mime`, e.g. "us-ascii" ("binary" for non-text).
    pub code_mime: &'static str,
    /// `type`: "text" or "binary".
    pub kind: &'static str,
    /// The text decoded to one code point per character.
    pub ubuf: Vec<u32>,
}

/// LOOKS(ascii/latin1/extended): accept bytes whose class is allowed.
fn looks(buf: &[u8], allow: impl Fn(u8) -> bool, ubuf: &mut Vec<u32>) -> bool {
    ubuf.clear();
    for &b in buf {
        if !allow(TEXT_CHARS[b as usize]) {
            return false;
        }
        ubuf.push(b as u32);
    }
    true
}

const XX: u8 = 0xF1;
const AS: u8 = 0xF0;
const S1: u8 = 0x02;
const S2: u8 = 0x13;
const S3: u8 = 0x03;
const S4: u8 = 0x23;
const S5: u8 = 0x34;
const S6: u8 = 0x04;
const S7: u8 = 0x44;

/// golang utf8 `first` table (encoding.c).
fn utf8_first(b: u8) -> u8 {
    match b {
        0x00..=0x7F => AS,
        0x80..=0xC1 => XX,
        0xC2..=0xDF => S1,
        0xE0 => S2,
        0xE1..=0xEC | 0xEE | 0xEF => S3,
        0xED => S4,
        0xF0 => S5,
        0xF1..=0xF3 => S6,
        0xF4 => S7,
        _ => XX,
    }
}

/// accept_ranges[16]: (lo, hi) for the second byte; unset entries are 0.
fn accept_range(x: u8) -> (u8, u8) {
    match x >> 4 {
        0 => (0x80, 0xBF),
        1 => (0xA0, 0xBF),
        2 => (0x80, 0x9F),
        3 => (0x90, 0xBF),
        4 => (0x80, 0x8F),
        _ => (0, 0),
    }
}

/// file_looks_utf8(): -1 invalid, 0 odd controls, 1 7-bit, 2 UTF-8.
pub(super) fn looks_utf8(buf: &[u8], mut ubuf: Option<&mut Vec<u32>>) -> i32 {
    if let Some(u) = ubuf.as_deref_mut() {
        u.clear();
    }
    let mut gotone = false;
    let mut ctrl = false;
    let mut i = 0usize;
    let n = buf.len();
    while i < n {
        let b = buf[i];
        if b & 0x80 == 0 {
            if TEXT_CHARS[b as usize] != T {
                ctrl = true;
            }
            if let Some(u) = ubuf.as_deref_mut() {
                u.push(b as u32);
            }
        } else if b & 0x40 == 0 {
            return -1;
        } else {
            let x = utf8_first(b);
            let (lo, hi) = accept_range(x);
            if x == XX {
                return -1;
            }
            let (mut c, following) = if b & 0x20 == 0 {
                ((b & 0x1f) as u32, 1)
            } else if b & 0x10 == 0 {
                ((b & 0x0f) as u32, 2)
            } else if b & 0x08 == 0 {
                ((b & 0x07) as u32, 3)
            } else if b & 0x04 == 0 {
                ((b & 0x03) as u32, 4)
            } else if b & 0x02 == 0 {
                ((b & 0x01) as u32, 5)
            } else {
                return -1;
            };
            for k in 0..following {
                i += 1;
                if i >= n {
                    return if ctrl {
                        0
                    } else if gotone {
                        2
                    } else {
                        1
                    };
                }
                let cb = buf[i];
                if k == 0 && (cb < lo || cb > hi) {
                    return -1;
                }
                if cb & 0x80 == 0 || cb & 0x40 != 0 {
                    return -1;
                }
                c = (c << 6) + (cb & 0x3f) as u32;
            }
            if let Some(u) = ubuf.as_deref_mut() {
                u.push(c);
            }
            gotone = true;
        }
        i += 1;
    }
    if ctrl {
        0
    } else if gotone {
        2
    } else {
        1
    }
}

fn looks_ucs16(bf: &[u8], ubuf: &mut Vec<u32>) -> i32 {
    if bf.len() < 2 {
        return 0;
    }
    let bigend = match (bf[0], bf[1]) {
        (0xff, 0xfe) => false,
        (0xfe, 0xff) => true,
        _ => return 0,
    };
    ubuf.clear();
    let mut hi: u32 = 0;
    let mut i = 2usize;
    while i + 1 < bf.len() {
        let mut uc = if bigend {
            (bf[i + 1] as u32) | ((bf[i] as u32) << 8)
        } else {
            (bf[i] as u32) | ((bf[i + 1] as u32) << 8)
        };
        uc &= 0xffff;
        if uc == 0xfffe || uc == 0xffff || (0xfdd0..=0xfdef).contains(&uc) {
            return 0;
        }
        if hi != 0 {
            if !(0xdc00..=0xdfff).contains(&uc) {
                return 0;
            }
            uc = 0x10000 + 0x400 * (hi - 1) + (uc - 0xdc00);
            hi = 0;
        }
        if uc < 128 && TEXT_CHARS[uc as usize] != T {
            return 0;
        }
        ubuf.push(uc);
        if (0xd800..=0xdbff).contains(&uc) {
            hi = uc - 0xd800 + 1;
        }
        if (0xdc00..=0xdfff).contains(&uc) {
            return 0;
        }
        i += 2;
    }
    1 + bigend as i32
}

fn looks_ucs32(bf: &[u8], ubuf: &mut Vec<u32>) -> i32 {
    if bf.len() < 4 {
        return 0;
    }
    let bigend = match (bf[0], bf[1], bf[2], bf[3]) {
        (0xff, 0xfe, 0, 0) => false,
        (0, 0, 0xfe, 0xff) => true,
        _ => return 0,
    };
    ubuf.clear();
    let mut i = 4usize;
    while i + 3 < bf.len() {
        let w = [bf[i], bf[i + 1], bf[i + 2], bf[i + 3]];
        let c = if bigend {
            u32::from_be_bytes(w)
        } else {
            u32::from_le_bytes(w)
        };
        ubuf.push(c);
        if c == 0xfffe {
            return 0;
        }
        if c < 128 && TEXT_CHARS[c as usize] != T {
            return 0;
        }
        i += 4;
    }
    1 + bigend as i32
}

/// file_encoding(): classify the first `encoding_max` bytes.
pub(super) fn file_encoding(buf: &[u8], encoding_max: usize) -> Encoding {
    let buf = &buf[..buf.len().min(encoding_max)];
    let mut ubuf: Vec<u32> = Vec::new();
    let enc = |code: &'static str, mime: &'static str, ubuf: Vec<u32>| Encoding {
        looks_text: true,
        code,
        code_mime: mime,
        kind: "text",
        ubuf,
    };
    if looks(buf, |t| t == T, &mut ubuf) {
        // looks_utf7 (it leaves no decoded text behind)
        if buf.len() > 4
            && buf[0] == b'+'
            && buf[1] == b'/'
            && buf[2] == b'v'
            && matches!(buf[3], b'8' | b'9' | b'+' | b'/')
        {
            return enc("Unicode text, UTF-7", "utf-7", Vec::new());
        }
        return enc("ASCII", "us-ascii", ubuf);
    }
    if buf.len() > 3 && buf[..3] == [0xef, 0xbb, 0xbf] && looks_utf8(&buf[3..], Some(&mut ubuf)) > 0
    {
        return enc("Unicode text, UTF-8 (with BOM)", "utf-8", ubuf);
    }
    if looks_utf8(buf, Some(&mut ubuf)) > 1 {
        return enc("Unicode text, UTF-8", "utf-8", ubuf);
    }
    match looks_ucs32(buf, &mut ubuf) {
        1 => return enc("Unicode text, UTF-32, little-endian", "utf-32le", ubuf),
        2 => return enc("Unicode text, UTF-32, big-endian", "utf-32be", ubuf),
        _ => {}
    }
    match looks_ucs16(buf, &mut ubuf) {
        1 => return enc("Unicode text, UTF-16, little-endian", "utf-16le", ubuf),
        2 => return enc("Unicode text, UTF-16, big-endian", "utf-16be", ubuf),
        _ => {}
    }
    if looks(buf, |t| t == T || t == I, &mut ubuf) {
        return enc("ISO-8859", "iso-8859-1", ubuf);
    }
    if looks(buf, |t| t != F, &mut ubuf) {
        return enc("Non-ISO extended-ASCII", "unknown-8bit", ubuf);
    }
    let nbuf: Vec<u8> = buf.iter().map(|&b| EBCDIC_TO_ASCII[b as usize]).collect();
    if looks(&nbuf, |t| t == T, &mut ubuf) {
        return enc("EBCDIC", "ebcdic", ubuf);
    }
    if looks(&nbuf, |t| t == T || t == I, &mut ubuf) {
        return enc("International EBCDIC", "ebcdic", ubuf);
    }
    Encoding {
        looks_text: false,
        code: "unknown",
        code_mime: "binary",
        kind: "binary",
        ubuf,
    }
}

/// trim_nuls(): drop trailing NULs but keep at least one byte.
pub(super) fn trim_nuls(buf: &[u8]) -> usize {
    let mut n = buf.len();
    while n > 1 && buf[n - 1] == 0 {
        n -= 1;
    }
    n
}

/// encode_utf8(): the decoded text back as UTF-8 for the text magic tests
/// (`None` for a code point beyond 0x7fffffff).
pub(super) fn encode_utf8(ubuf: &[u32]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(ubuf.len());
    for &c in ubuf {
        if c <= 0x7f {
            out.push(c as u8);
            continue;
        }
        let (lead, tail) = if c <= 0x7ff {
            ((c >> 6) + 0xc0, 1)
        } else if c <= 0xffff {
            ((c >> 12) + 0xe0, 2)
        } else if c <= 0x1f_ffff {
            ((c >> 18) + 0xf0, 3)
        } else if c <= 0x3ff_ffff {
            ((c >> 24) + 0xf8, 4)
        } else if c <= 0x7fff_ffff {
            ((c >> 30) + 0xfc, 5)
        } else {
            return None;
        };
        out.push(lead as u8);
        for k in (0..tail).rev() {
            out.push((((c >> (6 * k)) & 0x3f) + 0x80) as u8);
        }
    }
    Some(out)
}

/// The ascmagic.c line scan: the suffix after "<code> text" in the
/// description (`, with very long lines (N)`, the terminator list, escape
/// sequences, overstriking).
pub(super) fn text_details(ubuf: &[u32]) -> String {
    const MAXLINELEN: usize = 300;
    let mut n_crlf = 0usize;
    let mut n_lf = 0usize;
    let mut n_cr = 0usize;
    let mut n_nel = 0usize;
    let mut seen_cr = false;
    let mut has_escapes = false;
    let mut has_backspace = false;
    // last_line_end starts at (size_t)-1, so "i > last + MAXLINELEN"
    // wraps: model it as an Option.
    let mut last_line_end: Option<usize> = None;
    let mut has_long_lines = 0usize;
    for (i, &c) in ubuf.iter().enumerate() {
        if c == u32::from(b'\n') {
            if seen_cr {
                n_crlf += 1;
            } else {
                n_lf += 1;
            }
            last_line_end = Some(i);
        } else if seen_cr {
            n_cr += 1;
        }
        seen_cr = c == u32::from(b'\r');
        if seen_cr {
            last_line_end = Some(i);
        }
        if c == 0x85 {
            n_nel += 1;
            last_line_end = Some(i);
        }
        let start = last_line_end.unwrap_or(usize::MAX);
        if i > start.wrapping_add(MAXLINELEN) {
            let ll = i.wrapping_sub(start);
            if ll > has_long_lines {
                has_long_lines = ll;
            }
        }
        if c == 0x1b {
            has_escapes = true;
        }
        if c == 0x08 {
            has_backspace = true;
        }
    }
    let mut s = String::new();
    if has_long_lines != 0 {
        s.push_str(&format!(", with very long lines ({has_long_lines})"));
    }
    let none = n_crlf == 0 && n_cr == 0 && n_nel == 0 && n_lf == 0;
    if none || n_crlf != 0 || n_cr != 0 || n_nel != 0 {
        s.push_str(", with");
        if none {
            s.push_str(" no");
        } else {
            if n_crlf != 0 {
                s.push_str(" CRLF");
                if n_cr != 0 || n_lf != 0 || n_nel != 0 {
                    s.push(',');
                }
            }
            if n_cr != 0 {
                s.push_str(" CR");
                if n_lf != 0 || n_nel != 0 {
                    s.push(',');
                }
            }
            if n_lf != 0 {
                s.push_str(" LF");
                if n_nel != 0 {
                    s.push(',');
                }
            }
            if n_nel != 0 {
                s.push_str(" NEL");
            }
        }
        s.push_str(" line terminators");
    }
    if has_escapes {
        s.push_str(", with escape sequences");
    }
    if has_backspace {
        s.push_str(", with overstriking");
    }
    s
}

// ----------------------------------------------------------------------
// is_json.c
// ----------------------------------------------------------------------

const JSON_ARRAY: usize = 0;
const JSON_CONSTANT: usize = 1;
const JSON_NUMBER: usize = 2;
const JSON_OBJECT: usize = 3;
const JSON_STRING: usize = 4;
const JSON_ARRAYN: usize = 5;

fn json_isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\n' | b'\r' | b'\t')
}

fn json_skip_space(b: &[u8], mut uc: usize) -> usize {
    while uc < b.len() && json_isspace(b[uc]) {
        uc += 1;
    }
    uc
}

fn json_parse_string(b: &[u8], ucp: &mut usize) -> bool {
    let ue = b.len();
    let mut uc = *ucp;
    while uc < ue {
        let c = b[uc];
        uc += 1;
        match c {
            0 => break,
            b'\\' => {
                if uc == ue {
                    break;
                }
                let e = b[uc];
                uc += 1;
                match e {
                    0 => break,
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => continue,
                    b'u' => {
                        if ue - uc < 4 {
                            uc = ue;
                            break;
                        }
                        let mut ok = true;
                        for _ in 0..4 {
                            let h = b[uc];
                            uc += 1;
                            if !h.is_ascii_hexdigit() {
                                ok = false;
                                break;
                            }
                        }
                        if !ok {
                            break;
                        }
                        continue;
                    }
                    _ => break,
                }
            }
            b'"' => {
                *ucp = uc;
                return true;
            }
            _ => continue,
        }
    }
    *ucp = uc;
    false
}

fn json_parse_array(b: &[u8], ucp: &mut usize, st: &mut [usize; 6], lvl: usize) -> bool {
    let ue = b.len();
    let mut uc = *ucp;
    while uc < ue {
        uc = json_skip_space(b, uc);
        if uc == ue {
            break;
        }
        if b[uc] == b']' {
            st[JSON_ARRAYN] += 1;
            *ucp = uc + 1;
            return true;
        }
        if !json_parse(b, &mut uc, st, lvl + 1) {
            break;
        }
        if uc == ue {
            break;
        }
        match b[uc] {
            b',' => {
                uc += 1;
                continue;
            }
            b']' => {
                st[JSON_ARRAYN] += 1;
                *ucp = uc + 1;
                return true;
            }
            _ => break,
        }
    }
    *ucp = uc;
    false
}

fn json_parse_object(b: &[u8], ucp: &mut usize, st: &mut [usize; 6], lvl: usize) -> bool {
    let ue = b.len();
    let mut uc = *ucp;
    while uc < ue {
        uc = json_skip_space(b, uc);
        if uc == ue {
            break;
        }
        if b[uc] == b'}' {
            *ucp = uc + 1;
            return true;
        }
        let c = b[uc];
        uc += 1;
        if c != b'"' {
            break;
        }
        if !json_parse_string(b, &mut uc) {
            break;
        }
        uc = json_skip_space(b, uc);
        if uc == ue {
            break;
        }
        let c = b[uc];
        uc += 1;
        if c != b':' {
            break;
        }
        if !json_parse(b, &mut uc, st, lvl + 1) {
            break;
        }
        if uc == ue {
            break;
        }
        let c = b[uc];
        uc += 1;
        match c {
            b',' => continue,
            b'}' => {
                *ucp = uc;
                return true;
            }
            _ => {
                *ucp = uc - 1;
                return false;
            }
        }
    }
    *ucp = uc;
    false
}

fn json_parse_number(b: &[u8], ucp: &mut usize) -> bool {
    let ue = b.len();
    let mut uc = *ucp;
    let mut got = false;
    if uc == ue {
        return false;
    }
    'out: {
        if b[uc] == b'-' {
            uc += 1;
        }
        while uc < ue && b[uc].is_ascii_digit() {
            uc += 1;
            got = true;
        }
        if uc == ue {
            break 'out;
        }
        if b[uc] == b'.' {
            uc += 1;
        }
        while uc < ue && b[uc].is_ascii_digit() {
            uc += 1;
            got = true;
        }
        if uc == ue {
            break 'out;
        }
        if got && (b[uc] == b'e' || b[uc] == b'E') {
            uc += 1;
            got = false;
            if uc == ue {
                break 'out;
            }
            if b[uc] == b'+' || b[uc] == b'-' {
                uc += 1;
            }
            while uc < ue && b[uc].is_ascii_digit() {
                uc += 1;
                got = true;
            }
        }
    }
    *ucp = uc;
    got
}

/// json_parse_const(): `uc` sits just past the first letter of `word`.
fn json_parse_const(b: &[u8], ucp: &mut usize, word: &[u8]) -> bool {
    let ue = b.len();
    let mut uc = *ucp;
    // *ucp += --len - 1, with len = sizeof(word) (NUL included)
    *ucp = (*ucp + word.len() - 1).min(ue);
    let mut k = 1usize;
    while uc < ue && k < word.len() {
        if b[uc] != word[k] {
            return false;
        }
        uc += 1;
        k += 1;
    }
    true
}

fn json_parse(b: &[u8], ucp: &mut usize, st: &mut [usize; 6], lvl: usize) -> bool {
    let ue = b.len();
    let mut uc = json_skip_space(b, *ucp);
    let mut rv = false;
    if uc != ue {
        if lvl > 500 {
            return false;
        }
        let c = b[uc];
        uc += 1;
        let t = match c {
            b'"' => {
                rv = json_parse_string(b, &mut uc);
                JSON_STRING
            }
            b'[' => {
                rv = json_parse_array(b, &mut uc, st, lvl + 1);
                JSON_ARRAY
            }
            b'{' => {
                rv = json_parse_object(b, &mut uc, st, lvl + 1);
                JSON_OBJECT
            }
            b't' => {
                rv = json_parse_const(b, &mut uc, b"true");
                JSON_CONSTANT
            }
            b'f' => {
                rv = json_parse_const(b, &mut uc, b"false");
                JSON_CONSTANT
            }
            b'n' => {
                rv = json_parse_const(b, &mut uc, b"null");
                JSON_CONSTANT
            }
            _ => {
                uc -= 1;
                rv = json_parse_number(b, &mut uc);
                JSON_NUMBER
            }
        };
        if rv {
            st[t] += 1;
        }
        uc = json_skip_space(b, uc);
    }
    *ucp = uc;
    rv
}

/// file_is_json(): 0 not JSON, 1 JSON, 2 newline-delimited JSON.
pub(super) fn json_kind(b: &[u8]) -> i32 {
    let mut st = [0usize; 6];
    let mut uc = 0usize;
    let first = json_skip_space(b, 0);
    if !json_parse(b, &mut uc, &mut st, 0) {
        return 0;
    }
    let structured = st[JSON_ARRAYN] != 0 || st[JSON_OBJECT] != 0;
    if uc == b.len() {
        return if structured { 1 } else { 0 };
    }
    // lvl 0: a second value of the same opening kind makes it NDJSON
    if first < b.len() && b[first] == b[uc] && json_parse(b, &mut uc, &mut st, 1) {
        return if st[JSON_ARRAYN] != 0 || st[JSON_OBJECT] != 0 {
            2
        } else {
            0
        };
    }
    0
}

// ----------------------------------------------------------------------
// is_csv.c (CSV_LINES == 10)
// ----------------------------------------------------------------------

fn eatquote(b: &[u8], mut uc: usize) -> usize {
    let mut quote = false;
    while uc < b.len() {
        let c = b[uc];
        uc += 1;
        if c != b'"' {
            if quote {
                return uc - 1;
            }
            continue;
        }
        quote = !quote;
    }
    b.len()
}

pub(super) fn looks_csv(b: &[u8]) -> bool {
    let (mut nf, mut tf, mut nl) = (0usize, 0usize, 0usize);
    let mut uc = 0usize;
    while uc < b.len() {
        let c = b[uc];
        uc += 1;
        match c {
            b'"' => uc = eatquote(b, uc),
            b',' => nf += 1,
            b'\n' => {
                nl += 1;
                if nl == 10 {
                    return tf != 0 && tf == nf;
                }
                if tf == 0 {
                    if nf == 0 {
                        return false;
                    }
                    tf = nf;
                } else if tf != nf {
                    return false;
                }
                nf = 0;
            }
            _ => {}
        }
    }
    tf != 0 && nl >= 2
}

// ----------------------------------------------------------------------
// is_tar.c
// ----------------------------------------------------------------------

/// from_oct(): -1 for an all-blank or non-octal field. Like the C code
/// the blank skip may run past the `digs`-byte field into the record.
fn from_oct(rec: &[u8], start: usize, mut digs: usize) -> i64 {
    let isspace = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
    if digs == 0 {
        return -1;
    }
    let mut i = start;
    while i < rec.len() && isspace(rec[i]) {
        i += 1;
        if digs == 0 {
            return -1;
        }
        digs -= 1;
    }
    let mut value: i64 = 0;
    while digs > 0 && i < rec.len() && (b'0'..=b'7').contains(&rec[i]) {
        value = (value << 3) | (rec[i] - b'0') as i64;
        i += 1;
        digs -= 1;
    }
    if digs > 0 && i < rec.len() && rec[i] != 0 && !isspace(rec[i]) {
        return -1;
    }
    value
}

/// is_tar(): 0 not tar, 1 old UNIX tar, 2 POSIX ustar, 3 GNU tar.
pub(super) fn tar_kind(buf: &[u8]) -> i32 {
    if buf.len() < 512 {
        return 0;
    }
    let name = &buf[..100];
    if let Some(nul) = name.iter().position(|&c| c == 0) {
        const GPKG: &[u8] = b"/gpkg-1";
        if nul > GPKG.len() && &name[nul - GPKG.len()..nul] == GPKG {
            return 0;
        }
    }
    let recsum = from_oct(&buf[..512], 148, 8);
    let mut sum: i64 = buf[..512].iter().map(|&c| c as i64).sum();
    sum -= buf[148..156].iter().map(|&c| c as i64).sum::<i64>();
    sum += (b' ' as i64) * 8;
    if sum != recsum {
        return 0;
    }
    // strncmp(magic, GNUTMAGIC/TMAGIC, 8): compare up to the first NUL
    let strncmp_eq = |field: &[u8], want: &[u8]| -> bool {
        let padded = want.iter().copied().chain(std::iter::repeat(0));
        for (a, b) in field.iter().copied().take(8).zip(padded) {
            if a != b {
                return false;
            }
            if a == 0 {
                return true;
            }
        }
        true
    };
    let magic = &buf[257..265];
    if strncmp_eq(magic, b"ustar  \0") {
        return 3;
    }
    if strncmp_eq(magic, b"ustar\0") {
        return 2;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_follow_encoding_c() {
        let e = file_encoding(b"hello\n", 65536);
        assert_eq!((e.code, e.code_mime), ("ASCII", "us-ascii"));
        let e = file_encoding("caf\u{e9}\n".as_bytes(), 65536);
        assert_eq!(e.code, "Unicode text, UTF-8");
        let e = file_encoding(b"\xef\xbb\xbfbom\n", 65536);
        assert_eq!(e.code, "Unicode text, UTF-8 (with BOM)");
        let e = file_encoding(b"caf\xe9\n", 65536);
        assert_eq!((e.code, e.code_mime), ("ISO-8859", "iso-8859-1"));
        let e = file_encoding(b"caf\x80\n", 65536);
        assert_eq!(e.code_mime, "unknown-8bit");
        let e = file_encoding(b"\xff\xfeh\x00i\x00\n\x00", 65536);
        assert_eq!(e.code, "Unicode text, UTF-16, little-endian");
        assert_eq!(e.ubuf, vec![0x68, 0x69, 0x0a]);
        let e = file_encoding(b"h\x00e\x00l\x00", 65536);
        assert!(!e.looks_text);
        assert_eq!(e.kind, "binary");
        let e = file_encoding(b"\xc8\x85\x93\x93\x96\x25", 65536);
        assert_eq!(e.code_mime, "unknown-8bit");
    }

    #[test]
    fn line_details_follow_ascmagic() {
        let u = |s: &[u8]| s.iter().map(|&c| c as u32).collect::<Vec<u32>>();
        assert_eq!(text_details(&u(b"a\n")), "");
        assert_eq!(text_details(&u(b"ab")), ", with no line terminators");
        assert_eq!(
            text_details(&u(b"a\r\nb\nc\rd\n")),
            ", with CRLF, CR, LF line terminators"
        );
        assert_eq!(text_details(&u(b"esc\x1b[1m\n")), ", with escape sequences");
        let mut long = vec![b'x'; 301];
        long.push(b'\n');
        assert_eq!(text_details(&u(&long)), ", with very long lines (301)");
        let mut exact = vec![b'x'; 300];
        exact.push(b'\n');
        assert_eq!(text_details(&u(&exact)), "");
    }

    #[test]
    fn json_csv_and_tar_detectors() {
        assert_eq!(json_kind(b"{\"k\": 1}\n"), 1);
        assert_eq!(json_kind(b"{\"a\":1}\n{\"b\":2}\n"), 2);
        assert_eq!(json_kind(b"[1, 2, 3]\n"), 1);
        assert_eq!(json_kind(b"\"str\"\n"), 0);
        assert_eq!(json_kind(b"123\n"), 0);
        // an unterminated object is not JSON (is_json.c needs the close)
        assert_eq!(json_kind(b"{\"a\": tru"), 0);
        assert_eq!(json_kind(b"[tru"), 0);
        assert_eq!(json_kind(b"[true]"), 1);
        assert!(looks_csv(b"a,b,c\n1,2,3\n4,5,6\n"));
        assert!(!looks_csv(b"a,b\n"));
        assert!(!looks_csv(b"a;b\n1;2\n"));
        let mut hdr = vec![0u8; 512];
        hdr[..5].copy_from_slice(b"t.txt");
        hdr[257..265].copy_from_slice(b"ustar  \0");
        hdr[148..156].copy_from_slice(b"        ");
        let sum: u32 = hdr.iter().map(|&c| c as u32).sum();
        let field = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(field.as_bytes());
        assert_eq!(tar_kind(&hdr), 3);
        hdr[262] = 0;
        hdr[263] = b'0';
        hdr[264] = b'0';
        let mut fixed = hdr.clone();
        fixed[148..156].copy_from_slice(b"        ");
        let sum: u32 = fixed.iter().map(|&c| c as u32).sum();
        fixed[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        assert_eq!(tar_kind(&fixed), 2);
        assert_eq!(tar_kind(&[0u8; 100]), 0);
    }
}
