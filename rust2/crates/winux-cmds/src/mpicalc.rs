//! `mpicalc` — simple interactive big integer RPN calculator (#1488).
//!
//! Hexadecimal big-integer arithmetic, `std`-only, explicit `Io`/`Ctx`.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::{Read, Write};

use crate::argopt::{self, OptSpec};
use winux_core::{CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: None,
        long: "print-config",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "disable-hwf",
        takes_value: true,
    },
];

const MPICALC_HELP: &str = "\
+   add           [0] := [1] + [0]          {-1}
-   subtract      [0] := [1] - [0]          {-1}
*   multiply      [0] := [1] * [0]          {-1}
/   divide        [0] := [1] / [0]          {-1}
%   modulo        [0] := [1] % [0]          {-1}
<   left shift    [0] := [0] << 1           {0}
>   right shift   [0] := [0] >> 1           {0}
++  increment     [0] := [0]++              {0}
--  decrement     [0] := [0]--              {0}
m   multiply mod  [0] := [2] * [1] mod [0]  {-2}
^   power mod     [0] := [2] ^ [1] mod [0]  {-2}
G   gcd           [0] := gcd([1],[0])       {-1}
i   remove item   [0] := [1]                {-1}
d   dup item      [-1] := [0]               {+1}
r   reverse       [0] := [1], [1] := [0]    {0}
b   # of bits     [0] := nbits([0])         {0}
P   prime check   [0] := is_prime([0])?1:0  {0}
c   clear stack
p   print top item
f   print the stack
#   ignore until end of line
?   print this help
";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BigInt {
    sign: i8, // 0, 1, -1
    limbs: Vec<u32>,
}

