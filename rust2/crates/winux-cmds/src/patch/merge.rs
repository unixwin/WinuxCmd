//! `--merge`: apply a hunk with conflict markers instead of rejecting it
//! (GNU patch 2.7.6 `merge.c` and `bestmatch.h`).
//!
//! Line numbers are 1-based here, as upstream; `state.copy_ptr` is
//! `last_frozen_line`.

use super::cli::ConflictStyle;
use super::{copy_till, emit, FileState, Hunk, TLine};

/// The old and new sides of a hunk, addressed like `pch_char`.
struct Sides<'a> {
    old: Vec<(char, &'a str)>,
    new: Vec<(char, &'a str)>,
    new_no_newline: bool,
}

impl<'a> Sides<'a> {
    fn of(hunk: &'a Hunk) -> Self {
        let side = |skip: char| -> Vec<(char, &'a str)> {
            hunk.lines
                .iter()
                .filter(|l| l.tag != skip)
                .map(|l| (l.tag, l.text.as_str()))
                .collect()
        };
        Sides {
            old: side('+'),
            new: side('-'),
            new_no_newline: hunk.new_no_newline,
        }
    }

    fn o(&self, i: usize) -> char {
        self.old.get(i - 1).map_or('=', |l| l.0)
    }

    fn n(&self, i: usize) -> char {
        self.new.get(i - 1).map_or('^', |l| l.0)
    }

    fn new_line(&self, i: usize) -> TLine {
        TLine {
            text: self.new[i - 1].1.to_string(),
            nl: !(self.new_no_newline && i == self.new.len()),
        }
    }
}

/// `bestmatch`: the fewest insertions and deletions turning `a` into a
/// prefix of `b`, with at least `min` elements of `b` matched. Returns
/// `(changes, matched_in_b)`; `changes == max + 1` means no match.
fn bestmatch(a: i64, b: i64, equal: impl Fn(i64, i64) -> bool, min: i64, max: i64) -> (i64, i64) {
    let (xlim, ylim) = (a, b);
    let (dmin, dmax) = (-ylim, xlim);
    let (mut fmin, mut fmax) = (0i64, 0i64);
    let base = max + 1;
    let mut fd = vec![0i64; (2 * max + 3).max(3) as usize];
    let at = |d: i64| (d + base) as usize;
    let mut ymax = -1i64;
    let two_min = if min != 0 {
        if min > ylim {
            return (max + 1, -1);
        }
        2 * min
    } else {
        0
    };
    let (mut x, mut y) = (0i64, 0i64);
    while x < xlim && y < ylim && equal(x, y) {
        x += 1;
        y += 1;
    }
    if x == xlim && y >= min && x + y >= two_min {
        return (0, y);
    }
    fd[at(0)] = x;
    let mut c = 1i64;
    while c <= max {
        if fmin > dmin {
            fmin -= 1;
            fd[at(fmin - 1)] = -1;
        } else {
            fmin += 1;
        }
        if fmax < dmax {
            fmax += 1;
            fd[at(fmax + 1)] = -1;
        } else {
            fmax -= 1;
        }
        let mut d = fmax;
        while d >= fmin {
            let mut x = if fd[at(d - 1)] < fd[at(d + 1)] {
                fd[at(d + 1)]
            } else {
                fd[at(d - 1)] + 1
            };
            let mut y = x - d;
            while x < xlim && y < ylim && y >= 0 && equal(x, y) {
                x += 1;
                y += 1;
            }
            fd[at(d)] = x;
            if x == xlim && y >= min && x + y - c >= two_min {
                ymax = ymax.max(y);
                if y == ylim {
                    return (c, ymax);
                }
            }
            d -= 2;
        }
        if ymax != -1 {
            return (c, ymax);
        }
        c += 1;
    }
    (max + 1, ymax)
}

struct Matcher<'a> {
    sides: &'a Sides<'a>,
    input: &'a [TLine],
    same: &'a dyn Fn(&str, &str) -> bool,
}

