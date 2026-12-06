//! `column` — columnate lists (`#1488`).
//!
//! Ported from `src/commands/column.cpp` (`std`-only, explicit `Io`/`Ctx`).
//! Supports fill-cols (default), fill-rows (`-x`), table (`-t`), JSON (`-J`),
//! column definitions (`-N`/`-C`), hide/right/trunc/wrap/noextreme/order,
//! and terminal width resolution.

use std::ffi::OsString;
use std::fs;

use winux_core::{i18n, tr, CmdResult, Ctx, Io, StdioMeta};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('c'), long: "output-width", takes_value: true },
    OptSpec { short: None, long: "columns", takes_value: true },
    OptSpec { short: Some('x'), long: "fillrows", takes_value: false },
    OptSpec { short: Some('t'), long: "table", takes_value: false },
    OptSpec { short: Some('J'), long: "json", takes_value: false },
    OptSpec { short: Some('L'), long: "keep-empty-lines", takes_value: false },
    OptSpec { short: None, long: "table-empty-lines", takes_value: false },
    OptSpec { short: Some('s'), long: "separator", takes_value: true },
    OptSpec { short: Some('o'), long: "output-separator", takes_value: true },
    OptSpec { short: Some('N'), long: "table-columns", takes_value: true },
    OptSpec { short: Some('C'), long: "table-column", takes_value: true },
    OptSpec { short: Some('l'), long: "table-columns-limit", takes_value: true },
    OptSpec { short: Some('n'), long: "table-name", takes_value: true },
    OptSpec { short: Some('O'), long: "table-order", takes_value: true },
    OptSpec { short: Some('E'), long: "table-noextreme", takes_value: true },
    OptSpec { short: Some('d'), long: "table-noheadings", takes_value: false },
    OptSpec { short: Some('e'), long: "table-header-repeat", takes_value: false },
    OptSpec { short: Some('m'), long: "table-maxout", takes_value: false },
    OptSpec { short: Some('H'), long: "table-hide", takes_value: true },
    OptSpec { short: Some('R'), long: "table-right", takes_value: true },
    OptSpec { short: Some('T'), long: "table-truncate", takes_value: true },
    OptSpec { short: Some('W'), long: "table-wrap", takes_value: true },
    OptSpec { short: Some('r'), long: "tree", takes_value: true },
    OptSpec { short: Some('i'), long: "tree-id", takes_value: true },
    OptSpec { short: Some('p'), long: "tree-parent", takes_value: true },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
    OptSpec { short: Some('h'), long: "help", takes_value: false },
];

const USAGE: &str = "\
Usage:
 column [options] [<file>...]

Columnate lists.

 -t, --table                      create a table
 -n, --table-name <name>          table name for JSON output
 -O, --table-order <columns>      specify order of output columns
 -C, --table-column <properties>  define column
 -N, --table-columns <names>      comma separated columns names
 -l, --table-columns-limit <num>  maximal number of input columns
 -E, --table-noextreme <columns>  don't count long text from the columns to column width
 -d, --table-noheadings           don't print header
 -m, --table-maxout               fill all available space
 -e, --table-header-repeat        repeat header for each page
 -H, --table-hide <columns>       don't print the columns
 -R, --table-right <columns>      right align text in these columns
 -T, --table-truncate <columns>   truncate text in the columns when necessary
 -W, --table-wrap <columns>       wrap text in the columns when necessary
 -L, --keep-empty-lines           don't ignore empty lines
 -J, --json                       use JSON output format for table

 -r, --tree <column>              column to use tree-like output for the table
 -i, --tree-id <column>           line ID to specify child-parent relation
 -p, --tree-parent <column>       parent to specify child-parent relation

 -c, --output-width <width>       width of output in number of characters
 -o, --output-separator <string>  columns separator for table output (default is two spaces)
 -s, --separator <string>         possible table delimiters
 -x, --fillrows                   fill rows before columns

 -h, --help                       display this help
 -V, --version                    display version
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    FillCols,
    FillRows,
    Table,
    Simple,
}

#[derive(Clone, Default)]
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
    #[allow(dead_code)]
    header_repeat: bool,
    #[allow(dead_code)]
    maxout: bool,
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

fn text_width(s: &str) -> usize {
    let mut w = 0usize;
    for &c in s.as_bytes() {
        if (c >= 0x20 && c != 0x7F) || c >= 0xC0 {
            w += 1;
        }
    }
    w
}

