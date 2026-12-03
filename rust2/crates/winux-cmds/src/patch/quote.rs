//! File name quoting for patch diagnostics (gnulib `quotearg.c` as
//! `--quoting-style` / `QUOTING_STYLE` select it, C locale).
//!
//! A backslash is the path separator here, so the shell styles do not
//! treat it as a character that forces quoting.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuoteStyle {
    Literal,
    Shell,
    ShellAlways,
    ShellEscape,
    ShellEscapeAlways,
    C,
    CMaybe,
    Escape,
    Locale,
    CLocale,
}

/// gnulib `quoting_style_args`. The 2.7.6 help text names five of them,
/// but the binary matches against this whole table.
const STYLES: &[(&str, QuoteStyle)] = &[
    ("literal", QuoteStyle::Literal),
    ("shell", QuoteStyle::Shell),
    ("shell-always", QuoteStyle::ShellAlways),
    ("shell-escape", QuoteStyle::ShellEscape),
    ("shell-escape-always", QuoteStyle::ShellEscapeAlways),
    ("c", QuoteStyle::C),
    ("c-maybe", QuoteStyle::CMaybe),
    ("escape", QuoteStyle::Escape),
    ("locale", QuoteStyle::Locale),
    ("clocale", QuoteStyle::CLocale),
];

/// `argmatch`: exact match, else a unique prefix. `Err(true)` is
/// ambiguous, `Err(false)` matches nothing.
pub(super) fn argmatch(value: &str) -> Result<QuoteStyle, bool> {
    if let Some((_, style)) = STYLES.iter().find(|(name, _)| *name == value) {
        return Ok(*style);
    }
    let mut hits = STYLES.iter().filter(|(name, _)| name.starts_with(value));
    match (hits.next(), hits.next()) {
        (Some((_, style)), None) => Ok(*style),
        (Some(_), Some(_)) => Err(true),
        _ => Err(false),
    }
}

fn c_escape(c: char, quote: Option<char>, out: &mut String) {
    match c {
        '\\' => out.push_str("\\\\"),
        '\x07' => out.push_str("\\a"),
        '\x08' => out.push_str("\\b"),
        '\x0c' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\x0b' => out.push_str("\\v"),
        c if c.is_ascii_control() => out.push_str(&format!("\\{:03o}", c as u32)),
        c if Some(c) == quote => {
            out.push('\\');
            out.push(c);
        }
        c => out.push(c),
    }
}

fn delimited(name: &str, delimiter: char) -> String {
    let mut out = String::from(delimiter);
    for c in name.chars() {
        c_escape(c, Some(delimiter), &mut out);
    }
    out.push(delimiter);
    out
}

fn shell_needs_quotes(name: &str) -> bool {
    name.is_empty()
        || name.starts_with(['#', '~'])
        || name == "{"
        || name == "}"
        || name.chars().any(|c| {
            c.is_ascii_control()
                || matches!(
                    c,
                    ' ' | '!'
                        | '"'
                        | '$'
                        | '&'
                        | '\''
                        | '('
                        | ')'
                        | '*'
                        | ';'
                        | '<'
                        | '='
                        | '>'
                        | '['
                        | '^'
                        | '`'
                        | '|'
                        | '?'
                )
        })
}

fn shell_quote(name: &str, always: bool, escape: bool) -> String {
    if !always && !shell_needs_quotes(name) {
        return name.to_string();
    }
    let has_control = escape && name.chars().any(|c| c.is_ascii_control());
    if !has_control && name.contains('\'') && !name.contains(['"', '$', '`', '!']) {
        return format!("\"{name}\"");
    }
    let mut out = String::from("'");
    for c in name.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else if has_control && c.is_ascii_control() {
            out.push_str("'$'");
            c_escape(c, None, &mut out);
            out.push_str("''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

pub(super) fn quote(name: &str, style: QuoteStyle) -> String {
    match style {
        QuoteStyle::Literal => name.to_string(),
        QuoteStyle::Shell => shell_quote(name, false, false),
        QuoteStyle::ShellAlways => shell_quote(name, true, false),
        QuoteStyle::ShellEscape => shell_quote(name, false, true),
        QuoteStyle::ShellEscapeAlways => shell_quote(name, true, true),
        QuoteStyle::C | QuoteStyle::CLocale => delimited(name, '"'),
        QuoteStyle::Locale => delimited(name, '\''),
        QuoteStyle::CMaybe => {
            if name.chars().any(|c| c.is_ascii_control() || c == '"') {
                delimited(name, '"')
            } else {
                name.to_string()
            }
        }
        QuoteStyle::Escape => {
            let mut out = String::new();
            for c in name.chars() {
                c_escape(c, None, &mut out);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_forms() {
        let all = |name: &str, style| quote(name, style);
        assert_eq!(all("s p", QuoteStyle::Literal), "s p");
        assert_eq!(all("s p", QuoteStyle::Shell), "'s p'");
        assert_eq!(all("s p", QuoteStyle::C), "\"s p\"");
        assert_eq!(all("s p", QuoteStyle::CMaybe), "s p");
        assert_eq!(all("s p", QuoteStyle::Escape), "s p");
        assert_eq!(all("s p", QuoteStyle::Locale), "'s p'");
        assert_eq!(all("it's", QuoteStyle::Shell), "\"it's\"");
        assert_eq!(all("it's", QuoteStyle::ShellAlways), "\"it's\"");
        assert_eq!(all("it's", QuoteStyle::Escape), "it's");
        assert_eq!(all("a.txt", QuoteStyle::Shell), "a.txt");
        assert_eq!(all("a\nb", QuoteStyle::ShellEscape), "'a'$'\\n''b'");
    }

    #[test]
    fn argmatch_abbreviations() {
        assert_eq!(argmatch("c"), Ok(QuoteStyle::C));
        assert_eq!(argmatch("lit"), Ok(QuoteStyle::Literal));
        assert_eq!(argmatch("esc"), Ok(QuoteStyle::Escape));
        assert_eq!(argmatch("she"), Err(true));
        assert_eq!(argmatch("shell-"), Err(true));
        assert_eq!(argmatch("bogus"), Err(false));
    }
}