impl Matcher<'_> {
    fn old_matches(&self, old: usize, line: i64) -> bool {
        line >= 1
            && self
                .input
                .get((line - 1) as usize)
                .is_some_and(|l| (self.same)(&l.text, self.sides.old[old - 1].1))
    }

    /// `locate_merge`: where the old side matches best, and how many
    /// input lines that match covers.
    fn locate(&self, hunk: &Hunk, state: &FileState, prefix: i64, suffix: i64) -> (i64, i64) {
        let pat_lines = self.sides.old.len() as i64;
        let input_lines = self.input.len() as i64;
        let first = if pat_lines == 0 {
            hunk.old_start + 1
        } else {
            hunk.old_start
        };
        let first_guess = first + state.in_offset;
        let context_lines = self.sides.old.iter().filter(|l| l.0 == ' ').count() as i64;
        let max_where = input_lines - pat_lines + context_lines + 1;
        let min_where = state.copy_ptr + 1;
        let mut max_pos_offset = max_where - first_guess;
        let mut max_neg_offset = first_guess - min_where;
        let max_offset = max_pos_offset.max(max_neg_offset);
        let mut where1 = first_guess;
        let mut max_matched = 0i64;

        if context_lines != 0 {
            let mut max = 2 * context_lines;
            let mut min = pat_lines - context_lines;
            let anchor = suffix - prefix;
            if anchor > 0 && first <= 1 {
                max_pos_offset = 0;
            }
            let match_until_eof = anchor < 0;
            if first_guess <= max_neg_offset {
                max_neg_offset = first_guess - 1;
            }
            let mut offset = 0i64;
            'search: while offset <= max_offset {
                for (guess, allowed) in [
                    (first_guess + offset, offset <= max_pos_offset),
                    (first_guess - offset, 0 < offset && offset <= max_neg_offset),
                ] {
                    if !allowed || guess < 1 || guess > input_lines + 1 {
                        continue;
                    }
                    let (changes, last) = bestmatch(
                        pat_lines,
                        input_lines + 1 - guess,
                        |x, y| self.old_matches(x as usize + 1, guess + y),
                        if match_until_eof {
                            input_lines - guess + 1
                        } else {
                            min
                        },
                        max,
                    );
                    if changes <= max && max_matched < last {
                        max_matched = last;
                        where1 = guess;
                        if changes == 0 {
                            break 'search;
                        }
                        min = last;
                        max = changes - 1;
                        if max < 0 {
                            break 'search;
                        }
                    }
                }
                offset += 1;
            }
        }
        (where1.max(min_where), max_matched)
    }

    /// `compute_changes`: a minimal diff between the old side and the
    /// `matched` input lines at `where1`; marks deleted old lines `-` and
    /// extra input lines `+`.
    fn changes(&self, where1: i64, matched: i64) -> (Vec<char>, Vec<char>) {
        let (n, m) = (self.sides.old.len(), matched.max(0) as usize);
        let equal = |x: usize, y: usize| self.old_matches(x + 1, where1 + y as i64);
        let mut lcs = vec![vec![0u32; m + 1]; n + 1];
        for x in (0..n).rev() {
            for y in (0..m).rev() {
                lcs[x][y] = if equal(x, y) {
                    lcs[x + 1][y + 1] + 1
                } else {
                    lcs[x + 1][y].max(lcs[x][y + 1])
                };
            }
        }
        let mut old_marks = vec![' '; n];
        let mut file_marks = vec![' '; m];
        let (mut x, mut y) = (0usize, 0usize);
        while x < n || y < m {
            if x < n && y < m && equal(x, y) {
                x += 1;
                y += 1;
            } else if x < n && (y >= m || lcs[x + 1][y] >= lcs[x][y + 1]) {
                old_marks[x] = '-';
                x += 1;
            } else {
                file_marks[y] = '+';
                y += 1;
            }
        }
        (old_marks, file_marks)
    }
}

/// `merge_result`: "Hunk #N merged at 4, NOT MERGED at 6-9."
#[derive(Default)]
struct Report {
    hunk: i64,
    last_what: &'static str,
    line: String,
}

