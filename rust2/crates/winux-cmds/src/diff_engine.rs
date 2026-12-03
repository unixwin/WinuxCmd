//! GNU diffutils 3.10 comparison core for `diff` (#1488).
//!
//! `sdiff` and `diff3` reach this engine through `diff` itself, exactly as
//! GNU composes them (sdiff runs `diff -y` / `diff --sdiff-merge-assist`,
//! diff3 parses `diff`'s normal output), so this module is the single
//! place that decides which lines differ.
//!
//! It is a byte-faithful port of the parts of GNU `src/io.c` and
//! `src/analyze.c` (with gnulib `lib/diffseq.h`) that shape the edit
//! script:
//!
//! * [`FileText::new`] is `prepare_text`: optional `\r\n` -> `\n`
//!   stripping and the appended newline of an incomplete last line.
//! * [`Comparison::new`] is `find_identical_ends` + `find_and_hash_each_line`:
//!   the identical prefix/suffix (kept `horizon_lines` deep, so
//!   `--horizon-lines` limits how far `shift_boundaries` may move a hunk),
//!   and the line equivalence classes under `-i -E -Z -b -w`.
//! * [`Comparison::analyze`] is `discard_confusing_lines` + `compareseq`
//!   (Myers' O(ND) with GNU's `too_expensive` cutoff, the
//!   `--speed-large-files` heuristic, and `--minimal`) + `shift_boundaries`
//!   + `build_script` / `build_reverse_script`.
//!
//! Everything works on bytes: lines are never decoded, so non-UTF-8 text
//! and binary data under `-a` round-trip unchanged.

use std::borrow::Cow;
use std::collections::HashMap;

/// The C locale `isspace` set (space, `\t`, `\n`, `\v`, `\f`, `\r`).
pub fn c_isspace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// GNU `enum DIFF_white_space`, in GNU's order (the option handlers
/// compare against it: `-Z`/`-E` only add to modes below `-b`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum WhiteSpace {
    #[default]
    None,
    TabExpansion,
    TrailingSpace,
    TabExpansionAndTrailingSpace,
    SpaceChange,
    AllSpace,
}

impl WhiteSpace {
    /// `-b`: `if (ignore_white_space < IGNORE_SPACE_CHANGE) ... = IGNORE_SPACE_CHANGE`.
    pub fn with_space_change(self) -> WhiteSpace {
        if self < WhiteSpace::SpaceChange {
            WhiteSpace::SpaceChange
        } else {
            self
        }
    }

    /// `-Z`: `ignore_white_space |= IGNORE_TRAILING_SPACE` below `-b`.
    pub fn with_trailing_space(self) -> WhiteSpace {
        match self {
            WhiteSpace::None => WhiteSpace::TrailingSpace,
            WhiteSpace::TabExpansion => WhiteSpace::TabExpansionAndTrailingSpace,
            other => other,
        }
    }

    /// `-E`: `ignore_white_space |= IGNORE_TAB_EXPANSION` below `-b`.
    pub fn with_tab_expansion(self) -> WhiteSpace {
        match self {
            WhiteSpace::None => WhiteSpace::TabExpansion,
            WhiteSpace::TrailingSpace => WhiteSpace::TabExpansionAndTrailingSpace,
            other => other,
        }
    }

    fn tab_expansion(self) -> bool {
        matches!(
            self,
            WhiteSpace::TabExpansion | WhiteSpace::TabExpansionAndTrailingSpace
        )
    }

    pub fn trailing_space(self) -> bool {
        matches!(
            self,
            WhiteSpace::TrailingSpace | WhiteSpace::TabExpansionAndTrailingSpace
        )
    }
}

/// When two lines are "the same" (GNU `lines_differ` + the line hash).
#[derive(Clone, Copy, Debug)]
pub struct Equivalence {
    pub ignore_case: bool,
    pub white_space: WhiteSpace,
    pub tabsize: usize,
}

/// The byte sequence GNU `find_and_hash_each_line` feeds to its hash for
/// one line (`line` excludes the terminating newline). Two lines are in
/// one equivalence class exactly when these sequences are equal, which is
/// also what `lines_differ` decides for the same options.
fn canonical<'a>(line: &'a [u8], eq: &Equivalence) -> Cow<'a, [u8]> {
    let fold = |c: u8| {
        if eq.ignore_case {
            c.to_ascii_lowercase()
        } else {
            c
        }
    };
    match eq.white_space {
        WhiteSpace::None => {
            if eq.ignore_case {
                Cow::Owned(line.iter().map(|&c| c.to_ascii_lowercase()).collect())
            } else {
                Cow::Borrowed(line)
            }
        }
        WhiteSpace::AllSpace => Cow::Owned(
            line.iter()
                .filter(|&&c| !c_isspace(c))
                .map(|&c| fold(c))
                .collect(),
        ),
        WhiteSpace::SpaceChange => {
            let mut out = Vec::with_capacity(line.len());
            let mut i = 0usize;
            while i < line.len() {
                let c = line[i];
                if c_isspace(c) {
                    let mut j = i;
                    while j < line.len() && c_isspace(line[j]) {
                        j += 1;
                    }
                    if j == line.len() {
                        // trailing white space counts as nothing
                        break;
                    }
                    out.push(b' ');
                    i = j;
                    continue;
                }
                out.push(fold(c));
                i += 1;
            }
            Cow::Owned(out)
        }
        ws => {
            let tabsize = eq.tabsize.max(1);
            let mut out = Vec::with_capacity(line.len());
            let mut column = 0usize;
            let mut i = 0usize;
            while i < line.len() {
                let mut c = line[i];
                i += 1;
                if ws.trailing_space() && c_isspace(c) && line[i..].iter().all(|&b| c_isspace(b)) {
                    break;
                }
                let mut repetitions = 1usize;
                if ws.tab_expansion() {
                    match c {
                        0x08 => column = column.saturating_sub(1),
                        b'\t' => {
                            c = b' ';
                            repetitions = tabsize - column % tabsize;
                            column = column.checked_add(repetitions).unwrap_or(0);
                        }
                        b'\r' => column = 0,
                        _ => column += 1,
                    }
                }
                let c = fold(c);
                for _ in 0..repetitions {
                    out.push(c);
                }
            }
            Cow::Owned(out)
        }
    }
}

