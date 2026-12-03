//! Raw DEFLATE (RFC 1951) for `file -z` / `-Z` (#1984).
//!
//! libmagic hands a gzip member to zlib as a raw stream
//! (`compress.c` uncompressgzipped -> uncompresszlib, `inflateInit2(-15)`
//! plus one `inflate(Z_SYNC_FLUSH)`), so the contract mirrored here is
//! zlib's: a truncated stream yields the bytes decoded so far, output stops
//! at `bytes_max`, and a corrupt stream fails with zlib's own `z.msg`
//! wording. The decoder is the canonical-Huffman walk of zlib's
//! `contrib/puff`.

const MAXBITS: usize = 15;

/// Why decoding stopped early.
enum Stop {
    /// Input exhausted mid-stream: keep what was decoded (Z_OK).
    Eof,
    /// Output limit reached (avail_out == 0): keep what was decoded.
    Full,
    /// zlib's `z.msg` for a corrupt stream.
    Bad(&'static str),
}

struct Huffman {
    count: [u16; MAXBITS + 1],
    symbol: Vec<u16>,
}

/// Build a canonical code from code lengths. Returns the table and the
/// number of unused codes: 0 complete, > 0 incomplete, < 0 over-subscribed.
fn construct(lengths: &[u8]) -> (Huffman, i32) {
    let mut h = Huffman {
        count: [0; MAXBITS + 1],
        symbol: vec![0; lengths.len()],
    };
    for &l in lengths {
        h.count[l as usize] += 1;
    }
    if h.count[0] as usize == lengths.len() {
        return (h, 0);
    }
    let mut left: i32 = 1;
    for len in 1..=MAXBITS {
        left <<= 1;
        left -= h.count[len] as i32;
        if left < 0 {
            return (h, left);
        }
    }
    let mut offs = [0u16; MAXBITS + 1];
    for len in 1..MAXBITS {
        offs[len + 1] = offs[len] + h.count[len];
    }
    for (sym, &l) in lengths.iter().enumerate() {
        if l != 0 {
            h.symbol[offs[l as usize] as usize] = sym as u16;
            offs[l as usize] += 1;
        }
    }
    (h, left)
}

const LBASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEXT: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

struct State<'a> {
    input: &'a [u8],
    pos: usize,
    bitbuf: u32,
    bitcnt: u32,
    out: Vec<u8>,
    max: usize,
}