impl BigInt {
    fn from_u64(v: u64) -> Self {
        if v == 0 {
            return Self::default();
        }
        let mut limbs = vec![(v & 0xffff_ffff) as u32];
        let hi = (v >> 32) as u32;
        if hi != 0 {
            limbs.push(hi);
        }
        Self { sign: 1, limbs }
    }

    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        if self.limbs.is_empty() {
            self.sign = 0;
        }
    }

    fn is_zero(&self) -> bool {
        self.sign == 0
    }

    fn neg(&self) -> Self {
        let mut out = self.clone();
        out.sign = -out.sign;
        out
    }

    fn abs(&self) -> Self {
        let mut out = self.clone();
        if out.sign < 0 {
            out.sign = 1;
        }
        out
    }

    fn abs_cmp(&self, other: &Self) -> Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for i in (0..self.limbs.len()).rev() {
            if self.limbs[i] != other.limbs[i] {
                return self.limbs[i].cmp(&other.limbs[i]);
            }
        }
        Ordering::Equal
    }

    fn abs_add(a: &Self, b: &Self) -> Self {
        let n = a.limbs.len().max(b.limbs.len());
        let mut limbs = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let av = *a.limbs.get(i).unwrap_or(&0) as u64;
            let bv = *b.limbs.get(i).unwrap_or(&0) as u64;
            let sum = av + bv + carry;
            limbs.push((sum & 0xffff_ffff) as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
        let mut out = Self { sign: 1, limbs };
        out.normalize();
        out
    }

    fn abs_sub(a: &Self, b: &Self) -> Self {
        let mut limbs = vec![0u32; a.limbs.len()];
        let mut borrow = 0u64;
        for i in 0..a.limbs.len() {
            let av = a.limbs[i] as u64;
            let bv = *b.limbs.get(i).unwrap_or(&0) as u64;
            let need = bv + borrow;
            if av >= need {
                limbs[i] = (av - need) as u32;
                borrow = 0;
            } else {
                limbs[i] = ((1u64 << 32) + av - need) as u32;
                borrow = 1;
            }
        }
        let mut out = Self { sign: 1, limbs };
        out.normalize();
        out
    }

    fn add(&self, other: &Self) -> Self {
        if self.sign == 0 {
            return other.clone();
        }
        if other.sign == 0 {
            return self.clone();
        }
        if self.sign == other.sign {
            let mut out = Self::abs_add(self, other);
            out.sign = self.sign;
            return out;
        }
        match self.abs_cmp(other) {
            Ordering::Equal => Self::default(),
            Ordering::Greater => {
                let mut out = Self::abs_sub(self, other);
                out.sign = self.sign;
                out
            }
            Ordering::Less => {
                let mut out = Self::abs_sub(other, self);
                out.sign = other.sign;
                out
            }
        }
    }

    fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    fn mul(&self, other: &Self) -> Self {
        if self.sign == 0 || other.sign == 0 {
            return Self::default();
        }
        let mut limbs = vec![0u32; self.limbs.len() + other.limbs.len()];
        for i in 0..self.limbs.len() {
            let mut carry = 0u64;
            for j in 0..other.limbs.len() {
                let cur = limbs[i + j] as u64
                    + carry
                    + (self.limbs[i] as u64) * (other.limbs[j] as u64);
                limbs[i + j] = (cur & 0xffff_ffff) as u32;
                carry = cur >> 32;
            }
            let mut pos = i + other.limbs.len();
            while carry != 0 {
                if pos >= limbs.len() {
                    limbs.push(0);
                }
                let cur = limbs[pos] as u64 + carry;
                limbs[pos] = (cur & 0xffff_ffff) as u32;
                carry = cur >> 32;
                pos += 1;
            }
        }
        let mut out = Self {
            sign: self.sign * other.sign,
            limbs,
        };
        out.normalize();
        out
    }

    fn shift_left_one(&mut self) {
        if self.sign == 0 {
            return;
        }
        let mut carry = 0u64;
        for limb in &mut self.limbs {
            let cur = ((*limb as u64) << 1) | carry;
            *limb = (cur & 0xffff_ffff) as u32;
            carry = cur >> 32;
        }
        if carry != 0 {
            self.limbs.push(carry as u32);
        }
    }

    fn shift_right_one(&mut self) {
        if self.sign == 0 {
            return;
        }
        let mut carry = 0u32;
        for i in (0..self.limbs.len()).rev() {
            let next_carry = self.limbs[i] & 1;
            self.limbs[i] = (self.limbs[i] >> 1) | (carry << 31);
            carry = next_carry;
        }
        self.normalize();
    }

    fn bit_length(&self) -> usize {
        if self.sign == 0 {
            return 0;
        }
        let mut high = *self.limbs.last().unwrap();
        let mut bits = (self.limbs.len() - 1) * 32;
        while high != 0 {
            bits += 1;
            high >>= 1;
        }
        bits
    }

    fn get_bit(&self, bit: usize) -> bool {
        let limb = bit / 32;
        let offset = bit % 32;
        self.limbs
            .get(limb)
            .map_or(false, |&w| ((w >> offset) & 1) != 0)
    }

    fn set_bit(&mut self, bit: usize) {
        let limb = bit / 32;
        let offset = bit % 32;
        if self.limbs.len() <= limb {
            self.limbs.resize(limb + 1, 0);
        }
        self.limbs[limb] |= 1u32 << offset;
        if self.sign == 0 {
            self.sign = 1;
        }
    }

    fn add_small(&mut self, value: u32) {
        if value == 0 {
            return;
        }
        if self.sign == 0 {
            self.sign = 1;
            self.limbs.push(value);
            return;
        }
        let mut carry = value as u64;
        for limb in &mut self.limbs {
            let cur = *limb as u64 + carry;
            *limb = (cur & 0xffff_ffff) as u32;
            carry = cur >> 32;
            if carry == 0 {
                break;
            }
        }
        if carry != 0 {
            self.limbs.push(carry as u32);
        }
    }

    fn mul_small(&mut self, value: u32) {
        if self.sign == 0 || value == 1 {
            return;
        }
        if value == 0 {
            self.sign = 0;
            self.limbs.clear();
            return;
        }
        let mut carry = 0u64;
        for limb in &mut self.limbs {
            let cur = (*limb as u64) * (value as u64) + carry;
            *limb = (cur & 0xffff_ffff) as u32;
            carry = cur >> 32;
        }
        if carry != 0 {
            self.limbs.push(carry as u32);
        }
    }

    fn divmod_abs(a: &Self, b: &Self) -> (Self, Self) {
        let divisor = b.abs();
        if divisor.sign == 0 {
            return (Self::default(), Self::default());
        }
        let a_abs = a.abs();
        if a_abs.abs_cmp(&divisor) == Ordering::Less {
            return (Self::default(), a_abs);
        }
        let mut quotient = Self::default();
        let mut rem = Self::default();
        let bits = a_abs.bit_length();
        for i in (0..bits).rev() {
            rem.shift_left_one();
            if a_abs.get_bit(i) {
                rem.add_small(1);
            }
            if rem.abs_cmp(&divisor) != Ordering::Less {
                rem = Self::abs_sub(&rem, &divisor);
                quotient.set_bit(i);
            }
        }
        quotient.normalize();
        rem.normalize();
        (quotient, rem)
    }

    fn div(&self, other: &Self) -> Self {
        if other.sign == 0 {
            return Self::default();
        }
        let (mut q, _) = Self::divmod_abs(self, other);
        if !q.is_zero() {
            q.sign = self.sign * other.sign;
        }
        q
    }

    fn rem(&self, other: &Self) -> Self {
        if other.sign == 0 {
            return Self::default();
        }
        let (_, mut r) = Self::divmod_abs(self, other);
        if !r.is_zero() {
            r.sign = self.sign;
        }
        r
    }

    fn to_u64(&self) -> Option<u64> {
        if self.sign < 0 || self.limbs.len() > 2 {
            return None;
        }
        let lo = *self.limbs.first().unwrap_or(&0) as u64;
        let hi = *self.limbs.get(1).unwrap_or(&0) as u64;
        Some(lo | (hi << 32))
    }
}