/// One input after GNU `prepare_text`.
#[derive(Clone, Debug, Default)]
pub struct FileText {
    /// The text; non-empty text always ends with `\n` (an incomplete last
    /// line gets one appended and [`FileText::missing_newline`] set).
    pub buf: Vec<u8>,
    pub missing_newline: bool,
}

impl FileText {
    pub fn new(mut raw: Vec<u8>, strip_trailing_cr: bool) -> FileText {
        if strip_trailing_cr {
            // Only a CR that immediately precedes LF goes away.
            let n = raw.len();
            let mut dst = 0usize;
            let mut src = 0usize;
            while src < n {
                if raw[src] == b'\r' && src + 1 < n && raw[src + 1] == b'\n' {
                    src += 1;
                }
                raw[dst] = raw[src];
                dst += 1;
                src += 1;
            }
            raw.truncate(dst);
        }
        let mut missing_newline = false;
        if raw.last().is_some_and(|&b| b != b'\n') {
            raw.push(b'\n');
            missing_newline = true;
        }
        FileText {
            buf: raw,
            missing_newline,
        }
    }
}

/// One side of a comparison: the text, its line table, and the analysis
/// state for the lines between the identical prefix and suffix.
///
/// Line numbers follow GNU's internal convention: relative line 0 is the
/// first line after the identical prefix, prefix lines are negative, and
/// [`Side::translate`] turns a relative number into a 1-based file line.
pub struct Side<'a> {
    pub text: &'a [u8],
    pub missing_newline: bool,
    /// Absolute start offset of every line, plus one end offset. For an
    /// incomplete last line in a robust output style the end offset stops
    /// before the appended newline (GNU `linbuf[line]--`).
    starts: Vec<usize>,
    pub prefix_lines: isize,
    /// Lines between the identical prefix and suffix (GNU
    /// `buffered_lines`); only these take part in the comparison.
    pub buffered_lines: isize,
    /// Relative end of the file (GNU `valid_lines`).
    pub valid_lines: isize,
    equivs: Vec<usize>,
    /// `changed[r + 1]` for relative line `r`; one zero sentinel slot on
    /// each side (GNU `flag_space`).
    changed: Vec<u8>,
}

impl<'a> Side<'a> {
    fn index(&self, r: isize) -> usize {
        (self.prefix_lines + r) as usize
    }

    /// Offset where relative line `r` starts (`r == valid_lines` is the
    /// end of the text).
    pub fn line_start(&self, r: isize) -> usize {
        self.starts[self.index(r)]
    }

    /// Relative line `r`, including its newline (an incomplete last line
    /// in a robust style has none).
    pub fn line(&self, r: isize) -> &'a [u8] {
        let text: &'a [u8] = self.text;
        &text[self.line_start(r)..self.line_start(r + 1)]
    }

    /// Lines `from..upto` as one contiguous slice.
    pub fn lines(&self, from: isize, upto: isize) -> &'a [u8] {
        let text: &'a [u8] = self.text;
        &text[self.line_start(from)..self.line_start(upto)]
    }

    /// GNU `translate_line_number`.
    pub fn translate(&self, r: isize) -> isize {
        r + self.prefix_lines + 1
    }

    fn changed_at(&self, r: isize) -> bool {
        let i = r + 1;
        i >= 0 && (i as usize) < self.changed.len() && self.changed[i as usize] != 0
    }
}

/// One entry of an edit script (GNU `struct change`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub line0: isize,
    pub line1: isize,
    pub deleted: isize,
    pub inserted: isize,
    /// GNU context.c `mark_ignorable` result (context/unified only).
    pub ignore: bool,
}

/// Knobs of the comparison that are fixed before reading lines.
#[derive(Clone, Copy, Debug)]
pub struct BuildOptions {
    pub equivalence: Equivalence,
    /// GNU `robust_output_style`: everything but `-e`/`-f`. Non-robust
    /// styles silently complete an incomplete last line.
    pub robust: bool,
    /// `horizon_lines`, already raised to at least the context.
    pub horizon_lines: usize,
}

pub struct Comparison<'a> {
    pub files: [Side<'a>; 2],
    equiv_max: usize,
}

