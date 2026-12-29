//! `column` — columnate lists or format tables (`#1488`).
//!
//! Ported from `src/commands/column.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals), aligned with util-linux `column.c`.

use std::ffi::OsString;
use std::fs;
use std::io::Read;

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('c'),
        long: "output-width",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "columns",
        takes_value: true,
    },
    OptSpec {
        short: Some('x'),
        long: "fillrows",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "table",
        takes_value: false,
    },
    OptSpec {
        short: Some('J'),
        long: "json",
        takes_value: false,
    },
    OptSpec {
        short: Some('L'),
        long: "keep-empty-lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "separator",
        takes_value: true,
    },
    OptSpec {
        short: Some('o'),
        long: "output-separator",
        takes_value: true,
    },
    OptSpec {
        short: Some('r'),
        long: "tree",
        takes_value: true,
    },
    OptSpec {
        short: Some('i'),
        long: "tree-id",
        takes_value: true,
    },
    OptSpec {
        short: Some('p'),
        long: "tree-parent",
        takes_value: true,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
    OptSpec {
        short: Some('N'),
        long: "table-columns",
        takes_value: true,
    },
    OptSpec {
        short: Some('C'),
        long: "table-column",
        takes_value: true,
    },
    OptSpec {
        short: Some('l'),
        long: "table-columns-limit",
        takes_value: true,
    },
    OptSpec {
        short: Some('H'),
        long: "table-hide",
        takes_value: true,
    },
    OptSpec {
        short: Some('n'),
        long: "table-name",
        takes_value: true,
    },
    OptSpec {
        short: Some('m'),
        long: "table-maxout",
        takes_value: false,
    },
    OptSpec {
        short: Some('E'),
        long: "table-noextreme",
        takes_value: true,
    },
    OptSpec {
        short: Some('d'),
        long: "table-noheadings",
        takes_value: false,
    },
    OptSpec {
        short: Some('O'),
        long: "table-order",
        takes_value: true,
    },
    OptSpec {
        short: Some('R'),
        long: "table-right",
        takes_value: true,
    },
    OptSpec {
        short: Some('T'),
        long: "table-truncate",
        takes_value: true,
    },
    OptSpec {
        short: Some('W'),
        long: "table-wrap",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "table-empty-lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('e'),
        long: "table-header-repeat",
        takes_value: false,
    },
];

const USAGE: &str = concat!(
    "\nUsage:\n",
    " column [options] [<file>...]\n",
    "\n",
    "Columnate lists.\n",
    "\n",
    "Options:\n",
    " -t, --table                      create a table\n",
    " -n, --table-name <name>          table name for JSON output\n",
    " -O, --table-order <columns>      specify order of output columns\n",
    " -C, --table-column <properties>  define column\n",
    " -N, --table-columns <names>      comma separated columns names\n",
    " -l, --table-columns-limit <num>  maximal number of input columns\n",
    " -E, --table-noextreme <columns>  don't count long text from the columns to column width\n",
    " -d, --table-noheadings           don't print header\n",
    " -m, --table-maxout               fill all available space\n",
    " -e, --table-header-repeat        repeat header for each page\n",
    " -H, --table-hide <columns>       don't print the columns\n",
    " -R, --table-right <columns>      right align text in these columns\n",
    " -T, --table-truncate <columns>   truncate text in the columns when necessary\n",
    " -W, --table-wrap <columns>       wrap text in the columns when necessary\n",
    " -L, --keep-empty-lines           don't ignore empty lines\n",
    " -J, --json                       use JSON output format for table\n",
    "\n",
    " -r, --tree <column>              column to use tree-like output for the table\n",
    " -i, --tree-id <column>           line ID to specify child-parent relation\n",
    " -p, --tree-parent <column>       parent to specify child-parent relation\n",
    "\n",
    " -c, --output-width <width>       width of output in number of characters\n",
    " -o, --output-separator <string>  columns separator for table output (default is two spaces)\n",
    " -s, --separator <string>         possible table delimiters\n",
    " -x, --fillrows                   fill rows before columns\n",
    "\n",
    " -h, --help                       display this help\n",
    " -V, --version                    display version\n",
    "\nFor more details see column(1).\n",
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    FillCols,
    FillRows,
    Table,
    Simple,
}

#[derive(Default, Clone)]
struct ColDef {
    name: String,
    hidden: bool,
    right: bool,
    trunc: bool,
    wrap: bool,
    noextreme: bool,
}

struct Config {
    mode: Mode,
    termwidth_given: bool,
    termwidth: usize,
    keep_empty_lines: bool,
    json: bool,
    noheadings: bool,
    maxout: bool,
    header_repeat: bool,
    termheight: usize,
    input_separator: String,
    separator_given: bool,
    output_separator: String,
    table_name: String,
    table_order: String,
    coldefs: Vec<ColDef>,
    maxncols: usize,
    colhide: String,
    colright: String,
    coltrunc: String,
    colwrap: String,
    colnoextrem: String,
    any_table_option: bool,
    tree: String,
    tree_id: String,
    tree_parent: String,
    files: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::FillCols,
            termwidth_given: false,
            termwidth: 80,
            keep_empty_lines: false,
            json: false,
            noheadings: false,
            maxout: false,
            header_repeat: false,
            termheight: 24,
            input_separator: String::new(),
            separator_given: false,
            output_separator: "  ".to_string(),
            table_name: String::new(),
            table_order: String::new(),
            coldefs: Vec::new(),
            maxncols: 0,
            colhide: String::new(),
            colright: String::new(),
            coltrunc: String::new(),
            colwrap: String::new(),
            colnoextrem: String::new(),
            any_table_option: false,
            tree: String::new(),
            tree_id: String::new(),
            tree_parent: String::new(),
            files: Vec::new(),
        }
    }
}

fn char_width(ch: char) -> usize {
    let w = crate::col_unicode::wcwidth(ch);
    if w > 0 {
        w as usize
    } else {
        0
    }
}

fn text_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

fn is_space_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r')
}

fn line_is_empty(line: &str) -> bool {
    line.bytes().all(is_space_byte)
}

enum U32ParseError {
    Invalid,
    Range,
}

fn parse_u32_checked(text: &str) -> Result<usize, U32ParseError> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('-') {
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            return Err(U32ParseError::Range);
        }
        return Err(U32ParseError::Invalid);
    }
    let s = text.strip_prefix('+').unwrap_or(text);
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(U32ParseError::Invalid);
    }
    s.parse::<u32>()
        .map(|v| v as usize)
        .map_err(|_| U32ParseError::Range)
}

fn parse_u32(text: &str) -> Option<usize> {
    parse_u32_checked(text).ok()
}

fn parse_col_index(text: &str, ncols: usize, clamp_high: bool) -> Option<usize> {
    let trimmed = text.trim();
    if trimmed.is_empty() || ncols == 0 {
        return None;
    }
    let val = trimmed.parse::<i64>().ok()?;
    if val > 0 {
        let idx = val as usize;
        if clamp_high {
            Some(idx.min(ncols) - 1)
        } else if idx <= ncols {
            Some(idx - 1)
        } else {
            None
        }
    } else if val < 0 {
        let back = val.unsigned_abs() as usize;
        ncols.checked_sub(back)
    } else {
        None
    }
}

fn parse_coldef(props: &str) -> ColDef {
    let mut def = ColDef::default();
    for part in props.split(',') {
        let Some((key, val)) = part.split_once('=') else {
            continue;
        };
        let on = val == "1" || val == "true";
        match key {
            "name" => def.name = val.to_string(),
            "right" => def.right = on,
            "trunc" => def.trunc = on,
            "wrap" => def.wrap = on,
            "noextreme" | "noextremes" => def.noextreme = on,
            "hidden" => def.hidden = on,
            _ => {}
        }
    }
    def
}

fn split_lines(content: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < content.len() {
        if let Some(rel) = content[start..].find('\n') {
            lines.push(content[start..start + rel].to_string());
            start += rel + 1;
        } else {
            lines.push(content[start..].to_string());
            break;
        }
    }
    lines
}