fn is_number_token(token: &str) -> bool {
    let b = token.as_bytes();
    if b.is_empty() {
        return false;
    }
    if b[0].is_ascii_digit() {
        return true;
    }
    b.len() > 1 && b[0] == b'-' && b[1].is_ascii_hexdigit()
}

fn parse_hex_number(token: &str) -> Option<BigInt> {
    let (neg, hex) = if let Some(rest) = token.strip_prefix('-') {
        (true, rest)
    } else {
        (false, token)
    };
    if hex.is_empty() {
        return None;
    }
    let mut out = BigInt::default();
    for &b in hex.as_bytes() {
        let d = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'A'..=b'F' => (b - b'A' + 10) as u32,
            b'a'..=b'f' => (b - b'a' + 10) as u32,
            _ => return None,
        };
        out.mul_small(16);
        out.add_small(d);
    }
    if !out.is_zero() {
        out.sign = if neg { -1 } else { 1 };
    }
    Some(out)
}

fn format_hex(value: &BigInt) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    if value.sign == 0 {
        return "00".to_string();
    }
    let mut out = String::new();
    for i in (0..value.limbs.len()).rev() {
        let limb = value.limbs[i];
        let mut shift = 28i32;
        while shift >= 0 {
            let nibble = ((limb >> shift) & 0xF) as usize;
            if !out.is_empty() || nibble != 0 || i != value.limbs.len() - 1 || shift == 0 {
                out.push(HEX[nibble] as char);
            }
            shift -= 4;
        }
    }
    if out.len() % 2 != 0 {
        out.insert(0, '0');
    }
    if value.sign < 0 {
        out.insert(0, '-');
    }
    out
}

fn mod_positive(value: &BigInt, modulus: &BigInt) -> BigInt {
    if modulus.sign == 0 {
        return BigInt::default();
    }
    let r = value.rem(modulus);
    if r.sign < 0 {
        r.add(&modulus.abs())
    } else {
        r
    }
}

fn pow_mod(mut base: BigInt, mut exp: BigInt, modulus: &BigInt) -> BigInt {
    if modulus.sign == 0 {
        return BigInt::default();
    }
    base = mod_positive(&base, modulus);
    let mut result = BigInt::from_u64(1);
    let two = BigInt::from_u64(2);
    while exp.sign > 0 {
        if !exp.rem(&two).is_zero() {
            result = mod_positive(&result.mul(&base), modulus);
        }
        exp = exp.div(&two);
        if exp.sign > 0 {
            base = mod_positive(&base.mul(&base), modulus);
        }
    }
    result
}

fn gcd_value(mut a: BigInt, mut b: BigInt) -> BigInt {
    a = a.abs();
    b = b.abs();
    while !b.is_zero() {
        let r = a.rem(&b);
        a = b;
        b = r.abs();
    }
    a
}

fn prime_check(value: &BigInt) -> BigInt {
    let Some(n) = value.to_u64() else {
        return BigInt::default();
    };
    if n < 2 {
        return BigInt::default();
    }
    if n == 2 || n == 3 {
        return BigInt::from_u64(1);
    }
    if n % 2 == 0 {
        return BigInt::default();
    }
    let mut d = 3u64;
    while d <= n / d {
        if n % d == 0 {
            return BigInt::default();
        }
        d += 2;
    }
    BigInt::from_u64(1)
}

fn require_stack(stack: &[BigInt], need: usize, io: &mut Io) -> std::io::Result<bool> {
    if stack.len() < need {
        writeln!(io.stderr, "stack underflow")?;
        return Ok(false);
    }
    Ok(true)
}