fn line_starts(buf: &[u8], missing_newline: bool, robust: bool) -> Vec<usize> {
    let mut starts = Vec::with_capacity(buf.len() / 32 + 2);
    starts.push(0usize);
    for (i, &b) in buf.iter().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    if buf.is_empty() {
        return starts;
    }
    if missing_newline && robust {
        let last = starts.len() - 1;
        starts[last] -= 1;
    }
    starts
}

fn count_newlines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

/// GNU `find_identical_ends`: returns (prefix_end, suffix_begin) byte
/// offsets for both buffers.
fn identical_ends(
    t0: &FileText,
    t1: &FileText,
    same: bool,
    robust: bool,
    horizon: usize,
) -> ([usize; 2], [usize; 2]) {
    let b0 = &t0.buf;
    let b1 = &t1.buf;
    let n0 = b0.len();
    let n1 = b1.len();

    let (mut p0, mut p1);
    if same {
        p0 = n1;
        p1 = n1;
    } else {
        let lim = n0.min(n1);
        let mut i = 0usize;
        while i < lim && b0[i] == b1[i] {
            i += 1;
        }
        p0 = i;
        p1 = i;
        // Don't mistakenly count a missing newline as part of the prefix.
        if robust
            && ((n0 - usize::from(t0.missing_newline) < p0)
                != (n1 - usize::from(t1.missing_newline) < p1))
        {
            p0 -= 1;
            p1 -= 1;
        }
    }

    // Back up to a line beginning, then keep HORIZON more prefix lines.
    let mut h = horizon;
    while p0 != 0 {
        if b0[p0 - 1] == b'\n' {
            if h == 0 {
                break;
            }
            h -= 1;
        }
        p0 -= 1;
        p1 -= 1;
    }
    let prefix_end = [p0, p1];

    let mut s0 = n0;
    let mut s1 = n1;
    if !robust || t0.missing_newline == t1.missing_newline {
        let end0 = n0;
        let mut beg0 = prefix_end[0] + n0.saturating_sub(n1);
        let mut q0 = n0;
        let mut q1 = n1;
        while q0 != beg0 {
            q0 -= 1;
            q1 -= 1;
            if b0[q0] != b1[q1] {
                q0 += 1;
                q1 += 1;
                beg0 = q0;
                break;
            }
        }
        // Not at a line beginning in both files: the rest of that line
        // joins the body. Keep HORIZON more suffix lines, plus one that
        // shift_boundaries may need.
        let at_bol = (q0 == 0 || b0[q0 - 1] == b'\n') && (q1 == 0 || b1[q1 - 1] == b'\n');
        let mut i = horizon + usize::from(!at_bol);
        while i > 0 && q0 != end0 {
            i -= 1;
            while b0[q0] != b'\n' {
                q0 += 1;
            }
            q0 += 1;
        }
        q1 += q0 - beg0;
        s0 = q0;
        s1 = q1;
    }
    (prefix_end, [s0, s1])
}

impl<'a> Comparison<'a> {
    /// Split both texts into lines and assign equivalence classes to the
    /// lines between the identical prefix and suffix. `t0` and `t1` may be
    /// the same object (one file named twice, or `-` twice).
    pub fn new(t0: &'a FileText, t1: &'a FileText, opts: &BuildOptions) -> Comparison<'a> {
        let same = std::ptr::eq(t0, t1);
        let (prefix_end, suffix_begin) =
            identical_ends(t0, t1, same, opts.robust, opts.horizon_lines);
        let texts = [t0, t1];
        let prefix_lines = count_newlines(&t0.buf[..prefix_end[0]]) as isize;

        let mut sides: Vec<Side<'a>> = Vec::with_capacity(2);
        for f in 0..2 {
            let t = texts[f];
            let starts = line_starts(&t.buf, t.missing_newline, opts.robust);
            let total_lines = starts.len() as isize - 1;
            let buffered =
                count_newlines(&t.buf[prefix_end[f]..suffix_begin[f].max(prefix_end[f])]) as isize;
            sides.push(Side {
                text: &t.buf,
                missing_newline: t.missing_newline,
                starts,
                prefix_lines,
                buffered_lines: buffered,
                valid_lines: total_lines - prefix_lines,
                equivs: Vec::new(),
                changed: vec![0u8; buffered as usize + 3],
            });
        }

        // Equivalence classes; class 0 is reserved for unhashed lines.
        let mut classes: HashMap<(bool, Cow<'a, [u8]>), usize> = HashMap::new();
        let mut next_class = 1usize;
        for (f, side) in sides.iter_mut().enumerate() {
            let t = texts[f];
            let buf: &'a [u8] = &t.buf;
            let mut equivs = Vec::with_capacity(side.buffered_lines as usize);
            for r in 0..side.buffered_lines {
                let abs = (side.prefix_lines + r) as usize;
                let start = side.starts[abs];
                let mut end = start;
                while buf[end] != b'\n' {
                    end += 1;
                }
                // The incomplete last line can only equal the other file's
                // incomplete last line unless trailing white space is
                // ignored (GNU buckets[-1]).
                let incomplete = end + 1 == buf.len()
                    && t.missing_newline
                    && opts.robust
                    && opts.equivalence.white_space < WhiteSpace::TrailingSpace;
                let key = (incomplete, canonical(&buf[start..end], &opts.equivalence));
                let id = *classes.entry(key).or_insert_with(|| {
                    next_class += 1;
                    next_class - 1
                });
                equivs.push(id);
            }
            side.equivs = equivs;
        }

        let mut it = sides.into_iter();
        let s0 = it.next().expect("two sides");
        let s1 = it.next().expect("two sides");
        Comparison {
            files: [s0, s1],
            equiv_max: next_class,
        }
    }