impl Report {
    fn add(&mut self, what: &'static str, from: i64, to: i64) {
        if self.line.is_empty() {
            self.line = format!("Hunk #{} {what} at ", self.hunk);
        } else if self.last_what == what {
            self.line.push(',');
        } else {
            self.line.push_str(&format!(", {what} at "));
        }
        self.last_what = what;
        if to <= from {
            self.line.push_str(&from.to_string());
        } else {
            self.line.push_str(&format!("{from}-{to}"));
        }
    }
}

pub(super) struct Merged {
    /// The report line, empty when nothing needs saying.
    pub report: String,
    pub conflict: bool,
}

pub(super) struct MergeRequest<'a> {
    pub hunk: &'a Hunk,
    pub number: i64,
    /// 1-based line of an exact (fuzz 0) match, if any.
    pub exact: Option<i64>,
    pub style: ConflictStyle,
    pub verbose: bool,
    pub silent: bool,
    pub same: &'a dyn Fn(&str, &str) -> bool,
}

/// `merge_hunk`: append the merged result of one hunk to `state.out`.
/// `None` means the hunks are misordered and the file must be skipped.
pub(super) fn merge_hunk(request: &MergeRequest, state: &mut FileState) -> Option<Merged> {
    let sides = Sides::of(request.hunk);
    let input = std::mem::take(&mut state.input);
    let result = merge_into(request, &sides, &input, state);
    state.input = input;
    result
}