fn is_space_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r')
}

fn line_is_empty(line: &str) -> bool {
    line.as_bytes().iter().all(|&b| is_space_byte(b))
}

fn parse_u32(text: &str) -> Option<usize> {
    let t = text.strip_prefix('+').unwrap_or(text);
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v = t.parse::<u64>().ok()?;
    if v > 0xFFFF_FFFF {
        return None;
    }
    Some(v as usize)
}

fn split_commas(s: &str) -> Vec<String> {
    s.split(',').map(str::to_string).collect()
}

/// `column: invalid columns argument: 'x'` / the `--table-columns-limit`
/// spelling of the same diagnostic, catalogue-backed so the zh-CN catalog
/// reaches it through the `tr!` seam.
fn invalid_columns_arg(ctx: &Ctx, io: &mut Io, value: &str, is_limit: bool) -> u32 {
    let msg = if is_limit {
        tr!(
            ctx,
            "command.column.error.invalid_columns_limit",
            "column: invalid columns limit argument: '{value}'",
            value = value
        )
    } else {
        tr!(
            ctx,
            "command.column.error.invalid_columns",
            "column: invalid columns argument: '{value}'",
            value = value
        )
    };
    let _ = writeln!(io.stderr, "{msg}");
    1
}

fn columns_limit_zero(ctx: &Ctx, io: &mut Io) -> u32 {
    let _ = writeln!(
        io.stderr,
        "{}",
        tr!(
            ctx,
            "command.column.error.columns_limit_zero",
            "column: columns limit must be greater than zero"
        )
    );
    1
}

