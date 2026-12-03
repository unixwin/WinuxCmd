//! `expr` — evaluate expressions (GNU coreutils 9.4 semantics, #1488).
//!
//! Arbitrary-precision integer arithmetic (`BigInt`), POSIX BRE matching via
//! `winux_regex`, explicit `Io`/`Ctx`, zero globals.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::Write;

use winux_core::{tr, CmdResult, Ctx, Io};
use winux_regex::{ErrorKind, Regex, Syntax};

use crate::ls::locale_quote;

const BASE: u64 = 1_000_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct BigInt {
    neg: bool,
    digits: Vec<u32>, // little-endian base 10^9
}

impl BigInt {
    fn zero() -> Self {
        Self {
            neg: false,
            digits: Vec::new(),
        }
    }

    fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let neg = v < 0;
        let mut mag = v.unsigned_abs();
        let mut digits = Vec::new();
        while mag > 0 {
            digits.push((mag % BASE) as u32);
            mag /= BASE;
        }
        Self { neg, digits }
    }

    fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    fn trim(&mut self) {
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.is_empty() {
            self.neg = false;
        }
    }

    fn from_decimal(text: &str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let (neg, mut rest) = if let Some(r) = text.strip_prefix('-') {
            (true, r)
        } else {
            (false, text)
        };
        if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        rest = rest.trim_start_matches('0');
        if rest.is_empty() {
            return Some(Self::zero());
        }
        let mut digits = Vec::with_capacity((rest.len() + 8) / 9);
        let mut end = rest.len();
        while end > 0 {
            let start = end.saturating_sub(9);
            let chunk: u32 = rest[start..end].parse().ok()?;
            digits.push(chunk);
            end = start;
        }
        let mut out = Self { neg, digits };
        out.trim();
        Some(out)
    }

    fn to_decimal(&self) -> String {
        if self.is_zero() {
            return "0".to_owned();
        }
        let mut out = String::new();
        if self.neg {
            out.push('-');
        }
        let last = self.digits.len() - 1;
        out.push_str(&self.digits[last].to_string());
        for &d in self.digits[..last].iter().rev() {
            out.push_str(&format!("{d:09}"));
        }
        out
    }

    fn to_i64_saturating(&self) -> i64 {
        if self.is_zero() {
            return 0;
        }
        let mut acc: u128 = 0;
        for &d in self.digits.iter().rev() {
            acc = acc.saturating_mul(BASE as u128).saturating_add(d as u128);
            if acc > i64::MAX as u128 + 1 {
                return if self.neg { i64::MIN } else { i64::MAX };
            }
        }
        if self.neg {
            if acc >= (i64::MAX as u128) + 1 {
                i64::MIN
            } else {
                -(acc as i64)
            }
        } else if acc > i64::MAX as u128 {
            i64::MAX
        } else {
            acc as i64
        }
    }

    fn cmp_abs(a: &[u32], b: &[u32]) -> Ordering {
        if a.len() != b.len() {
            return a.len().cmp(&b.len());
        }
        for i in (0..a.len()).rev() {
            if a[i] != b[i] {
                return a[i].cmp(&b[i]);
            }
        }
        Ordering::Equal
    }

    fn add_abs(a: &[u32], b: &[u32]) -> Vec<u32> {
        let len = a.len().max(b.len());
        let mut out = Vec::with_capacity(len + 1);
        let mut carry = 0u64;
        for i in 0..len {
            let av = *a.get(i).unwrap_or(&0) as u64;
            let bv = *b.get(i).unwrap_or(&0) as u64;
            let sum = av + bv + carry;
            out.push((sum % BASE) as u32);
            carry = sum / BASE;
        }
        if carry > 0 {
            out.push(carry as u32);
        }
        out
    }

    // Assumes a >= b
    fn sub_abs(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len());
        let mut borrow = 0i64;
        for i in 0..a.len() {
            let av = a[i] as i64;
            let bv = *b.get(i).unwrap_or(&0) as i64;
            let mut diff = av - bv - borrow;
            if diff < 0 {
                diff += BASE as i64;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(diff as u32);
        }
        out
    }

    fn add(&self, rhs: &Self) -> Self {
        if self.neg == rhs.neg {
            let mut out = Self {
                neg: self.neg,
                digits: Self::add_abs(&self.digits, &rhs.digits),
            };
            out.trim();
            out
        } else {
            match Self::cmp_abs(&self.digits, &rhs.digits) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => {
                    let mut out = Self {
                        neg: self.neg,
                        digits: Self::sub_abs(&self.digits, &rhs.digits),
                    };
                    out.trim();
                    out
                }
                Ordering::Less => {
                    let mut out = Self {
                        neg: rhs.neg,
                        digits: Self::sub_abs(&rhs.digits, &self.digits),
                    };
                    out.trim();
                    out
                }
            }
        }
    }

    fn sub(&self, rhs: &Self) -> Self {
        let mut neg_rhs = rhs.clone();
        if !neg_rhs.is_zero() {
            neg_rhs.neg = !neg_rhs.neg;
        }
        self.add(&neg_rhs)
    }

    fn mul(&self, rhs: &Self) -> Self {
        if self.is_zero() || rhs.is_zero() {
            return Self::zero();
        }
        let mut res = vec![0u64; self.digits.len() + rhs.digits.len()];
        for (i, &a) in self.digits.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in rhs.digits.iter().enumerate() {
                let cur = res[i + j] + (a as u64) * (b as u64) + carry;
                res[i + j] = cur % BASE;
                carry = cur / BASE;
            }
            if carry > 0 {
                res[i + rhs.digits.len()] += carry;
            }
        }
        let mut out = Self {
            neg: self.neg != rhs.neg,
            digits: res.into_iter().map(|x| x as u32).collect(),
        };
        out.trim();
        out
    }

    fn div_rem_abs(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
        if Self::cmp_abs(a, b) == Ordering::Less {
            return (Vec::new(), a.to_vec());
        }
        if b.len() == 1 {
            let div = b[0] as u64;
            let mut q = vec![0u32; a.len()];
            let mut rem = 0u64;
            for i in (0..a.len()).rev() {
                let cur = rem * BASE + a[i] as u64;
                q[i] = (cur / div) as u32;
                rem = cur % div;
            }
            return (q, if rem == 0 { Vec::new() } else { vec![rem as u32] });
        }
        // Binary long division in base 10^9 chunks (bit by bit from MSB)
        let mut q = vec![0u32; a.len()];
        let mut rem: Vec<u32> = Vec::new();
        for i in (0..a.len()).rev() {
            for bit in (0..30).rev() {
                // rem = rem * 2 + bit
                let mut carry = ((a[i] >> bit) & 1) as u64;
                for d in &mut rem {
                    let v = (*d as u64) * 2 + carry;
                    *d = (v % BASE) as u32;
                    carry = v / BASE;
                }
                if carry > 0 {
                    rem.push(carry as u32);
                }
                while rem.last() == Some(&0) {
                    rem.pop();
                }
                if Self::cmp_abs(&rem, b) != Ordering::Less {
                    rem = Self::sub_abs(&rem, b);
                    while rem.last() == Some(&0) {
                        rem.pop();
                    }
                    q[i] |= 1 << bit;
                }
            }
        }
        (q, rem)
    }

    fn div_rem(&self, rhs: &Self) -> Option<(Self, Self)> {
        if rhs.is_zero() {
            return None;
        }
        let (q_d, r_d) = Self::div_rem_abs(&self.digits, &rhs.digits);
        let mut q = Self {
            neg: self.neg != rhs.neg,
            digits: q_d,
        };
        q.trim();
        let mut r = Self {
            neg: self.neg,
            digits: r_d,
        };
        r.trim();
        Some((q, r))
    }
}