fn merge_into(
    request: &MergeRequest,
    sides: &Sides,
    input: &[TLine],
    state: &mut FileState,
) -> Option<Merged> {
    let matcher = Matcher {
        sides,
        input,
        same: request.same,
    };
    let lines = &request.hunk.lines;
    let prefix = lines.iter().take_while(|l| l.tag == ' ').count() as i64;
    let suffix = lines.iter().rev().take_while(|l| l.tag == ' ').count() as i64;
    let (mut where1, matched, clean) = match request.exact {
        Some(line) => (line, sides.old.len() as i64, true),
        None => {
            let (line, matched) = matcher.locate(request.hunk, state, prefix, suffix);
            (line, matched, false)
        }
    };
    let (old_marks, file_marks) = matcher.changes(where1, matched);
    let om = |i: usize| old_marks.get(i - 1).copied().unwrap_or('=');
    let fm = |i: usize| file_marks.get(i).copied().unwrap_or('^');
    let file_is = |text: &str, line: i64| {
        line >= 1
            && input
                .get((line - 1) as usize)
                .is_some_and(|l| (request.same)(&l.text, text))
    };

    let mut report = Report {
        hunk: request.number,
        ..Report::default()
    };
    let mut conflict_seen = false;
    let (mut old, mut new, mut at) = (1usize, 1usize, 0usize);

    if state.copy_ptr < where1 - 1 {
        copy_till(state, input, where1 - 1)?;
    }

    loop {
        let (first_old, mut first_new, mut first_in) = (old, new, at);
        let conflict = 'step: {
            if sides.o(old) == '-' || sides.n(new) == '+' {
                while sides.o(old) == '-' {
                    if om(old) == '-' || fm(at) == '+' {
                        break 'step true;
                    } else if om(old) == ' ' {
                        at += 1;
                    }
                    old += 1;
                }
                if om(old) == '-' || fm(at) == '+' {
                    break 'step true;
                }
                while sides.n(new) == '+' {
                    new += 1;
                }
                let added = (new - first_new) as i64;
                if request.verbose || (!request.silent && !clean) {
                    report.add(
                        "merged",
                        where1 + state.out_offset,
                        where1 + added - 1 + state.out_offset,
                    );
                }
                let removed = (old - first_old) as i64;
                state.copy_ptr += removed;
                where1 += removed;
                state.out_offset += added;
                for i in first_new..new {
                    emit(&mut state.out, sides.new_line(i));
                }
            } else if sides.o(old) == ' ' {
                if om(old) == '-' {
                    while sides.o(old) == ' ' {
                        if om(old) != '-' {
                            break;
                        }
                        if sides.n(new) == '+' {
                            break 'step true;
                        }
                        old += 1;
                        new += 1;
                    }
                    if sides.o(old) == '-' || sides.n(new) == '+' {
                        break 'step true;
                    }
                } else if fm(at) == '+' {
                    while fm(at) == '+' {
                        at += 1;
                    }
                    where1 += (at - first_in) as i64;
                    copy_till(state, input, where1 - 1)?;
                } else if om(old) == ' ' {
                    while sides.o(old) == ' '
                        && om(old) == ' '
                        && sides.n(new) == ' '
                        && fm(at) == ' '
                    {
                        old += 1;
                        new += 1;
                        at += 1;
                    }
                    where1 += (at - first_in) as i64;
                    copy_till(state, input, where1 - 1)?;
                }
            } else {
                return Some(Merged {
                    report: if report.line.is_empty() {
                        String::new()
                    } else {
                        format!("{}.", report.line)
                    },
                    conflict: conflict_seen,
                });
            }
            false
        };
        if !conflict {
            // No line of either side moved: a malformed hunk.
            if (old, new, at) == (first_old, first_new, first_in) {
                return None;
            }
            continue;
        }

        // Find the end of the conflict.
        loop {
            if sides.o(old) == '-' {
                while fm(at) == '+' {
                    at += 1;
                }
                if om(old) == ' ' {
                    at += 1;
                }
                old += 1;
            } else if om(old) == '-' {
                while sides.n(new) == '+' {
                    new += 1;
                }
                if sides.o(old) == ' ' {
                    new += 1;
                }
                old += 1;
            } else if sides.n(new) == '+' {
                while sides.n(new) == '+' {
                    new += 1;
                }
            } else if fm(at) == '+' {
                while fm(at) == '+' {
                    at += 1;
                }
            } else {
                break;
            }
        }

        // Output common prefix lines.
        let mut last_where = where1;
        while first_in < at && first_new < new && file_is(sides.new[first_new - 1].1, last_where) {
            first_in += 1;
            first_new += 1;
            last_where += 1;
        }
        let already_applied = first_in == at && first_new == new;
        if already_applied {
            report.add(
                "already applied",
                where1 + state.out_offset,
                last_where - 1 + state.out_offset,
            );
        }
        if request.style == ConflictStyle::Diff3 {
            // Forget about common prefix lines.
            let common = (last_where - where1) as usize;
            first_in -= common;
            first_new -= common;
            last_where -= common as i64;
        }
        if where1 != last_where {
            where1 = last_where;
            copy_till(state, input, where1 - 1)?;
        }
        if already_applied {
            continue;
        }

        let mut common_suffix = 0usize;
        if request.style == ConflictStyle::Merge {
            let mut tail = where1 + (at - first_in) as i64;
            while first_in < at && first_new < new && file_is(sides.new[new - 2].1, tail - 1) {
                at -= 1;
                new -= 1;
                tail -= 1;
                common_suffix += 1;
            }
        }
        let mut written = 3 + (at - first_in) as i64 + (new - first_new) as i64;
        if request.style == ConflictStyle::Diff3 {
            written += 1 + (old - first_old) as i64;
        }
        report.add(
            "NOT MERGED",
            where1 + state.out_offset,
            where1 + written - 1 + state.out_offset,
        );
        state.out_offset += written - (at - first_in) as i64;

        let marker = |state: &mut FileState, text: &str| {
            emit(
                &mut state.out,
                TLine {
                    text: text.to_string(),
                    nl: true,
                },
            );
        };
        marker(state, "<<<<<<<");
        if first_in < at {
            where1 += (at - first_in) as i64;
            copy_till(state, input, where1 - 1)?;
        }
        if request.style == ConflictStyle::Diff3 {
            marker(state, "|||||||");
            for i in first_old..old {
                marker(state, sides.old[i - 1].1);
            }
        }
        marker(state, "=======");
        for i in first_new..new {
            emit(&mut state.out, sides.new_line(i));
        }
        marker(state, ">>>>>>>");
        conflict_seen = true;

        if common_suffix > 0 {
            where1 += common_suffix as i64;
            copy_till(state, input, where1 - 1)?;
            at += common_suffix;
            new += common_suffix;
        }
    }
}
