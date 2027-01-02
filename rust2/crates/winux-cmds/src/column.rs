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
mod tests;