fn prescan(args: &[OsString], io: &mut Io, ctx: &Ctx) -> Option<u32> {
    let mut seen_c = false;
    let mut seen_n = false;
    let mut seen_j = false;
    let mut seen_x = false;
    let mut seen_t = false;
    let exclusive = |io: &mut Io, a: &str, b: &str| -> u32 {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.column.error.mutually_exclusive",
                "column: mutually exclusive arguments: {first} {second}",
                first = a,
                second = b
            )
        );
        1
    };
    const VALUE_SHORTS: &str = "CcEHilNnOopRrsTW";
    let mut i = 0usize;
    while i < args.len() {
        let tok = args[i].to_string_lossy();
        if tok == "--" {
            break;
        }
        if tok == "--version" {
            let _ = writeln!(
                io.stdout,
                "{}",
                tr!(ctx, "command.column.version", "column (WinuxCmd) 1.0")
            );
            return Some(0);
        }
        if tok == "--help" {
            let _ = write!(
                io.stdout,
                "{}",
                i18n::text(ctx, "command.column.usage", USAGE)
            );
            return Some(0);
        }
        if tok == "--table-column" {
            if seen_n {
                return Some(exclusive(io, "--table-column", "--table-columns"));
            }
            seen_c = true;
            i += 2;
            continue;
        }
        if tok == "--table-columns" {
            if seen_c {
                return Some(exclusive(io, "--table-column", "--table-columns"));
            }
            seen_n = true;
            i += 2;
            continue;
        }
        if tok == "--json" {
            if seen_x {
                return Some(exclusive(io, "--json", "--fillrows"));
            }
            seen_j = true;
            i += 1;
            continue;
        }
        if tok == "--fillrows" {
            if seen_j {
                return Some(exclusive(io, "--json", "--fillrows"));
            }
            if seen_t {
                return Some(exclusive(io, "--table", "--fillrows"));
            }
            seen_x = true;
            i += 1;
            continue;
        }
        if tok == "--table" {
            if seen_x {
                return Some(exclusive(io, "--table", "--fillrows"));
            }
            seen_t = true;
            i += 1;
            continue;
        }
        if tok == "--output-width" || tok == "--columns" || tok == "--table-columns-limit" {
            let is_limit = tok == "--table-columns-limit";
            if i + 1 >= args.len() {
                return None;
            }
            let val = args[i + 1].to_string_lossy();
            if !is_limit && val == "unlimited" {
                i += 2;
                continue;
            }
            match parse_u32(&val) {
                None => return Some(invalid_columns_arg(ctx, io, &val, is_limit)),
                Some(0) if is_limit => return Some(columns_limit_zero(ctx, io)),
                _ => {}
            }
            i += 2;
            continue;
        }
        if tok.starts_with("--output-width=")
            || tok.starts_with("--columns=")
            || tok.starts_with("--table-columns-limit=")
        {
            let is_limit = tok.starts_with("--table-columns-limit=");
            let val = &tok[tok.find('=').unwrap() + 1..];
            if !is_limit && val == "unlimited" {
                i += 1;
                continue;
            }
            match parse_u32(val) {
                None => return Some(invalid_columns_arg(ctx, io, val, is_limit)),
                Some(0) if is_limit => return Some(columns_limit_zero(ctx, io)),
                _ => {}
            }
            i += 1;
            continue;
        }
        if tok.starts_with("--") {
            const LONG_VALUES: &[&str] = &[
                "--separator",
                "--output-separator",
                "--table-name",
                "--table-order",
                "--table-noextreme",
                "--table-hide",
                "--table-right",
                "--table-truncate",
                "--table-wrap",
                "--tree",
                "--tree-id",
                "--tree-parent",
            ];
            if LONG_VALUES.contains(&tok.as_ref()) {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tok.len() >= 2 && tok.starts_with('-') {
            let chars: Vec<char> = tok[1..].chars().collect();
            let mut j = 0usize;
            while j < chars.len() {
                let c = chars[j];
                if c == 'V' {
                    let _ = writeln!(
                        io.stdout,
                        "{}",
                        tr!(ctx, "command.column.version", "column (WinuxCmd) 1.0")
                    );
                    return Some(0);
                }
                if c == 'h' {
                    let _ = write!(
                        io.stdout,
                        "{}",
                        i18n::text(ctx, "command.column.usage", USAGE)
                    );
                    return Some(0);
                }
                match c {
                    'C' => {
                        if seen_n {
                            return Some(exclusive(io, "--table-column", "--table-columns"));
                        }
                        seen_c = true;
                    }
                    'N' => {
                        if seen_c {
                            return Some(exclusive(io, "--table-column", "--table-columns"));
                        }
                        seen_n = true;
                    }
                    'J' => {
                        if seen_x {
                            return Some(exclusive(io, "--json", "--fillrows"));
                        }
                        seen_j = true;
                    }
                    'x' => {
                        if seen_j {
                            return Some(exclusive(io, "--json", "--fillrows"));
                        }
                        if seen_t {
                            return Some(exclusive(io, "--table", "--fillrows"));
                        }
                        seen_x = true;
                    }
                    't' => {
                        if seen_x {
                            return Some(exclusive(io, "--table", "--fillrows"));
                        }
                        seen_t = true;
                    }
                    _ => {}
                }
                if VALUE_SHORTS.contains(c) {
                    let val_opt: Option<String> = if j + 1 < chars.len() {
                        Some(chars[j + 1..].iter().collect())
                    } else if i + 1 < args.len() {
                        i += 1;
                        Some(args[i].to_string_lossy().into_owned())
                    } else {
                        None
                    };
                    if let Some(val) = val_opt {
                        if c == 'c' || c == 'l' {
                            if !(c == 'c' && val == "unlimited") {
                                match parse_u32(&val) {
                                    None => {
                                        return Some(invalid_columns_arg(ctx, io, &val, c == 'l'))
                                    }
                                    Some(0) if c == 'l' => {
                                        return Some(columns_limit_zero(ctx, io))
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    break;
                }
                j += 1;
            }
        }
        i += 1;
    }
    None
}

fn parse_coldef(props: &str) -> ColDef {
    let mut def = ColDef::default();
    for part in split_commas(props) {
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
        match content[start..].find('\n') {
            None => {
                lines.push(content[start..].to_string());
                break;
            }
            Some(rel) => {
                let end = start + rel;
                lines.push(content[start..end].to_string());
                start = end + 1;
            }
        }
    }
    lines
}

fn print_fill(cfg: &Config, ents: &[String], maxlength: usize, io: &mut Io) {
    let mut out = String::new();
    let nents = ents.len();
    if cfg.mode == Mode::Simple {
        for e in ents {
            out.push_str(e);
            out.push('\n');
        }
        let _ = write!(io.stdout, "{out}");
        return;
    }
    let pitch = (maxlength + 8) & !7usize;
    let mut numcols = if pitch > 0 { cfg.termwidth / pitch } else { 0 };
    if numcols == 0 {
        numcols = 1;
    }
    if cfg.mode == Mode::FillCols {
        let numrows = nents.div_ceil(numcols);
        for row in 0..numrows {
            let mut endcol = pitch;
            let mut chcnt = 0usize;
            let mut base = row;
            for _col in 0..numcols {
                out.push_str(&ents[base]);
                chcnt += text_width(&ents[base]);
                base += numrows;
                if base >= nents {
                    break;
                }
                while ((chcnt + 8) & !7usize) <= endcol {
                    out.push('\t');
                    chcnt = (chcnt + 8) & !7usize;
                }
                endcol += pitch;
            }
            out.push('\n');
        }
    } else {
        let mut endcol = pitch;
        let mut chcnt = 0usize;
        let mut col = 0usize;
        for (idx, ent) in ents.iter().enumerate() {
            out.push_str(ent);
            chcnt += text_width(ent);
            if idx + 1 == nents {
                break;
            }
            col += 1;
            if col == numcols {
                chcnt = 0;
                col = 0;
                endcol = pitch;
                out.push('\n');
            } else {
                while ((chcnt + 8) & !7usize) <= endcol {
                    out.push('\t');
                    chcnt = (chcnt + 8) & !7usize;
                }
                endcol += pitch;
            }
        }
        if chcnt > 0 {
            out.push('\n');
        }
    }
    let _ = write!(io.stdout, "{out}");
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

    let sep: Vec<char> = cfg.input_separator.chars().collect();
    let mut start = 0usize;
    loop {
        if cfg.maxncols > 0 && cells.len() + 1 == cfg.maxncols {
            cells.push(line[start..].to_string());
            return cells;
        }
        match line[start..].find(|c: char| sep.contains(&c)) {
            None => {
                cells.push(line[start..].to_string());
                break;
            }
            Some(rel) => {
                let end = start + rel;
                cells.push(line[start..end].to_string());
                start = end + line[end..].chars().next().map_or(1, char::len_utf8);
                if start > line.len() {
                    break;
                }
                if start == line.len() {
                    if cfg.maxncols == 0 || cells.len() + 1 <= cfg.maxncols {
                        cells.push(String::new());
                    }
                    break;
                }
            }
        }
    }
    cells
}

fn resolve_columns(spec: &str, cols: &[ColDef]) -> Vec<usize> {
    let mut out = Vec::new();
    for token in split_commas(spec) {
        if token.is_empty() {
            continue;
        }
        if let Some(dash) = token[1..].find('-').map(|d| d + 1) {
            if let (Some(lo), Some(hi)) = (parse_u32(&token[..dash]), parse_u32(&token[dash + 1..]))
            {
                if lo >= 1 && hi >= lo {
                    for n in lo..=hi.min(cols.len()) {
                        out.push(n - 1);
                    }
                    continue;
                }
            }
        }
        if let Some(num) = parse_u32(&token) {
            if num >= 1 && num <= cols.len() {
                out.push(num - 1);
                continue;
            }
        }
        if let Some(idx) = cols.iter().position(|c| c.name == token) {
            out.push(idx);
        }
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for &c in s.as_bytes() {
        match c {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            0x0C => out.push_str("\\f"),
            b'\r' => out.push_str("\\r"),
            _ if c < 0x20 => out.push_str(&format!("\\u{:04x}", c)),
            _ => out.push(c as char),
        }
    }
    out
}

fn print_table(cfg: &Config, mut cols: Vec<ColDef>, rows: &[Vec<String>], io: &mut Io) -> u32 {
    for i in resolve_columns(&cfg.colhide, &cols) {
        cols[i].hidden = true;
    }
    for i in resolve_columns(&cfg.colright, &cols) {
        cols[i].right = true;
    }
    for i in resolve_columns(&cfg.coltrunc, &cols) {
        cols[i].trunc = true;
    }
    for i in resolve_columns(&cfg.colwrap, &cols) {
        cols[i].wrap = true;
    }
    for i in resolve_columns(&cfg.colnoextrem, &cols) {
        cols[i].noextreme = true;
    }

    let mut order = Vec::new();
    if !cfg.table_order.is_empty() {
        let wanted = resolve_columns(&cfg.table_order, &cols);
        let mut used = vec![false; cols.len()];
        for i in wanted {
            if !used[i] {
                order.push(i);
                used[i] = true;
            }
        }
        for (i, u) in used.iter().enumerate() {
            if !*u {
                order.push(i);
            }
        }
    } else {
        order.extend(0..cols.len());
    }

    let visible: Vec<usize> = order.into_iter().filter(|&i| !cols[i].hidden).collect();

    if cfg.json {
        let name = if cfg.table_name.is_empty() {
            "table".to_string()
        } else {
            cfg.table_name.to_ascii_lowercase()
        };
        let mut out = format!("{{\n   \"{}\": [\n", json_escape(&name));
        for (r_idx, row) in rows.iter().enumerate() {
            if r_idx > 0 {
                out.push_str(",{\n");
            } else {
                out.push_str("      {\n");
            }
            for (k, &vi) in visible.iter().enumerate() {
                if k > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&format!(
                    "         \"{}\": ",
                    json_escape(&cols[vi].name.to_ascii_lowercase())
                ));
                match row.get(vi).filter(|c| !c.is_empty()) {
                    Some(cell) => out.push_str(&format!("\"{}\"", json_escape(cell))),
                    None => out.push_str("null"),
                }
            }
            out.push_str("\n      }");
        }
        out.push_str("\n   ]\n}\n");
        let _ = write!(io.stdout, "{out}");
        return 0;
    }

    let mut widths: Vec<usize> = cols.iter().map(|c| text_width(&c.name)).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(text_width(cell));
            }
        }
    }

    if cfg.termwidth > 0 {
        loop {
            let total: usize = visible
                .iter()
                .enumerate()
                .map(|(k, &vi)| (if k > 0 { cfg.output_separator.len() } else { 0 }) + widths[vi])
                .sum();
            if total <= cfg.termwidth {
                break;
            }
            let best = visible
                .iter()
                .copied()
                .filter(|&vi| (cols[vi].trunc || cols[vi].noextreme) && widths[vi] > 1)
                .max_by_key(|&vi| widths[vi]);
            let Some(bi) = best else {
                break;
            };
            widths[bi] -= 1;
        }
    }

    let render_row = |cells: &[String], is_header: bool| -> Vec<String> {
        let mut segments: Vec<Vec<String>> = vec![Vec::new(); visible.len()];
        let mut lines_needed = 1usize;
        for (k, &vi) in visible.iter().enumerate() {
            let mut cell = cells.get(vi).cloned().unwrap_or_default();
            let w = widths[vi];
            if !is_header && (cols[vi].trunc || cols[vi].noextreme) && text_width(&cell) > w {
                let mut cut = String::new();
                let mut cw = 0usize;
                let bytes = cell.as_bytes();
                let mut b = 0usize;
                while b < bytes.len() {
                    let lead = bytes[b];
                    let step = if lead >= 0xF0 {
                        4
                    } else if lead >= 0xE0 {
                        3
                    } else if lead >= 0xC0 {
                        2
                    } else {
                        1
                    };
                    let step = if b + step > bytes.len() { 1 } else { step };
                    let add = if (lead >= 0x20 && lead != 0x7F) || lead >= 0xC0 {
                        1
                    } else {
                        0
                    };
                    if cw + add > w {
                        break;
                    }
                    cw += add;
                    if let Ok(s) = std::str::from_utf8(&bytes[b..b + step]) {
                        cut.push_str(s);
                    }
                    b += step;
                }
                cell = cut;
            }
            if !is_header && cols[vi].wrap && w > 0 && text_width(&cell) > w {
                let mut b = 0usize;
                while b < cell.len() {
                    let end = (b + w).min(cell.len());
                    segments[k].push(cell[b..end].to_string());
                    b = end;
                }
            } else {
                segments[k].push(cell);
            }
            lines_needed = lines_needed.max(segments[k].len());
        }

        let mut lines = Vec::with_capacity(lines_needed);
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
                    if !last && cw < w {
                        line.extend(std::iter::repeat_n(' ', w - cw));
                    }
                }
                if !last {
                    line.push_str(&cfg.output_separator);
                }
            }
            lines.push(line);
        }
        lines
    };

    let mut out = String::new();
    let any_named = visible.iter().any(|&vi| !cols[vi].name.is_empty());
    if !cfg.noheadings && any_named {
        let header: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
        for l in render_row(&header, true) {
            out.push_str(&l);
            out.push('\n');
        }
    }
    for row in rows {
        if row.is_empty() {
            out.push('\n');
            continue;
        }
        for l in render_row(row, false) {
            out.push_str(&l);
            out.push('\n');
        }
    }
    let _ = write!(io.stdout, "{out}");
    0
}