#[derive(Clone)]
enum Value {
    Integer(BigInt),
    String(String),
}

impl Value {
    fn as_string(&self) -> String {
        match self {
            Value::Integer(i) => i.to_decimal(),
            Value::String(s) => s.clone(),
        }
    }

    fn is_null(&self) -> bool {
        match self {
            Value::Integer(i) => i.is_zero(),
            Value::String(s) => {
                if s.is_empty() {
                    return true;
                }
                let rest = s.strip_prefix('-').unwrap_or(s.as_str());
                !rest.is_empty() && rest.bytes().all(|b| b == b'0')
            }
        }
    }
}

fn looks_like_integer(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let rest = s.strip_prefix('-').unwrap_or(s);
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

fn compare_integer_text(lhs: &str, rhs: &str) -> Ordering {
    let l = BigInt::from_decimal(lhs).unwrap_or_else(BigInt::zero);
    let r = BigInt::from_decimal(rhs).unwrap_or_else(BigInt::zero);
    if l.neg != r.neg {
        return if l.neg {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    let ord = BigInt::cmp_abs(&l.digits, &r.digits);
    if l.neg {
        ord.reverse()
    } else {
        ord
    }
}

fn utf8_logical_length(s: &str) -> usize {
    s.chars().count()
}

fn utf8_logical_substr(s: &str, pos: i64, len: i64) -> String {
    if pos <= 0 || len <= 0 {
        return String::new();
    }
    s.chars()
        .skip((pos - 1) as usize)
        .take(len as usize)
        .collect()
}

fn utf8_index_any(text: &str, chars: &str) -> i64 {
    if text.is_empty() || chars.is_empty() {
        return 0;
    }
    for (idx, ch) in text.chars().enumerate() {
        if chars.chars().any(|c| c == ch) {
            return (idx + 1) as i64;
        }
    }
    0
}

const BADBR: &str = "Invalid content of \\{\\}";
const EBRACE: &str = "Unmatched \\{";
const ESIZE: &str = "Regular expression too big";
/// glibc regex.h RE_DUP_MAX.
const RE_DUP_MAX: i64 = 0x7fff;

/// glibc `re_compile_pattern` text for a winux-regex compile error, which
/// GNU expr prints verbatim after its prefix (#1955; probed coreutils 9.4
/// on glibc 2.39). The engine's own wording ("unmatched [ or [^") is not
/// GNU's, and two classes depend on the pattern itself: an unterminated
/// bracket is REG_BADPAT when the pattern ends right after its `[` or
/// `[^`, and a malformed interval takes glibc's own verdict
/// ([`interval_error`]).
fn regex_error_text(e: &winux_regex::Error, pattern: &[u8]) -> &'static str {
    match e.kind() {
        ErrorKind::TrailingBackslash => "Trailing backslash",
        ErrorKind::UnmatchedOpen => "Unmatched ( or \\(",
        ErrorKind::UnmatchedClose => "Unmatched ) or \\)",
        ErrorKind::UnmatchedBracket if bracket_is_bare(pattern) => "Invalid regular expression",
        ErrorKind::UnmatchedBracket => "Unmatched [, [^, [:, [., or [=",
        ErrorKind::InvalidInterval if e.message() == "invalid preceding regular expression" => {
            "Invalid preceding regular expression"
        }
        ErrorKind::InvalidInterval => interval_error(pattern, BADBR),
        ErrorKind::IntervalTooBig => interval_error(pattern, ESIZE),
        ErrorKind::TooComplex => ESIZE,
        ErrorKind::InvalidBackReference => "Invalid back reference",
        ErrorKind::InvalidClassName => "Invalid character class name",
        ErrorKind::InvalidCollation => "Invalid collation character",
        ErrorKind::InvalidRangeEnd => "Invalid range end",
        ErrorKind::WorkLimit => "Memory exhausted",
    }
}

/// One past the `]` closing the bracket expression that opens at `open`,
/// or None when the pattern ends inside it. A `]` right after `[` or `[^`
/// is a member, and `[:` `[.` `[=` run to their own `:]` `.]` `=]`.
fn bracket_end(p: &[u8], open: usize) -> Option<usize> {
    let mut j = open + 1;
    if p.get(j) == Some(&b'^') {
        j += 1;
    }
    if p.get(j) == Some(&b']') {
        j += 1;
    }
    while j < p.len() {
        match (p[j], p.get(j + 1).copied()) {
            (b']', _) => return Some(j + 1),
            (b'[', Some(d @ (b':' | b'.' | b'='))) => {
                let close = (j + 2..p.len() - 1).find(|&k| p[k] == d && p[k + 1] == b']')?;
                j = close + 2;
            }
            _ => j += 1,
        }
    }
    None
}

/// Does the first unterminated bracket of `p` end the pattern right after
/// its `[` or `[^`? glibc parse_bracket_exp says REG_BADPAT there and
/// REG_EBRACK for every later end (`expr a : '['` vs `expr a : '[*'`).
fn bracket_is_bare(p: &[u8]) -> bool {
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            b'\\' => i += 2,
            b'[' => match bracket_end(p, i) {
                Some(end) => i = end,
                None => {
                    let body = i + 1 + usize::from(p.get(i + 1) == Some(&b'^'));
                    return body >= p.len();
                }
            },
            _ => i += 1,
        }
    }
    false
}