    fn set_changed(&mut self, f: usize, r: usize) {
        self.files[f].changed[r + 1] = 1;
    }

    /// Run the GNU analysis and return the edit script: forward order, or
    /// last-change-first when `reverse` (GNU `build_reverse_script`, the
    /// `-e` order).
    pub fn analyze(
        &mut self,
        minimal: bool,
        speed_large_files: bool,
        reverse: bool,
    ) -> Vec<Change> {
        let (undiscarded, realindexes) = self.discard_confusing_lines(minimal);
        let n0 = undiscarded[0].len() as isize;
        let n1 = undiscarded[1].len() as isize;
        let diags = n0 + n1 + 3;
        let mut too_expensive: isize = 1;
        let mut d = diags;
        while d != 0 {
            too_expensive <<= 1;
            d >>= 2;
        }
        let mut seq = DiffSeq {
            xvec: &undiscarded[0],
            yvec: &undiscarded[1],
            fdiag: vec![0isize; diags as usize],
            bdiag: vec![0isize; diags as usize],
            offset: n1 + 1,
            heuristic: speed_large_files,
            too_expensive: too_expensive.max(4096),
            deleted: Vec::new(),
            inserted: Vec::new(),
        };
        seq.compareseq(0, n0, 0, n1, minimal);
        let deleted = std::mem::take(&mut seq.deleted);
        let inserted = std::mem::take(&mut seq.inserted);
        drop(seq);
        for x in deleted {
            let r = realindexes[0][x as usize];
            self.set_changed(0, r);
        }
        for y in inserted {
            let r = realindexes[1][y as usize];
            self.set_changed(1, r);
        }
        self.shift_boundaries();
        if reverse {
            self.build_reverse_script()
        } else {
            self.build_script()
        }
    }

    /// GNU `discard_confusing_lines`: lines with no match in the other
    /// file (and runs of over-frequent lines) are marked changed up front
    /// and hidden from `compareseq`.
    fn discard_confusing_lines(&mut self, minimal: bool) -> ([Vec<usize>; 2], [Vec<usize>; 2]) {
        let mut equiv_count = [vec![0isize; self.equiv_max], vec![0isize; self.equiv_max]];
        for (counts, side) in equiv_count.iter_mut().zip(self.files.iter()) {
            for &e in &side.equivs {
                counts[e] += 1;
            }
        }

        let mut discarded: [Vec<u8>; 2] = [
            vec![0u8; self.files[0].buffered_lines as usize],
            vec![0u8; self.files[1].buffered_lines as usize],
        ];

        for f in 0..2 {
            let end = self.files[f].buffered_lines as usize;
            let counts = &equiv_count[1 - f];
            let equivs = &self.files[f].equivs;
            let mut many: isize = 5;
            let mut tem = end / 64;
            loop {
                tem >>= 2;
                if tem == 0 {
                    break;
                }
                many *= 2;
            }
            for i in 0..end {
                if equivs[i] == 0 {
                    continue;
                }
                let nmatch = counts[equivs[i]];
                if nmatch == 0 {
                    discarded[f][i] = 1;
                } else if nmatch > many {
                    discarded[f][i] = 2;
                }
            }
        }

        for discards in discarded.iter_mut() {
            let end = discards.len() as isize;
            let mut i: isize = 0;
            while i < end {
                let d = |k: isize| k as usize;
                if discards[d(i)] == 2 {
                    discards[d(i)] = 0;
                } else if discards[d(i)] != 0 {
                    // A nonprovisional discard: find the end of its run.
                    let mut j = i;
                    let mut provisional: isize = 0;
                    while j < end {
                        if discards[d(j)] == 0 {
                            break;
                        }
                        if discards[d(j)] == 2 {
                            provisional += 1;
                        }
                        j += 1;
                    }
                    // Cancel provisional discards at the end, shrinking the run.
                    while j > i && discards[d(j - 1)] == 2 {
                        j -= 1;
                        discards[d(j)] = 0;
                        provisional -= 1;
                    }
                    let length = j - i;
                    if provisional * 4 > length {
                        while j > i {
                            j -= 1;
                            if discards[d(j)] == 2 {
                                discards[d(j)] = 0;
                            }
                        }
                    } else {
                        let mut minimum: isize = 1;
                        let mut tem = length >> 2;
                        loop {
                            tem >>= 2;
                            if tem <= 0 {
                                break;
                            }
                            minimum <<= 1;
                        }
                        minimum += 1;

                        // Cancel any subrun of MINIMUM or more provisionals.
                        let mut consec: isize = 0;
                        let mut jj: isize = 0;
                        while jj < length {
                            if discards[d(i + jj)] != 2 {
                                consec = 0;
                            } else {
                                consec += 1;
                                if minimum == consec {
                                    // Back up to the start of the subrun.
                                    jj -= consec;
                                } else if minimum < consec {
                                    discards[d(i + jj)] = 0;
                                }
                            }
                            jj += 1;
                        }

                        // From the start of the run: cancel provisionals
                        // until 3 nonprovisionals in a row, or the first
                        // nonprovisional at least 8 lines in.
                        consec = 0;
                        jj = 0;
                        while jj < length {
                            let k = d(i + jj);
                            if jj >= 8 && discards[k] == 1 {
                                break;
                            }
                            if discards[k] == 2 {
                                consec = 0;
                                discards[k] = 0;
                            } else if discards[k] == 0 {
                                consec = 0;
                            } else {
                                consec += 1;
                            }
                            if consec == 3 {
                                break;
                            }
                            jj += 1;
                        }

                        // I advances to the last line of the run.
                        i += length - 1;

                        // Same thing, from the end.
                        consec = 0;
                        jj = 0;
                        while jj < length {
                            let k = d(i - jj);
                            if jj >= 8 && discards[k] == 1 {
                                break;
                            }
                            if discards[k] == 2 {
                                consec = 0;
                                discards[k] = 0;
                            } else if discards[k] == 0 {
                                consec = 0;
                            } else {
                                consec += 1;
                            }
                            if consec == 3 {
                                break;
                            }
                            jj += 1;
                        }
                    }
                }
                i += 1;
            }
        }

        let mut undiscarded: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
        let mut realindexes: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
        for (f, discards) in discarded.iter().enumerate() {
            for (i, &d) in discards.iter().enumerate() {
                if minimal || d == 0 {
                    undiscarded[f].push(self.files[f].equivs[i]);
                    realindexes[f].push(i);
                } else {
                    self.set_changed(f, i);
                }
            }
        }
        (undiscarded, realindexes)
    }