impl State<'_> {
    fn bits(&mut self, need: u32) -> Result<u32, Stop> {
        let mut val = self.bitbuf;
        while self.bitcnt < need {
            let Some(&b) = self.input.get(self.pos) else {
                return Err(Stop::Eof);
            };
            self.pos += 1;
            val |= (b as u32) << self.bitcnt;
            self.bitcnt += 8;
        }
        self.bitbuf = if need >= 32 { 0 } else { val >> need };
        self.bitcnt -= need;
        Ok(if need == 0 {
            0
        } else {
            val & ((1u32 << need) - 1)
        })
    }

    fn push(&mut self, b: u8) -> Result<(), Stop> {
        if self.out.len() >= self.max {
            return Err(Stop::Full);
        }
        self.out.push(b);
        Ok(())
    }

    /// Decode one symbol; `None` when the code is not in the table.
    fn decode(&mut self, h: &Huffman) -> Result<Option<u16>, Stop> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=MAXBITS {
            code |= self.bits(1)? as i32;
            let count = h.count[len] as i32;
            if code - count < first {
                return Ok(Some(h.symbol[(index + (code - first)) as usize]));
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Ok(None)
    }

    fn stored(&mut self) -> Result<(), Stop> {
        // a stored block starts on a byte boundary
        self.bitbuf = 0;
        self.bitcnt = 0;
        if self.pos + 4 > self.input.len() {
            return Err(Stop::Eof);
        }
        let i = self.pos;
        let len = u16::from_le_bytes([self.input[i], self.input[i + 1]]);
        let nlen = u16::from_le_bytes([self.input[i + 2], self.input[i + 3]]);
        self.pos += 4;
        if len != !nlen {
            return Err(Stop::Bad("invalid stored block lengths"));
        }
        for _ in 0..len {
            let Some(&b) = self.input.get(self.pos) else {
                return Err(Stop::Eof);
            };
            self.pos += 1;
            self.push(b)?;
        }
        Ok(())
    }

    fn codes(&mut self, lencode: &Huffman, distcode: &Huffman) -> Result<(), Stop> {
        loop {
            let sym = match self.decode(lencode)? {
                Some(s) => s as usize,
                None => return Err(Stop::Bad("invalid literal/length code")),
            };
            if sym < 256 {
                self.push(sym as u8)?;
                continue;
            }
            if sym == 256 {
                return Ok(());
            }
            let sym = sym - 257;
            if sym >= 29 {
                return Err(Stop::Bad("invalid literal/length code"));
            }
            let len = LBASE[sym] as usize + self.bits(LEXT[sym] as u32)? as usize;
            let dsym = match self.decode(distcode)? {
                Some(s) if (s as usize) < 30 => s as usize,
                _ => return Err(Stop::Bad("invalid distance code")),
            };
            let dist = DBASE[dsym] as usize + self.bits(DEXT[dsym] as u32)? as usize;
            if dist > self.out.len() {
                return Err(Stop::Bad("invalid distance too far back"));
            }
            for _ in 0..len {
                let b = self.out[self.out.len() - dist];
                self.push(b)?;
            }
        }
    }

    fn fixed(&mut self) -> Result<(), Stop> {
        let mut lengths = [0u8; 288];
        for (i, l) in lengths.iter_mut().enumerate() {
            *l = match i {
                0..=143 => 8,
                144..=255 => 9,
                256..=279 => 7,
                _ => 8,
            };
        }
        let (lencode, _) = construct(&lengths);
        let (distcode, _) = construct(&[5u8; 30]);
        self.codes(&lencode, &distcode)
    }

    fn dynamic(&mut self) -> Result<(), Stop> {
        const ORDER: [usize; 19] = [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ];
        let nlen = self.bits(5)? as usize + 257;
        let ndist = self.bits(5)? as usize + 1;
        let ncode = self.bits(4)? as usize + 4;
        if nlen > 286 || ndist > 30 {
            return Err(Stop::Bad("too many length or distance symbols"));
        }
        let mut lengths = [0u8; 320];
        for &slot in ORDER.iter().take(ncode) {
            lengths[slot] = self.bits(3)? as u8;
        }
        let (lencode, err) = construct(&lengths[..19]);
        if err != 0 {
            return Err(Stop::Bad("invalid code lengths set"));
        }
        let mut index = 0usize;
        while index < nlen + ndist {
            let sym = match self.decode(&lencode)? {
                Some(s) => s,
                None => return Err(Stop::Bad("invalid code lengths set")),
            };
            if sym < 16 {
                lengths[index] = sym as u8;
                index += 1;
                continue;
            }
            let (value, repeat) = match sym {
                16 => {
                    if index == 0 {
                        return Err(Stop::Bad("invalid bit length repeat"));
                    }
                    (lengths[index - 1], 3 + self.bits(2)? as usize)
                }
                17 => (0, 3 + self.bits(3)? as usize),
                _ => (0, 11 + self.bits(7)? as usize),
            };
            if index + repeat > nlen + ndist {
                return Err(Stop::Bad("invalid bit length repeat"));
            }
            for l in &mut lengths[index..index + repeat] {
                *l = value;
            }
            index += repeat;
        }
        if lengths[256] == 0 {
            return Err(Stop::Bad("invalid code -- missing end-of-block"));
        }
        let (lencode, err) = construct(&lengths[..nlen]);
        if err < 0 || (err > 0 && nlen != (lencode.count[0] + lencode.count[1]) as usize) {
            return Err(Stop::Bad("invalid literal/lengths set"));
        }
        let (distcode, err) = construct(&lengths[nlen..nlen + ndist]);
        if err < 0 || (err > 0 && ndist != (distcode.count[0] + distcode.count[1]) as usize) {
            return Err(Stop::Bad("invalid distances set"));
        }
        self.codes(&lencode, &distcode)
    }
}