/// glibc's verdict on the first malformed interval of an expr pattern,
/// walked the way glibc lexes expr's syntax (RE_SYNTAX_POSIX_BASIC minus
/// RE_CONTEXT_INVALID_DUP): a `\{` with no atom before it — at the start,
/// after `\(`, `\|` or an anchor — is a literal brace, not an interval.
/// `fallback` answers a pattern glibc itself would not reject.
fn interval_error(p: &[u8], fallback: &'static str) -> &'static str {
    let mut i = 0;
    let mut have_atom = false;
    while i < p.len() {
        match (p[i], p.get(i + 1).copied()) {
            (b'[', _) => {
                i = bracket_end(p, i).unwrap_or(p.len());
                have_atom = true;
            }
            (b'\\', Some(b'{')) if have_atom => match glibc_interval(p, i) {
                Ok(len) => i += len,
                Err(text) => return text,
            },
            (b'\\', Some(c)) => {
                have_atom = !matches!(c, b'(' | b'|' | b'<' | b'>' | b'b' | b'B' | b'`' | b'\'');
                i += 2;
            }
            (b'^', _) if !have_atom => i += 1,
            _ => {
                have_atom = true;
                i += 1;
            }
        }
    }
    fallback
}

/// glibc parse_dup_op on the BRE interval whose `\{` is at `open`: the
/// bytes through its `\}`, or the error text. fetch_number reads up to a
/// `\}` or `,`: no digit at all is -1, any other token makes the number
/// -2, and running off the pattern is -2 at END, which is REG_EBRACE
/// where every other malformed shape is REG_BADBR (`a\{1` vs `a\{x\}`).
fn glibc_interval(p: &[u8], open: usize) -> Result<usize, &'static str> {
    #[derive(Clone, Copy, PartialEq)]
    enum Stop {
        Close,
        Comma,
        End,
    }
    let fetch = |cur: &mut usize| -> (i64, Stop) {
        let mut num: i64 = -1;
        loop {
            let Some(&c) = p.get(*cur) else {
                return (-2, Stop::End);
            };
            *cur += 1;
            let (tok, escaped) = match (c, p.get(*cur)) {
                (b'\\', Some(&n)) => {
                    *cur += 1;
                    (n, true)
                }
                // a trailing backslash is one more non-digit token
                (b'\\', None) => (c, true),
                _ => (c, false),
            };
            if escaped && tok == b'}' {
                return (num, Stop::Close);
            }
            if tok == b',' {
                return (num, Stop::Comma);
            }
            num = match tok {
                b'0'..=b'9' if !escaped && num != -2 => {
                    let d = i64::from(tok - b'0');
                    if num == -1 {
                        d
                    } else {
                        (num * 10 + d).min(RE_DUP_MAX + 1)
                    }
                }
                _ => -2,
            };
        }
    };
    let mut cur = open + 2;
    let (mut start, first_stop) = fetch(&mut cur);
    if start == -1 {
        if first_stop != Stop::Comma {
            return Err(BADBR); // `\{\}`
        }
        start = 0; // `\{,m\}` is `\{0,m\}`
    }
    let (end, last_stop) = if start == -2 {
        (0, first_stop)
    } else {
        match first_stop {
            Stop::Close => (start, Stop::Close),
            Stop::Comma => fetch(&mut cur),
            Stop::End => (-2, Stop::End),
        }
    };
    if start == -2 || end == -2 {
        return Err(match last_stop {
            Stop::End => EBRACE,
            _ => BADBR,
        });
    }
    if (end != -1 && start > end) || last_stop != Stop::Close {
        return Err(BADBR);
    }
    let top = if end == -1 { start } else { end };
    if top > RE_DUP_MAX {
        return Err(ESIZE);
    }
    Ok(cur - open)
}