    /// GNU `shift_boundaries`: slide each run of changes to merge with
    /// neighbouring runs and, failing that, as far down as possible.
    fn shift_boundaries(&mut self) {
        for f in 0..2 {
            let i_end = self.files[f].buffered_lines;
            let equivs = std::mem::take(&mut self.files[f].equivs);
            let (left, right) = self.files.split_at_mut(1);
            let (this, other) = if f == 0 {
                (&mut left[0], &right[0])
            } else {
                (&mut right[0], &left[0])
            };
            let ch: &mut [u8] = &mut this.changed;
            let oc: &[u8] = &other.changed;
            let c = flag_at;
            let set = set_flag;
            let eq = |a: isize, b: isize| equivs[a as usize] == equivs[b as usize];

            let mut i: isize = 0;
            let mut j: isize = 0;
            loop {
                // Find the beginning of the next run of changes, tracking
                // the corresponding point in the other file.
                while i < i_end && !c(ch, i) {
                    loop {
                        let v = c(oc, j);
                        j += 1;
                        if !v {
                            break;
                        }
                    }
                    i += 1;
                }
                if i == i_end {
                    break;
                }
                let mut start = i;
                // Find the end of this run.
                loop {
                    i += 1;
                    if !c(ch, i) {
                        break;
                    }
                }
                while c(oc, j) {
                    j += 1;
                }

                let mut corresponding;
                loop {
                    let runlength = i - start;

                    // Move the run back while the previous unchanged line
                    // matches the last changed one.
                    while start != 0 && eq(start - 1, i - 1) {
                        start -= 1;
                        set(ch, start, 1);
                        i -= 1;
                        set(ch, i, 0);
                        while c(ch, start - 1) {
                            start -= 1;
                        }
                        loop {
                            j -= 1;
                            if !c(oc, j) {
                                break;
                            }
                        }
                    }

                    corresponding = if c(oc, j - 1) { i } else { i_end };

                    // Move it forward while the first changed line matches
                    // the following unchanged one.
                    while i != i_end && eq(start, i) {
                        set(ch, start, 0);
                        start += 1;
                        set(ch, i, 1);
                        i += 1;
                        while c(ch, i) {
                            i += 1;
                        }
                        loop {
                            j += 1;
                            if !c(oc, j) {
                                break;
                            }
                            corresponding = i;
                        }
                    }

                    if runlength == i - start {
                        break;
                    }
                }

                // Move the fully merged run back to a corresponding run in
                // the other file, if possible.
                while corresponding < i {
                    start -= 1;
                    set(ch, start, 1);
                    i -= 1;
                    set(ch, i, 0);
                    loop {
                        j -= 1;
                        if !c(oc, j) {
                            break;
                        }
                    }
                }
            }
            self.files[f].equivs = equivs;
        }
    }

    fn build_script(&self) -> Vec<Change> {
        let s0 = &self.files[0];
        let s1 = &self.files[1];
        let mut script = Vec::new();
        let mut i0 = s0.buffered_lines;
        let mut i1 = s1.buffered_lines;
        while i0 >= 0 || i1 >= 0 {
            if s0.changed_at(i0 - 1) || s1.changed_at(i1 - 1) {
                let line0 = i0;
                let line1 = i1;
                while s0.changed_at(i0 - 1) {
                    i0 -= 1;
                }
                while s1.changed_at(i1 - 1) {
                    i1 -= 1;
                }
                script.push(Change {
                    line0: i0,
                    line1: i1,
                    deleted: line0 - i0,
                    inserted: line1 - i1,
                    ignore: false,
                });
            }
            i0 -= 1;
            i1 -= 1;
        }
        script.reverse();
        script
    }