pub fn column_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    if let Some(rc) = prescan(args, io, ctx) {
        return Ok(rc);
    }

    let parsed = match argopt::parse("column", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    let mut cfg = Config {
        mode: Mode::FillCols,
        termwidth_given: false,
        termwidth: 80,
        keep_empty_lines: parsed.has("keep-empty-lines") || parsed.has("table-empty-lines"),
        json: parsed.has("json"),
        noheadings: parsed.has("table-noheadings"),
        header_repeat: parsed.has("table-header-repeat"),
        maxout: parsed.has("table-maxout"),
        input_separator: parsed.value_of("separator").unwrap_or("").to_string(),
        separator_given: false,
        output_separator: parsed
            .value_of("output-separator")
            .filter(|s| !s.is_empty())
            .unwrap_or("  ")
            .to_string(),
        table_name: parsed.value_of("table-name").unwrap_or("").to_string(),
        table_order: parsed.value_of("table-order").unwrap_or("").to_string(),
        coldefs: Vec::new(),
        maxncols: 0,
        colhide: parsed.value_of("table-hide").unwrap_or("").to_string(),
        colright: parsed.value_of("table-right").unwrap_or("").to_string(),
        coltrunc: parsed.value_of("table-truncate").unwrap_or("").to_string(),
        colwrap: parsed.value_of("table-wrap").unwrap_or("").to_string(),
        colnoextrem: parsed.value_of("table-noextreme").unwrap_or("").to_string(),
        any_table_option: false,
        tree: parsed.value_of("tree").unwrap_or("").to_string(),
        tree_id: parsed.value_of("tree-id").unwrap_or("").to_string(),
        tree_parent: parsed.value_of("tree-parent").unwrap_or("").to_string(),
        files: Vec::new(),
    };
    cfg.separator_given = !cfg.input_separator.is_empty();

    if let Some(w) = parsed
        .value_of("output-width")
        .or_else(|| parsed.value_of("columns"))
    {
        cfg.termwidth_given = true;
        cfg.termwidth = if w == "unlimited" {
            0
        } else {
            parse_u32(w).unwrap_or(80)
        };
    }

    let names = parsed.value_of("table-columns").unwrap_or("");
    if !names.is_empty() {
        for n in split_commas(names) {
            cfg.coldefs.push(ColDef {
                name: n,
                ..Default::default()
            });
        }
    }
    let coldef = parsed.value_of("table-column").unwrap_or("");
    if !coldef.is_empty() {
        cfg.coldefs.push(parse_coldef(coldef));
    }

    if let Some(limit) = parsed.value_of("table-columns-limit") {
        cfg.maxncols = parse_u32(limit).unwrap_or(0);
    }

    if parsed.has("table") || cfg.json || !cfg.tree.is_empty() {
        cfg.mode = Mode::Table;
    } else if parsed.has("fillrows") {
        cfg.mode = Mode::FillRows;
    }

    cfg.any_table_option = !cfg.table_order.is_empty()
        || !cfg.table_name.is_empty()
        || !cfg.colwrap.is_empty()
        || !cfg.colhide.is_empty()
        || !cfg.coltrunc.is_empty()
        || !cfg.colnoextrem.is_empty()
        || !cfg.colright.is_empty()
        || !names.is_empty()
        || !coldef.is_empty();

    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy();
        if glob::contains_wildcard(&arg) {
            if let Some(files) = glob::glob_expand_in(ctx, &arg) {
                if !files.is_empty() {
                    cfg.files.extend(files);
                    continue;
                }
            }
        }
        cfg.files.push(arg.into_owned());
    }

    if !cfg.termwidth_given {
        if StdioMeta::pipe().is_tty(1) {
            if let Some(cols_env) = ctx.env.get("COLUMNS") {
                if let Some(v) = parse_u32(&cols_env.to_string_lossy()) {
                    if v > 0 {
                        cfg.termwidth = v;
                    }
                }
            }
        } else if let Some(cols_env) = ctx.env.get("COLUMNS") {
            if let Some(v) = parse_u32(&cols_env.to_string_lossy()) {
                if v > 0 {
                    cfg.termwidth = v;
                }
            }
        }
    }

    if !cfg.tree.is_empty() && (cfg.tree_id.is_empty() || cfg.tree_parent.is_empty()) {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.column.error.tree_needs_id_parent",
                "column: options --tree-id and --tree-parent are required for tree formatting"
            )
        );
        return Ok(1);
    }
    if cfg.mode != Mode::Table && cfg.any_table_option {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.column.error.table_option_needs_table",
                "column: option --table required for all --table-*"
            )
        );
        return Ok(1);
    }
    if cfg.coldefs.is_empty() && cfg.json {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.column.error.json_needs_columns",
                "column: option --table-columns or --table-column required for --json"
            )
        );
        return Ok(1);
    }

    let mut eval = 0i32;
    let mut lines = Vec::new();
    if cfg.files.is_empty() {
        let mut buf = Vec::new();
        io.stdin.read_to_end(&mut buf)?;
        let content = String::from_utf8_lossy(&buf);
        lines = split_lines(&content);
    } else {
        for file in &cfg.files {
            if file.is_empty() {
                continue;
            }
            let resolved = fsutil::resolve(ctx, file);
            if fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.column.error.read_failed_is_directory",
                        "column: read failed: Is a directory"
                    )
                );
                return Ok(1);
            }
            match fs::read(&resolved) {
                Ok(buf) => {
                    let content = String::from_utf8_lossy(&buf);
                    lines.extend(split_lines(&content));
                }
                Err(_) => {
                    let _ = writeln!(
                        io.stderr,
                        "{}",
                        tr!(
                            ctx,
                            "command.column.error.cannot_open",
                            "column: {file}: No such file or directory",
                            file = file
                        )
                    );
                    eval += 1;
                }
            }
        }
    }

    if cfg.mode == Mode::Table {
        let mut cols = cfg.coldefs.clone();
        let hide_unnamed = split_commas(&cfg.colhide).iter().any(|t| t == "-");
        let mut rows: Vec<Vec<String>> = Vec::new();
        for line in &lines {
            if line_is_empty(line) {
                if cfg.keep_empty_lines {
                    rows.push(Vec::new());
                }
                continue;
            }
            let cells = split_cells(line, &cfg);
            while cols.len() < cells.len() {
                if cfg.json && !hide_unnamed {
                    let _ = writeln!(
                        io.stderr,
                        "{}",
                        tr!(
                            ctx,
                            "command.column.error.json_column_name_required",
                            "column: line {line}: for JSON the name of the column {column} is required",
                            line = rows.len() + 1,
                            column = cols.len() + 1
                        )
                    );
                    return Ok(1);
                }
                cols.push(ColDef {
                    hidden: hide_unnamed,
                    ..Default::default()
                });
            }
            rows.push(cells);
        }
        if rows.is_empty() {
            return Ok(if eval != 0 { 1 } else { 0 });
        }
        return Ok(print_table(&cfg, cols, &rows, io));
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
        return Ok(if eval != 0 { 1 } else { 0 });
    }
    if cfg.mode != Mode::Table && maxlength >= cfg.termwidth {
        cfg.mode = Mode::Simple;
    }
    print_fill(&cfg, &ents, maxlength, io);
    Ok(if eval != 0 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn table_and_json_modes() {
        let sc = ScratchCtx::new("column-table");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("a:1\nb:22\n");
        let args1 = vec![
            OsString::from("-t"),
            OsString::from("-s"),
            OsString::from(":"),
            OsString::from("-N"),
            OsString::from("k,v"),
        ];
        assert_eq!(column_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(io1.out(), "k  v\na  1\nb  22\n");

        let mut io2 = MemIo::new("a 1\n");
        let args2 = vec![
            OsString::from("-J"),
            OsString::from("-N"),
            OsString::from("k,v"),
        ];
        assert_eq!(column_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert!(io2.out().contains("\"k\": \"a\""));
    }

    #[test]
    fn fill_rows_and_exclusive_checks() {
        let sc = ScratchCtx::new("column-fill");
        let ctx = sc.ctx();

        let mut io1 = MemIo::new("a\nb\nc\nd\n");
        let args1 = vec![
            OsString::from("-x"),
            OsString::from("-c"),
            OsString::from("20"),
        ];
        assert_eq!(column_cmd(&args1, &mut io1.split(), &ctx).unwrap(), 0);
        assert_eq!(io1.out(), "a\tb\nc\td\n");

        let mut io2 = MemIo::new("");
        let args2 = vec![OsString::from("-t"), OsString::from("-x")];
        assert_eq!(column_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 1);
        assert!(io2.err().contains("mutually exclusive"));
    }
}