fn print_fill(io: &mut Io, cfg: &Config, ents: &[String], maxlength: usize) -> std::io::Result<()> {
    let mut out = String::new();
    let nents = ents.len();
    if cfg.mode == Mode::Simple {
        for e in ents {
            out.push_str(e);
            out.push('\n');
        }
        return io.stdout.write_all(out.as_bytes());
    }
    let pitch = (maxlength + 8) & !7usize;
    let mut numcols = if pitch > 0 { cfg.termwidth / pitch } else { 0 };
    if numcols == 0 {
        numcols = 1;
    }

    if cfg.mode == Mode::FillCols {
        let numrows = nents / numcols + usize::from(!nents.is_multiple_of(numcols));
        for row in 0..numrows {
            let mut endcol = pitch;
            let mut chcnt = 0usize;
            let mut base = row;
            for _ in 0..numcols {
                out.push_str(&ents[base]);
                chcnt += text_width(&ents[base]);
                base += numrows;
                if base >= nents {
                    break;
                }
                loop {
                    let cnt = (chcnt + 8) & !7usize;
                    if cnt > endcol {
                        break;
                    }
                    out.push('\t');
                    chcnt = cnt;
                }
                endcol += pitch;
            }
            out.push('\n');
        }
    } else {
        let mut endcol = pitch;
        let mut chcnt = 0usize;
        let mut col = 0usize;
        let mut row_has_entry = false;
        for (idx, ent) in ents.iter().enumerate() {
            out.push_str(ent);
            row_has_entry = true;
            chcnt += text_width(ent);
            if idx + 1 == nents {
                break;
            }
            col += 1;
            if col == numcols {
                chcnt = 0;
                col = 0;
                endcol = pitch;
                row_has_entry = false;
                out.push('\n');
            } else {
                loop {
                    let cnt = (chcnt + 8) & !7usize;
                    if cnt > endcol {
                        break;
                    }
                    out.push('\t');
                    chcnt = cnt;
                }
                endcol += pitch;
            }
        }
        if row_has_entry {
            out.push('\n');
        }
    }
    io.stdout.write_all(out.as_bytes())
}

fn split_cells(line: &str, cfg: &Config) -> Vec<String> {
    let mut cells = Vec::new();
    if !cfg.separator_given {
        let bytes = line.as_bytes();
        let mut pos = 0usize;
        while pos < bytes.len() {
            while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
                pos += 1;
            }
            if pos >= bytes.len() {
                break;
            }
            if cfg.maxncols > 0 && cells.len() + 1 == cfg.maxncols {
                cells.push(line[pos..].to_string());
                return cells;
            }
            let mut end = pos;
            while end < bytes.len() && bytes[end] != b' ' && bytes[end] != b'\t' {
                end += 1;
            }
            cells.push(line[pos..end].to_string());
            pos = end;
        }
        return cells;
    }

    if cfg.input_separator.is_empty() {
        return vec![line.to_string()];
    }
    let seps: Vec<char> = cfg.input_separator.chars().collect();
    let mut start = 0usize;
    loop {
        if cfg.maxncols > 0 && cells.len() + 1 == cfg.maxncols {
            cells.push(line[start..].to_string());
            return cells;
        }
        let found = line[start..].find(|c: char| seps.contains(&c));
        let Some(rel) = found else {
            cells.push(line[start..].to_string());
            break;
        };
        let end = start + rel;
        cells.push(line[start..end].to_string());
        let ch_len = line[end..].chars().next().map_or(1, char::len_utf8);
        start = end + ch_len;
        if start > line.len() {
            break;
        }
        if start == line.len() {
            cells.push(String::new());
            break;
        }
    }
    cells
}

fn split_col_range(token: &str) -> Option<(&str, &str)> {
    // Find a '-' range delimiter after the first character (so a leading '-'
    // on a negative start index like `-2--1` is preserved as part of `lhs`).
    let bytes = token.as_bytes();
    for i in 1..bytes.len() {
        if bytes[i] == b'-' {
            return Some((&token[..i], &token[i + 1..]));
        }
    }
    None
}

fn is_numeric_selector(token: &str) -> bool {
    let trimmed = token.trim();
    let digits = trimmed.strip_prefix('-').unwrap_or(trimmed);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn resolve_columns(
    spec: &str,
    cols: &[ColDef],
    allow_dash_sentinel: bool,
) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    for token in spec.split(',') {
        if token.is_empty() {
            continue;
        }
        if allow_dash_sentinel && token == "-" {
            continue;
        }
        if token.trim() == "0" {
            out.extend(0..cols.len());
            continue;
        }
        let mut numeric_selector = false;
        if let Some((lhs, rhs)) = split_col_range(token) {
            if !lhs.is_empty() && !rhs.is_empty() {
                if let (Some(lo), Some(hi)) = (
                    parse_col_index(lhs, cols.len(), false),
                    parse_col_index(rhs, cols.len(), true),
                ) {
                    if hi >= lo {
                        out.extend(lo..=hi);
                        continue;
                    }
                }
                if is_numeric_selector(lhs) && is_numeric_selector(rhs) {
                    numeric_selector = true;
                }
            }
        }
        if !numeric_selector && is_numeric_selector(token) {
            if let Some(idx) = parse_col_index(token, cols.len(), false) {
                out.push(idx);
                continue;
            }
            numeric_selector = true;
        }
        let mut matched = false;
        for (i, col) in cols.iter().enumerate() {
            if col.name == token {
                out.push(i);
                matched = true;
                break;
            }
        }
        if !matched && !numeric_selector {
            return Err(token.to_string());
        }
    }
    Ok(out)
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\x08' => out.push_str("\\b"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\x0c' => out.push_str("\\f"),
            b'\r' => out.push_str("\\r"),
            b if b < 0x20 => out.push_str(&format!("\\u{b:04x}")),
            b => out.push(b as char),
        }
    }
    out
}

// When wrap columns have identical width profiles, their deviations tie.
// A narrower, constant non-wrap field cannot take priority over that tie.
// Handle only the first reduction. Later rounds depend on the deviation.
fn first_wrap_tie(
    cols: &[ColDef],
    rows: &[Vec<String>],
    widths: &[usize],
    excess: usize,
) -> Option<(usize, usize)> {
    if excess > 3 || cols.iter().any(|c| c.trunc || c.noextreme || c.right) {
        return None;
    }
    let last_wrap = cols.iter().rposition(|c| c.wrap)?;
    if widths[last_wrap] < 4 || !cols[..last_wrap].iter().any(|c| c.wrap) {
        return None;
    }
    let fixed = cols
        .iter()
        .zip(widths)
        .filter_map(|(c, &w)| (!c.wrap).then_some(w))
        .max()
        .unwrap_or(0);
    let fixed_tail = last_wrap + 1 != cols.len();
    for row in rows {
        if row.len() != cols.len() {
            return None;
        }
        let tied = text_width(&row[last_wrap]);
        if tied <= fixed || (fixed_tail && tied != widths[last_wrap]) {
            return None;
        }
        for ((c, cell), &width) in cols.iter().zip(row).zip(widths) {
            let expected = if c.wrap { tied } else { width };
            if text_width(cell) != expected {
                return None;
            }
        }
    }
    // libsmartcols pads any spare cells back on the last output column.
    Some((last_wrap, if fixed_tail { 3 } else { excess }))
}

// Preserve sibling order even if a child precedes its parent. Walk
// iteratively so cycles and deep inputs cannot recurse indefinitely.
fn tree_rows(
    rows: &mut [Vec<String>],
    label: usize,
    id: usize,
    parent: usize,
    json: bool,
) -> Vec<usize> {
    let mut ids = std::collections::HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(key) = row.get(id).filter(|s| !s.is_empty()) {
            ids.entry(key.as_str()).or_insert(index);
        }
    }
    let mut children = vec![Vec::new(); rows.len()];
    let mut roots = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        match row.get(parent).and_then(|s| ids.get(s.as_str())).copied() {
            Some(p) if p != index => children[p].push(index),
            _ => roots.push(index),
        }
    }
    let mut ordered = Vec::with_capacity(rows.len());
    let mut depths = Vec::with_capacity(rows.len());
    let mut seen = vec![false; rows.len()];
    let mut branches = Vec::new();
    // Any remaining component without a root is a cycle.
    for root in roots.into_iter().chain(0..rows.len()) {
        if seen[root] {
            continue;
        }
        let mut stack = vec![(root, 0, true)];
        while let Some((index, depth, last)) = stack.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let mut row = std::mem::take(&mut rows[index]);
            branches.truncate(depth);
            if !json && depth > 0 {
                let mut prefix = String::new();
                for &end in branches.iter().skip(1) {
                    prefix.push_str(if end { "  " } else { "│ " });
                }
                prefix.push_str(if last { "└─" } else { "├─" });
                if row.len() <= label {
                    row.resize(label + 1, String::new());
                }
                row[label].insert_str(0, &prefix);
            }
            branches.push(last);
            ordered.push(row);
            depths.push(depth);
            let kids = &children[index];
            for (n, &child) in kids.iter().enumerate().rev() {
                stack.push((child, depth + 1, n + 1 == kids.len()));
            }
        }
    }
    rows.swap_with_slice(&mut ordered);
    depths
}

