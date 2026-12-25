//! The one ASCII quote engine for rust2 diagnostics.
//!
//! Before this module the tree spelled the same single-quote wrap six ways
//! (`fsutil::quotef`, `winux_core::q`, `cp::opts::q`, `mv::opts::q`,
//! `test_cmd::q`, `tail`'s inline closures, `stat::quote_name`), with two
//! genuinely different policies hidden among the duplicates:
//!
//! * **`quotef`** — gnulib's `quotef`: print the bare name when it is
//!   shell-safe, quote only when it is not (and always quote the empty
//!   name as `''`). This is the policy the open/read-failure diagnostics
//!   use, and the one most commands already agreed with (13 callers:
//!   `sort`, `digestsum`, `cksum`, `shuf`, `date`, `tail/follow`, `df`,
//!   `od`, `basenc`, `cut`, `join`, `sum`).
//! * **`quoteaf`** — gnulib's `quoteaf`: always quote, never conditional.
//!   The verbose/operand diagnostics (`cp: cannot stat 'x'`) need this
//!   shape even for a plain name; folding them onto [`quotef`] would drop
//!   the quotes and change bytes.
//!
//! Both policies share [`wrap`] below, so the glyph and the wrap stay in
//! one place. `winux_core::q` was the historical name for [`quoteaf`] (32
//! call sites); it is gone and those callers now spell `quoteaf`.
//!
//! Deliberately **not** merged, because they are different rules, not
//! copies (see the commit that introduced this module for the full list):
//! `mv::opts::q` (gnulib shell-escape-always: control-byte `$'\ooo'`
//! splices), `tail::follow::quoteaf` (`"..."` when the name contains an
//! apostrophe), `mknod::quotef_mknod` (quotes only for
//! space/tab/newline/quote/backslash, not the `quotef` safe set) and
//! `grep::text::argmatch_quote` (locale-dependent curly vs ASCII).

/// Wrap a name in the ASCII single quotes every rust2 diagnostic uses.
///
/// This is the only place the glyph is written; the policies differ only
/// in *when* they call it.
fn wrap(name: &str) -> String {
    format!("'{name}'")
}

/// gnulib `quotef`: bare unless the name is empty or carries a character
/// outside the shell-safe set, then ASCII `'...'`.
///
/// gnulib quotearg (quotearg.c, shell_escape_quoting_style) treats `~` as
/// shell-special only at index 0 (tilde expansion), so `~` at any later
/// index — the RUNNER~1 8.3-short-name shape — stays bare.
///
/// A name with an apostrophe picks its quote character by content, as the
/// same gnulib style does (probed on coreutils 9.4 through `stty -F NAME`,
/// `LC_ALL=C`):
///
/// * every character plain inside double quotes — ASCII letters and digits,
///   blank, `%+,-./:@]_`, a leading `#` or `~` — prints `"a'b"`;
/// * anything else next to the apostrophe (`"`, `\`, `$`, backtick, `!`,
///   brackets, operators, control or non-ASCII bytes) prints the
///   single-quote form with each `'` spelled `'\''`: `'a'\''b"c'`.
///
/// The port does not spell control and non-ASCII bytes as `$'...'`
/// splices the way gnulib does (`'a'$'\t''b'`); they keep the plain wrap.
pub fn quotef(name: &str) -> String {
    if name.contains('\'') {
        let plain = name.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphanumeric()
                || b" %+,-./:@]_'".contains(&b)
                || (b == b'#' && i == 0)
                || (b == b'~' && i == 0)
        });
        return if plain {
            format!("\"{name}\"")
        } else {
            // `a'b"c` -> `'a'\''b"c'`: close, an escaped apostrophe, reopen.
            format!("'{}'", name.replace('\'', r"'\''"))
        };
    }
    let safe = !name.is_empty()
        && name.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphanumeric() || b"_.-/:@%^+,".contains(&b) || (b == b'~' && i != 0)
        });
    if safe {
        name.to_string()
    } else {
        wrap(name)
    }
}

/// gnulib `quoteaf`: always quote, ASCII `'...'`, in every locale.
///
/// GNU's verbose/operand diagnostics (`cannot stat 'x'`) quote a plain
/// name too; the AT&T `-f`-family spelling is what this tree has always
/// emitted on stderr (see `winux_core::usage_error`'s locale note).
pub fn quoteaf(name: &str) -> String {
    wrap(name)
}

#[cfg(test)]
mod tests {
    use super::{quoteaf, quotef};

    #[test]
    fn quotef_leaves_safe_names_bare() {
        for name in [
            "missing.txt",
            "a-b_c.d",
            "dir/file",
            "user@host",
            "50%",
            "a^b",
            "a+b",
            "a,b",
            "RUNNER~1",
        ] {
            assert_eq!(quotef(name), name);
        }
    }

    #[test]
    fn quotef_quotes_unsafe_and_empty_names() {
        assert_eq!(quotef("*.txt"), "'*.txt'");
        assert_eq!(quotef("a b"), "'a b'");
        // A leading tilde is shell expansion; later ones are not.
        assert_eq!(quotef("~user"), "'~user'");
        assert_eq!(quotef("~"), "'~'");
        // The empty name is the one shape gnulib always quotes.
        assert_eq!(quotef(""), "''");
    }

    /// The apostrophe forms, byte for byte as coreutils 9.4 prints them
    /// (`stty -F NAME size`, `wc`, `sort`, `cksum`, `cat`, ...: one gnulib
    /// function for every `quotef` diagnostic).
    #[test]
    fn quotef_picks_the_quote_character_by_content() {
        // Plain inside double quotes: "a'b".
        for (name, quoted) in [
            ("it's", "\"it's\""),
            ("a'b", "\"a'b\""),
            ("'ab", "\"'ab\""),
            ("''", "\"''\""),
            ("a''b", "\"a''b\""),
            ("a'b c", "\"a'b c\""),
            ("a'b/c", "\"a'b/c\""),
            ("a'b:c", "\"a'b:c\""),
            ("a'b%c", "\"a'b%c\""),
            ("a'b]c", "\"a'b]c\""),
            ("#a'b", "\"#a'b\""),
            ("~a'b", "\"~a'b\""),
        ] {
            assert_eq!(quotef(name), quoted, "{name}");
        }
        // Anything else next to the apostrophe: 'a'\''b"c'.
        for (name, quoted) in [
            ("a'b\"c", "'a'\\''b\"c'"),
            ("a'b\\c", "'a'\\''b\\c'"),
            ("a'b$c", "'a'\\''b$c'"),
            ("a'b`c", "'a'\\''b`c'"),
            ("a'b!c", "'a'\\''b!c'"),
            ("a'b#c", "'a'\\''b#c'"),
            ("a'b~c", "'a'\\''b~c'"),
            ("a'b{c}", "'a'\\''b{c}'"),
            ("a'b[c]", "'a'\\''b[c]'"),
            ("a'b\tc", "'a'\\''b\tc'"),
        ] {
            assert_eq!(quotef(name), quoted, "{name}");
        }
    }

    #[test]
    fn quoteaf_always_quotes() {
        assert_eq!(quoteaf("x"), "'x'");
        assert_eq!(quoteaf("missing.txt"), "'missing.txt'");
        assert_eq!(quoteaf(""), "''");
        assert_eq!(quoteaf("it's"), "'it's'");
    }
}
