//! `locale` — get locale-specific information (`#1488`).
//!
//! Ported from `src/commands/locale.cpp` and `src/utils/locale_db.cppm`
//! (`std`-only, explicit `Io`/`Ctx`, zero process globals).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::Write;

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;

const OPTS: &[OptSpec] = &[
    OptSpec { short: Some('a'), long: "all-locales", takes_value: false },
    OptSpec { short: None, long: "all", takes_value: false },
    OptSpec { short: Some('c'), long: "category-name", takes_value: false },
    OptSpec { short: Some('k'), long: "keyword-name", takes_value: false },
    OptSpec { short: Some('m'), long: "charmaps", takes_value: false },
    OptSpec { short: Some('v'), long: "verbose", takes_value: false },
    OptSpec { short: None, long: "usage", takes_value: false },
    OptSpec { short: Some('V'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: locale [OPTION...] name
  or:  locale [OPTION...] [-a|-m] [OPTION...]
Get locale-specific information.

  -a, --all-locales    print all available locales
  -c, --category-name  print the names of defined locale categories
  -k, --keyword-name   print the names and values of keyword definitions
  -m, --charmaps       print available character maps
  -v, --verbose        print more information
      --usage          print this short usage message and exit
      --help           display this help and exit
  -V, --version        output version information and exit
";

const USAGE_TEXT: &str = "\
Usage: locale [OPTION...] name
  or:  locale [OPTION...] [-a|-m] [OPTION...]

Get locale-specific information.

Mandatory arguments to long options are also mandatory for any corresponding
short options.

  -a, --all-locales    print all available locales
  -c, --category-name  print the names of defined locale categories
  -k, --keyword-name   print the names and values of keyword definitions
  -m, --charmaps       print available character maps
  -v, --verbose        print more information
      --usage          print this short usage message and exit
";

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

const COLLATE_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "collate-nrules", kind: ItemKind::Word },
    CategoryItem { name: "collate-rulesets", kind: ItemKind::String },
    CategoryItem { name: "collate-symb-hash-sizemb", kind: ItemKind::Word },
    CategoryItem { name: "collate-codeset", kind: ItemKind::String },
];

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

const NUMERIC_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "decimal_point", kind: ItemKind::String },
    CategoryItem { name: "thousands_sep", kind: ItemKind::String },
    CategoryItem { name: "grouping", kind: ItemKind::ByteArray },
    CategoryItem { name: "numeric-decimal-point-wc", kind: ItemKind::Word },
    CategoryItem { name: "numeric-thousands-sep-wc", kind: ItemKind::Word },
    CategoryItem { name: "numeric-codeset", kind: ItemKind::String },
];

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

const MESSAGES_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "yesexpr", kind: ItemKind::String },
    CategoryItem { name: "noexpr", kind: ItemKind::String },
    CategoryItem { name: "yesstr", kind: ItemKind::String },
    CategoryItem { name: "nostr", kind: ItemKind::String },
    CategoryItem { name: "messages-codeset", kind: ItemKind::String },
];

const PAPER_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "height", kind: ItemKind::Word },
    CategoryItem { name: "width", kind: ItemKind::Word },
    CategoryItem { name: "paper-codeset", kind: ItemKind::String },
];

const NAME_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "name_fmt", kind: ItemKind::String },
    CategoryItem { name: "name_gen", kind: ItemKind::String },
    CategoryItem { name: "name_mr", kind: ItemKind::String },
    CategoryItem { name: "name_mrs", kind: ItemKind::String },
    CategoryItem { name: "name_miss", kind: ItemKind::String },
    CategoryItem { name: "name_ms", kind: ItemKind::String },
    CategoryItem { name: "name-codeset", kind: ItemKind::String },
];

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

const TELEPHONE_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "tel_int_fmt", kind: ItemKind::String },
    CategoryItem { name: "tel_dom_fmt", kind: ItemKind::String },
    CategoryItem { name: "int_select", kind: ItemKind::String },
    CategoryItem { name: "int_prefix", kind: ItemKind::String },
    CategoryItem { name: "telephone-codeset", kind: ItemKind::String },
];

