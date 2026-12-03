//! `locale` — get locale-specific information (`#1488` port; glibc
//! `locale(1)` compatibility, `#2005`).
//!
//! Ported from `src/commands/locale.cpp` and `src/utils/locale_db.cppm`
//! (`std`-only, explicit `Io`/`Ctx`, zero process globals). The oracle is
//! upstream glibc 2.43 `locale/programs/locale.c`, probed through the WSL
//! glibc 2.39 binary wherever the two agree (Ubuntu's `--version` prefix,
//! bug-report URL and `LANGUAGE=` line are distro patches and are not
//! reproduced):
//!
//! * Startup mirrors `main`: `setlocale (LC_CTYPE, "")` and
//!   `setlocale (LC_MESSAGES, "")` run before argp parses the options,
//!   `-a` adds `LC_COLLATE`, every other mode `LC_ALL`. A name that loads
//!   no locale is `locale: Cannot set LC_xxx to default locale: No such
//!   file or directory` on stderr; the exit status is unaffected. A locale
//!   loads when it is `C`/`POSIX`, glibc's `C.UTF-8` (any spelling of the
//!   UTF-8 codeset), or its language part names a locale of the Windows
//!   NLS inventory (`EnumSystemLocalesEx`, the set `-a` lists).
//! * Options are argp's: getopt_long permutation (stopped by
//!   `POSIXLY_CORRECT`) and abbreviations, `-?` for `--help`, `--usage`,
//!   `-V`. An option error ends with "Try `locale --help' or `locale
//!   --usage' for more information." and exit status 64 (EX_USAGE).
//! * The bare report is `show_locale_vars`: `LANG`, the twelve categories,
//!   `LC_ALL`, and no `LANGUAGE` line. A category prints `LC_ALL`, else
//!   `LANG`, else `POSIX`, double-quoted — unless `LC_ALL` is empty and
//!   the category's own variable is set, which prints that value unquoted.
//!   Values are backslash-escaped for the shell (`print_assignment`).
//! * `-a -v` writes a verbose block per locale that has locale data:
//!   `C.utf8` (glibc's C.UTF-8 LC_IDENTIFICATION, its "archive" being this
//!   program, as on Cygwin) and every NLS locale (language and territory
//!   from NLS, the archive kernel32.dll). `C` and `POSIX` are built in and
//!   omitted, as glibc omits them.
//! * glibc's wide-string items (`ctype-class`, `wide-abday`, ...) are
//!   known names whose value is never printed: rc 0 and no output, except
//!   the category name under `-c`.
//! * The C.UTF-8 record carries glibc 2.43's values: `ctype-mb-cur-max` 6,
//!   `ctype-translit-tab-size` 6527 (2.39 had 6398), `time-era-entries`
//!   "S" and the "C locale" LC_IDENTIFICATION (`i18n:2012`).

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io;

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::argopt;

/// argp `--help` of glibc 2.43 (upstream `REPORT_BUGS_TO`).
const HELP: &str = "\
Usage: locale [OPTION...] NAME
  or:  locale [OPTION...] [-a|-m]
Get locale-specific information.

 System information:
  -a, --all-locales          Write names of available locales
  -m, --charmaps             Write names of available charmaps

 Modify output format:
  -c, --category-name        Write names of selected categories
  -k, --keyword-name         Write names of selected keywords
  -v, --verbose              Print more information

  -?, --help                 Give this help list
      --usage                Give a short usage message
  -V, --version              Print program version

For bug reporting instructions, please see:
<https://www.gnu.org/software/libc/bugs.html>.
";

/// argp `--usage`: compact, `-a`/`-m` are OPTION_NO_USAGE.
const USAGE_TEXT: &str = "\
Usage: locale [-ckv?V] [--category-name] [--keyword-name] [--verbose] [--help]
            [--usage] [--version] NAME
  or:  locale [OPTION...] [-a|-m]
";

/// `print_version` of glibc 2.43 (`PKGVERSION` "(GNU libc) ").
const VERSION_TEXT: &str = "\
locale (GNU libc) 2.43
Copyright (C) 2026 Free Software Foundation, Inc.
This is free software; see the source for copying conditions.  There is NO
warranty; not even for MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
Written by Ulrich Drepper.
";

/// argp's exit status for an option error (`argp_err_exit_status`).
const EX_USAGE: u32 = 64;

const CATEGORIES: &[&str] = &[
    "LC_CTYPE",
    "LC_NUMERIC",
    "LC_TIME",
    "LC_COLLATE",
    "LC_MONETARY",
    "LC_MESSAGES",
    "LC_PAPER",
    "LC_NAME",
    "LC_ADDRESS",
    "LC_TELEPHONE",
    "LC_MEASUREMENT",
    "LC_IDENTIFICATION",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    String,
    StringArray,
    StringList,
    Byte,
    ByteArray,
    Word,
    WordArray,
}

struct CategoryItem {
    name: &'static str,
    kind: ItemKind,
}

struct ItemValue {
    kind: ItemKind,
    text: String,
    elements: Vec<String>,
}

#[rustfmt::skip]
const COLLATE_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "collate-nrules", kind: ItemKind::Word },
    CategoryItem { name: "collate-rulesets", kind: ItemKind::String },
    CategoryItem { name: "collate-symb-hash-sizemb", kind: ItemKind::Word },
    CategoryItem { name: "collate-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const CTYPE_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "ctype-class-names", kind: ItemKind::StringList },
    CategoryItem { name: "ctype-map-names", kind: ItemKind::StringList },
    CategoryItem { name: "ctype-width", kind: ItemKind::ByteArray },
    CategoryItem { name: "ctype-mb-cur-max", kind: ItemKind::Word },
    CategoryItem { name: "charmap", kind: ItemKind::String },
    CategoryItem { name: "ctype-class-offset", kind: ItemKind::Word },
    CategoryItem { name: "ctype-map-offset", kind: ItemKind::Word },
    CategoryItem { name: "ctype-indigits_mb-len", kind: ItemKind::Word },
    CategoryItem { name: "ctype-indigits0_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits1_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits2_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits3_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits4_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits5_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits6_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits7_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits8_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits9_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-indigits_wc-len", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit0_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit1_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit2_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit3_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit4_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit5_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit6_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit7_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit8_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit9_mb", kind: ItemKind::String },
    CategoryItem { name: "ctype-outdigit0_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit1_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit2_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit3_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit4_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit5_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit6_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit7_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit8_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-outdigit9_wc", kind: ItemKind::Word },
    CategoryItem { name: "ctype-translit-tab-size", kind: ItemKind::Word },
    CategoryItem { name: "ctype-translit-default-missing-len", kind: ItemKind::Word },
    CategoryItem { name: "ctype-translit-ignore-len", kind: ItemKind::Word },
    CategoryItem { name: "ctype-translit-ignore", kind: ItemKind::String },
    CategoryItem { name: "map-to-nonascii", kind: ItemKind::Word },
    CategoryItem { name: "nonascii-case", kind: ItemKind::Word },
];

#[rustfmt::skip]
const NUMERIC_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "decimal_point", kind: ItemKind::String },
    CategoryItem { name: "thousands_sep", kind: ItemKind::String },
    CategoryItem { name: "grouping", kind: ItemKind::ByteArray },
    CategoryItem { name: "numeric-decimal-point-wc", kind: ItemKind::Word },
    CategoryItem { name: "numeric-thousands-sep-wc", kind: ItemKind::Word },
    CategoryItem { name: "numeric-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const TIME_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "abday", kind: ItemKind::StringArray },
    CategoryItem { name: "day", kind: ItemKind::StringArray },
    CategoryItem { name: "abmon", kind: ItemKind::StringArray },
    CategoryItem { name: "mon", kind: ItemKind::StringArray },
    CategoryItem { name: "am_pm", kind: ItemKind::StringArray },
    CategoryItem { name: "d_t_fmt", kind: ItemKind::String },
    CategoryItem { name: "d_fmt", kind: ItemKind::String },
    CategoryItem { name: "t_fmt", kind: ItemKind::String },
    CategoryItem { name: "t_fmt_ampm", kind: ItemKind::String },
    CategoryItem { name: "era", kind: ItemKind::StringList },
    CategoryItem { name: "era_year", kind: ItemKind::String },
    CategoryItem { name: "era_d_fmt", kind: ItemKind::String },
    CategoryItem { name: "alt_digits", kind: ItemKind::StringList },
    CategoryItem { name: "era_d_t_fmt", kind: ItemKind::String },
    CategoryItem { name: "era_t_fmt", kind: ItemKind::String },
    CategoryItem { name: "time-era-num-entries", kind: ItemKind::Word },
    CategoryItem { name: "time-era-entries", kind: ItemKind::String },
    CategoryItem { name: "week-ndays", kind: ItemKind::Word },
    CategoryItem { name: "week-1stday", kind: ItemKind::Word },
    CategoryItem { name: "week-1stweek", kind: ItemKind::Word },
    CategoryItem { name: "first_weekday", kind: ItemKind::Word },
    CategoryItem { name: "first_workday", kind: ItemKind::Word },
    CategoryItem { name: "cal_direction", kind: ItemKind::Word },
    CategoryItem { name: "timezone", kind: ItemKind::String },
    CategoryItem { name: "date_fmt", kind: ItemKind::String },
    CategoryItem { name: "time-codeset", kind: ItemKind::String },
    CategoryItem { name: "alt_mon", kind: ItemKind::StringArray },
    CategoryItem { name: "ab_alt_mon", kind: ItemKind::StringArray },
];

