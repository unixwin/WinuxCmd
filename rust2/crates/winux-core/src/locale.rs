//! The one locale-codeset resolver for rust2.
//!
//! `setlocale(LC_CTYPE, "")` precedence is `LC_ALL`, then `LC_CTYPE`, then
//! `LANG`; an empty value counts as unset, like the C library. Before this
//! module the tree answered "which codeset is effective?" four times
//! (`grep::locale_is_utf8`, `ls::utf8_locale`, `sed::utf8_locale`,
//! `rev::byte_locale`) and they agreed on the precedence but disagreed on
//! **the unset case**:
//!
//! | resolver | unset means |
//! |---|---|
//! | `grep::locale_is_utf8` | UTF-8 |
//! | `ls::utf8_locale` | UTF-8 |
//! | `sed::utf8_locale` | UTF-8 |
//! | `rev::byte_locale` | C |
//!
//! The majority (three of four, and every call site that renders text)
//! treats unset as UTF-8, and that is the product's own documented
//! choice: the Windows process manifest pins the narrow-char plane to
//! UTF-8 and the gate oracle runs `C.UTF-8`. [`locale_is_utf8`] makes that
//! default explicit here, once.
//!
//! `rev` is the deliberate exception: util-linux `rev` really does fall
//! back to the C locale on an unset environment (gate row
//! `rv25-default-ascii` asserts byte-wise reversal), so it calls
//! [`effective_locale`] for the precedence rule and then applies its own
//! C/POSIX test. That keeps the precedence in one place without changing
//! a byte of `rev`'s output.
//!
//! Category-specific resolvers (`date`'s `LC_TIME`, `numfmt`'s
//! `LC_NUMERIC`) are *not* routed here: they answer a different question
//! about a different POSIX category.
//!
//! Value matching mirrors what the four resolvers already did: a codeset
//! name selects the multibyte model when it contains `utf-8`/`utf8` (ASCII
//! case-insensitive), so `C.UTF-8`, `en_US.UTF-8` and `UTF8` are UTF-8
//! while `C`, `POSIX` and single-byte locales are not.

use crate::{win32_env_get, EnvSource};

/// The environment variable names `setlocale` consults, in precedence
/// order.
pub const LOCALE_KEYS: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];

/// The locale name the C library falls back to when none of
/// [`LOCALE_KEYS`] is set.
pub const DEFAULT_CODESET: &str = "C";

/// The effective locale value, or `None` when no key is set to a
/// non-empty value (the C library's "unset" case).
///
/// Names are matched exactly ([`EnvSource::get`]), the way `grep`, `sed`
/// and `rev` already read them, and empty values are skipped so the next
/// key wins (`setlocale(LC_ALL, "")`). Use [`effective_locale_ci`] where
/// a command resolved names case-insensitively (the Win32 block is
/// case-insensitive; `ls` relied on that through its generic env helper).
pub fn effective_locale(env: &dyn EnvSource) -> Option<String> {
    LOCALE_KEYS.iter().find_map(|k| {
        env.get(k)
            .filter(|v| !v.is_empty())
            .map(|v| v.to_string_lossy().into_owned())
    })
}

/// [`effective_locale`] with case-insensitive name matching, for call
/// sites that read the Win32 environment block the way the CRT `getenv`
/// does. Same precedence, same empty-is-unset rule.
pub fn effective_locale_ci(env: &dyn EnvSource) -> Option<String> {
    LOCALE_KEYS.iter().find_map(|k| {
        win32_env_get(env, k)
            .filter(|v| !v.is_empty())
            .map(|v| v.to_string_lossy().into_owned())
    })
}

/// Does a concrete locale value name a UTF-8 codeset?
fn value_is_utf8(v: &str) -> bool {
    let v = v.to_ascii_lowercase();
    v.contains("utf-8") || v.contains("utf8")
}

/// Does `effective` select multibyte (UTF-8) semantics, treating the
/// unset case as UTF-8? This is the interpretation [`locale_is_utf8`] and
/// [`locale_is_utf8_ci`] share.
pub fn locale_value_is_utf8(effective: Option<&str>) -> bool {
    match effective {
        Some(v) => value_is_utf8(v),
        None => true,
    }
}