struct Parser<'a> {
    args: &'a [String],
    pos: usize,
    ctx: &'a Ctx<'a>,
}

impl<'a> Parser<'a> {
    fn at_end(&self) -> bool {
        self.pos >= self.args.len()
    }

    fn previous_token(&self) -> String {
        if self.pos == 0 || self.pos - 1 >= self.args.len() {
            String::new()
        } else {
            self.args[self.pos - 1].clone()
        }
    }

    /// [GNU] expr.c quotes the token of a syntax diagnostic with
    /// quotearg_n_style(locale_quoting_style): ‘3’ under a UTF-8 locale,
    /// '3' under C (#1955).
    fn quote(&self, token: &str) -> String {
        locale_quote(self.ctx, token)
    }

    fn require_more_args(&self) -> Result<(), String> {
        if !self.at_end() {
            return Ok(());
        }
        if self.pos == 0 {
            return Err("missing operand".to_owned());
        }
        Err(format!(
            "syntax error: missing argument after {}",
            self.quote(&self.previous_token())
        ))
    }

    fn next_is(&mut self, tok: &str) -> bool {
        if !self.at_end() && self.args[self.pos] == tok {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn coerce_integer(&self, v: &Value) -> Result<BigInt, String> {
        match v {
            Value::Integer(i) => Ok(i.clone()),
            Value::String(s) => BigInt::from_decimal(s).ok_or_else(|| {
                tr!(
                    self.ctx,
                    "command.expr.error.non_integer_argument",
                    "non-integer argument"
                )
            }),
        }
    }

    fn do_colon(&self, lhs: &Value, rhs: &Value) -> Result<Value, String> {
        let text = lhs.as_string();
        let pat = rhs.as_string();
        let re = Regex::compile(Syntax::Basic, &pat)
            .map_err(|e| regex_error_text(&e, pat.as_bytes()).to_owned())?;
        let mut cache = re.new_cache();
        let has_cap = re.capture_count() > 0;
        let Some(m) = re.find_at_bytes_with(&mut cache, text.as_bytes(), 0) else {
            return Ok(if has_cap {
                Value::String(String::new())
            } else {
                Value::Integer(BigInt::zero())
            });
        };
        if m.begin != 0 {
            return Ok(if has_cap {
                Value::String(String::new())
            } else {
                Value::Integer(BigInt::zero())
            });
        }
        if has_cap {
            if let Some((b, e)) = m.group(1) {
                return Ok(Value::String(text[b..e].to_owned()));
            }
            return Ok(Value::String(String::new()));
        }
        let matched = &text[..m.end];
        Ok(Value::Integer(BigInt::from_i64(
            utf8_logical_length(matched) as i64,
        )))
    }

    fn parse(&mut self) -> Result<Value, String> {
        if self.args.is_empty() {
            return Err("missing operand".to_owned());
        }
        let v = self.eval_or(true)?;
        if !self.at_end() {
            return Err(format!(
                "syntax error: unexpected argument {}",
                self.quote(&self.args[self.pos])
            ));
        }
        Ok(v)
    }

    fn eval_or(&mut self, eval: bool) -> Result<Value, String> {
        let mut lhs = self.eval_and(eval)?;
        while self.next_is("|") {
            let need_rhs = eval && lhs.is_null();
            let rhs = self.eval_and(need_rhs)?;
            if !eval {
                continue;
            }
            if lhs.is_null() {
                lhs = if rhs.is_null() {
                    Value::Integer(BigInt::zero())
                } else {
                    rhs
                };
            }
        }
        Ok(lhs)
    }

    fn eval_and(&mut self, eval: bool) -> Result<Value, String> {
        let mut lhs = self.eval_compare(eval)?;
        while self.next_is("&") {
            let need_rhs = eval && !lhs.is_null();
            let rhs = self.eval_compare(need_rhs)?;
            if !eval {
                continue;
            }
            if lhs.is_null() || rhs.is_null() {
                lhs = Value::Integer(BigInt::zero());
            }
        }
        Ok(lhs)
    }

    fn eval_compare(&mut self, eval: bool) -> Result<Value, String> {
        let mut lhs = self.eval_add(eval)?;
        loop {
            let op = if self.next_is("<") {
                0
            } else if self.next_is("<=") {
                1
            } else if self.next_is("=") || self.next_is("==") {
                2
            } else if self.next_is("!=") {
                3
            } else if self.next_is(">=") {
                4
            } else if self.next_is(">") {
                5
            } else {
                return Ok(lhs);
            };
            let rhs = self.eval_add(eval)?;
            if !eval {
                continue;
            }
            let ls = lhs.as_string();
            let rs = rhs.as_string();
            let cmp = if looks_like_integer(&ls) && looks_like_integer(&rs) {
                compare_integer_text(&ls, &rs)
            } else {
                ls.cmp(&rs)
            };
            let ok = match op {
                0 => cmp == Ordering::Less,
                1 => cmp != Ordering::Greater,
                2 => cmp == Ordering::Equal,
                3 => cmp != Ordering::Equal,
                4 => cmp != Ordering::Less,
                5 => cmp == Ordering::Greater,
                _ => false,
            };
            lhs = Value::Integer(BigInt::from_i64(if ok { 1 } else { 0 }));
        }
    }

    fn eval_add(&mut self, eval: bool) -> Result<Value, String> {
        let mut lhs = self.eval_mul(eval)?;
        loop {
            let plus = if self.next_is("+") {
                true
            } else if self.next_is("-") {
                false
            } else {
                return Ok(lhs);
            };
            let rhs = self.eval_mul(eval)?;
            if !eval {
                continue;
            }
            let l = self.coerce_integer(&lhs)?;
            let r = self.coerce_integer(&rhs)?;
            lhs = Value::Integer(if plus { l.add(&r) } else { l.sub(&r) });
        }
    }

    fn eval_mul(&mut self, eval: bool) -> Result<Value, String> {
        let mut lhs = self.eval_colon(eval)?;
        loop {
            let op = if self.next_is("*") {
                0
            } else if self.next_is("/") {
                1
            } else if self.next_is("%") {
                2
            } else {
                return Ok(lhs);
            };
            let rhs = self.eval_colon(eval)?;
            if !eval {
                continue;
            }
            let l = self.coerce_integer(&lhs)?;
            let r = self.coerce_integer(&rhs)?;
            lhs = match op {
                0 => Value::Integer(l.mul(&r)),
                1 => {
                    let (q, _) = l.div_rem(&r).ok_or_else(|| {
                        tr!(
                            self.ctx,
                            "command.expr.error.division_by_zero",
                            "division by zero"
                        )
                    })?;
                    Value::Integer(q)
                }
                _ => {
                    let (_, rem) = l.div_rem(&r).ok_or_else(|| {
                        tr!(
                            self.ctx,
                            "command.expr.error.division_by_zero",
                            "division by zero"
                        )
                    })?;
                    Value::Integer(rem)
                }
            };
        }
    }

    fn eval_colon(&mut self, eval: bool) -> Result<Value, String> {
        let mut lhs = self.eval_keyword(eval)?;
        while self.next_is(":") {
            let rhs = self.eval_keyword(eval)?;
            if eval {
                lhs = self.do_colon(&lhs, &rhs)?;
            }
        }
        Ok(lhs)
    }

    fn eval_keyword(&mut self, eval: bool) -> Result<Value, String> {
        if self.next_is("+") {
            self.require_more_args()?;
            let tok = self.args[self.pos].clone();
            self.pos += 1;
            return Ok(Value::String(tok));
        }
        if self.next_is("length") {
            let val = self.eval_keyword(eval)?;
            return Ok(Value::Integer(BigInt::from_i64(
                utf8_logical_length(&val.as_string()) as i64,
            )));
        }
        if self.next_is("match") {
            let lhs = self.eval_keyword(eval)?;
            let rhs = self.eval_keyword(eval)?;
            return if eval {
                self.do_colon(&lhs, &rhs)
            } else {
                Ok(lhs)
            };
        }
        if self.next_is("index") {
            let lhs = self.eval_keyword(eval)?;
            let rhs = self.eval_keyword(eval)?;
            return Ok(Value::Integer(BigInt::from_i64(utf8_index_any(
                &lhs.as_string(),
                &rhs.as_string(),
            ))));
        }
        if self.next_is("substr") {
            let src = self.eval_keyword(eval)?;
            let pos = self.eval_keyword(eval)?;
            let len = self.eval_keyword(eval)?;
            let ps = pos.as_string();
            let ls = len.as_string();
            let (Some(pi), Some(li)) = (BigInt::from_decimal(&ps), BigInt::from_decimal(&ls)) else {
                return Ok(Value::String(String::new()));
            };
            return Ok(Value::String(utf8_logical_substr(
                &src.as_string(),
                pi.to_i64_saturating(),
                li.to_i64_saturating(),
            )));
        }
        self.eval_primary(eval)
    }

    fn eval_primary(&mut self, eval: bool) -> Result<Value, String> {
        self.require_more_args()?;
        if self.next_is("(") {
            let val = self.eval_or(eval)?;
            if self.at_end() {
                return Err(format!(
                    "syntax error: expecting ')' after {}",
                    self.quote(&self.previous_token())
                ));
            }
            if !self.next_is(")") {
                return Err(format!(
                    "syntax error: expecting ')' instead of {}",
                    self.quote(&self.args[self.pos])
                ));
            }
            return Ok(val);
        }
        if self.next_is(")") {
            return Err("syntax error: unexpected ')'".to_owned());
        }
        let tok = self.args[self.pos].clone();
        self.pos += 1;
        Ok(Value::String(tok))
    }
}

pub fn expr_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    if args.len() == 1 {
        let s = args[0].to_string_lossy();
        if s == "--help" {
            writeln!(
                io.stdout,
                "Usage: expr EXPRESSION\n  or:  expr OPTION\nPrint the value of EXPRESSION to standard output."
            )?;
            return Ok(0);
        }
        if s == "--version" {
            writeln!(io.stdout, "expr (GNU coreutils) 9.4")?;
            return Ok(0);
        }
    }

    let tokens: Vec<String> = if args.first().map(|a| a.to_string_lossy() == "--").unwrap_or(false) {
        args[1..].iter().map(|a| a.to_string_lossy().into_owned()).collect()
    } else {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    };

    if tokens.is_empty() {
        writeln!(io.stderr, "expr: {}", crate::messages::missing_operand(ctx))?;
        writeln!(io.stderr, "{}", winux_core::try_help(ctx, "expr"))?;
        return Ok(2);
    }

    let mut parser = Parser {
        args: &tokens,
        pos: 0,
        ctx,
    };
    match parser.parse() {
        Ok(val) => {
            writeln!(io.stdout, "{}", val.as_string())?;
            Ok(if val.is_null() { 1 } else { 0 })
        }
        Err(msg) => {
            writeln!(io.stderr, "expr: {msg}")?;
            Ok(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_expr(args: &[&str]) -> (u32, String, String) {
        let sc = ScratchCtx::new("expr-test");
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = expr_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn arithmetic_bignum_and_regex() {
        assert_eq!(run_expr(&["2", "+", "3", "*", "4"]), (0, "14\n".to_owned(), String::new()));
        assert_eq!(
            run_expr(&["100000000000000000000", "+", "23"]),
            (0, "100000000000000000023\n".to_owned(), String::new())
        );
        assert_eq!(
            run_expr(&["abc123", ":", r"[a-z]*\([0-9]*\)"]),
            (0, "123\n".to_owned(), String::new())
        );
        assert_eq!(run_expr(&["0"]), (1, "0\n".to_owned(), String::new()));
    }

    fn run_expr_env(env: &[(&str, &str)], args: &[&str]) -> (u32, String, String) {
        let mut sc = ScratchCtx::new("expr-test");
        for (k, v) in env {
            sc.env.set(k, v);
        }
        let mut io = MemIo::new("");
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = expr_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    // #1955 O1: the token of a syntax diagnostic is quoted the gnulib
    // locale_quoting_style way: ‘…’ under a UTF-8 locale, '…' with C
    // escapes under C (probed coreutils 9.4).
    #[test]
    fn syntax_errors_quote_their_token_per_locale() {
        let unexpected = "unexpected argument";
        let missing = "missing argument after";
        for (args, what, token) in [
            (&["1", "+", "2", "3"][..], unexpected, "3"),
            (&["1", "+"][..], missing, "+"),
            (&["substr", "abc"][..], missing, "abc"),
            (&["(", "1"][..], "expecting ')' after", "1"),
            (&["(", "1", "2"][..], "expecting ')' instead of", "2"),
            (&["1", "tab\tx"][..], unexpected, "tab\\tx"),
            (&["1", "it's"][..], unexpected, "it's"),
            (&["1", "\u{e9}"][..], unexpected, "\u{e9}"),
            (&["1", ""][..], unexpected, ""),
        ] {
            let want = format!("expr: syntax error: {what} \u{2018}{token}\u{2019}\n");
            let got = run_expr_env(&[("LC_ALL", "C.UTF-8")], args);
            assert_eq!(got, (2, String::new(), want), "{args:?}");
        }
        // the C locale quotes with apostrophes and escapes the rest
        for (args, token) in [
            (&["1", "+", "2", "3"][..], "'3'"),
            (&["1", "it's"][..], "'it\\'s'"),
            (&["1", "\u{e9}"][..], "'\\303\\251'"),
            (&["1", "back\\slash"][..], "'back\\\\slash'"),
        ] {
            let want = format!("expr: syntax error: unexpected argument {token}\n");
            let got = run_expr_env(&[("LC_ALL", "C")], args);
            assert_eq!(got, (2, String::new(), want), "{args:?}");
        }
        // a diagnostic without a token has nothing to quote
        let got = run_expr_env(&[("LC_ALL", "C.UTF-8")], &[")"]);
        let want = "expr: syntax error: unexpected ')'\n".to_owned();
        assert_eq!(got, (2, String::new(), want));
    }

    // #1955 O2: a regex compile error prints glibc's regerror text (probed
    // coreutils 9.4 on glibc 2.39), not the engine's own wording.
    #[test]
    fn regex_errors_print_the_glibc_text() {
        for (pattern, msg) in [
            ("[*", "Unmatched [, [^, [:, [., or [="),
            ("[a", "Unmatched [, [^, [:, [., or [="),
            ("[]", "Unmatched [, [^, [:, [., or [="),
            ("[[:alpha:", "Unmatched [, [^, [:, [., or [="),
            ("[", "Invalid regular expression"),
            ("[^", "Invalid regular expression"),
            ("[a]b[", "Invalid regular expression"),
            ("[[:foo:]]", "Invalid character class name"),
            ("[[.ab.]]", "Invalid collation character"),
            ("\\(", "Unmatched ( or \\("),
            ("a\\)", "Unmatched ) or \\)"),
            ("a\\{1", "Unmatched \\{"),
            ("a\\{1,", "Unmatched \\{"),
            ("a\\{1,2", "Unmatched \\{"),
            ("a\\{1\\", "Unmatched \\{"),
            ("a\\{1\\}b\\{x", "Unmatched \\{"),
            ("a\\{x\\}", "Invalid content of \\{\\}"),
            ("a\\{2,1\\}", "Invalid content of \\{\\}"),
            ("a\\{1,2,3\\}", "Invalid content of \\{\\}"),
            ("a\\{1,2,3", "Invalid content of \\{\\}"),
            ("a\\{1\\{2\\}", "Invalid content of \\{\\}"),
            ("\\(a[)", "Unmatched [, [^, [:, [., or [="),
            ("a\\{99999\\}", "Regular expression too big"),
            ("a\\", "Trailing backslash"),
            ("\\1", "Invalid back reference"),
            ("\\(a\\)\\2", "Invalid back reference"),
        ] {
            assert_eq!(
                run_expr(&["abc", ":", pattern]),
                (2, String::new(), format!("expr: {msg}\n")),
                "{pattern}"
            );
        }
        // a well-formed interval still matches
        assert_eq!(
            run_expr(&["abc", ":", "a\\{,2\\}"]),
            (0, "1\n".to_owned(), String::new())
        );
    }
}