#[rustfmt::skip]
const MONETARY_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "int_curr_symbol", kind: ItemKind::String },
    CategoryItem { name: "currency_symbol", kind: ItemKind::String },
    CategoryItem { name: "mon_decimal_point", kind: ItemKind::String },
    CategoryItem { name: "mon_thousands_sep", kind: ItemKind::String },
    CategoryItem { name: "mon_grouping", kind: ItemKind::ByteArray },
    CategoryItem { name: "positive_sign", kind: ItemKind::String },
    CategoryItem { name: "negative_sign", kind: ItemKind::String },
    CategoryItem { name: "int_frac_digits", kind: ItemKind::Byte },
    CategoryItem { name: "frac_digits", kind: ItemKind::Byte },
    CategoryItem { name: "p_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "p_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "n_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "n_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "p_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "n_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "crncystr", kind: ItemKind::String },
    CategoryItem { name: "int_p_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "int_p_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "int_n_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "int_n_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "int_p_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "int_n_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_curr_symbol", kind: ItemKind::String },
    CategoryItem { name: "duo_currency_symbol", kind: ItemKind::String },
    CategoryItem { name: "duo_int_frac_digits", kind: ItemKind::Byte },
    CategoryItem { name: "duo_frac_digits", kind: ItemKind::Byte },
    CategoryItem { name: "duo_p_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "duo_p_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "duo_n_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "duo_n_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_p_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_p_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_n_cs_precedes", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_n_sep_by_space", kind: ItemKind::Byte },
    CategoryItem { name: "duo_p_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "duo_n_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_p_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "duo_int_n_sign_posn", kind: ItemKind::Byte },
    CategoryItem { name: "uno_valid_from", kind: ItemKind::Word },
    CategoryItem { name: "uno_valid_to", kind: ItemKind::Word },
    CategoryItem { name: "duo_valid_from", kind: ItemKind::Word },
    CategoryItem { name: "duo_valid_to", kind: ItemKind::Word },
    CategoryItem { name: "conversion_rate", kind: ItemKind::WordArray },
    CategoryItem { name: "monetary-decimal-point-wc", kind: ItemKind::Word },
    CategoryItem { name: "monetary-thousands-sep-wc", kind: ItemKind::Word },
    CategoryItem { name: "monetary-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const MESSAGES_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "yesexpr", kind: ItemKind::String },
    CategoryItem { name: "noexpr", kind: ItemKind::String },
    CategoryItem { name: "yesstr", kind: ItemKind::String },
    CategoryItem { name: "nostr", kind: ItemKind::String },
    CategoryItem { name: "messages-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const PAPER_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "height", kind: ItemKind::Word },
    CategoryItem { name: "width", kind: ItemKind::Word },
    CategoryItem { name: "paper-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const NAME_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "name_fmt", kind: ItemKind::String },
    CategoryItem { name: "name_gen", kind: ItemKind::String },
    CategoryItem { name: "name_mr", kind: ItemKind::String },
    CategoryItem { name: "name_mrs", kind: ItemKind::String },
    CategoryItem { name: "name_miss", kind: ItemKind::String },
    CategoryItem { name: "name_ms", kind: ItemKind::String },
    CategoryItem { name: "name-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const ADDRESS_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "postal_fmt", kind: ItemKind::String },
    CategoryItem { name: "country_name", kind: ItemKind::String },
    CategoryItem { name: "country_post", kind: ItemKind::String },
    CategoryItem { name: "country_ab2", kind: ItemKind::String },
    CategoryItem { name: "country_ab3", kind: ItemKind::String },
    CategoryItem { name: "country_car", kind: ItemKind::String },
    CategoryItem { name: "country_num", kind: ItemKind::Word },
    CategoryItem { name: "country_isbn", kind: ItemKind::String },
    CategoryItem { name: "lang_name", kind: ItemKind::String },
    CategoryItem { name: "lang_ab", kind: ItemKind::String },
    CategoryItem { name: "lang_term", kind: ItemKind::String },
    CategoryItem { name: "lang_lib", kind: ItemKind::String },
    CategoryItem { name: "address-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const TELEPHONE_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "tel_int_fmt", kind: ItemKind::String },
    CategoryItem { name: "tel_dom_fmt", kind: ItemKind::String },
    CategoryItem { name: "int_select", kind: ItemKind::String },
    CategoryItem { name: "int_prefix", kind: ItemKind::String },
    CategoryItem { name: "telephone-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const MEASUREMENT_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "measurement", kind: ItemKind::Byte },
    CategoryItem { name: "measurement-codeset", kind: ItemKind::String },
];

#[rustfmt::skip]
const IDENTIFICATION_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "title", kind: ItemKind::String },
    CategoryItem { name: "source", kind: ItemKind::String },
    CategoryItem { name: "address", kind: ItemKind::String },
    CategoryItem { name: "contact", kind: ItemKind::String },
    CategoryItem { name: "email", kind: ItemKind::String },
    CategoryItem { name: "tel", kind: ItemKind::String },
    CategoryItem { name: "fax", kind: ItemKind::String },
    CategoryItem { name: "language", kind: ItemKind::String },
    CategoryItem { name: "territory", kind: ItemKind::String },
    CategoryItem { name: "audience", kind: ItemKind::String },
    CategoryItem { name: "application", kind: ItemKind::String },
    CategoryItem { name: "abbreviation", kind: ItemKind::String },
    CategoryItem { name: "revision", kind: ItemKind::String },
    CategoryItem { name: "date", kind: ItemKind::String },
    CategoryItem { name: "category", kind: ItemKind::StringArray },
    CategoryItem { name: "identification-codeset", kind: ItemKind::String },
];

/// glibc's wide-string items (categories.def `wstring`, `wstringarray`,
/// `wstringlist`), probed from the glibc 2.39 binary: valid names whose
/// `print_item` writes nothing at all.
const WIDE_ITEMS: &[(&str, &str)] = &[
    ("LC_COLLATE", "collate-tablemb"),
    ("LC_COLLATE", "collate-weightmb"),
    ("LC_COLLATE", "collate-extramb"),
    ("LC_COLLATE", "collate-indirectmb"),
    ("LC_COLLATE", "collate-tablewc"),
    ("LC_COLLATE", "collate-weightwc"),
    ("LC_COLLATE", "collate-extrawc"),
    ("LC_COLLATE", "collate-indirectwc"),
    ("LC_COLLATE", "collate-symb-tablemb"),
    ("LC_COLLATE", "collate-symb-extramb"),
    ("LC_COLLATE", "collate-collseqmb"),
    ("LC_COLLATE", "collate-collseqwc"),
    ("LC_CTYPE", "ctype-class"),
    ("LC_CTYPE", "ctype-toupper"),
    ("LC_CTYPE", "ctype-tolower"),
    ("LC_CTYPE", "ctype-class32"),
    ("LC_CTYPE", "ctype-toupper32"),
    ("LC_CTYPE", "ctype-tolower32"),
    ("LC_CTYPE", "ctype-indigits0_wc"),
    ("LC_CTYPE", "ctype-indigits1_wc"),
    ("LC_CTYPE", "ctype-indigits2_wc"),
    ("LC_CTYPE", "ctype-indigits3_wc"),
    ("LC_CTYPE", "ctype-indigits4_wc"),
    ("LC_CTYPE", "ctype-indigits5_wc"),
    ("LC_CTYPE", "ctype-indigits6_wc"),
    ("LC_CTYPE", "ctype-indigits7_wc"),
    ("LC_CTYPE", "ctype-indigits8_wc"),
    ("LC_CTYPE", "ctype-indigits9_wc"),
    ("LC_CTYPE", "ctype-translit-from-idx"),
    ("LC_CTYPE", "ctype-translit-from-tbl"),
    ("LC_CTYPE", "ctype-translit-to-idx"),
    ("LC_CTYPE", "ctype-translit-to-tbl"),
    ("LC_CTYPE", "ctype-translit-default-missing"),
    ("LC_TIME", "wide-abday"),
    ("LC_TIME", "wide-day"),
    ("LC_TIME", "wide-abmon"),
    ("LC_TIME", "wide-mon"),
    ("LC_TIME", "wide-am_pm"),
    ("LC_TIME", "wide-d_t_fmt"),
    ("LC_TIME", "wide-d_fmt"),
    ("LC_TIME", "wide-t_fmt"),
    ("LC_TIME", "wide-t_fmt_ampm"),
    ("LC_TIME", "wide-era_year"),
    ("LC_TIME", "wide-era_d_fmt"),
    ("LC_TIME", "wide-alt_digits"),
    ("LC_TIME", "wide-era_d_t_fmt"),
    ("LC_TIME", "wide-era_t_fmt"),
    ("LC_TIME", "wide-date_fmt"),
    ("LC_TIME", "wide-alt_mon"),
    ("LC_TIME", "wide-ab_alt_mon"),
];

fn category_items(category: &str) -> &'static [CategoryItem] {
    match category {
        "LC_CTYPE" => CTYPE_ITEMS,
        "LC_NUMERIC" => NUMERIC_ITEMS,
        "LC_TIME" => TIME_ITEMS,
        "LC_COLLATE" => COLLATE_ITEMS,
        "LC_MONETARY" => MONETARY_ITEMS,
        "LC_MESSAGES" => MESSAGES_ITEMS,
        "LC_PAPER" => PAPER_ITEMS,
        "LC_NAME" => NAME_ITEMS,
        "LC_ADDRESS" => ADDRESS_ITEMS,
        "LC_TELEPHONE" => TELEPHONE_ITEMS,
        "LC_MEASUREMENT" => MEASUREMENT_ITEMS,
        "LC_IDENTIFICATION" => IDENTIFICATION_ITEMS,
        _ => &[],
    }
}

fn item_category(item_name: &str) -> Option<&'static str> {
    CATEGORIES
        .iter()
        .copied()
        .find(|&cat| category_items(cat).iter().any(|i| i.name == item_name))
}

/// LC_IDENTIFICATION strings of one record.
struct Identification {
    title: &'static str,
    source: &'static str,
    address: &'static str,
    contact: &'static str,
    email: &'static str,
    tel: &'static str,
    fax: &'static str,
    territory: &'static str,
    revision: &'static str,
    date: &'static str,
    /// `category[0]`; glibc prints `category` as `[0];<codeset>;;;...`.
    category: &'static str,
}

/// glibc's built-in C locale (the ISO/IEC 14652 FDCC-set record), which
/// the NLS-backed records also report: Win32 has no identification data.
const FDCC_IDENTIFICATION: Identification = Identification {
    title: "ISO/IEC 14652 i18n FDCC-set",
    source: "ISO/IEC JTC1/SC22/WG20 - internationalization",
    address: "C/o Keld Simonsen, Skt. Jorgens Alle 8, DK-1615 Kobenhavn V",
    contact: "Keld Simonsen",
    email: "keld@dkuug.dk",
    tel: "+45 3122-6543",
    fax: "+45 3325-6543",
    territory: "ISO",
    revision: "1.0",
    date: "1997-12-20",
    category: "i18n:1999",
};

/// glibc's C.UTF-8 (`localedata/locales/C`).
const C_UTF8_IDENTIFICATION: Identification = Identification {
    title: "C locale",
    source: "",
    address: "",
    contact: "",
    email: "bug-glibc-locales@gnu.org",
    tel: "",
    fax: "",
    territory: "",
    revision: "2.1",
    date: "2022-01-30",
    category: "i18n:2012",
};

struct LocaleValues {
    is_c: bool,
    charmap: String,
    max_char_size: u32,
    utf8: bool,
    decimal_point: String,
    thousands_sep: String,
    grouping_text: String,
    int_curr_symbol: String,
    currency_symbol: String,
    mon_decimal_point: String,
    mon_thousands_sep: String,
    mon_grouping_text: String,
    positive_sign: String,
    negative_sign: String,
    int_frac_digits: i32,
    frac_digits: i32,
    p_cs_precedes: i32,
    p_sep_by_space: i32,
    n_cs_precedes: i32,
    n_sep_by_space: i32,
    p_sign_posn: i32,
    n_sign_posn: i32,
    day: [&'static str; 7],
    abday: [&'static str; 7],
    mon: [&'static str; 12],
    abmon: [&'static str; 12],
    am_pm: String,
    d_fmt: String,
    t_fmt: String,
    d_t_fmt: String,
    t_fmt_ampm: String,
    date_fmt: String,
    first_weekday: i32,
    first_workday: i32,
    week_1stweek: i32,
    yesexpr: String,
    noexpr: String,
    yesstr: String,
    nostr: String,
    measurement: i32,
}

impl LocaleValues {
    /// glibc's C.UTF-8: the C values plus the UTF-8 codeset.
    fn is_c_utf8(&self) -> bool {
        self.is_c && self.utf8
    }
}

/// The C (`utf8 == false`) or C.UTF-8 record. glibc's UTF-8 charmap
/// declares `<mb_cur_max> 6`.
fn c_locale(utf8: bool) -> LocaleValues {
    LocaleValues {
        is_c: true,
        charmap: if utf8 { "UTF-8" } else { "ANSI_X3.4-1968" }.to_string(),
        max_char_size: if utf8 { 6 } else { 1 },
        utf8,
        decimal_point: ".".to_string(),
        thousands_sep: String::new(),
        grouping_text: "-1".to_string(),
        int_curr_symbol: String::new(),
        currency_symbol: String::new(),
        mon_decimal_point: String::new(),
        mon_thousands_sep: String::new(),
        mon_grouping_text: "-1".to_string(),
        positive_sign: String::new(),
        negative_sign: String::new(),
        int_frac_digits: -1,
        frac_digits: -1,
        p_cs_precedes: -1,
        p_sep_by_space: -1,
        n_cs_precedes: -1,
        n_sep_by_space: -1,
        p_sign_posn: -1,
        n_sign_posn: -1,
        day: [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ],
        abday: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
        mon: [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ],
        abmon: [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ],
        am_pm: "AM;PM".to_string(),
        d_fmt: "%m/%d/%y".to_string(),
        t_fmt: "%H:%M:%S".to_string(),
        d_t_fmt: "%a %b %e %H:%M:%S %Y".to_string(),
        t_fmt_ampm: "%I:%M:%S %p".to_string(),
        date_fmt: "%a %b %e %H:%M:%S %Z %Y".to_string(),
        first_weekday: 1,
        first_workday: 2,
        week_1stweek: 4,
        yesexpr: "^[yY]".to_string(),
        noexpr: "^[nN]".to_string(),
        yesstr: String::new(),
        nostr: String::new(),
        measurement: 1,
    }
}

fn env_var(ctx: &Ctx, name: &str) -> String {
    ctx.env
        .get(name)
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(windows)]
mod win_nls {
    use super::BTreeSet;
    use core::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
        fn EnumSystemLocalesEx(
            lp_locale_enum_proc_ex: extern "system" fn(*mut u16, u32, isize) -> i32,
            dw_flags: u32,
            lparam: isize,
            lp_reserved: *const c_void,
        ) -> i32;
        fn GetLocaleInfoEx(name: *const u16, lc_type: u32, data: *mut u16, cch: i32) -> i32;
        fn GetModuleHandleW(module_name: *const u16) -> *mut c_void;
        fn GetModuleFileNameW(module: *mut c_void, file_name: *mut u16, size: u32) -> u32;
    }

    const LOCALE_SENGLISHLANGUAGENAME: u32 = 0x0000_1001;
    const LOCALE_SENGLISHCOUNTRYNAME: u32 = 0x0000_1002;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn host_locale_name() -> String {
        let mut buf = [0u16; 85];
        // SAFETY: `buf` holds `buf.len()` writable UTF-16 units.
        let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 1 {
            return String::new();
        }
        let s = String::from_utf16_lossy(&buf[..(n as usize - 1)]);
        s.replace('-', "_")
    }

    extern "system" fn collect_locale(name: *mut u16, _flags: u32, param: isize) -> i32 {
        if !name.is_null() && param != 0 {
            // SAFETY: NLS hands a NUL-terminated name; `param` is the
            // `Vec<String>` `enumerate` passed in for this call.
            unsafe {
                let mut len = 0usize;
                while *name.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts(name, len);
                let names = &mut *(param as *mut Vec<String>);
                names.push(String::from_utf16_lossy(slice));
            }
        }
        1
    }

    /// Every NLS locale name (`LOCALE_ALL`), in enumeration order.
    fn enumerate() -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        // SAFETY: the callback only runs during this call and receives a
        // pointer to `names`, which outlives it.
        unsafe {
            EnumSystemLocalesEx(
                collect_locale,
                0,
                &mut names as *mut Vec<String> as isize,
                core::ptr::null(),
            );
        }
        names
    }

    /// `locale -a`: C, C.utf8, POSIX and every NLS locale (alternate sort
    /// orders excluded) in POSIX spelling with the `.utf8` codeset.
    pub fn available_locales() -> Vec<String> {
        let mut set = BTreeSet::new();
        set.insert("C".to_string());
        set.insert("C.utf8".to_string());
        set.insert("POSIX".to_string());
        for name in enumerate() {
            if !name.is_empty() && !name.contains('_') {
                set.insert(format!("{}.utf8", name.replace('-', "_")));
            }
        }
        set.into_iter().collect()
    }

    /// The NLS inventory as lower-case BCP-47 names (`en-us`): the names
    /// `setlocale` can load. `IsValidLocaleName` cannot answer that, since
    /// Windows 10 accepts any well-formed tag ("Unknown Language (zz)").
    pub fn nls_locale_names() -> BTreeSet<String> {
        enumerate()
            .into_iter()
            .filter(|n| !n.is_empty())
            .map(|n| n.to_ascii_lowercase())
            .collect()
    }

    fn locale_info(name: &str, lc_type: u32) -> String {
        let name = wide(name);
        let mut buf = [0u16; 256];
        // SAFETY: `name` is NUL-terminated and `buf` holds `buf.len()`
        // writable UTF-16 units.
        let n =
            unsafe { GetLocaleInfoEx(name.as_ptr(), lc_type, buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 1 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..(n as usize - 1)])
    }

    /// English language and territory names of an NLS locale (`en-US` ->
    /// `English`, `United States`).
    pub fn english_names(name: &str) -> (String, String) {
        (
            locale_info(name, LOCALE_SENGLISHLANGUAGENAME),
            locale_info(name, LOCALE_SENGLISHCOUNTRYNAME),
        )
    }

    /// The module holding the NLS data, as Cygwin's `locale -v` reports it.
    pub fn nls_archive() -> String {
        let module = wide("kernel32.dll");
        let mut buf = [0u16; 1024];
        // SAFETY: `module` is NUL-terminated; `buf` holds `buf.len()`
        // writable UTF-16 units.
        let n = unsafe {
            let handle = GetModuleHandleW(module.as_ptr());
            if handle.is_null() {
                0
            } else {
                GetModuleFileNameW(handle, buf.as_mut_ptr(), buf.len() as u32)
            }
        };
        if n == 0 {
            return "kernel32.dll".to_string();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }

    pub fn available_charmaps() -> Vec<String> {
        let mut set = BTreeSet::new();
        set.insert("ANSI_X3.4-1968".to_string());
        set.insert("CP1252".to_string());
        set.insert("UTF-8".to_string());
        set.into_iter().collect()
    }
}

#[cfg(not(windows))]
mod win_nls {
    use super::BTreeSet;

    pub fn host_locale_name() -> String {
        String::new()
    }
    pub fn available_locales() -> Vec<String> {
        vec!["C".to_string(), "C.utf8".to_string(), "POSIX".to_string()]
    }
    pub fn nls_locale_names() -> BTreeSet<String> {
        BTreeSet::new()
    }
    pub fn english_names(_name: &str) -> (String, String) {
        (String::new(), String::new())
    }
    pub fn nls_archive() -> String {
        "kernel32.dll".to_string()
    }
    pub fn available_charmaps() -> Vec<String> {
        vec!["ANSI_X3.4-1968".to_string(), "UTF-8".to_string()]
    }
}

/// The locale the value model answers a category from: the environment
/// (LC_ALL > LC_<category> > LANG), else the Windows user default — the
/// "Windows-native default" of the value layer — else C.
fn name_for_category(ctx: &Ctx, category: &str) -> String {
    let name = env_locale_name(ctx, category);
    if !name.is_empty() {
        return name;
    }
    let host = win_nls::host_locale_name();
    if !host.is_empty() {
        return host;
    }
    "C".to_string()
}

fn values_for_category(ctx: &Ctx, category: &str) -> LocaleValues {
    let name = name_for_category(ctx, category);
    let lower = name.to_ascii_lowercase();
    let is_utf8 = lower.contains("utf-8") || lower.contains("utf8");
    let base = name
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .replace('-', "_");
    let mut vals = c_locale(is_utf8);
    // NLS-projected records keep the Win32 codeset width (design doc §7);
    // only the synthetic C.UTF-8 reports glibc's charmap value.
    let nls_max_char_size = if is_utf8 { 4 } else { 1 };
    if base.eq_ignore_ascii_case("en_US") {
        vals.is_c = false;
        vals.max_char_size = nls_max_char_size;
        vals.decimal_point = ".".to_string();
        vals.thousands_sep = ",".to_string();
        vals.grouping_text = "3".to_string();
        vals.int_curr_symbol = "USD ".to_string();
        vals.currency_symbol = "$".to_string();
        vals.mon_decimal_point = ".".to_string();
        vals.mon_thousands_sep = ",".to_string();
        vals.mon_grouping_text = "3".to_string();
        vals.negative_sign = "-".to_string();
        vals.int_frac_digits = 2;
        vals.frac_digits = 2;
        vals.p_cs_precedes = 1;
        vals.p_sep_by_space = 0;
        vals.n_cs_precedes = 1;
        vals.n_sep_by_space = 0;
        vals.p_sign_posn = 1;
        vals.n_sign_posn = 1;
        vals.d_fmt = "%m/%d/%Y".to_string();
        vals.t_fmt = "%I:%M:%S %p".to_string();
        vals.d_t_fmt = "%m/%d/%Y %I:%M:%S %p".to_string();
        vals.t_fmt_ampm = "%I:%M:%S %p".to_string();
        vals.date_fmt = "%m/%d/%Y %I:%M:%S %p %Z".to_string();
        vals.measurement = 2;
    } else if !base.is_empty()
        && !base.eq_ignore_ascii_case("C")
        && !base.eq_ignore_ascii_case("POSIX")
    {
        vals.is_c = false;
        vals.max_char_size = nls_max_char_size;
        if base.ends_with("_US") || base.ends_with("_LR") || base.ends_with("_MM") {
            vals.measurement = 2;
        }
    }
    vals
}

fn first_code_point(s: &str) -> u32 {
    s.chars().next().map(|c| c as u32).unwrap_or(0)
}

fn item_value(item: &str, values: &LocaleValues) -> ItemValue {
    let charmap = &values.charmap;
    let ascii_ctype = values.is_c && !values.utf8;
    let ident = if values.is_c_utf8() {
        &C_UTF8_IDENTIFICATION
    } else {
        &FDCC_IDENTIFICATION
    };
    let make_s = |t: String| ItemValue {
        kind: ItemKind::String,
        text: t,
        elements: Vec::new(),
    };
    let make_a = |t: String| ItemValue {
        kind: ItemKind::StringArray,
        text: t,
        elements: Vec::new(),
    };
    let make_l = |els: Vec<String>| ItemValue {
        kind: ItemKind::StringList,
        text: els.join(";"),
        elements: els,
    };
    let make_n = |n: i64, k: ItemKind| ItemValue {
        kind: k,
        text: n.to_string(),
        elements: Vec::new(),
    };
    let make_na = |t: String, k: ItemKind| ItemValue {
        kind: k,
        text: t,
        elements: Vec::new(),
    };

    if let Some(rest) = item
        .strip_prefix("ctype-indigits")
        .and_then(|r| r.strip_suffix("_mb"))
    {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return make_s(rest.to_string());
        }
    }
    if let Some(rest) = item
        .strip_prefix("ctype-outdigit")
        .and_then(|r| r.strip_suffix("_mb"))
    {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return make_s(rest.to_string());
        }
    }
    if let Some(rest) = item
        .strip_prefix("ctype-outdigit")
        .and_then(|r| r.strip_suffix("_wc"))
    {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return make_n(48 + i64::from(rest.as_bytes()[0] - b'0'), ItemKind::Word);
        }
    }

    match item {
        "collate-nrules" | "collate-symb-hash-sizemb" => make_n(0, ItemKind::Word),
        "collate-rulesets" => make_s(String::new()),
        "collate-codeset" => make_s(charmap.clone()),

        "ctype-class-names" => {
            let mut cls = vec![
                "upper", "lower", "alpha", "digit", "xdigit", "space", "print", "graph", "blank",
                "cntrl", "punct", "alnum",
            ]
            .into_iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
            if !ascii_ctype {
                cls.push("combining".to_string());
                cls.push("combining_level3".to_string());
            }
            make_l(cls)
        }
        "ctype-map-names" => {
            let mut maps = vec!["toupper".to_string(), "tolower".to_string()];
            if !ascii_ctype {
                maps.push("totitle".to_string());
            }
            make_l(maps)
        }
        "ctype-width" => make_na(
            if ascii_ctype { "7" } else { "16" }.to_string(),
            ItemKind::ByteArray,
        ),
        "ctype-mb-cur-max" => make_n(i64::from(values.max_char_size), ItemKind::Word),
        "charmap" => make_s(charmap.clone()),
        "ctype-class-offset" => make_n(72, ItemKind::Word),
        "ctype-map-offset" => make_n(if ascii_ctype { 84 } else { 86 }, ItemKind::Word),
        "ctype-indigits_mb-len"
        | "ctype-indigits_wc-len"
        | "ctype-translit-default-missing-len" => make_n(1, ItemKind::Word),
        // glibc 2.43's C.UTF-8 transliteration table (2.39 had 6398); the
        // NLS-projected UTF-8 records keep the 2.39 figure.
        "ctype-translit-tab-size" => make_n(
            if ascii_ctype {
                1659
            } else if values.is_c {
                6527
            } else {
                6398
            },
            ItemKind::Word,
        ),
        "ctype-translit-ignore-len" | "map-to-nonascii" | "nonascii-case" => {
            make_n(0, ItemKind::Word)
        }
        "ctype-translit-ignore" => make_s(String::new()),

        "decimal_point" => make_s(values.decimal_point.clone()),
        "thousands_sep" => make_s(values.thousands_sep.clone()),
        "grouping" => make_na(values.grouping_text.clone(), ItemKind::ByteArray),
        "numeric-decimal-point-wc" => make_n(
            i64::from(first_code_point(&values.decimal_point)),
            ItemKind::Word,
        ),
        "numeric-thousands-sep-wc" => make_n(
            i64::from(first_code_point(&values.thousands_sep)),
            ItemKind::Word,
        ),
        "numeric-codeset" => make_s(charmap.clone()),

        "int_curr_symbol" | "duo_int_curr_symbol" => make_s(values.int_curr_symbol.clone()),
        "currency_symbol" | "duo_currency_symbol" => make_s(values.currency_symbol.clone()),
        "mon_decimal_point" => make_s(values.mon_decimal_point.clone()),
        "mon_thousands_sep" => make_s(values.mon_thousands_sep.clone()),
        "mon_grouping" => make_na(values.mon_grouping_text.clone(), ItemKind::ByteArray),
        "positive_sign" => make_s(values.positive_sign.clone()),
        "negative_sign" => make_s(values.negative_sign.clone()),
        "int_frac_digits" | "duo_int_frac_digits" => {
            make_n(i64::from(values.int_frac_digits), ItemKind::Byte)
        }
        "frac_digits" | "duo_frac_digits" => make_n(i64::from(values.frac_digits), ItemKind::Byte),
        "p_cs_precedes" | "duo_p_cs_precedes" => {
            make_n(i64::from(values.p_cs_precedes), ItemKind::Byte)
        }
        "p_sep_by_space" | "duo_p_sep_by_space" => {
            make_n(i64::from(values.p_sep_by_space), ItemKind::Byte)
        }
        "n_cs_precedes" | "duo_n_cs_precedes" => {
            make_n(i64::from(values.n_cs_precedes), ItemKind::Byte)
        }
        "n_sep_by_space" | "duo_n_sep_by_space" => {
            make_n(i64::from(values.n_sep_by_space), ItemKind::Byte)
        }
        "p_sign_posn" | "duo_p_sign_posn" => make_n(i64::from(values.p_sign_posn), ItemKind::Byte),
        "n_sign_posn" | "duo_n_sign_posn" => make_n(i64::from(values.n_sign_posn), ItemKind::Byte),
        "crncystr" => {
            let pfx = if values.p_cs_precedes == 0 { "+" } else { "-" };
            make_s(format!("{pfx}{}", values.currency_symbol))
        }
        "int_p_cs_precedes"
        | "int_p_sep_by_space"
        | "int_n_cs_precedes"
        | "int_n_sep_by_space"
        | "int_p_sign_posn"
        | "int_n_sign_posn"
        | "duo_int_p_cs_precedes"
        | "duo_int_p_sep_by_space"
        | "duo_int_n_cs_precedes"
        | "duo_int_n_sep_by_space"
        | "duo_int_p_sign_posn"
        | "duo_int_n_sign_posn" => make_n(-1, ItemKind::Byte),
        "uno_valid_from" | "duo_valid_from" => make_n(10101, ItemKind::Word),
        "uno_valid_to" | "duo_valid_to" => make_n(99991231, ItemKind::Word),
        "conversion_rate" => make_na("1;1".to_string(), ItemKind::WordArray),
        "monetary-decimal-point-wc" => make_n(
            i64::from(first_code_point(&values.mon_decimal_point)),
            ItemKind::Word,
        ),
        "monetary-thousands-sep-wc" => make_n(
            i64::from(first_code_point(&values.mon_thousands_sep)),
            ItemKind::Word,
        ),
        "monetary-codeset" => make_s(charmap.clone()),

        "abday" => make_a(values.abday.join(";")),
        "day" => make_a(values.day.join(";")),
        "abmon" | "ab_alt_mon" => make_a(values.abmon.join(";")),
        "mon" | "alt_mon" => make_a(values.mon.join(";")),
        "am_pm" => make_a(values.am_pm.clone()),
        "d_t_fmt" => make_s(values.d_t_fmt.clone()),
        "d_fmt" => make_s(values.d_fmt.clone()),
        "t_fmt" => make_s(values.t_fmt.clone()),
        "t_fmt_ampm" => make_s(values.t_fmt_ampm.clone()),
        "era" | "alt_digits" => make_l(Vec::new()),
        "era_year" | "era_d_fmt" | "era_d_t_fmt" | "era_t_fmt" | "timezone" => {
            make_s(String::new())
        }
        // glibc's C.UTF-8 reports "S" here; the C locale has no era data.
        "time-era-entries" => make_s(if values.is_c_utf8() { "S" } else { "" }.to_string()),
        "time-era-num-entries" => make_n(0, ItemKind::Word),
        "week-ndays" => make_n(7, ItemKind::Word),
        "week-1stday" => make_n(19971130, ItemKind::Word),
        "week-1stweek" => make_n(i64::from(values.week_1stweek), ItemKind::Word),
        "first_weekday" => make_n(i64::from(values.first_weekday), ItemKind::Word),
        "first_workday" => make_n(i64::from(values.first_workday), ItemKind::Word),
        "cal_direction" => make_n(1, ItemKind::Word),
        "date_fmt" => make_s(values.date_fmt.clone()),
        "time-codeset" => make_s(charmap.clone()),

        "yesexpr" => make_s(values.yesexpr.clone()),
        "noexpr" => make_s(values.noexpr.clone()),
        "yesstr" => make_s(values.yesstr.clone()),
        "nostr" => make_s(values.nostr.clone()),
        "messages-codeset" => make_s(charmap.clone()),

        "height" => make_n(297, ItemKind::Word),
        "width" => make_n(210, ItemKind::Word),
        "paper-codeset" => make_s(charmap.clone()),

        "name_fmt" => make_s("%p%t%g%t%m%t%f".to_string()),
        "name-codeset" => make_s(charmap.clone()),

        "postal_fmt" => make_s("%a%N%f%N%d%N%b%N%s %h %e %r%N%C-%z %T%N%c%N".to_string()),
        "country_num" => make_n(0, ItemKind::Word),
        "address-codeset" => make_s(charmap.clone()),

        "tel_int_fmt" => make_s("+%c %a %l".to_string()),
        "telephone-codeset" => make_s(charmap.clone()),

        "measurement" => make_n(i64::from(values.measurement), ItemKind::Byte),
        "measurement-codeset" => make_s(charmap.clone()),

        "title" => make_s(ident.title.to_string()),
        "source" => make_s(ident.source.to_string()),
        "address" => make_s(ident.address.to_string()),
        "contact" => make_s(ident.contact.to_string()),
        "email" => make_s(ident.email.to_string()),
        "tel" => make_s(ident.tel.to_string()),
        "fax" => make_s(ident.fax.to_string()),
        "territory" => make_s(ident.territory.to_string()),
        "revision" => make_s(ident.revision.to_string()),
        "date" => make_s(ident.date.to_string()),
        "category" => {
            // print_item walks item_id + 0..13: [0] is the category
            // string, [1] the next item (the codeset), the rest empty.
            let mut cats = vec![ident.category.to_string(), charmap.clone()];
            cats.resize(13, String::new());
            make_a(cats.join(";"))
        }
        "identification-codeset" => make_s(charmap.clone()),

        _ => make_s(String::new()),
    }
}

fn print_item(
    item: &CategoryItem,
    values: &LocaleValues,
    keyword_mode: bool,
    io: &mut Io,
) -> io::Result<()> {
    let val = item_value(item.name, values);
    // The tables carry glibc's categories.def type; the value model must
    // render the same shape.
    debug_assert!(
        item.kind == val.kind,
        "{} renders as another type",
        item.name
    );
    if !keyword_mode {
        return writeln!(io.stdout, "{}", val.text);
    }
    match val.kind {
        ItemKind::String | ItemKind::StringArray => {
            writeln!(io.stdout, "{}=\"{}\"", item.name, val.text)
        }
        ItemKind::StringList => {
            let quoted: Vec<String> = val.elements.iter().map(|e| format!("\"{e}\"")).collect();
            writeln!(io.stdout, "{}={}", item.name, quoted.join(";"))
        }
        ItemKind::Byte | ItemKind::ByteArray | ItemKind::Word | ItemKind::WordArray => {
            writeln!(io.stdout, "{}={}", item.name, val.text)
        }
    }
}

// ---------------------------------------------------------------------------
// setlocale (CATEGORY, "") emulation
// ---------------------------------------------------------------------------

/// The name `setlocale (category, "")` resolves from the environment:
/// LC_ALL, else the category's own variable, else LANG (empty values do
/// not count). Empty means the C locale.
fn env_locale_name(ctx: &Ctx, category: &str) -> String {
    for var in ["LC_ALL", category, "LANG"] {
        let value = env_var(ctx, var);
        if !value.is_empty() {
            return value;
        }
    }
    String::new()
}

/// glibc `_nl_normalize_codeset`: lower-case alphanumerics only.
fn normalize_codeset(codeset: &str) -> String {
    codeset
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Which locale names `setlocale` could load, with the NLS inventory
/// enumerated at most once per run.
struct Loadable {
    nls: OnceCell<BTreeSet<String>>,
}

impl Loadable {
    fn new() -> Self {
        Loadable {
            nls: OnceCell::new(),
        }
    }

    /// `C` and `POSIX` are built in; glibc ships `C.UTF-8` (any spelling
    /// of the codeset, no modifier) and no other C variant; any other name
    /// loads when its language part is an NLS locale (the codeset and
    /// modifier are projections WinuxCmd applies to every NLS locale).
    fn exists(&self, name: &str) -> bool {
        if name == "C" || name == "POSIX" {
            return true;
        }
        let split = name.find(['.', '@']).unwrap_or(name.len());
        let (base, rest) = name.split_at(split);
        if base == "C" || base == "POSIX" {
            return base == "C"
                && rest
                    .strip_prefix('.')
                    .is_some_and(|cs| !cs.contains('@') && normalize_codeset(cs) == "utf8");
        }
        !base.is_empty()
            && self
                .nls
                .get_or_init(win_nls::nls_locale_names)
                .contains(&base.replace('_', "-").to_ascii_lowercase())
    }
}

/// One `setlocale (CATEGORY, "")` of glibc `main`: `categories` are the
/// categories it loads (all twelve for LC_ALL, which fails as a whole).
fn report_unloadable(
    ctx: &Ctx,
    io: &mut Io,
    loadable: &Loadable,
    label: &str,
    categories: &[&str],
) -> io::Result<()> {
    let fails = categories.iter().any(|category| {
        let name = env_locale_name(ctx, category);
        !name.is_empty() && !loadable.exists(&name)
    });
    if fails {
        let msg = tr!(
            ctx,
            "command.locale.error.cannot_set_default",
            "Cannot set {category} to default locale",
            category = label
        );
        writeln!(io.stderr, "locale: {msg}: No such file or directory")?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// argp option parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Opt {
    AllLocales,
    Charmaps,
    CategoryName,
    KeywordName,
    Verbose,
    Help,
    Usage,
    Version,
}

/// The getopt_long table argp builds: locale's options, then argp's
/// `help`/`usage`, then `version` (argp's hidden debugging options are
/// not offered).
const LONG_OPTS: &[(&str, Opt)] = &[
    ("all-locales", Opt::AllLocales),
    ("charmaps", Opt::Charmaps),
    ("category-name", Opt::CategoryName),
    ("keyword-name", Opt::KeywordName),
    ("verbose", Opt::Verbose),
    ("help", Opt::Help),
    ("usage", Opt::Usage),
    ("version", Opt::Version),
];

fn short_opt(c: char) -> Option<Opt> {
    Some(match c {
        'a' => Opt::AllLocales,
        'm' => Opt::Charmaps,
        'c' => Opt::CategoryName,
        'k' => Opt::KeywordName,
        'v' => Opt::Verbose,
        '?' => Opt::Help,
        'V' => Opt::Version,
        _ => return None,
    })
}

/// glibc getopt_long on a `--` token: an exact name, else a unique
/// prefix; every option here has its own value, so two prefix matches are
/// ambiguous. Errors are the getopt diagnostics (without `locale: `).
fn match_long(ctx: &Ctx, token: &str) -> Result<Opt, String> {
    let (name, has_value) = match token.split_once('=') {
        Some((name, _)) => (name, true),
        None => (token, false),
    };
    let resolved = match LONG_OPTS.iter().find(|(long, _)| *long == name) {
        Some(exact) => exact,
        None => {
            let candidates: Vec<&(&str, Opt)> = LONG_OPTS
                .iter()
                .filter(|(long, _)| long.starts_with(name))
                .collect();
            match candidates.as_slice() {
                [] => return Err(argopt::unrecognized_option(ctx, &format!("--{token}"))),
                [only] => *only,
                many => {
                    let list: Vec<String> =
                        many.iter().map(|(long, _)| format!("'--{long}'")).collect();
                    return Err(argopt::ambiguous_option(
                        ctx,
                        &format!("--{token}"),
                        &list.join(" "),
                    ));
                }
            }
        }
    };
    if has_value {
        return Err(argopt::option_no_argument(
            ctx,
            &format!("--{}", resolved.0),
        ));
    }
    Ok(resolved.1)
}

#[derive(Default)]
struct Options {
    all_locales: bool,
    charmaps: bool,
    category_name: bool,
    keyword_name: bool,
    verbose: bool,
    names: Vec<String>,
}

enum Parsed {
    Run(Options),
    Exit(u32),
}

/// argp_parse: options in argv order (permuted past NAME operands unless
/// POSIXLY_CORRECT), `--help`/`--usage`/`--version` print and exit at once,
/// and an option error exits with EX_USAGE after argp's hint.
fn parse_args(args: &[OsString], io: &mut Io, ctx: &Ctx) -> io::Result<Parsed> {
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    let mut opts = Options::default();
    let mut names_only = false;
    for arg in args {
        let arg = arg.to_string_lossy();
        if names_only {
            opts.names.push(arg.into_owned());
            continue;
        }
        if arg == "--" {
            names_only = true;
            continue;
        }
        if arg.len() < 2 || !arg.starts_with('-') {
            opts.names.push(arg.into_owned());
            names_only = posixly_correct;
            continue;
        }
        let parsed: Vec<Result<Opt, String>> = match arg.strip_prefix("--") {
            Some(long) => vec![match_long(ctx, long)],
            None => arg[1..]
                .chars()
                .map(|c| short_opt(c).ok_or_else(|| argopt::invalid_option(ctx, &c.to_string())))
                .collect(),
        };
        for opt in parsed {
            let opt = match opt {
                Ok(opt) => opt,
                Err(msg) => {
                    writeln!(io.stderr, "locale: {msg}")?;
                    let hint = tr!(
                        ctx,
                        "command.locale.try_help",
                        "Try `{prog} --help' or `{prog} --usage' for more information.",
                        prog = "locale"
                    );
                    writeln!(io.stderr, "{hint}")?;
                    return Ok(Parsed::Exit(EX_USAGE));
                }
            };
            match opt {
                Opt::AllLocales => opts.all_locales = true,
                Opt::Charmaps => opts.charmaps = true,
                Opt::CategoryName => opts.category_name = true,
                Opt::KeywordName => opts.keyword_name = true,
                Opt::Verbose => opts.verbose = true,
                Opt::Help => {
                    io.stdout.write_all(HELP.as_bytes())?;
                    return Ok(Parsed::Exit(0));
                }
                Opt::Usage => {
                    io.stdout.write_all(USAGE_TEXT.as_bytes())?;
                    return Ok(Parsed::Exit(0));
                }
                Opt::Version => {
                    io.stdout.write_all(VERSION_TEXT.as_bytes())?;
                    return Ok(Parsed::Exit(0));
                }
            }
        }
    }
    Ok(Parsed::Run(opts))
}

// ---------------------------------------------------------------------------
// Output faces
// ---------------------------------------------------------------------------

/// glibc `print_assignment`: `NAME=VALUE` with VALUE backslash-escaped
/// for the shell — inside double quotes only `"`, `$`, `\` and `` ` ``,
/// unquoted also blanks, newlines and the shell operators `&'();<>|~`.
fn shell_assignment(name: &str, value: &str, dquote: bool) -> String {
    let mut out = format!("{name}=");
    if dquote {
        out.push('"');
    }
    for c in value.chars() {
        let escape = if dquote {
            matches!(c, '"' | '$' | '\\' | '`')
        } else {
            matches!(
                c,
                '\t' | '\n'
                    | ' '
                    | '"'
                    | '$'
                    | '&'
                    | '\''
                    | '('
                    | ')'
                    | ';'
                    | '<'
                    | '>'
                    | '\\'
                    | '`'
                    | '|'
                    | '~'
            )
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
    if dquote {
        out.push('"');
    }
    out
}

/// `show_locale_vars`.
fn show_locale_vars(ctx: &Ctx, io: &mut Io) -> io::Result<()> {
    let lc_all = env_var(ctx, "LC_ALL");
    let lang = env_var(ctx, "LANG");
    writeln!(io.stdout, "{}", shell_assignment("LANG", &lang, false))?;
    for &category in CATEGORIES {
        let own = env_var(ctx, category);
        let line = if !lc_all.is_empty() || own.is_empty() {
            let value = if !lc_all.is_empty() {
                &lc_all
            } else if !lang.is_empty() {
                &lang
            } else {
                "POSIX"
            };
            shell_assignment(category, value, true)
        } else {
            shell_assignment(category, &own, false)
        };
        writeln!(io.stdout, "{line}")?;
    }
    writeln!(io.stdout, "{}", shell_assignment("LC_ALL", &lc_all, false))
}

/// `write_locales`. With `-v` every locale with locale data gets glibc's
/// verbose block (header, 79 dashes, the non-empty identification fields
/// as `%9s | %s`, the codeset), blocks separated by an empty line; the
/// built-in C and POSIX have none and are not listed.
fn write_locales(io: &mut Io, verbose: bool) -> io::Result<()> {
    let locales = win_nls::available_locales();
    if !verbose {
        for locale in &locales {
            writeln!(io.stdout, "{locale}")?;
        }
        return Ok(());
    }
    let dashes = "-".repeat(79);
    let nls_archive = win_nls::nls_archive();
    let mut first = true;
    for locale in &locales {
        let (archive, fields): (String, Vec<(&str, String)>) = match locale.as_str() {
            "C" | "POSIX" => continue,
            "C.utf8" => {
                let id = &C_UTF8_IDENTIFICATION;
                let program = std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| "locale".to_string());
                (
                    program,
                    vec![
                        ("title", id.title.to_string()),
                        ("source", id.source.to_string()),
                        ("address", id.address.to_string()),
                        ("contact", id.contact.to_string()),
                        ("email", id.email.to_string()),
                        ("telephone", id.tel.to_string()),
                        ("fax", id.fax.to_string()),
                        ("territory", id.territory.to_string()),
                        ("revision", id.revision.to_string()),
                        ("date", id.date.to_string()),
                    ],
                )
            }
            _ => {
                let nls_name = locale
                    .strip_suffix(".utf8")
                    .unwrap_or(locale)
                    .replace('_', "-");
                let (language, territory) = win_nls::english_names(&nls_name);
                (
                    nls_archive.clone(),
                    vec![("language", language), ("territory", territory)],
                )
            }
        };
        if !first {
            writeln!(io.stdout)?;
        }
        first = false;
        writeln!(io.stdout, "locale: {locale:<15.15} archive: {archive}")?;
        writeln!(io.stdout, "{dashes}")?;
        for (label, value) in fields {
            if !value.is_empty() {
                writeln!(io.stdout, "{label:>9} | {value}")?;
            }
        }
        writeln!(io.stdout, "  codeset | UTF-8")?;
    }
    Ok(())
}

/// `show_info`: a category dumps its items, an item prints itself (its
/// category first under `-c`), a wide-string item prints nothing. `false`
/// for a name glibc does not know.
fn show_info(name: &str, opts: &Options, io: &mut Io, ctx: &Ctx) -> io::Result<bool> {
    if CATEGORIES.contains(&name) {
        let values = values_for_category(ctx, name);
        if opts.category_name {
            writeln!(io.stdout, "{name}")?;
        }
        for item in category_items(name) {
            print_item(item, &values, opts.keyword_name, io)?;
        }
        return Ok(true);
    }
    if let Some(category) = item_category(name) {
        let values = values_for_category(ctx, category);
        if opts.category_name {
            writeln!(io.stdout, "{category}")?;
        }
        if let Some(item) = category_items(category).iter().find(|i| i.name == name) {
            print_item(item, &values, opts.keyword_name, io)?;
        }
        return Ok(true);
    }
    if let Some((category, _)) = WIDE_ITEMS.iter().find(|(_, item)| *item == name) {
        if opts.category_name {
            writeln!(io.stdout, "{category}")?;
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn locale_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let loadable = Loadable::new();
    // glibc main() sets LC_CTYPE and LC_MESSAGES before argp runs, so these
    // diagnostics precede even --help and option errors.
    report_unloadable(ctx, io, &loadable, "LC_CTYPE", &["LC_CTYPE"])?;
    report_unloadable(ctx, io, &loadable, "LC_MESSAGES", &["LC_MESSAGES"])?;
    let opts = match parse_args(args, io, ctx)? {
        Parsed::Run(opts) => opts,
        Parsed::Exit(rc) => return Ok(rc),
    };

    // -a wins over -m (main() branches on do_all first).
    if opts.all_locales {
        report_unloadable(ctx, io, &loadable, "LC_COLLATE", &["LC_COLLATE"])?;
        write_locales(io, opts.verbose)?;
        return Ok(0);
    }
    if opts.charmaps {
        for charmap in win_nls::available_charmaps() {
            writeln!(io.stdout, "{charmap}")?;
        }
        return Ok(0);
    }

    report_unloadable(ctx, io, &loadable, "LC_ALL", CATEGORIES)?;

    // Only the no-argument-at-all form reports the environment; a bare -c
    // or -k is silent.
    if opts.names.is_empty() {
        if !opts.category_name && !opts.keyword_name {
            show_locale_vars(ctx, io)?;
        }
        return Ok(0);
    }
    for name in &opts.names {
        if !show_info(name, &opts, io, ctx)? {
            writeln!(io.stderr, "locale: unknown name \"{name}\"")?;
            return Ok(1);
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = locale_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    fn with_env(env: &[(&str, &str)]) -> ScratchCtx {
        let mut sc = ScratchCtx::new("locale");
        for (k, v) in env {
            sc.env.set(k, v);
        }
        sc
    }

    fn report(lc: &str, other: &str, lc_all: &str) -> String {
        let mut out = String::new();
        for &cat in CATEGORIES {
            out.push_str(&format!("{cat}={lc}\n"));
        }
        format!("LANG={other}\n{out}LC_ALL={lc_all}\n")
    }

    #[test]
    fn report_without_environment_is_posix_and_has_no_language_line() {
        // #2005 items 1 and 2.
        let (rc, out, err) = run(&with_env(&[]), &[]);
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, report("\"POSIX\"", "", ""));
        assert!(!out.contains("LANGUAGE"));
    }

    #[test]
    fn report_quotes_only_inherited_values() {
        // #2005 item 3: the category's own variable is printed unquoted.
        let sc = with_env(&[("LANG", "C.UTF-8"), ("LC_NUMERIC", "POSIX")]);
        let (rc, out, _) = run(&sc, &[]);
        assert_eq!(rc, 0);
        let expected = report("\"C.UTF-8\"", "C.UTF-8", "")
            .replace("LC_NUMERIC=\"C.UTF-8\"\n", "LC_NUMERIC=POSIX\n");
        assert_eq!(out, expected);

        // LC_ALL wins over everything and quotes every category.
        let sc = with_env(&[("LC_ALL", "C"), ("LC_TIME", "C.UTF-8")]);
        assert_eq!(run(&sc, &[]).1, report("\"C\"", "", "C"));

        // An empty LC_ALL does not count.
        let sc = with_env(&[("LC_ALL", ""), ("LC_CTYPE", "C.UTF-8")]);
        let out = run(&sc, &[]).1;
        assert!(
            out.contains("\nLC_CTYPE=C.UTF-8\nLC_NUMERIC=\"POSIX\"\n"),
            "{out}"
        );
    }

    #[test]
    fn report_escapes_values_for_the_shell() {
        // #2005 item 4, probed against glibc 2.39 for every ASCII byte.
        let sc = with_env(&[("LANG", "sp ace"), ("LC_TIME", "a$b`c\"d\\e")]);
        let out = run(&sc, &[]).1;
        assert!(out.starts_with("LANG=sp\\ ace\n"), "{out}");
        assert!(out.contains("\nLC_CTYPE=\"sp ace\"\n"));
        assert!(out.contains("\nLC_TIME=a\\$b\\`c\\\"d\\\\e\n"));
        let sc = with_env(&[("LC_ALL", "x y$z")]);
        let out = run(&sc, &[]).1;
        assert!(out.contains("\nLC_CTYPE=\"x y\\$z\"\n"));
        assert!(out.ends_with("\nLC_ALL=x\\ y\\$z\n"));

        assert_eq!(
            shell_assignment("V", "\t\n \"$&'();<>\\`|~*#!?[]{}=,%^+:@", false),
            "V=\\\t\\\n\\ \\\"\\$\\&\\'\\(\\)\\;\\<\\>\\\\\\`\\|\\~*#!?[]{}=,%^+:@"
        );
        assert_eq!(
            shell_assignment("V", "\t\n \"$&'();<>\\`|~", true),
            "V=\"\t\n \\\"\\$&'();<>\\\\\\`|~\""
        );
    }

    #[cfg(windows)]
    #[test]
    fn unloadable_locales_are_diagnosed_like_glibc_main() {
        // #2005 item 5.
        let line = |cat: &str| {
            format!("locale: Cannot set {cat} to default locale: No such file or directory\n")
        };
        let sc = with_env(&[("LANG", "xx_YY.UTF-8")]);
        let (rc, out, err) = run(&sc, &[]);
        assert_eq!(rc, 0);
        assert!(out.starts_with("LANG=xx_YY.UTF-8\n"));
        assert_eq!(
            err,
            line("LC_CTYPE") + &line("LC_MESSAGES") + &line("LC_ALL")
        );
        // -a loads LC_COLLATE instead of LC_ALL; -m loads nothing more.
        assert_eq!(
            run(&sc, &["-a"]).2,
            line("LC_CTYPE") + &line("LC_MESSAGES") + &line("LC_COLLATE")
        );
        assert_eq!(run(&sc, &["-m"]).2, line("LC_CTYPE") + &line("LC_MESSAGES"));
        // Startup runs before argp: help still follows the two lines.
        let (rc, out, err) = run(&sc, &["--help"]);
        assert_eq!((rc, out.as_str()), (0, HELP));
        assert_eq!(err, line("LC_CTYPE") + &line("LC_MESSAGES"));
        // Only the categories that resolve to the bad name fail.
        assert_eq!(
            run(&with_env(&[("LC_TIME", "xx_YY")]), &["charmap"]).2,
            line("LC_ALL")
        );
        assert_eq!(
            run(&with_env(&[("LC_MESSAGES", "xx_YY")]), &["charmap"]).2,
            line("LC_MESSAGES") + &line("LC_ALL")
        );
        // Loadable names: the built-ins, glibc's C.UTF-8 spellings, NLS.
        for good in [
            "C",
            "POSIX",
            "C.UTF-8",
            "C.utf8",
            "en_US.UTF-8",
            "zh_CN",
            "de_DE.ISO-8859-1",
        ] {
            assert_eq!(
                run(&with_env(&[("LANG", good)]), &["charmap"]).2,
                "",
                "{good}"
            );
        }
        for bad in [
            "C.ISO-8859-1",
            "POSIX.UTF-8",
            "c",
            "C.UTF-8@euro",
            ".UTF-8",
            "English_United States.1252",
        ] {
            assert_eq!(
                run(&with_env(&[("LANG", bad)]), &["charmap"]).2,
                line("LC_CTYPE") + &line("LC_MESSAGES") + &line("LC_ALL"),
                "{bad}"
            );
        }
    }

    #[test]
    fn verbose_all_locales_writes_glibc_blocks() {
        // #2005 item 6.
        let (rc, out, _) = run(&with_env(&[("LC_ALL", "C")]), &["-a", "-v"]);
        assert_eq!(rc, 0);
        let dashes = "-".repeat(79);
        assert!(
            out.starts_with("locale: C.utf8          archive: "),
            "{out}"
        );
        assert!(out.contains(&format!(
            "\n{dashes}\n    title | C locale\n    email | bug-glibc-locales@gnu.org\n revision | 2.1\n     date | 2022-01-30\n  codeset | UTF-8\n"
        )));
        // The built-in C and POSIX have no block.
        assert!(!out.contains("locale: C ") && !out.contains("locale: POSIX"));
        #[cfg(windows)]
        assert!(out.contains(&format!(
            "\n\nlocale: en_US.utf8      archive: {}\n{dashes}\n language | English\nterritory | United States\n  codeset | UTF-8\n",
            win_nls::nls_archive()
        )));
        // Without -v the flat list keeps the built-ins.
        let flat = run(&with_env(&[("LC_ALL", "C")]), &["-a"]).1;
        assert!(flat.starts_with("C\nC.utf8\nPOSIX\n"));
    }

    #[test]
    fn c_utf8_carries_glibc_values() {
        // #2005 item 7.
        let sc = with_env(&[("LC_ALL", "C.UTF-8")]);
        let (rc, out, _) = run(
            &sc,
            &[
                "-k",
                "ctype-mb-cur-max",
                "ctype-translit-tab-size",
                "time-era-entries",
                "category",
            ],
        );
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "ctype-mb-cur-max=6\nctype-translit-tab-size=6527\ntime-era-entries=\"S\"\n\
             category=\"i18n:2012;UTF-8;;;;;;;;;;;\"\n"
        );
        let (_, out, _) = run(&sc, &["-k", "LC_IDENTIFICATION"]);
        assert_eq!(
            out,
            "title=\"C locale\"\nsource=\"\"\naddress=\"\"\ncontact=\"\"\n\
             email=\"bug-glibc-locales@gnu.org\"\ntel=\"\"\nfax=\"\"\nlanguage=\"\"\n\
             territory=\"\"\naudience=\"\"\napplication=\"\"\nabbreviation=\"\"\n\
             revision=\"2.1\"\ndate=\"2022-01-30\"\ncategory=\"i18n:2012;UTF-8;;;;;;;;;;;\"\n\
             identification-codeset=\"UTF-8\"\n"
        );
        // Plain C keeps its own values.
        let sc = with_env(&[("LC_ALL", "C")]);
        let (_, out, _) = run(
            &sc,
            &[
                "-k",
                "ctype-mb-cur-max",
                "ctype-translit-tab-size",
                "time-era-entries",
                "title",
            ],
        );
        assert_eq!(
            out,
            "ctype-mb-cur-max=1\nctype-translit-tab-size=1659\ntime-era-entries=\"\"\n\
             title=\"ISO/IEC 14652 i18n FDCC-set\"\n"
        );
        // NLS-projected UTF-8 records keep the Win32 codeset width.
        let sc = with_env(&[("LC_ALL", "en_US.UTF-8")]);
        assert_eq!(
            run(&sc, &["-k", "ctype-mb-cur-max"]).1,
            "ctype-mb-cur-max=4\n"
        );
    }

    #[test]
    fn wide_string_items_print_nothing() {
        // #2005 item 8.
        let sc = with_env(&[("LC_ALL", "C")]);
        for name in [
            "ctype-class",
            "ctype-toupper",
            "wide-abday",
            "collate-tablemb",
        ] {
            assert_eq!(
                run(&sc, &[name]),
                (0, String::new(), String::new()),
                "{name}"
            );
            assert_eq!(run(&sc, &["-k", name]).1, "", "{name}");
        }
        assert_eq!(run(&sc, &["-c", "-k", "wide-abday"]).1, "LC_TIME\n");
        assert_eq!(
            run(&sc, &["-c", "ctype-class", "charmap"]).1,
            "LC_CTYPE\nLC_CTYPE\nANSI_X3.4-1968\n"
        );
        assert_eq!(WIDE_ITEMS.len(), 50);
    }

    #[test]
    fn usage_help_and_version_are_argp_texts() {
        // #2005 items 9 and 10.
        let sc = with_env(&[("LC_ALL", "C")]);
        assert_eq!(
            run(&sc, &["--usage"]),
            (0, USAGE_TEXT.to_string(), String::new())
        );
        assert!(!USAGE_TEXT.contains("all-locales") && !USAGE_TEXT.contains("Mandatory"));
        for flag in ["--help", "-?", "--he"] {
            assert_eq!(run(&sc, &[flag]).1, HELP, "{flag}");
        }
        for flag in ["--version", "-V", "--vers"] {
            assert_eq!(run(&sc, &[flag]).1, VERSION_TEXT, "{flag}");
        }
        assert!(VERSION_TEXT.starts_with("locale (GNU libc) 2.43\n"));
        // The first terminating option wins.
        assert_eq!(run(&sc, &["--usage", "--help"]).1, USAGE_TEXT);
        assert_eq!(run(&sc, &["--help", "--usage"]).1, HELP);
    }

    #[test]
    fn option_errors_are_argp_shaped_with_exit_64() {
        let sc = with_env(&[("LC_ALL", "C")]);
        let hint = "Try `locale --help' or `locale --usage' for more information.\n";
        for (args, msg) in [
            (&["-x"][..], "invalid option -- 'x'"),
            (&["-cx"], "invalid option -- 'x'"),
            (&["--bogus=1"], "unrecognized option '--bogus=1'"),
            (
                &["--c"],
                "option '--c' is ambiguous; possibilities: '--charmaps' '--category-name'",
            ),
            (
                &["--v=1"],
                "option '--v=1' is ambiguous; possibilities: '--verbose' '--version'",
            ),
            (
                &["--verbose=1"],
                "option '--verbose' doesn't allow an argument",
            ),
            (&["--usage=1"], "option '--usage' doesn't allow an argument"),
        ] {
            let (rc, out, err) = run(&sc, args);
            assert_eq!((rc, out.as_str()), (64, ""), "{args:?}");
            assert_eq!(err, format!("locale: {msg}\n{hint}"), "{args:?}");
        }
    }

    #[test]
    fn options_permute_and_names_follow_glibc() {
        let sc = with_env(&[("LC_ALL", "C")]);
        assert_eq!(
            run(&sc, &["charmap", "-k"]).1,
            "charmap=\"ANSI_X3.4-1968\"\n"
        );
        assert_eq!(
            run(&sc, &["-kc", "charmap"]).1,
            "LC_CTYPE\ncharmap=\"ANSI_X3.4-1968\"\n"
        );
        assert_eq!(
            run(&sc, &["--all"]).0,
            0,
            "--all is an abbreviation of --all-locales"
        );
        assert_eq!(run(&sc, &["--", "-k"]).2, "locale: unknown name \"-k\"\n");
        let (rc, out, err) = run(&sc, &["-", "charmap"]);
        assert_eq!(
            (rc, out.as_str(), err.as_str()),
            (1, "", "locale: unknown name \"-\"\n")
        );
        // The first unknown name stops the run.
        let (rc, out, _) = run(&sc, &["charmap", "foo", "decimal_point"]);
        assert_eq!((rc, out.as_str()), (1, "ANSI_X3.4-1968\n"));
        // POSIXLY_CORRECT stops option parsing at the first name.
        let sc = with_env(&[("LC_ALL", "C"), ("POSIXLY_CORRECT", "1")]);
        let (rc, out, err) = run(&sc, &["charmap", "-k"]);
        assert_eq!((rc, out.as_str()), (1, "ANSI_X3.4-1968\n"));
        assert_eq!(err, "locale: unknown name \"-k\"\n");
        // A bare -c/-k is silent.
        assert_eq!(
            run(&with_env(&[("LC_ALL", "C")]), &["-c", "-k"]),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn keyword_and_category_queries() {
        let sc = with_env(&[("LC_ALL", "C.UTF-8")]);
        let (rc, out, _) = run(&sc, &["-k", "charmap"]);
        assert_eq!((rc, out.as_str()), (0, "charmap=\"UTF-8\"\n"));
        let (rc, out, _) = run(&sc, &["-c", "-k", "LC_PAPER"]);
        assert_eq!(
            (rc, out.as_str()),
            (
                0,
                "LC_PAPER\nheight=297\nwidth=210\npaper-codeset=\"UTF-8\"\n"
            )
        );
    }

    #[test]
    fn en_us_values_date_fmt_and_measurement() {
        let sc = with_env(&[("LC_ALL", "en_US.UTF-8")]);
        let (rc, out, _) = run(
            &sc,
            &["-k", "thousands_sep", "currency_symbol", "measurement"],
        );
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "thousands_sep=\",\"\ncurrency_symbol=\"$\"\nmeasurement=2\n"
        );
        let (rc, out, _) = run(&sc, &["date_fmt"]);
        assert_eq!((rc, out.as_str()), (0, "%m/%d/%Y %I:%M:%S %p %Z\n"));
    }

    #[test]
    fn unknown_name() {
        let (rc, _, err) = run(&with_env(&[]), &["NO_SUCH_ITEM"]);
        assert_eq!(rc, 1);
        assert_eq!(err, "locale: unknown name \"NO_SUCH_ITEM\"\n");
    }
}