/// Does the effective codeset select multibyte (UTF-8) semantics?
///
/// The unset case is **UTF-8**: the rust2 host is a UTF-8 environment, the
/// Windows process manifest pins the narrow-char plane to UTF-8, and the
/// gate oracle runs `C.UTF-8`. This is the default the majority of the
/// previous resolvers used.
pub fn locale_is_utf8(env: &dyn EnvSource) -> bool {
    locale_value_is_utf8(effective_locale(env).as_deref())
}

/// [`locale_is_utf8`] with the case-insensitive name matching of
/// [`effective_locale_ci`].
pub fn locale_is_utf8_ci(env: &dyn EnvSource) -> bool {
    locale_value_is_utf8(effective_locale_ci(env).as_deref())
}

#[cfg(test)]
mod tests {
    use super::{
        effective_locale, effective_locale_ci, locale_is_utf8, locale_is_utf8_ci,
        locale_value_is_utf8, DEFAULT_CODESET, LOCALE_KEYS,
    };
    use crate::MapEnv;

    fn env_of(kv: &[(&str, &str)]) -> MapEnv {
        let mut env = MapEnv::new();
        for (k, v) in kv {
            env.set(k, v);
        }
        env
    }

    #[test]
    fn precedence_is_lc_all_then_lc_ctype_then_lang() {
        assert_eq!(
            effective_locale(&env_of(&[
                ("LC_ALL", "C.UTF-8"),
                ("LC_CTYPE", "C"),
                ("LANG", "C"),
            ]))
            .as_deref(),
            Some("C.UTF-8")
        );
        assert_eq!(
            effective_locale(&env_of(&[("LC_CTYPE", "C"), ("LANG", "C.UTF-8")])).as_deref(),
            Some("C")
        );
        assert_eq!(
            effective_locale(&env_of(&[("LANG", "C.UTF-8")])).as_deref(),
            Some("C.UTF-8")
        );
    }

    #[test]
    fn empty_values_are_unset() {
        // LC_ALL="" must fall through to LC_CTYPE, like setlocale.
        assert_eq!(
            effective_locale(&env_of(&[("LC_ALL", ""), ("LC_CTYPE", "C.UTF-8")])).as_deref(),
            Some("C.UTF-8")
        );
        assert_eq!(effective_locale(&env_of(&[("LANG", "")])), None);
        assert_eq!(effective_locale(&MapEnv::new()), None);
    }

    #[test]
    fn unset_defaults_to_utf8() {
        assert!(locale_is_utf8(&MapEnv::new()));
        assert!(locale_is_utf8_ci(&MapEnv::new()));
        assert!(locale_value_is_utf8(None));
    }

    #[test]
    fn c_and_posix_are_not_utf8() {
        for v in ["C", "POSIX", "en_US.ISO-8859-1", "C.ISO-8859-1"] {
            assert!(!locale_is_utf8(&env_of(&[("LC_ALL", v)])), "{v}");
            assert!(!locale_value_is_utf8(Some(v)), "{v}");
        }
    }

    #[test]
    fn utf8_spellings_are_utf8() {
        for v in ["C.UTF-8", "en_US.utf-8", "UTF8", "C.utf8"] {
            assert!(locale_is_utf8(&env_of(&[("LC_ALL", v)])), "{v}");
        }
    }

    #[test]
    fn case_insensitive_lookup_matches_win32_names() {
        let env = env_of(&[("lc_all", "C")]);
        assert_eq!(effective_locale(&env), None);
        assert_eq!(effective_locale_ci(&env).as_deref(), Some("C"));
        assert!(!locale_is_utf8_ci(&env));
    }

    #[test]
    fn key_order_is_the_setlocale_order() {
        assert_eq!(LOCALE_KEYS, ["LC_ALL", "LC_CTYPE", "LANG"]);
        assert_eq!(DEFAULT_CODESET, "C");
    }
}