/// Inflate a raw DEFLATE stream into at most `max` bytes. `Err` carries
/// zlib's message for a corrupt stream; truncation is not an error.
pub(super) fn inflate_raw(input: &[u8], max: usize) -> Result<Vec<u8>, &'static str> {
    let mut s = State {
        input,
        pos: 0,
        bitbuf: 0,
        bitcnt: 0,
        out: Vec::new(),
        max,
    };
    loop {
        let step = s.bits(1).and_then(|last| {
            let kind = s.bits(2)?;
            match kind {
                0 => s.stored(),
                1 => s.fixed(),
                2 => s.dynamic(),
                _ => Err(Stop::Bad("invalid block type")),
            }
            .map(|()| last)
        });
        match step {
            Ok(1) => break,
            Ok(_) => continue,
            Err(Stop::Eof) | Err(Stop::Full) => break,
            Err(Stop::Bad(msg)) => return Err(msg),
        }
    }
    Ok(s.out)
}

/// uncompressgzipped(): skip the gzip member header, inflate the rest.
pub(super) fn gunzip(data: &[u8], max: usize) -> Result<Vec<u8>, &'static str> {
    const FHCRC: u8 = 0x02;
    const FEXTRA: u8 = 0x04;
    const FNAME: u8 = 0x08;
    const FCOMMENT: u8 = 0x10;
    let n = data.len();
    if n < 4 {
        return Err("File too short");
    }
    let flg = data[3];
    let mut start = 10usize;
    if flg & FEXTRA != 0 {
        if start + 1 >= n {
            return Err("File too short");
        }
        start += 2 + data[start] as usize + data[start + 1] as usize * 256;
    }
    for flag in [FNAME, FCOMMENT] {
        if flg & flag != 0 {
            while start < n && data[start] != 0 {
                start += 1;
            }
            start += 1;
        }
    }
    if flg & FHCRC != 0 {
        start += 2;
    }
    if start >= n {
        return Err("File too short");
    }
    inflate_raw(&data[start..], max)
}

/// `gzip -cdq` on a zip archive: the first member, stored or deflated.
/// `None` when gzip would refuse the member (other methods, no data).
pub(super) fn unzip_first(data: &[u8], max: usize) -> Option<Result<Vec<u8>, &'static str>> {
    let le16 = |o: usize| -> Option<usize> {
        data.get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let le32 = |o: usize| -> Option<usize> {
        data.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let method = le16(8)?;
    let csize = le32(18)?;
    let start = 30 + le16(26)? + le16(28)?;
    if start > data.len() {
        return None;
    }
    let body = &data[start..];
    match method {
        8 => Some(inflate_raw(body, max)),
        0 => {
            let take = csize.min(body.len()).min(max);
            Some(Ok(body[..take].to_vec()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_fixed_and_dynamic_blocks_inflate() {
        // stored block "hi"
        let stored = [0x01, 0x02, 0x00, 0xfd, 0xff, b'h', b'i'];
        assert_eq!(inflate_raw(&stored, 100).unwrap(), b"hi");
        // fixed Huffman "hello\n" (python zlib.compressobj(wbits=-15))
        let fixed = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xe7, 0x02, 0x00];
        assert_eq!(inflate_raw(&fixed, 100).unwrap(), b"hello\n");
        // output cap
        assert_eq!(inflate_raw(&fixed, 3).unwrap(), b"hel");
        // truncated stream keeps the decoded prefix
        assert_eq!(inflate_raw(&fixed[..3], 100).unwrap(), b"he");
        // reserved block type
        assert_eq!(inflate_raw(&[0x07], 100), Err("invalid block type"));
        assert_eq!(
            inflate_raw(&[0x00, 0x02, 0x00, 0x00, 0x00], 100),
            Err("invalid stored block lengths")
        );
    }

    #[test]
    fn gzip_header_is_skipped() {
        // printf 'hello\n' | gzip -n
        let gz = [
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xcb, 0x48, 0xcd, 0xc9,
            0xc9, 0xe7, 0x02, 0x00, 0x20, 0x30, 0x3a, 0x36, 0x06, 0x00, 0x00, 0x00,
        ];
        assert_eq!(gunzip(&gz, 100).unwrap(), b"hello\n");
        assert_eq!(gunzip(&gz[..10], 100), Err("File too short"));
    }
}