    fn build_reverse_script(&self) -> Vec<Change> {
        let s0 = &self.files[0];
        let s1 = &self.files[1];
        let mut script = Vec::new();
        let len0 = s0.buffered_lines;
        let len1 = s1.buffered_lines;
        let mut i0: isize = 0;
        let mut i1: isize = 0;
        while i0 < len0 || i1 < len1 {
            if s0.changed_at(i0) || s1.changed_at(i1) {
                let line0 = i0;
                let line1 = i1;
                while s0.changed_at(i0) {
                    i0 += 1;
                }
                while s1.changed_at(i1) {
                    i1 += 1;
                }
                script.push(Change {
                    line0,
                    line1,
                    deleted: i0 - line0,
                    inserted: i1 - line1,
                    ignore: false,
                });
            }
            i0 += 1;
            i1 += 1;
        }
        script.reverse();
        script
    }
}

/// `changed` flag of relative line `k` (sentinel slots read as unset).
fn flag_at(v: &[u8], k: isize) -> bool {
    let i = k + 1;
    i >= 0 && (i as usize) < v.len() && v[i as usize] != 0
}

fn set_flag(v: &mut [u8], k: isize, val: u8) {
    v[(k + 1) as usize] = val;
}

/// gnulib `diffseq.h` state (`struct context`).
struct DiffSeq<'v> {
    xvec: &'v [usize],
    yvec: &'v [usize],
    fdiag: Vec<isize>,
    bdiag: Vec<isize>,
    /// Index of diagonal 0 in `fdiag`/`bdiag`.
    offset: isize,
    heuristic: bool,
    too_expensive: isize,
    deleted: Vec<isize>,
    inserted: Vec<isize>,
}

/// gnulib `struct partition`.
struct Partition {
    xmid: isize,
    ymid: isize,
    lo_minimal: bool,
    hi_minimal: bool,
}

const SNAKE_LIMIT: isize = 20;