fn render_table(
    io: &mut Io,
    cfg: &Config,
    mut cols: Vec<ColDef>,
    rows: &mut [Vec<String>],
) -> std::io::Result<u32> {
    macro_rules! resolve_or_err {
        ($spec:expr, $allow_dash:expr) => {
            match resolve_columns($spec, &cols, $allow_dash) {
                Ok(idxs) => idxs,
                Err(name) => {
                    let _ = writeln!(io.stderr, "column: undefined column name '{}'", name);
                    return Ok(1);
                }
            }
        };
        ($spec:expr) => {
            resolve_or_err!($spec, false)
        };
    }

    for i in resolve_or_err!(&cfg.colhide, true) {
        cols[i].hidden = true;
    }
    for i in resolve_or_err!(&cfg.colright) {
        cols[i].right = true;
    }
    for i in resolve_or_err!(&cfg.coltrunc) {
        cols[i].trunc = true;
    }
    for i in resolve_or_err!(&cfg.colwrap) {
        cols[i].wrap = true;
    }
    for i in resolve_or_err!(&cfg.colnoextrem) {
        cols[i].noextreme = true;
    }

    let order: Vec<usize> = if !cfg.table_order.is_empty() {
        let wanted = resolve_or_err!(&cfg.table_order);
        let mut used = vec![false; cols.len()];
        let mut ord = Vec::with_capacity(cols.len());
        for i in wanted {
            if !used[i] {
                ord.push(i);
                used[i] = true;
            }
        }
        for (i, u) in used.iter().enumerate() {
            if !u {
                ord.push(i);
            }
        }
        ord
    } else {
        (0..cols.len()).collect()
    };

    let visible: Vec<usize> = order.into_iter().filter(|&i| !cols[i].hidden).collect();

    let depths = if cfg.tree.is_empty() {
        Vec::new()
    } else {
        let mut keys = [0; 3];
        for (key, spec) in keys
            .iter_mut()
            .zip([&cfg.tree, &cfg.tree_id, &cfg.tree_parent])
        {
            let indexes = resolve_or_err!(spec);
            let [index] = indexes.as_slice() else {
                writeln!(io.stderr, "column: undefined column name '{spec}'")?;
                return Ok(1);
            };
            *key = *index;
        }
        tree_rows(rows, keys[0], keys[1], keys[2], cfg.json)
    };
    let rows = &*rows;

    if cfg.json {
        let name = if cfg.table_name.is_empty() {
            "table".to_owned()
        } else {
            cfg.table_name.to_ascii_lowercase()
        };
        let mut out = format!("{{\n   \"{}\": [\n", json_escape(&name));
        let mut level = 0;
        for (i, row) in rows.iter().enumerate() {
            let depth = depths.get(i).copied().unwrap_or(0);
            if i == 0 {
                out.push_str("      {\n");
            } else if depth > level {
                out.push_str(&format!(
                    ",\n{}\"children\": [\n{}{{\n",
                    " ".repeat(9 + 6 * level),
                    " ".repeat(12 + 6 * level)
                ));
            } else {
                out.push_str(&format!("\n{}}}", " ".repeat(6 + 6 * level)));
                while level > depth {
                    level -= 1;
                    out.push_str(&format!(
                        "\n{}]\n{}}}",
                        " ".repeat(9 + 6 * level),
                        " ".repeat(6 + 6 * level)
                    ));
                }
                out.push_str(",{\n");
            }
            level = depth;
            for (idx, &vi) in visible.iter().enumerate() {
                if idx > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&format!(
                    "{}\"{}\": ",
                    " ".repeat(9 + 6 * level),
                    json_escape(&cols[vi].name.to_ascii_lowercase())
                ));
                match row.get(vi).filter(|s| !s.is_empty()) {
                    Some(cell) => out.push_str(&format!("\"{}\"", json_escape(cell))),
                    None => out.push_str("null"),
                }
            }
        }
        out.push_str(&format!("\n{}}}", " ".repeat(6 + 6 * level)));
        while level > 0 {
            level -= 1;
            out.push_str(&format!(
                "\n{}]\n{}}}",
                " ".repeat(9 + 6 * level),
                " ".repeat(6 + 6 * level)
            ));
        }
        out.push_str("\n   ]\n}\n");
        io.stdout.write_all(out.as_bytes())?;
        return Ok(0);
    }

    let any_named = visible.iter().any(|&vi| !cols[vi].name.is_empty());
    let show_headings = !cfg.noheadings && any_named;
    // libsmartcols 2.39.3 uses the name as a width floor even with -d.
    // Only the emission of the heading row depends on show_headings.
    let mut widths: Vec<usize> = cols.iter().map(|c| text_width(&c.name)).collect();
    let mut min_widths: Vec<usize> = widths.iter().map(|&w| w.max(1)).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(text_width(cell));
                if cols[i].wrap {
                    let max_ch = cell.chars().map(char_width).max().unwrap_or(0);
                    min_widths[i] = min_widths[i].max(max_ch);
                }
            }
        }
    }

    // Maxout pads to the final column widths even for an exact fit
    // or an unlimited output width, where no columns need to grow.
    let mut pad_last = cfg.maxout;
    if cfg.termwidth > 0 {
        let sep_w = text_width(&cfg.output_separator);
        let sep_total = visible.len().saturating_sub(1).saturating_mul(sep_w);
        let total: usize = visible
            .iter()
            .map(|&vi| widths[vi])
            .sum::<usize>()
            .saturating_add(sep_total);
        // libsmartcols ranks columns by mean + three sample deviations.
        // Stable ties are visited from the right. Reuse that order for maxout.
        let mut ranked = visible.clone();
        let mut stats = vec![(0.0, 0.0); cols.len()];
        if (cfg.maxout && total < cfg.termwidth)
            || (total > cfg.termwidth && visible.iter().any(|&i| cols[i].trunc))
        {
            for &i in &visible {
                let widths = || rows.iter().map(|r| r.get(i).map_or(0, |s| text_width(s)));
                let avg = (widths().sum::<usize>() / rows.len().max(1)) as f64;
                let sum = widths().map(|w| (w as f64 - avg).powi(2)).sum::<f64>();
                stats[i] = (avg, (sum / rows.len().saturating_sub(1).max(1) as f64).sqrt());
            }
            ranked.sort_by(|&a, &b| {
                let score = |i: usize| stats[i].0 + 3.0 * stats[i].1;
                score(a).total_cmp(&score(b))
            });
        }
        if total > cfg.termwidth {
            let mut excess = total - cfg.termwidth;
            let floor_of = |vi: usize| if cols[vi].wrap { min_widths[vi] } else { 1 };
            let can_shrink = |vi: usize, w: usize| {
                (cols[vi].trunc || cols[vi].noextreme || cols[vi].wrap) && w > floor_of(vi)
            };
            let total_slack: usize = visible
                .iter()
                .copied()
                .filter(|&vi| can_shrink(vi, widths[vi]))
                .map(|vi| widths[vi] - floor_of(vi))
                .sum();
            // Preserve overflow behavior when even the narrowest table cannot fit.
            if total_slack < excess {
                pad_last = false;
            }
            if total_slack <= excess {
                // One-cell names add no extra width to the wrap floor. Keep
                // wrapping even if the separator makes that floor too wide.
                let names_overflow = cfg.noheadings
                    && any_named
                    && !visible.iter().all(|&vi| text_width(&cols[vi].name) == 1)
                    && visible
                        .iter()
                        .map(|&vi| text_width(&cols[vi].name))
                        .sum::<usize>()
                        .saturating_add(sep_total)
                        > cfg.termwidth;
                for &vi in &visible {
                    if can_shrink(vi, widths[vi]) && !(names_overflow && cols[vi].wrap) {
                        widths[vi] = floor_of(vi);
                    }
                }
            } else if visible.iter().filter(|&&i| cols[i].trunc).count() > 1
                && !visible.iter().any(|&i| cols[i].wrap)
            {
                // Narrow the largest outlier, then columns marked noextreme
                // (the last by default), before reducing high-variance columns.
                let last = visible.last().copied();
                let mut overflow = false;
                for (n, &i) in ranked.iter().rev().enumerate() {
                    let (avg, dev) = stats[i];
                    let extreme = cols[i].noextreme || (cfg.colnoextrem.is_empty() && Some(i) == last);
                    if dev < 1.0 || !(extreme || (n == 0 && cols[i].trunc)) {
                        continue;
                    }
                    let target = ((avg + dev) as usize).max(min_widths[i]);
                    if target > widths[i] && excess >= widths[i] {
                        // No representable reduction. Preserve the natural widths.
                        overflow = true;
                        break;
                    }
                    let take = widths[i].saturating_sub(target).min(excess);
                    widths[i] -= take;
                    excess -= take;
                }
                if !overflow {
                    for high_variance in [true, false] {
                        while excess > 0 {
                            let before = excess;
                            for (n, &i) in ranked.iter().rev().enumerate() {
                                let (avg, dev) = stats[i];
                                if high_variance && dev < avg / 2.2 {
                                    continue;
                                }
                                if cols[i].trunc || cols[i].noextreme {
                                    let take = widths[i].saturating_sub(min_widths[i])
                                        .min(if n == 0 { 3 } else { 1 });
                                    widths[i] -= take;
                                    // Smartcols can overshoot by two cells. Give
                                    // those cells back to the trailing column.
                                    if take >= excess {
                                        if let Some(&tail) = visible.last() {
                                            widths[tail] += take - excess;
                                        }
                                        excess = 0;
                                        break;
                                    }
                                    excess -= take;
                                }
                            }
                            if before == excess {
                                break;
                            }
                        }
                    }
                }
            } else if visible.len() >= 2
                && visible.len() == cols.len()
                && cfg.table_order.is_empty()
                && cols.iter().all(|c| c.wrap && !c.trunc && !c.noextreme)
                && min_widths.iter().all(|&w| w == 1)
                && rows.iter().all(|row| {
                    row.len() == cols.len() && row.iter().all(|cell| text_width(cell) == widths[0])
                })
            {
                // With uniform cells the deviations tie. libsmartcols 2.39.3
                // takes up to three from the last column, then one from each
                // other column right to left. Batch whole rounds and give any
                // excess past the last column's floor to the others.
                let last = widths.len() - 1;
                let round = last + 3;
                let right = (excess / round * 3 + (excess % round).min(3)).min(widths[last] - 1);
                widths[last] -= right;
                let rest = excess - right;
                for (i, w) in widths[..last].iter_mut().rev().enumerate() {
                    *w -= rest / last + usize::from(i < rest % last);
                }
            } else if let Some((last, take)) = (visible.len() == cols.len()
                && cfg.table_order.is_empty()
                && min_widths.iter().all(|&w| w == 1))
            .then(|| first_wrap_tie(&cols, rows, &widths, excess))
            .flatten()
            {
                widths[last] -= take;
            } else {
                while excess > 0 {
                    let mut max_w = 0usize;
                    let mut second_w = 0usize;
                    for &vi in &visible {
                        let w = widths[vi];
                        if !can_shrink(vi, w) {
                            continue;
                        }
                        if w > max_w {
                            second_w = max_w;
                            max_w = w;
                        } else if w < max_w && w > second_w {
                            second_w = w;
                        }
                    }
                    if max_w == 0 {
                        break;
                    }
                    let group: Vec<usize> = visible
                        .iter()
                        .copied()
                        .filter(|&vi| can_shrink(vi, widths[vi]) && widths[vi] == max_w)
                        .collect();
                    let min_slack = group
                        .iter()
                        .map(|&vi| widths[vi] - floor_of(vi))
                        .min()
                        .unwrap_or(0);
                    let step = min_slack.min(max_w - second_w);
                    let batch = step.saturating_mul(group.len());
                    if batch <= excess {
                        for &vi in &group {
                            widths[vi] -= step;
                        }
                        excess -= batch;
                    } else {
                        let full = excess / group.len();
                        let rem = excess % group.len();
                        for (idx, &vi) in group.iter().rev().enumerate() {
                            widths[vi] -= full + usize::from(idx < rem);
                        }
                        break;
                    }
                }
            }
        } else if cfg.maxout && !visible.is_empty() && total < cfg.termwidth {
            // libsmartcols uses the separator's display width without expanding
            // tabs, then grows visible columns one cell at a time from the right.
            let extra = cfg.termwidth - total;
            let add = extra / visible.len();
            let rem = extra % visible.len();
            for (idx, &vi) in ranked.iter().rev().enumerate() {
                widths[vi] += add + usize::from(idx < rem);
            }
        }
    }

    let render_row = |cells: &[String], is_header: bool| -> Vec<String> {
        let mut segments: Vec<Vec<String>> = vec![Vec::new(); visible.len()];
        let mut lines_needed = 1usize;
        for (k, &vi) in visible.iter().enumerate() {
            let mut cell = cells.get(vi).cloned().unwrap_or_default();
            let w = widths[vi];
            if !is_header
                && !cols[vi].wrap
                && (cols[vi].trunc || cols[vi].noextreme)
                && text_width(&cell) > w
            {
                let mut cut = String::new();
                let mut cw = 0usize;
                for ch in cell.chars() {
                    let add = char_width(ch);
                    if cw + add > w {
                        break;
                    }
                    cw += add;
                    cut.push(ch);
                }
                cell = cut;
            }
            if !is_header && cols[vi].wrap && w > 0 && text_width(&cell) > w {
                let mut cur = String::new();
                let mut cw = 0usize;
                for ch in cell.chars() {
                    let add = char_width(ch);
                    if cw + add > w && !cur.is_empty() {
                        segments[k].push(std::mem::take(&mut cur));
                        cw = 0;
                    }
                    cur.push(ch);
                    cw += add;
                }
                if !cur.is_empty() {
                    segments[k].push(cur);
                }
            } else {
                segments[k].push(cell);
            }
            lines_needed = lines_needed.max(segments[k].len());
        }

        let mut out_lines = Vec::with_capacity(lines_needed);
        for li in 0..lines_needed {
            let mut line = String::new();
            for (k, &vi) in visible.iter().enumerate() {
                let cell = segments[k].get(li).map(String::as_str).unwrap_or("");
                let w = widths[vi];
                let cw = text_width(cell);
                let last = k + 1 == visible.len();
                if cols[vi].right {
                    if cw < w {
                        line.extend(std::iter::repeat_n(' ', w - cw));
                    }
                    line.push_str(cell);
                } else {
                    line.push_str(cell);
                    if (!last || pad_last) && cw < w {
                        line.extend(std::iter::repeat_n(' ', w - cw));
                    }
                }
                if !last {
                    line.push_str(&cfg.output_separator);
                }
            }
            out_lines.push(line);
        }
        out_lines
    };

    let header_lines = if show_headings {
        let header: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
        render_row(&header, true)
    } else {
        Vec::new()
    };
    let write_header = |out: &mut dyn std::io::Write| -> std::io::Result<()> {
        for line in &header_lines {
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
        }
        Ok(())
    };
    write_header(io.stdout)?;
    // libsmartcols starts the interval after the heading and checks it
    // between records. A wrapped record may cross the page boundary.
    let mut body_lines = 0usize;
    for row in rows {
        if cfg.header_repeat && show_headings && cfg.termheight > 0 && body_lines >= cfg.termheight
        {
            write_header(io.stdout)?;
            body_lines = 0;
        }
        // Kept blank rows also need the separators and padding of a fitted table.
        if row.is_empty() && !pad_last {
            io.stdout.write_all(b"\n")?;
            body_lines += 1;
            continue;
        }
        let rendered = render_row(row, false);
        body_lines += rendered.len();
        for line in rendered {
            io.stdout.write_all(line.as_bytes())?;
            io.stdout.write_all(b"\n")?;
        }
    }
    Ok(0)
}