const MEASUREMENT_ITEMS: &[CategoryItem] = &[
    CategoryItem { name: "measurement", kind: ItemKind::Byte },
    CategoryItem { name: "measurement-codeset", kind: ItemKind::String },
];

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
    for &cat in CATEGORIES {
        if category_items(cat).iter().any(|i| i.name == item_name) {
            return Some(cat);
        }
    }
    None
}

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

fn c_locale(utf8: bool) -> LocaleValues {
    LocaleValues {
        is_c: true,
        charmap: if utf8 { "UTF-8" } else { "ANSI_X3.4-1968" }.to_string(),
        max_char_size: if utf8 { 4 } else { 1 },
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
        day: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
        abday: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
        mon: [
            "January", "February", "March", "April", "May", "June",
            "July", "August", "September", "October", "November", "December",
        ],
        abmon: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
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

    #[link(name = "kernel32")]
    extern "system" {
        fn EnumSystemLocalesEx(
            lp_locale_enum_proc_ex: extern "system" fn(*mut u16, u32, isize) -> i32,
            dw_flags: u32,
            lparam: isize,
            lp_reserved: *const core::ffi::c_void,
        ) -> i32;
    }

    extern "system" fn collect_locale(name: *mut u16, _flags: u32, param: isize) -> i32 {
        if !name.is_null() && param != 0 {
            let mut len = 0usize;
            unsafe {
                while *name.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts(name, len);
                let s = String::from_utf16_lossy(slice);
                let set = &mut *(param as *mut BTreeSet<String>);
                if !s.is_empty() && !s.contains('_') {
                    set.insert(format!("{}.utf8", s.replace('-', "_")));
                }
            }
        }
        1
    }

    pub fn available_locales() -> Vec<String> {
        let mut set = BTreeSet::new();
        set.insert("C".to_string());
        set.insert("C.utf8".to_string());
        set.insert("POSIX".to_string());
        unsafe {
            EnumSystemLocalesEx(
                collect_locale,
                0,
                &mut set as *mut BTreeSet<String> as isize,
                core::ptr::null(),
            );
        }
        set.into_iter().collect()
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
    pub fn available_locales() -> Vec<String> {
        vec!["C".to_string(), "C.utf8".to_string(), "POSIX".to_string()]
    }
    pub fn available_charmaps() -> Vec<String> {
        vec!["ANSI_X3.4-1968".to_string(), "UTF-8".to_string()]
    }
}

fn name_for_category(ctx: &Ctx, category: &str) -> String {
    let lc_all = env_var(ctx, "LC_ALL");
    if !lc_all.is_empty() {
        return lc_all;
    }
    let lc_cat = env_var(ctx, category);
    if !lc_cat.is_empty() {
        return lc_cat;
    }
    let lang = env_var(ctx, "LANG");
    if !lang.is_empty() {
        return lang;
    }
    // #2005 (glibc 2.39 oracle, probed): with LC_ALL, the category's LC_*
    // and LANG all unset or empty, glibc's locale resolves every category
    // to the POSIX locale — `env -i locale` prints `LANG=`, each `LC_*`
    // as `"POSIX"` (quoted) and `LC_ALL=`. There is no host-default
    // fallback in glibc, so the Win32 host-locale answer this port
    // inherited from the predecessor must not hijack the resolution.
    "POSIX".to_string()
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
    if base.eq_ignore_ascii_case("en_US") {
        vals.is_c = false;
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
    let make_s = |t: String| ItemValue { kind: ItemKind::String, text: t, elements: Vec::new() };
    let make_a = |t: String| ItemValue { kind: ItemKind::StringArray, text: t, elements: Vec::new() };
    let make_l = |els: Vec<String>| ItemValue { kind: ItemKind::StringList, text: els.join(";"), elements: els };
    let make_n = |n: i64, k: ItemKind| ItemValue { kind: k, text: n.to_string(), elements: Vec::new() };
    let make_na = |t: String, k: ItemKind| ItemValue { kind: k, text: t, elements: Vec::new() };

    if let Some(rest) = item.strip_prefix("ctype-indigits").and_then(|r| r.strip_suffix("_mb")) {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return make_s(rest.to_string());
        }
    }
    if let Some(rest) = item.strip_prefix("ctype-outdigit").and_then(|r| r.strip_suffix("_mb")) {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return make_s(rest.to_string());
        }
    }
    if let Some(rest) = item.strip_prefix("ctype-outdigit").and_then(|r| r.strip_suffix("_wc")) {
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
                "upper", "lower", "alpha", "digit", "xdigit", "space",
                "print", "graph", "blank", "cntrl", "punct", "alnum",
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
        "ctype-width" => make_na(if ascii_ctype { "7" } else { "16" }.to_string(), ItemKind::ByteArray),
        "ctype-mb-cur-max" => make_n(i64::from(values.max_char_size), ItemKind::Word),
        "charmap" => make_s(charmap.clone()),
        "ctype-class-offset" => make_n(72, ItemKind::Word),
        "ctype-map-offset" => make_n(if ascii_ctype { 84 } else { 86 }, ItemKind::Word),
        "ctype-indigits_mb-len" | "ctype-indigits_wc-len" | "ctype-translit-default-missing-len" => {
            make_n(1, ItemKind::Word)
        }
        "ctype-translit-tab-size" => make_n(if ascii_ctype { 1659 } else { 6398 }, ItemKind::Word),
        "ctype-translit-ignore-len" | "map-to-nonascii" | "nonascii-case" => make_n(0, ItemKind::Word),
        "ctype-translit-ignore" => make_s(String::new()),

        "decimal_point" => make_s(values.decimal_point.clone()),
        "thousands_sep" => make_s(values.thousands_sep.clone()),
        "grouping" => make_na(values.grouping_text.clone(), ItemKind::ByteArray),
        "numeric-decimal-point-wc" => make_n(i64::from(first_code_point(&values.decimal_point)), ItemKind::Word),
        "numeric-thousands-sep-wc" => make_n(i64::from(first_code_point(&values.thousands_sep)), ItemKind::Word),
        "numeric-codeset" => make_s(charmap.clone()),

        "int_curr_symbol" | "duo_int_curr_symbol" => make_s(values.int_curr_symbol.clone()),
        "currency_symbol" | "duo_currency_symbol" => make_s(values.currency_symbol.clone()),
        "mon_decimal_point" => make_s(values.mon_decimal_point.clone()),
        "mon_thousands_sep" => make_s(values.mon_thousands_sep.clone()),
        "mon_grouping" => make_na(values.mon_grouping_text.clone(), ItemKind::ByteArray),
        "positive_sign" => make_s(values.positive_sign.clone()),
        "negative_sign" => make_s(values.negative_sign.clone()),
        "int_frac_digits" | "duo_int_frac_digits" => make_n(i64::from(values.int_frac_digits), ItemKind::Byte),
        "frac_digits" | "duo_frac_digits" => make_n(i64::from(values.frac_digits), ItemKind::Byte),
        "p_cs_precedes" | "duo_p_cs_precedes" => make_n(i64::from(values.p_cs_precedes), ItemKind::Byte),
        "p_sep_by_space" | "duo_p_sep_by_space" => make_n(i64::from(values.p_sep_by_space), ItemKind::Byte),
        "n_cs_precedes" | "duo_n_cs_precedes" => make_n(i64::from(values.n_cs_precedes), ItemKind::Byte),
        "n_sep_by_space" | "duo_n_sep_by_space" => make_n(i64::from(values.n_sep_by_space), ItemKind::Byte),
        "p_sign_posn" | "duo_p_sign_posn" => make_n(i64::from(values.p_sign_posn), ItemKind::Byte),
        "n_sign_posn" | "duo_n_sign_posn" => make_n(i64::from(values.n_sign_posn), ItemKind::Byte),
        "crncystr" => {
            let pfx = if values.p_cs_precedes == 0 { "+" } else { "-" };
            make_s(format!("{pfx}{}", values.currency_symbol))
        }
        "int_p_cs_precedes" | "int_p_sep_by_space" | "int_n_cs_precedes"
        | "int_n_sep_by_space" | "int_p_sign_posn" | "int_n_sign_posn"
        | "duo_int_p_cs_precedes" | "duo_int_p_sep_by_space" | "duo_int_n_cs_precedes"
        | "duo_int_n_sep_by_space" | "duo_int_p_sign_posn" | "duo_int_n_sign_posn" => {
            make_n(-1, ItemKind::Byte)
        }
        "uno_valid_from" | "duo_valid_from" => make_n(10101, ItemKind::Word),
        "uno_valid_to" | "duo_valid_to" => make_n(99991231, ItemKind::Word),
        "conversion_rate" => make_na("1;1".to_string(), ItemKind::WordArray),
        "monetary-decimal-point-wc" => make_n(i64::from(first_code_point(&values.mon_decimal_point)), ItemKind::Word),
        "monetary-thousands-sep-wc" => make_n(i64::from(first_code_point(&values.mon_thousands_sep)), ItemKind::Word),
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
        "era_year" | "era_d_fmt" | "era_d_t_fmt" | "era_t_fmt" | "time-era-entries" | "timezone" => {
            make_s(String::new())
        }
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

        "title" => make_s("ISO/IEC 14652 i18n FDCC-set".to_string()),
        "source" => make_s("ISO/IEC JTC1/SC22/WG20 - internationalization".to_string()),
        "address" => make_s("C/o Keld Simonsen, Skt. Jorgens Alle 8, DK-1615 Kobenhavn V".to_string()),
        "contact" => make_s("Keld Simonsen".to_string()),
        "email" => make_s("keld@dkuug.dk".to_string()),
        "tel" => make_s("+45 3122-6543".to_string()),
        "fax" => make_s("+45 3325-6543".to_string()),
        "territory" => make_s("ISO".to_string()),
        "revision" => make_s("1.0".to_string()),
        "date" => make_s("1997-12-20".to_string()),
        "category" => {
            let mut cats = vec!["i18n:1999".to_string(), charmap.clone()];
            cats.resize(13, String::new());
            make_a(cats.join(";"))
        }
        "identification-codeset" => make_s(charmap.clone()),

        _ => make_s(String::new()),
    }
}

fn print_item(item: &CategoryItem, values: &LocaleValues, keyword_mode: bool, io: &mut Io) {
    let val = item_value(item.name, values);
    if !keyword_mode {
        let _ = writeln!(io.stdout, "{}", val.text);
        return;
    }
    match val.kind {
        ItemKind::String | ItemKind::StringArray => {
            let _ = writeln!(io.stdout, "{}=\"{}\"", item.name, val.text);
        }
        ItemKind::StringList => {
            let quoted: Vec<String> = val.elements.iter().map(|e| format!("\"{e}\"")).collect();
            let _ = writeln!(io.stdout, "{}={}", item.name, quoted.join(";"));
        }
        ItemKind::Byte | ItemKind::ByteArray | ItemKind::Word | ItemKind::WordArray => {
            let _ = writeln!(io.stdout, "{}={}", item.name, val.text);
        }
    }
}

pub fn locale_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("locale", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("usage") {
        let _ = write!(io.stdout, "{USAGE_TEXT}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("locale", "WinuxCmd")
        );
        return Ok(0);
    }

    let show_all = parsed.has("all-locales") || parsed.has("all");
    let show_charmaps = parsed.has("charmaps");
    let show_cat = parsed.has("category-name");
    let show_kw = parsed.has("keyword-name");

    if show_all {
        for loc in win_nls::available_locales() {
            let _ = writeln!(io.stdout, "{loc}");
        }
        return Ok(0);
    }

    if show_charmaps {
        for cm in win_nls::available_charmaps() {
            let _ = writeln!(io.stdout, "{cm}");
        }
        return Ok(0);
    }

    if !parsed.positionals.is_empty() {
        for pos in &parsed.positionals {
            let name = pos.to_string_lossy();
            if CATEGORIES.contains(&name.as_ref()) {
                let vals = values_for_category(ctx, &name);
                if show_cat {
                    let _ = writeln!(io.stdout, "{name}");
                }
                for item in category_items(&name) {
                    print_item(item, &vals, show_kw, io);
                }
                continue;
            }
            if let Some(cat) = item_category(&name) {
                let vals = values_for_category(ctx, cat);
                if show_cat {
                    let _ = writeln!(io.stdout, "{cat}");
                }
                if let Some(item) = category_items(cat).iter().find(|i| i.name == name.as_ref()) {
                    print_item(item, &vals, show_kw, io);
                }
                continue;
            }
            let _ = writeln!(
                io.stderr,
                "locale: {}",
                tr!(
                    ctx,
                    "command.locale.error.unknown_name",
                    "unknown name \"{name}\"",
                    name = name
                )
            );
            return Ok(1);
        }
        return Ok(0);
    }

    if show_cat || show_kw {
        return Ok(0);
    }

    let _ = writeln!(io.stdout, "LANG={}", env_var(ctx, "LANG"));
    let _ = writeln!(io.stdout, "LANGUAGE={}", env_var(ctx, "LANGUAGE"));
    for &cat in CATEGORIES {
        let _ = writeln!(io.stdout, "{cat}=\"{}\"", name_for_category(ctx, cat));
    }
    let _ = writeln!(io.stdout, "LC_ALL={}", env_var(ctx, "LC_ALL"));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::locale_cmd;
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = locale_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn default_report_and_env_precedence() {
        let mut sc = ScratchCtx::new("locale_env");
        sc.env.set("LANG", "C.UTF-8");
        sc.env.set("LC_NUMERIC", "POSIX");
        let (rc, out, err) = run(&sc, &[]);
        assert_eq!(rc, 0, "err={err}");
        assert!(out.contains("LANG=C.UTF-8\n"));
        assert!(out.contains("LC_NUMERIC=\"POSIX\"\n"));
        assert!(out.contains("LC_TIME=\"C.UTF-8\"\n"));
    }

    /// #2005: with every locale variable empty (the hermetic stand-in for
    /// unset, which the port cannot distinguish), glibc resolves the whole
    /// default report to the POSIX locale: bare `LANG=`/`LANGUAGE=`/`LC_ALL=`
    /// lines and every category quoted `"POSIX"`. The gate row
    /// lo-note-default-all-empty gates the same shape strict.
    #[test]
    fn default_report_falls_back_to_posix() {
        let mut sc = ScratchCtx::new("locale_posix");
        for name in [
            "LC_ALL",
            "LANG",
            "LANGUAGE",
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
        ] {
            sc.env.set(name, "");
        }
        let (rc, out, err) = run(&sc, &[]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(
            out,
            "LANG=\nLANGUAGE=\nLC_CTYPE=\"POSIX\"\nLC_NUMERIC=\"POSIX\"\n\
             LC_TIME=\"POSIX\"\nLC_COLLATE=\"POSIX\"\nLC_MONETARY=\"POSIX\"\n\
             LC_MESSAGES=\"POSIX\"\nLC_PAPER=\"POSIX\"\nLC_NAME=\"POSIX\"\n\
             LC_ADDRESS=\"POSIX\"\nLC_TELEPHONE=\"POSIX\"\n\
             LC_MEASUREMENT=\"POSIX\"\nLC_IDENTIFICATION=\"POSIX\"\nLC_ALL=\n"
        );
    }

    #[test]
    fn keyword_and_category_queries() {
        let mut sc = ScratchCtx::new("locale_kw");
        sc.env.set("LC_ALL", "C.UTF-8");
        let (rc, out, _) = run(&sc, &["-k", "charmap"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "charmap=\"UTF-8\"\n");

        let (rc2, out2, _) = run(&sc, &["-c", "-k", "LC_PAPER"]);
        assert_eq!(rc2, 0);
        assert_eq!(out2, "LC_PAPER\nheight=297\nwidth=210\npaper-codeset=\"UTF-8\"\n");
    }

    #[test]
    fn en_us_values_date_fmt_and_measurement() {
        let mut sc = ScratchCtx::new("locale_en_us");
        sc.env.set("LC_ALL", "en_US.UTF-8");
        let (rc, out, _) = run(&sc, &["-k", "thousands_sep", "currency_symbol", "measurement"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "thousands_sep=\",\"\ncurrency_symbol=\"$\"\nmeasurement=2\n");

        let (rc2, out2, _) = run(&sc, &["date_fmt"]);
        assert_eq!(rc2, 0);
        assert_eq!(out2, "%m/%d/%Y %I:%M:%S %p %Z\n");
    }

    #[test]
    fn unknown_name_and_usage() {
        let sc = ScratchCtx::new("locale_err");
        let (rc, _, err) = run(&sc, &["NO_SUCH_ITEM"]);
        assert_eq!(rc, 1);
        assert!(err.contains("unknown name \"NO_SUCH_ITEM\""));

        let (rc2, out2, _) = run(&sc, &["--usage"]);
        assert_eq!(rc2, 0);
        assert!(out2.contains("Usage: locale"));
    }
}