fn process_token(token: &str, stack: &mut Vec<BigInt>, io: &mut Io) -> std::io::Result<()> {
    if token.is_empty() {
        return Ok(());
    }
    if is_number_token(token) {
        if let Some(v) = parse_hex_number(token) {
            if stack.len() < 500 {
                stack.push(v);
            } else {
                writeln!(io.stderr, "stack overflow")?;
            }
        } else {
            writeln!(io.stderr, "invalid number")?;
        }
        return Ok(());
    }
    match token {
        "+" => {
            if require_stack(stack, 2, io)? {
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(l.add(&r));
            }
        }
        "-" => {
            if require_stack(stack, 2, io)? {
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(l.sub(&r));
            }
        }
        "*" => {
            if require_stack(stack, 2, io)? {
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(l.mul(&r));
            }
        }
        "/" => {
            if require_stack(stack, 2, io)? {
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(l.div(&r));
            }
        }
        "%" => {
            if require_stack(stack, 2, io)? {
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(l.rem(&r));
            }
        }
        "++" => {
            if require_stack(stack, 1, io)? {
                let v = stack.pop().unwrap();
                stack.push(v.add(&BigInt::from_u64(1)));
            }
        }
        "--" => {
            if require_stack(stack, 1, io)? {
                let v = stack.pop().unwrap();
                stack.push(v.sub(&BigInt::from_u64(1)));
            }
        }
        "<" => {
            if require_stack(stack, 1, io)? {
                stack.last_mut().unwrap().shift_left_one();
            }
        }
        ">" => {
            if require_stack(stack, 1, io)? {
                stack.last_mut().unwrap().shift_right_one();
            }
        }
        "m" => {
            if require_stack(stack, 3, io)? {
                let m = stack.pop().unwrap();
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(mod_positive(&l.mul(&r), &m));
            }
        }
        "^" => {
            if require_stack(stack, 3, io)? {
                let m = stack.pop().unwrap();
                let e = stack.pop().unwrap();
                let b = stack.pop().unwrap();
                stack.push(pow_mod(b, e, &m));
            }
        }
        "G" => {
            if require_stack(stack, 2, io)? {
                let r = stack.pop().unwrap();
                let l = stack.pop().unwrap();
                stack.push(gcd_value(l, r));
            }
        }
        "i" => {
            if require_stack(stack, 1, io)? {
                stack.pop();
            }
        }
        "d" => {
            if require_stack(stack, 1, io)? {
                if stack.len() < 500 {
                    let top = stack.last().unwrap().clone();
                    stack.push(top);
                } else {
                    writeln!(io.stderr, "stack overflow")?;
                }
            }
        }
        "r" => {
            if require_stack(stack, 2, io)? {
                let len = stack.len();
                stack.swap(len - 1, len - 2);
            }
        }
        "b" => {
            if require_stack(stack, 1, io)? {
                let bits = stack.pop().unwrap().abs().bit_length() as u64;
                stack.push(BigInt::from_u64(bits));
            }
        }
        "P" => {
            if require_stack(stack, 1, io)? {
                let v = stack.pop().unwrap();
                stack.push(prime_check(&v));
            }
        }
        "c" => stack.clear(),
        "p" => {
            if let Some(v) = stack.pop() {
                writeln!(io.stdout, "{}", format_hex(&v))?;
            } else {
                writeln!(io.stdout, "stack is empty")?;
            }
        }
        "f" => {
            for i in (0..stack.len()).rev() {
                writeln!(io.stdout, "[{:2}]: {}", i, format_hex(&stack[i]))?;
            }
        }
        "?" => {
            write!(io.stdout, "{MPICALC_HELP}")?;
        }
        _ => {
            writeln!(io.stderr, "invalid operator")?;
        }
    }
    Ok(())
}

pub fn mpicalc_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("mpicalc", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if p.has(argopt::HELP) || p.has(argopt::VERSION) {
        writeln!(io.stdout, "mpicalc 2.0")?;
        writeln!(io.stdout, "libgcrypt-compatible WinuxCmd implementation")?;
        writeln!(io.stdout, "Syntax: mpicalc [options]")?;
        writeln!(io.stdout, "Simple interactive big integer RPN calculator")?;
        return Ok(0);
    }
    if p.has("print-config") {
        writeln!(io.stdout, "mpi-implementation: winuxcmd-portable")?;
        return Ok(0);
    }
    if !p.positionals.is_empty() {
        writeln!(io.stderr, "usage: mpicalc [options]  (--help for help)")?;
        return Ok(1);
    }

    let mut input = String::new();
    let mut raw = Vec::new();
    io.stdin.read_to_end(&mut raw)?;
    input.push_str(&String::from_utf8_lossy(&raw));

    let mut stack = Vec::new();
    for line in input.lines() {
        let active = match line.find('#') {
            Some(pos) => &line[..pos],
            None => line,
        };
        for token in active.split_whitespace() {
            process_token(token, &mut stack, io)?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{os, MemIo, ScratchCtx};

    #[test]
    fn mpicalc_rpn_ops() {
        let sb = ScratchCtx::new("mpicalc");
        let ctx = sb.ctx();
        let mut h = MemIo::new("0A 05 + p 02 03 05 ^ p 0FF P p\n");
        let mut io = h.split();
        let rc = mpicalc_cmd(&os(&[]), &mut io, &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(h.out(), "0F\n03\n00\n");
        assert_eq!(h.err(), "");
    }
}