// Decode before measuring cells so invalid bytes occupy four display columns.
fn decode_cells(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for byte in chunk.invalid() {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    text
}

pub fn column_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("column", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        io.stdout.write_all(winux_core::i18n::text(ctx, "command.column.usage", USAGE).as_bytes())?;
        return Ok(0);
    }
    if parsed.has("version") {
        writeln!(io.stdout, "column from util-linux 2.39.3")?;
        return Ok(0);
    }

    let mut cfg = Config::default();
    let mut seen_c = false;
    let mut seen_n = false;
    let mut seen_j = false;
    let mut seen_x = false;
    let mut seen_t = false;
    let mut saw_table_opt = false;

    for ev in &parsed.events {
        match ev.key.as_str() {
            "table-column" => {
                if seen_n {
                    writeln!(
                        io.stderr,
                        "column: mutually exclusive arguments: --table-column --table-columns"
                    )?;
                    return Ok(1);
                }
                seen_c = true;
                saw_table_opt = true;
                if let Some(v) = ev.value.as_deref() {
                    cfg.coldefs.push(parse_coldef(v));
                }
            }
            "table-columns" => {
                if seen_c {
                    writeln!(
                        io.stderr,
                        "column: mutually exclusive arguments: --table-column --table-columns"
                    )?;
                    return Ok(1);
                }
                seen_n = true;
                saw_table_opt = true;
                if let Some(v) = ev.value.as_deref() {
                    for name in v.split(',') {
                        cfg.coldefs.push(ColDef {
                            name: name.to_string(),
                            ..ColDef::default()
                        });
                    }
                }
            }
            "json" => {
                if seen_x {
                    writeln!(
                        io.stderr,
                        "column: mutually exclusive arguments: --json --fillrows"
                    )?;
                    return Ok(1);
                }
                seen_j = true;
                cfg.json = true;
            }
            "fillrows" => {
                if seen_j {
                    writeln!(
                        io.stderr,
                        "column: mutually exclusive arguments: --json --fillrows"
                    )?;
                    return Ok(1);
                }
                if seen_t {
                    writeln!(
                        io.stderr,
                        "column: mutually exclusive arguments: --table --fillrows"
                    )?;
                    return Ok(1);
                }
                seen_x = true;
                cfg.mode = Mode::FillRows;
            }
            "table" => {
                if seen_x {
                    writeln!(
                        io.stderr,
                        "column: mutually exclusive arguments: --table --fillrows"
                    )?;
                    return Ok(1);
                }
                seen_t = true;
            }
            "output-width" | "columns" => {
                let v = ev.value.as_deref().unwrap_or("");
                cfg.termwidth_given = true;
                if v == "unlimited" {
                    cfg.termwidth = 0;
                } else {
                    match parse_u32_checked(v) {
                        Ok(n) => cfg.termwidth = n,
                        Err(U32ParseError::Range) => {
                            writeln!(
                                io.stderr,
                                "column: invalid columns argument: '{v}': Numerical result out of range"
                            )?;
                            return Ok(1);
                        }
                        Err(U32ParseError::Invalid) => {
                            writeln!(io.stderr, "column: invalid columns argument: '{v}'")?;
                            return Ok(1);
                        }
                    }
                }
            }
            "table-columns-limit" => {
                let v = ev.value.as_deref().unwrap_or("");
                let Some(n) = parse_u32(v) else {
                    writeln!(io.stderr, "column: invalid columns limit argument: '{v}'")?;
                    return Ok(1);
                };
                if n == 0 {
                    writeln!(io.stderr, "column: columns limit must be greater than zero")?;
                    return Ok(1);
                }
                cfg.maxncols = n;
            }
            "keep-empty-lines" | "table-empty-lines" => cfg.keep_empty_lines = true,
            "table-noheadings" => cfg.noheadings = true,
            "table-maxout" => cfg.maxout = true,
            // util-linux accepts -e outside table mode, where it has no effect.
            "table-header-repeat" => cfg.header_repeat = true,
            "separator" => {
                let v = ev.value.as_deref().unwrap_or("");
                cfg.input_separator = v.to_string();
                cfg.separator_given = true;
            }
            "output-separator" => {
                if let Some(v) = ev.value.as_deref() {
                    cfg.output_separator = v.to_string();
                }
            }
            "table-name" => {
                saw_table_opt = true;
                cfg.table_name = ev.value.clone().unwrap_or_default();
            }
            "table-order" => {
                saw_table_opt = true;
                cfg.table_order = ev.value.clone().unwrap_or_default();
            }
            "table-hide" => {
                saw_table_opt = true;
                cfg.colhide = ev.value.clone().unwrap_or_default();
            }
            "table-right" => {
                saw_table_opt = true;
                cfg.colright = ev.value.clone().unwrap_or_default();
            }
            "table-truncate" => {
                saw_table_opt = true;
                cfg.coltrunc = ev.value.clone().unwrap_or_default();
            }
            "table-wrap" => {
                saw_table_opt = true;
                cfg.colwrap = ev.value.clone().unwrap_or_default();
            }
            "table-noextreme" => {
                saw_table_opt = true;
                cfg.colnoextrem = ev.value.clone().unwrap_or_default();
            }
            "tree" => cfg.tree = ev.value.clone().unwrap_or_default(),
            "tree-id" => cfg.tree_id = ev.value.clone().unwrap_or_default(),
            "tree-parent" => cfg.tree_parent = ev.value.clone().unwrap_or_default(),
            _ => {}
        }
    }

    if seen_t || cfg.json || !cfg.tree.is_empty() {
        cfg.mode = Mode::Table;
    }
    cfg.any_table_option = saw_table_opt;

    let console = ctx.host.console_size();
    cfg.termheight = if console.height > 0 {
        console.height
    } else {
        winux_core::win32_env_get(ctx.env, "LINES")
            .and_then(|v| v.to_string_lossy().trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(24)
    };
    if !cfg.termwidth_given {
        if let Some(val) = winux_core::win32_env_get(ctx.env, "COLUMNS") {
            let val = val.to_string_lossy();
            if let Some(n) = parse_u32(&val) {
                if n > 0 {
                    cfg.termwidth = n;
                }
            }
        }
    }

    // Positive widths force terminal formatting even on a pipe.
    if cfg.termwidth == 0 && !ctx.host.stdio().is_tty(1) {
        cfg.header_repeat = false;
    }
    if !cfg.tree.is_empty() && (cfg.tree_id.is_empty() || cfg.tree_parent.is_empty()) {
        writeln!(
            io.stderr,
            "column: options --tree-id and --tree-parent are required for tree formatting"
        )?;
        return Ok(1);
    }
    if cfg.mode != Mode::Table && cfg.any_table_option {
        writeln!(
            io.stderr,
            "column: option --table required for all --table-*"
        )?;
        return Ok(1);
    }
    if cfg.coldefs.is_empty() && cfg.json {
        writeln!(
            io.stderr,
            "column: option --table-columns or --table-column required for --json"
        )?;
        return Ok(1);
    }

    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                cfg.files.extend(expanded);
                continue;
            }
        }
        cfg.files.push(arg);
    }

    let mut eval = 0usize;
    let mut lines: Vec<String> = Vec::new();
    if cfg.files.is_empty() {
        let mut buf = Vec::new();
        io.stdin.read_to_end(&mut buf)?;
        let content = decode_cells(&buf);
        lines.extend(split_lines(&content));
    } else {
        for file in &cfg.files {
            if file.is_empty() {
                continue;
            }
            let resolved = fsutil::resolve(ctx, file);
            if fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
                writeln!(io.stderr, "column: read failed: Is a directory")?;
                return Ok(1);
            }
            match fs::read(&resolved) {
                Ok(bytes) => {
                    let content = decode_cells(&bytes);
                    lines.extend(split_lines(&content));
                }
                Err(_) => {
                    writeln!(io.stderr, "column: {file}: No such file or directory")?;
                    eval += 1;
                }
            }
        }
    }

    if cfg.mode == Mode::Table {
        let mut cols = cfg.coldefs.clone();
        let hide_unnamed = cfg.colhide.split(',').any(|t| t == "-");
        let mut rows: Vec<Vec<String>> = Vec::new();
        for line in &lines {
            if line_is_empty(line) {
                if cfg.keep_empty_lines {
                    rows.push(Vec::new());
                }
                continue;
            }
            let cells = split_cells(line, &cfg);
            for n in cols.len()..cells.len() {
                if cfg.json && !hide_unnamed {
                    writeln!(
                        io.stderr,
                        "column: line {}: for JSON the name of the column {} is required",
                        rows.len() + 1,
                        n + 1
                    )?;
                    return Ok(1);
                }
                cols.push(ColDef {
                    hidden: hide_unnamed,
                    ..ColDef::default()
                });
            }
            rows.push(cells);
        }
        if rows.is_empty() {
            return Ok(if eval > 0 { 1 } else { 0 });
        }
        let rc = render_table(io, &cfg, cols, &mut rows)?;
        return Ok(if rc != 0 {
            rc
        } else if eval > 0 {
            1
        } else {
            0
        });
    }

    let mut ents = Vec::new();
    let mut maxlength = 0usize;
    for line in lines {
        if line_is_empty(&line) {
            if cfg.keep_empty_lines {
                ents.push(String::new());
            }
            continue;
        }
        maxlength = maxlength.max(text_width(&line));
        ents.push(line);
    }
    if ents.is_empty() {
        return Ok(if eval > 0 { 1 } else { 0 });
    }
    if maxlength >= cfg.termwidth {
        cfg.mode = Mode::Simple;
    }
    print_fill(io, &cfg, &ents, maxlength)?;
    Ok(if eval > 0 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, stdin: &str, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(stdin);
        let rc = column_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn tree_reorders_children_and_preserves_orphans() {
        let sc = ScratchCtx::new("column-tree");
        let input = "2 1 a\n1 0 r\n3 1 b\n4 2 c\n5 6 orphan\n";
        let (rc, out, _) = run_in(&sc, input, &["-t", "-r", "3", "-i", "1", "-p", "2"]);
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "1  0  r\n2  1  ├─a\n4  2  │ └─c\n3  1  └─b\n5  6  orphan\n"
        );
        let (_, json, _) = run_in(
            &sc,
            input,
            &["-J", "-N", "ID,P,Name", "-r", "Name", "-i", "ID", "-p", "P"],
        );
        assert_eq!(json.matches("\"children\": [").count(), 2);
        assert!(!json.contains('└'));
        let (_, cycle, _) = run_in(&sc, "1 2 a\n2 1 b\n", &["-r3", "-i1", "-p2"]);
        assert_eq!(cycle, "1  2  a\n2  1  └─b\n");
        assert_eq!(decode_cells(b"x\xff\xfe\xef\xbf\xbd"), "x\\xff\\xfe�");
    }

    #[test]
    fn json_tree_closes_children_before_next_root() {
        let sc = ScratchCtx::new("column-json-depth");
        let (rc, out, err) = run_in(
            &sc,
            "1 0\n2 1\n3 2\n4 0\n",
            &["-J", "-N", "ID,P", "-r1", "-i1", "-p2"],
        );
        assert_eq!(rc, 0, "{err}");
        assert_eq!(
            out.split_whitespace().collect::<String>(),
            r#"{"table":[{"id":"1","p":"0","children":[{"id":"2","p":"1","children":[{"id":"3","p":"2"}]}]},{"id":"4","p":"0"}]}"#
        );
    }

    #[test]
    fn upstream_width_order_and_escapes() {
        let sc = ScratchCtx::new("column-widths");
        assert_eq!(decode_cells(b"abc\xff"), "abc\\xff");
        let input = "a abcdefghijklmn 1\nbbb xy 123\n";
        assert_eq!(run_in(&sc, input, &["-t", "-m", "-c", "25"]).1,
                   "a    abcdefghijklmn   1  \nbbb  xy               123\n");
        let input = format!("abc 中文行日本語\nlonglongword a\n{}", "a bb\n".repeat(10));
        let output = run_in(&sc, &input, &["-t", "-T", "1,2", "-c", "10"]).1;
        assert!(output.starts_with("ab  中文行\nlo  a\n"), "{output}");
    }

    #[test]
    fn table_and_json_and_fillrows() {
        let sc = ScratchCtx::new("column-basic");
        let (rc, out, err) = run_in(&sc, "a:1\nbbb:22\n", &["-t", "-s", ":", "-o", " | "]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "a   | 1\nbbb | 22\n");

        let (rc_j, out_j, err_j) = run_in(
            &sc,
            "alice 10\nbob \n",
            &["-t", "-J", "-N", "Name,Score", "-n", "Users"],
        );
        assert_eq!(rc_j, 0, "err_j={err_j}");
        assert!(out_j.contains("\"users\": ["));
        assert!(out_j.contains("\"name\": \"alice\""));
        assert!(out_j.contains("\"score\": null"));

        let (rc_x, out_x, _) = run_in(&sc, "a\nb\nc\nd\n", &["-x", "-c", "20"]);
        assert_eq!(rc_x, 0);
        assert_eq!(out_x, "a\tb\nc\td\n");
    }

    #[test]
    fn validates_mutually_exclusive_and_table_opts() {
        let sc = ScratchCtx::new("column-err");
        let (rc1, _, err1) = run_in(&sc, "", &["-t", "-x"]);
        assert_eq!(rc1, 1);
        assert!(err1.contains("mutually exclusive arguments: --table --fillrows"));

        let (rc2, _, err2) = run_in(&sc, "", &["-N", "A,B"]);
        assert_eq!(rc2, 1);
        assert!(err2.contains("option --table required for all --table-*"));
    }

    #[test]
    fn empty_separators_and_leading_whitespace_width_match_util_linux() {
        let sc = ScratchCtx::new("column-1979");
        let (rc_o, out_o, _) = run_in(&sc, "a b\nc d\n", &["-t", "-o", ""]);
        assert_eq!(rc_o, 0);
        assert_eq!(out_o, "ab\ncd\n");

        let (rc_s, out_s, _) = run_in(&sc, "a b\nc d\n", &["-t", "-s", ""]);
        assert_eq!(rc_s, 0);
        assert_eq!(out_s, "a b\nc d\n");

        let (rc_c, out_c, _) = run_in(&sc, "a\nb\nc\nd\n", &["-x", "-c", " 20"]);
        assert_eq!(rc_c, 0);
        assert_eq!(out_c, "a\tb\nc\td\n");
    }

    #[test]
    fn width_range_error_and_zero_negative_column_selectors() {
        let sc = ScratchCtx::new("column-1979-range");

        let (rc_neg, _, err_neg) = run_in(&sc, "", &["-c", "-5"]);
        assert_eq!(rc_neg, 1);
        assert_eq!(
            err_neg.trim(),
            "column: invalid columns argument: '-5': Numerical result out of range"
        );

        let (rc_ovf, _, err_ovf) = run_in(&sc, "", &["-c", "99999999999"]);
        assert_eq!(rc_ovf, 1);
        assert_eq!(
            err_ovf.trim(),
            "column: invalid columns argument: '99999999999': Numerical result out of range"
        );

        let (rc_inv, _, err_inv) = run_in(&sc, "", &["-c", "abc"]);
        assert_eq!(rc_inv, 1);
        assert_eq!(err_inv.trim(), "column: invalid columns argument: 'abc'");

        // -R 0 right-aligns all columns.
        let (rc_all, out_all, _) = run_in(&sc, "a 1\nbbb 22\n", &["-t", "-R", "0"]);
        assert_eq!(rc_all, 0);
        assert_eq!(out_all, "  a   1\nbbb  22\n");

        // -R -1 right-aligns the last column.
        let (rc_last, out_last, _) = run_in(&sc, "a 1\nbbb 22\n", &["-t", "-R", "-1"]);
        assert_eq!(rc_last, 0);
        assert_eq!(out_last, "a     1\nbbb  22\n");

        // -R 2--1 right-aligns columns 2 through last.
        let (rc_rng, out_rng, _) = run_in(&sc, "a 1 x\nbbb 22 yyy\n", &["-t", "-R", "2--1"]);
        assert_eq!(rc_rng, 0);
        assert_eq!(out_rng, "a     1    x\nbbb  22  yyy\n");

        // -R 1-10 clamps the upper endpoint to the column count instead of dropping the range.
        let (rc_clamp, out_clamp, _) = run_in(&sc, "a 1 x\nbbb 22 yyy\n", &["-t", "-R", "1-10"]);
        assert_eq!(rc_clamp, 0);
        assert_eq!(out_clamp, "  a   1    x\nbbb  22  yyy\n");

        // -R -4 with 3 columns must not underflow/panic; out-of-range selector is ignored.
        let (rc_oob, out_oob, _) = run_in(&sc, "a 1 x\nbbb 22 yyy\n", &["-t", "-R", "-4"]);
        assert_eq!(rc_oob, 0);
        assert_eq!(out_oob, "a    1   x\nbbb  22  yyy\n");
    }

    #[test]
    fn undefined_column_name_exits_one() {
        let sc = ScratchCtx::new("column-1979-undef");
        let (rc, out, err) = run_in(
            &sc,
            "a 1\nb 2\n",
            &["-t", "-N", "Name,Val", "-R", "Missing"],
        );
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(err.trim(), "column: undefined column name 'Missing'");

        // Out-of-range integer exceeding i64::MAX stays a numeric selector (ignored, rc=0).
        let (rc_ovf, out_ovf, err_ovf) = run_in(&sc, "a 1\n", &["-t", "-R", "9223372036854775808"]);
        assert_eq!(rc_ovf, 0);
        assert_eq!(out_ovf, "a  1\n");
        assert_eq!(err_ovf, "");

        // Unresolved numeric selector still falls back to an exact matching column name.
        let (rc_num_name, out_num_name, err_num_name) =
            run_in(&sc, "a 1\nbbb 22\n", &["-t", "-N", "9,Val", "-R", "9"]);
        assert_eq!(rc_num_name, 0);
        assert_eq!(out_num_name, "  9  Val\n  a  1\nbbb  22\n");
        assert_eq!(err_num_name, "");

        // `--table-hide -` sentinel hides unnamed extra columns instead of erroring.
        let (rc_dash, out_dash, err_dash) = run_in(
            &sc,
            "a 1\n",
            &["-t", "-J", "-N", "Name", "--table-hide", "-"],
        );
        assert_eq!(rc_dash, 0);
        assert!(out_dash.contains("\"name\": \"a\""));
        assert_eq!(err_dash, "");
    }

    #[test]
    fn wide_wrap_table_batches_width_reductions() {
        let sc = ScratchCtx::new("column-1979-batch-wrap");
        let cell = "a".repeat(200);
        let input = format!("{} {} {}\n", cell, cell, cell);
        let (rc, out, err) = run_in(&sc, &input, &["-t", "-W", "0", "-c", "40"]);
        assert_eq!(rc, 0, "stderr={err}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(!lines.is_empty());
        assert!(lines.iter().all(|l| text_width(l) <= 40), "out={out}");
    }

    #[test]
    fn cjk_display_width_and_table_wrap() {
        let sc = ScratchCtx::new("column-1979-wcwidth-wrap");

        // CJK characters have display width 2, so "中文" (width 4) aligns with "abcd" (width 4).
        let (rc_cjk, out_cjk, err_cjk) = run_in(&sc, "中文 1\nabcd 2\n", &["-t"]);
        assert_eq!(rc_cjk, 0);
        assert_eq!(err_cjk, "");
        assert_eq!(out_cjk, "中文  1\nabcd  2\n");

        // Combining acute accent has width 0, so "e\u{0301}x" (width 2) aligns with "ab" (width 2).
        let (rc_comb, out_comb, err_comb) = run_in(&sc, "e\u{0301}x 1\nab 2\n", &["-t"]);
        assert_eq!(rc_comb, 0);
        assert_eq!(err_comb, "");
        assert_eq!(out_comb, "e\u{0301}x  1\nab  2\n");

        // -W shrinks the wrapped column to fit -c and wraps ASCII cells across continuation lines.
        let (rc_wrap, out_wrap, err_wrap) =
            run_in(&sc, "k1 abcdefghij\nk2 xy\n", &["-t", "-c", "8", "-W", "2"]);
        assert_eq!(rc_wrap, 0);
        assert_eq!(err_wrap, "");
        assert_eq!(out_wrap, "k1  abcd\n    efgh\n    ij\nk2  xy\n");

        // -W wraps CJK cells on display-width char boundaries without corrupting UTF-8.
        let (rc_cjk_wrap, out_cjk_wrap, err_cjk_wrap) =
            run_in(&sc, "a 中文测试\n", &["-t", "-c", "8", "-W", "2"]);
        assert_eq!(rc_cjk_wrap, 0);
        assert_eq!(err_cjk_wrap, "");
        assert_eq!(out_cjk_wrap, "a  中文\n   测试\n");

        // Zero-width combining mark alone in -x still emits its trailing newline.
        let (rc_zw, out_zw, err_zw) = run_in(&sc, "\u{0301}\n", &["-x", "-c", "8"]);
        assert_eq!(rc_zw, 0);
        assert_eq!(err_zw, "");
        assert_eq!(out_zw, "\u{0301}\n");

        // Wrapping column keeps at least its widest character's display width (CJK = 2).
        let (rc_minw, out_minw, err_minw) =
            run_in(&sc, "abcd 中文\n", &["-t", "-W", "0", "-c", "5"]);
        assert_eq!(rc_minw, 0);
        assert_eq!(err_minw, "");
        assert_eq!(out_minw, "a  中\nb  文\nc  \nd  \n");

        // Wrap-only column preserves heading width so headings stay aligned with body columns.
        let (rc_hdr, out_hdr, err_hdr) = run_in(
            &sc,
            "abcd x\n",
            &["-t", "-N", "Name,V", "-W", "1", "-c", "4"],
        );
        assert_eq!(rc_hdr, 0);
        assert_eq!(err_hdr, "");
        assert_eq!(out_hdr, "Name  V\nabcd  x\n");
    }

    #[test]
    fn hidden_headings_keep_their_layout_width() {
        let sc = ScratchCtx::new("column-2262");
        // util-linux 2.39.3: -d suppresses the heading row, not the name width.
        for (names, limit, expected) in [
            ("A,B", "30", "x  abcdefgh\n"),
            ("LONGHEADERNAME,B", "30", "x               abcdefgh\n"),
            ("LONGHEADERNAME,B", "12", "x               abcdefgh\n"),
            (
                "LONGHEADERNAME,B",
                "20",
                "x               abcd\n                efgh\n",
            ),
        ] {
            let (rc, out, err) = run_in(
                &sc,
                "x abcdefgh\n",
                &["-t", "-d", "-N", names, "-W", "2", "-c", limit],
            );
            assert_eq!(rc, 0);
            assert_eq!(err, "");
            assert_eq!(out, expected, "{names} -c {limit}");
        }
    }

    #[test]
    fn one_cell_hidden_names_keep_wrapping_below_minimum_width() {
        let sc = ScratchCtx::new("column-2262-minimum");
        // Three cells cannot fit two one-cell fields and the separator.
        // Keep the four-cell layout instead of abandoning wrapping.
        for limit in ["3", "4"] {
            let (rc, out, err) = run_in(
                &sc,
                "x abcdefghij\n",
                &["-t", "-d", "-N", "A,B", "-W", "2", "-c", limit],
            );
            assert_eq!(rc, 0);
            assert_eq!(err, "");
            assert_eq!(
                out,
                "x  a\n   b\n   c\n   d\n   e\n   f\n   g\n   h\n   i\n   j\n"
            );
        }
    }

    #[test]
    fn equal_wrap_profiles_keep_the_rightmost_reduction() {
        let sc = ScratchCtx::new("column-tied-profiles");
        for (data, args, expected) in [
            (
                "aaaaaaaaaa bbbbbbbbbb\n",
                &["-t", "-N", "A,B", "-d", "-W", "0", "-c", "19"][..],
                "aaaaaaaaaa  bbbbbbb\n            bbb\n",
            ),
            (
                "aaaaaaaaaa bbbbbbbbbb\naa bb\n",
                &["-t", "-W", "0", "-c", "19"][..],
                "aaaaaaaaaa  bbbbbbb\n            bbb\naa          bb\n",
            ),
            (
                "aaaaaaaaaa bbbbbbbbbb xx\n",
                &["-t", "-W", "1,2", "-c", "23"][..],
                "aaaaaaaaaa  bbbbbbb  xx\n            bbb      \n",
            ),
            (
                "aaaaaaaaaa bbbbbbbbbb x\n",
                &["-t", "-W", "1,2", "-c", "22"][..],
                "aaaaaaaaaa  bbbbbbb  x\n            bbb      \n",
            ),
        ] {
            let (rc, out, err) = run_in(&sc, data, args);
            assert_eq!(rc, 0, "{err}");
            assert_eq!(err, "");
            assert_eq!(out, expected, "{args:?}");
        }
    }

    #[test]
    fn equal_wrap_widths_follow_util_linux_2393() {
        let sc = ScratchCtx::new("column-2262-tie");
        // -W 0 selects both columns. With three cells of excess the
        // entire first reduction goes to the rightmost column.
        for (limit, expected) in [
            ("18", "aaaaaaaaa  bbbbbbb\na          bbb\n"),
            ("19", "aaaaaaaaaa  bbbbbbb\n            bbb\n"),
            ("20", "aaaaaaaaaa  bbbbbbbb\n            bb\n"),
            ("21", "aaaaaaaaaa  bbbbbbbbb\n            b\n"),
            ("22", "aaaaaaaaaa  bbbbbbbbbb\n"),
        ] {
            let (rc, out, err) = run_in(
                &sc,
                "aaaaaaaaaa bbbbbbbbbb\n",
                &["-t", "-W", "0", "-c", limit],
            );
            assert_eq!(rc, 0, "{err}");
            assert_eq!(err, "");
            assert_eq!(out, expected, "-c {limit}");
        }
        // Three columns, with a partial reduction in the second round.
        let (rc, out, err) = run_in(
            &sc,
            "aaaaaaaaaa bbbbbbbbbb cccccccccc\n",
            &["-t", "-W", "1,2,3", "-c", "28"],
        );
        assert_eq!(rc, 0, "{err}");
        assert_eq!(err, "");
        assert_eq!(
            out,
            "aaaaaaaaa  bbbbbbbbb  cccccc\na          b          cccc\n"
        );

        // Once the last column hits its floor, the next reduction moves left.
        let (rc, out, err) = run_in(&sc, "aaa bbb ccc\n", &["-t", "-W", "0", "-c", "10"]);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(err, "");
        assert_eq!(out, "aaa  bb  c\n     b   c\n         c\n");
    }

    #[test]
    fn table_maxout_distributes_remainder_from_the_right() {
        let sc = ScratchCtx::new("column-maxout-remainder");
        let (rc, out, err) = run_in(&sc, "a b\n", &["-t", "-m", "-c", "9"]);
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        assert_eq!(out, "a    b   \n");

        let (rc, out, err) = run_in(&sc, "a b c\n", &["-t", "-m", "-c", "12"]);
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        assert_eq!(out, "a   b    c  \n");
    }

    #[test]
    fn table_maxout_pads_fitted_and_wrapped_rows() {
        let sc = ScratchCtx::new("column-maxout-fit");
        let check = |args: &[&str], expected: &str| {
            let (rc, out, err) = run_in(&sc, "1 a\n2 bbb\n", args);
            assert_eq!((rc, err), (0, String::new()), "{args:?}");
            assert_eq!(out, expected, "{args:?}");
        };
        for width in ["6", "0", "unlimited"] {
            check(&["-t", "-m", "-c", width], "1  a  \n2  bbb\n");
        }
        check(
            &["-t", "--table-maxout", "-c", "5", "-W", "2"],
            "1  a \n2  bb\n   b \n",
        );
        check(&["-t", "-m", "-c", "5", "-T", "2"], "1  a \n2  bb\n");
        check(&["-t", "-c", "6"], "1  a\n2  bbb\n");
        check(&["-t", "-m", "-c", "6", "-R", "2"], "1    a\n2  bbb\n");

        let (rc, out, err) = run_in(
            &sc,
            "a bbb\n\nx y\n",
            &["-t", "-m", "-c", "10", "-o", "|", "-L"],
        );
        assert_eq!((rc, err), (0, String::new()));
        assert_eq!(out, "a  |bbb   \n   |      \nx  |y     \n");
    }

    #[test]
    fn table_maxout_fills_available_width() {
        let sc = ScratchCtx::new("column-1979-maxout");

        // Two visible columns with default 2-space separator: base width = 1 + 2 + 1 = 4.
        // With -c 10 and -m, extra = 6 -> +3 to each column (widths = 4, 4).
        let (rc, out, err) = run_in(&sc, "a b\n", &["-t", "-m", "-c", "10"]);
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        assert_eq!(out, "a     b   \n");

        // Single visible column still receives maxout padding.
        let (rc1, out1, err1) = run_in(&sc, "a\n", &["-t", "-m", "-c", "10"]);
        assert_eq!(rc1, 0);
        assert_eq!(err1, "");
        assert_eq!(out1, "a         \n");

        // The second column receives the extra cell before right alignment.
        let (rc2, out2, err2) = run_in(
            &sc,
            "a b\n",
            &["-t", "--table-maxout", "-R", "2", "-c", "9"],
        );
        assert_eq!(rc2, 0);
        assert_eq!(err2, "");
        assert_eq!(out2, "a       b\n");

        // When -c is smaller than natural width, -m does not override shrinking.
        let (rc3, out3, err3) = run_in(&sc, "abcdef ghijkl\n", &["-t", "-m", "-c", "10"]);
        assert_eq!(rc3, 0);
        assert_eq!(err3, "");
        assert_eq!(out3, "abcdef  ghijkl\n");

        // libsmartcols measures separators without expanding tab stops.
        let (rc4, out4, err4) = run_in(&sc, "a b\n", &["-t", "-m", "-c", "10", "-o", "\t"]);
        assert_eq!(rc4, 0);
        assert_eq!(err4, "");
        assert_eq!(out4, "a    \tb    \n");

        // Do not pad the final column when the table cannot fit.
        let (rc5, out5, err5) = run_in(&sc, "a abcdefgh\nb x\n", &["-t", "-m", "-c", "3"]);
        assert_eq!(rc5, 0);
        assert_eq!(err5, "");
        assert_eq!(out5, "a  abcdefgh\nb  x\n");
    }

    #[test]
    fn header_repeat_alone_preserves_default_columnation() {
        let sc = ScratchCtx::new("column-header-repeat-alone");
        for flag in ["-e", "--table-header-repeat"] {
            let (rc, out, err) = run_in(&sc, "a b\nc d\ne f\n", &[flag]);
            assert_eq!(rc, 0, "{flag}: {err}");
            assert_eq!(out, "a b\tc d\te f\n");
            assert_eq!(err, "");
        }
        let (rc, _, err) = run_in(&sc, "", &["-e", "-N", "A,B"]);
        assert_eq!(rc, 1);
        assert!(err.contains("option --table required for all --table-*"));
    }

    #[test]
    fn table_header_repeat_repeats_per_page() {
        let mut sc = ScratchCtx::new("column-header-repeat");
        sc.env.set("LINES", "3");
        let (rc, out, err) = run_in(&sc, "1 a\n2 b\n3 c\n4 d\n", &["-t", "-e", "-N", "ID,VAL"]);
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        assert_eq!(out, "ID  VAL\n1   a\n2   b\n3   c\nID  VAL\n4   d\n");

        // util-linux 2.39.3 libsmartcols/src/print.c advances termlines_used
        // on record and wrap boundaries, not within a literal separator.
        // Confirm both sides of the boundary (also verified on 2.41.5).
        let mut sc = ScratchCtx::new("column-repeat-separator");
        sc.env.set("LINES", "4");
        let (rc_nl, out_nl, err_nl) = run_in(
            &sc,
            "1 2\n3 4\n5 6\n7 8\n9 0\n",
            &["-t", "-e", "-N", "A,B", "-o", "\n"],
        );
        assert_eq!(rc_nl, 0);
        assert_eq!(err_nl, "");
        assert_eq!(out_nl, "A\nB\n1\n2\n3\n4\n5\n6\n7\n8\nA\nB\n9\n0\n");

        let mut sc = ScratchCtx::new("column-repeat-pipe");
        sc.env.set("LINES", "2");
        let (rc_pipe, out_pipe, err_pipe) =
            run_in(&sc, "1\n2\n3\n", &["-t", "-e", "-N", "N", "-c", "0"]);
        assert_eq!(rc_pipe, 0);
        assert_eq!(err_pipe, "");
        assert_eq!(out_pipe, "N\n1\n2\n3\n");

        // A wrapped row fills the page before the next record.
        let mut sc = ScratchCtx::new("column-repeat-wrap");
        sc.env.set("LINES", "3");
        let (rc_tall, out_tall, err_tall) = run_in(
            &sc,
            "abc\nd\n",
            &["-t", "-e", "-N", "A", "-W", "1", "-c", "1"],
        );
        assert_eq!(rc_tall, 0);
        assert_eq!(err_tall, "");
        assert_eq!(out_tall, "A\na\nb\nc\nA\nd\n");
    }
}