impl DiffSeq<'_> {
    fn fd(&self, d: isize) -> isize {
        self.fdiag[(d + self.offset) as usize]
    }
    fn set_fd(&mut self, d: isize, v: isize) {
        let i = (d + self.offset) as usize;
        self.fdiag[i] = v;
    }
    fn bd(&self, d: isize) -> isize {
        self.bdiag[(d + self.offset) as usize]
    }
    fn set_bd(&mut self, d: isize, v: isize) {
        let i = (d + self.offset) as usize;
        self.bdiag[i] = v;
    }
    fn eq(&self, x: isize, y: isize) -> bool {
        self.xvec[x as usize] == self.yvec[y as usize]
    }

    /// gnulib `diag`: the midpoint of the shortest edit script for
    /// `[xoff, xlim) x [yoff, ylim)`.
    fn diag(
        &mut self,
        xoff: isize,
        xlim: isize,
        yoff: isize,
        ylim: isize,
        find_minimal: bool,
    ) -> Partition {
        let dmin = xoff - ylim;
        let dmax = xlim - yoff;
        let fmid = xoff - yoff;
        let bmid = xlim - ylim;
        let mut fmin = fmid;
        let mut fmax = fmid;
        let mut bmin = bmid;
        let mut bmax = bmid;
        let odd = (fmid - bmid) & 1 != 0;

        self.set_fd(fmid, xoff);
        self.set_bd(bmid, xlim);

        let mut c: isize = 1;
        loop {
            let mut big_snake = false;

            // Extend the top-down search by an edit step in each diagonal.
            if fmin > dmin {
                fmin -= 1;
                self.set_fd(fmin - 1, -1);
            } else {
                fmin += 1;
            }
            if fmax < dmax {
                fmax += 1;
                self.set_fd(fmax + 1, -1);
            } else {
                fmax -= 1;
            }
            let mut d = fmax;
            while d >= fmin {
                let tlo = self.fd(d - 1);
                let thi = self.fd(d + 1);
                let x0 = if tlo < thi { thi } else { tlo + 1 };
                let mut x = x0;
                let mut y = x0 - d;
                while x < xlim && y < ylim && self.eq(x, y) {
                    x += 1;
                    y += 1;
                }
                if x - x0 > SNAKE_LIMIT {
                    big_snake = true;
                }
                self.set_fd(d, x);
                if odd && bmin <= d && d <= bmax && self.bd(d) <= x {
                    return Partition {
                        xmid: x,
                        ymid: y,
                        lo_minimal: true,
                        hi_minimal: true,
                    };
                }
                d -= 2;
            }

            // Similarly extend the bottom-up search.
            if bmin > dmin {
                bmin -= 1;
                self.set_bd(bmin - 1, isize::MAX);
            } else {
                bmin += 1;
            }
            if bmax < dmax {
                bmax += 1;
                self.set_bd(bmax + 1, isize::MAX);
            } else {
                bmax -= 1;
            }
            let mut d = bmax;
            while d >= bmin {
                let tlo = self.bd(d - 1);
                let thi = self.bd(d + 1);
                let x0 = if tlo < thi { tlo } else { thi - 1 };
                let mut x = x0;
                let mut y = x0 - d;
                while xoff < x && yoff < y && self.eq(x - 1, y - 1) {
                    x -= 1;
                    y -= 1;
                }
                if x0 - x > SNAKE_LIMIT {
                    big_snake = true;
                }
                self.set_bd(d, x);
                if !odd && fmin <= d && d <= fmax && x <= self.fd(d) {
                    return Partition {
                        xmid: x,
                        ymid: y,
                        lo_minimal: true,
                        hi_minimal: true,
                    };
                }
                d -= 2;
            }

            if find_minimal {
                c += 1;
                continue;
            }

            // --speed-large-files: when some diagonal has made lots of
            // progress compared with the edit distance, return it as if it
            // had succeeded.
            if 200 < c && big_snake && self.heuristic {
                let mut best: isize = 0;
                let mut part = Partition {
                    xmid: 0,
                    ymid: 0,
                    lo_minimal: true,
                    hi_minimal: false,
                };
                let mut d = fmax;
                while d >= fmin {
                    let dd = d - fmid;
                    let x = self.fd(d);
                    let y = x - d;
                    let v = (x - xoff) * 2 - dd;
                    if v > 12 * (c + dd.abs())
                        && v > best
                        && xoff + SNAKE_LIMIT <= x
                        && x < xlim
                        && yoff + SNAKE_LIMIT <= y
                        && y < ylim
                    {
                        // Insist that it end with a significant snake.
                        let mut k: isize = 1;
                        while self.eq(x - k, y - k) {
                            if k == SNAKE_LIMIT {
                                best = v;
                                part.xmid = x;
                                part.ymid = y;
                                break;
                            }
                            k += 1;
                        }
                    }
                    d -= 2;
                }
                if best > 0 {
                    return part;
                }

                best = 0;
                let mut part = Partition {
                    xmid: 0,
                    ymid: 0,
                    lo_minimal: false,
                    hi_minimal: true,
                };
                let mut d = bmax;
                while d >= bmin {
                    let dd = d - bmid;
                    let x = self.bd(d);
                    let y = x - d;
                    let v = (xlim - x) * 2 + dd;
                    if v > 12 * (c + dd.abs())
                        && v > best
                        && xoff < x
                        && x <= xlim - SNAKE_LIMIT
                        && yoff < y
                        && y <= ylim - SNAKE_LIMIT
                    {
                        let mut k: isize = 0;
                        while self.eq(x + k, y + k) {
                            if k == SNAKE_LIMIT - 1 {
                                best = v;
                                part.xmid = x;
                                part.ymid = y;
                                break;
                            }
                            k += 1;
                        }
                    }
                    d -= 2;
                }
                if best > 0 {
                    return part;
                }
            }

            // Gone well beyond the call of duty: report halfway between the
            // best results so far.
            if c >= self.too_expensive {
                let mut fxybest: isize = -1;
                let mut fxbest: isize = 0;
                let mut d = fmax;
                while d >= fmin {
                    let mut x = self.fd(d).min(xlim);
                    let mut y = x - d;
                    if ylim < y {
                        x = ylim + d;
                        y = ylim;
                    }
                    if fxybest < x + y {
                        fxybest = x + y;
                        fxbest = x;
                    }
                    d -= 2;
                }
                let mut bxybest = isize::MAX;
                let mut bxbest: isize = 0;
                let mut d = bmax;
                while d >= bmin {
                    let mut x = xoff.max(self.bd(d));
                    let mut y = x - d;
                    if y < yoff {
                        x = yoff + d;
                        y = yoff;
                    }
                    if x + y < bxybest {
                        bxybest = x + y;
                        bxbest = x;
                    }
                    d -= 2;
                }
                return if (xlim + ylim) - bxybest < fxybest - (xoff + yoff) {
                    Partition {
                        xmid: fxbest,
                        ymid: fxybest - fxbest,
                        lo_minimal: true,
                        hi_minimal: false,
                    }
                } else {
                    Partition {
                        xmid: bxbest,
                        ymid: bxybest - bxbest,
                        lo_minimal: false,
                        hi_minimal: true,
                    }
                };
            }
            c += 1;
        }
    }

    /// gnulib `compareseq`.
    fn compareseq(
        &mut self,
        mut xoff: isize,
        mut xlim: isize,
        mut yoff: isize,
        mut ylim: isize,
        mut find_minimal: bool,
    ) {
        loop {
            // Slide down the bottom initial diagonal.
            while xoff < xlim && yoff < ylim && self.eq(xoff, yoff) {
                xoff += 1;
                yoff += 1;
            }
            // Slide up the top initial diagonal.
            while xoff < xlim && yoff < ylim && self.eq(xlim - 1, ylim - 1) {
                xlim -= 1;
                ylim -= 1;
            }
            if xoff == xlim {
                while yoff < ylim {
                    self.inserted.push(yoff);
                    yoff += 1;
                }
                return;
            }
            if yoff == ylim {
                while xoff < xlim {
                    self.deleted.push(xoff);
                    xoff += 1;
                }
                return;
            }

            let part = self.diag(xoff, xlim, yoff, ylim, find_minimal);

            let (xoff1, xlim1, yoff1, ylim1, fm1, xoff2, xlim2, yoff2, ylim2, fm2) = if (xlim
                + ylim)
                - (part.xmid + part.ymid)
                < (part.xmid + part.ymid) - (xoff + yoff)
            {
                // The second problem is smaller: do it first to lessen
                // recursion.
                (
                    part.xmid,
                    xlim,
                    part.ymid,
                    ylim,
                    part.hi_minimal,
                    xoff,
                    part.xmid,
                    yoff,
                    part.ymid,
                    part.lo_minimal,
                )
            } else {
                (
                    xoff,
                    part.xmid,
                    yoff,
                    part.ymid,
                    part.lo_minimal,
                    part.xmid,
                    xlim,
                    part.ymid,
                    ylim,
                    part.hi_minimal,
                )
            };
            self.compareseq(xoff1, xlim1, yoff1, ylim1, fm1);
            xoff = xoff2;
            xlim = xlim2;
            yoff = yoff2;
            ylim = ylim2;
            find_minimal = fm2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> BuildOptions {
        BuildOptions {
            equivalence: Equivalence {
                ignore_case: false,
                white_space: WhiteSpace::None,
                tabsize: 8,
            },
            robust: true,
            horizon_lines: 0,
        }
    }

    fn script(a: &[u8], b: &[u8], o: &BuildOptions) -> Vec<(isize, isize, isize, isize)> {
        let t0 = FileText::new(a.to_vec(), false);
        let t1 = FileText::new(b.to_vec(), false);
        let mut c = Comparison::new(&t0, &t1, o);
        c.analyze(false, false, false)
            .into_iter()
            .map(|ch| {
                (
                    c.files[0].translate(ch.line0),
                    c.files[1].translate(ch.line1),
                    ch.deleted,
                    ch.inserted,
                )
            })
            .collect()
    }

    #[test]
    fn prepare_text_appends_newline_and_strips_cr() {
        let t = FileText::new(b"a\r\nb\r".to_vec(), true);
        assert_eq!(t.buf, b"a\nb\r\n");
        assert!(t.missing_newline);
        let e = FileText::new(Vec::new(), false);
        assert!(e.buf.is_empty() && !e.missing_newline);
    }

    #[test]
    fn single_change_script() {
        let s = script(b"a\nb\nc\n", b"a\nB\nc\n", &opts());
        assert_eq!(s, vec![(2, 2, 1, 1)]);
    }

    #[test]
    fn shift_boundaries_moves_insertion_down() {
        // GNU prefers the later of two equivalent insertion points:
        // inserting "x\na\n" after the first "a" shifts below it.
        let s = script(b"a\nb\n", b"a\nx\na\nb\n", &opts());
        assert_eq!(s, vec![(2, 2, 0, 2)]);
    }

    #[test]
    fn incomplete_last_line_differs_from_complete() {
        let s = script(b"a\nb", b"a\nb\n", &opts());
        assert_eq!(s, vec![(2, 2, 1, 1)]);
        let mut o = opts();
        o.equivalence.white_space = WhiteSpace::TrailingSpace;
        assert!(script(b"a\nb", b"a\nb\n", &o).is_empty());
    }

    #[test]
    fn white_space_classes() {
        let mut o = opts();
        o.equivalence.white_space = WhiteSpace::SpaceChange;
        assert!(script(b"a  b \n", b"a b\n", &o).is_empty());
        assert_eq!(script(b" a\n", b"a\n", &o), vec![(1, 1, 1, 1)]);
        o.equivalence.white_space = WhiteSpace::AllSpace;
        assert!(script(b" a b\n", b"ab\n", &o).is_empty());
        o.equivalence.white_space = WhiteSpace::TabExpansion;
        assert!(script(b"\tx\n", b"        x\n", &o).is_empty());
        o.equivalence.white_space = WhiteSpace::None;
        o.equivalence.ignore_case = true;
        assert!(script(b"ABC\n", b"abc\n", &o).is_empty());
    }

    #[test]
    fn white_space_mode_ordering() {
        assert_eq!(
            WhiteSpace::None.with_trailing_space().with_tab_expansion(),
            WhiteSpace::TabExpansionAndTrailingSpace
        );
        assert_eq!(
            WhiteSpace::SpaceChange.with_trailing_space(),
            WhiteSpace::SpaceChange
        );
        assert_eq!(
            WhiteSpace::AllSpace.with_space_change(),
            WhiteSpace::AllSpace
        );
    }

    #[test]
    fn minimal_and_heuristic_agree_on_small_input() {
        let a = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let b = b"1\n2\nX\n4\n5\n6\nY\n8\n9\n";
        let t0 = FileText::new(a.to_vec(), false);
        let t1 = FileText::new(b.to_vec(), false);
        for (minimal, heuristic) in [(false, false), (true, false), (false, true)] {
            let mut c = Comparison::new(&t0, &t1, &opts());
            let s = c.analyze(minimal, heuristic, false);
            assert_eq!(s.len(), 2);
        }
    }

    #[test]
    fn reverse_script_is_last_first() {
        let t0 = FileText::new(b"a\nb\nc\nd\n".to_vec(), false);
        let t1 = FileText::new(b"A\nb\nc\nD\n".to_vec(), false);
        let mut c = Comparison::new(&t0, &t1, &opts());
        let s = c.analyze(false, false, true);
        assert_eq!(s.len(), 2);
        assert!(s[0].line0 > s[1].line0);
    }
}
