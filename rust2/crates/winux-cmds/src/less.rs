//! `less` — GNU less 710 compatible pager (#1488 port, #1999 upstream
//! fidelity).
//!
//! Argument handling is a port of less's own option machinery, not
//! getopt: `scan_option` (option.c) over the full less 710 option table
//! (opttbl.c), fed first from the `LESS` environment variable and then
//! from argv the way main.c feeds it (`--` ends options, `POSIXLY_CORRECT`
//! stops at the first file, a value option without an attached value
//! takes the next argument whole). Option errors are warnings: less prints
//! them and goes on, so `less --bogus file` still shows the file and exits
//! 0; only a dangling value option (`less -z`) is fatal.
//!
//! Every diagnostic goes through less's `error()` (output.c): before the
//! first input is open it lands on stderr; once main.c has switched the
//! output to fd 1 it is written to stdout, in order with the text (so a
//! missing second file reports itself after the first file's content).
//!
//! Output not a terminal: the inputs are copied to stdout (main.c's
//! `cat_file` loop, edit.c's `edit_first`/`edit_next` error routing);
//! only "no input could be opened" is an error exit. Output a terminal: a
//! small pager driven by the injected stdin keys, with less's prompt
//! language (prompt.c `pr_expand`) and line prefix (line.c `plinestart`:
//! the number right-aligned in `--line-num-width` columns, then a space).
//!
//! Console facts arrive injected through [`StdioMeta`]; [`less_cmd`] (the
//! registry/ABI entry) sees the all-pipe default.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{Read, Write};

use winux_core::{i18n, tr, CmdResult, Ctx, Io, StdioMeta};
use winux_regex::{Regex, Syntax};

use crate::{fsutil, glob};

// ---------------------------------------------------------------- table --

const OPT_OFF: i32 = 0;
const OPT_ON: i32 = 1;
const OPT_ONPLUS: i32 = 2;
/// opttbl.c OLETTER_NONE: a long-only option.
const OLETTER_NONE: u8 = 1;
/// option.h END_OPTION_STRING: `$` ends an option string.
const END_OPTION_STRING: u8 = b'$';
const MIN_LINENUM_WIDTH: i32 = 7;
const MAX_LINENUM_WIDTH: i32 = 16;
const MAX_STATUSCOL_WIDTH: i32 = 4;
/// command.c `ungetcc_end_command`: ends a queued +cmd / -p command (a
/// search pattern, a bare `+N`), unlike RETURN, which is a command.
const END_COMMAND: u8 = 0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Bool,
    Triple,
    Number,
    Str,
    NoVar,
}

/// The integer variables the option table controls (opttbl.c globals).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Var {
    None,
    HowSearch,
    Bufspace,
    Autobuf,
    TopScroll,
    KnowDumb,
    QuitAtEof,
    ForceOpen,
    QuitIfOneScreen,
    HiliteSearch,
    BackScroll,
    Caseless,
    StatusCol,
    QuitOnIntr,
    UseLessopen,
    PrType,
    Linenums,
    Quiet,
    Ctldisp,
    Squeeze,
    Chopline,
    BsMode,
    HiliteTarget,
    ShowAttn,
    NoInit,
    ForwScroll,
    Swindow,
    Twiddle,
    NoKeypad,
    Oldbot,
    FollowMode,
    UseBackslash,
    NoHistDups,
    Xmouse,
    MouseReverse,
    WheelLines,
    PermaMarks,
    LinenumWidth,
    StatusColWidth,
    IncrSearch,
    UseColor,
    WantFilesize,
    StatusLine,
    NoPaste,
    FormFeed,
    PastEof,
    NoEditWarn,
    NonumHeaders,
    RedrawOnQuit,
    ExitFOnClose,
    NoVbell,
    Modelines,
    Wordwrap,
    ShowPreprocError,
    ProcBackspace,
    ProcTab,
    ProcReturn,
}
const VAR_COUNT: usize = Var::ProcReturn as usize + 1;

/// Option handlers with an INIT-time effect (optfunc.c). A handler whose
/// INIT case has no observable effect here is `Func::None`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Func {
    None,
    Color,
    JumpTarget,
    Lesskey,
    LesskeySrc,
    LogFile,
    LogFileForce,
    Pattern,
    Prompt,
    Tag,
    TagFile,
    Version,
    Tabs,
    Quote,
    Help,
    Shift,
    Rscroll,
    Emouse,
    LinenumWidth,
    StatusColWidth,
    SearchType,
    Cmd,
    MatchShift,
    EndPrompt,
}

struct OptDef {
    letter: u8,
    names: &'static [&'static str],
    kind: Kind,
    default: i32,
    negok: bool,
    /// odesc[1] of a string option: the optstring() validchars.
    valid: Option<&'static str>,
    var: Var,
    func: Func,
}

const fn o(
    letter: u8,
    names: &'static [&'static str],
    kind: Kind,
    default: i32,
    var: Var,
) -> OptDef {
    OptDef {
        letter,
        names,
        kind,
        default,
        negok: false,
        valid: None,
        var,
        func: Func::None,
    }
}

const fn s(
    letter: u8,
    names: &'static [&'static str],
    valid: Option<&'static str>,
    func: Func,
) -> OptDef {
    OptDef {
        letter,
        names,
        kind: Kind::Str,
        default: 0,
        negok: false,
        valid,
        var: Var::None,
        func,
    }
}

const fn with_func(mut d: OptDef, func: Func) -> OptDef {
    d.func = func;
    d
}

/// less 710 opttbl.c `option[]`, in table order (findopt and
/// findopt_name depend on it). The LESSTEST-only `--tty` is not built.
static OPTIONS: &[OptDef] = &[
    o(
        b'a',
        &["search-skip-screen"],
        Kind::Triple,
        OPT_ONPLUS,
        Var::HowSearch,
    ),
    o(b'b', &["buffers"], Kind::Number, 64, Var::Bufspace),
    o(b'B', &["auto-buffers"], Kind::Bool, OPT_ON, Var::Autobuf),
    o(
        b'c',
        &["clear-screen"],
        Kind::Triple,
        OPT_OFF,
        Var::TopScroll,
    ),
    o(b'd', &["dumb"], Kind::Bool, OPT_OFF, Var::KnowDumb),
    s(b'D', &["color"], Some("s"), Func::Color),
    o(
        b'e',
        &["quit-at-eof"],
        Kind::Triple,
        OPT_OFF,
        Var::QuitAtEof,
    ),
    o(b'f', &["force"], Kind::Bool, OPT_OFF, Var::ForceOpen),
    o(
        b'F',
        &["quit-if-one-screen"],
        Kind::Bool,
        OPT_OFF,
        Var::QuitIfOneScreen,
    ),
    o(
        b'g',
        &["hilite-search"],
        Kind::Triple,
        OPT_ONPLUS,
        Var::HiliteSearch,
    ),
    o(
        b'h',
        &["max-back-scroll"],
        Kind::Number,
        -1,
        Var::BackScroll,
    ),
    o(b'i', &["ignore-case"], Kind::Triple, OPT_OFF, Var::Caseless),
    s(b'j', &["jump-target"], Some("-.d"), Func::JumpTarget),
    o(
        b'J',
        &["status-column"],
        Kind::Bool,
        OPT_OFF,
        Var::StatusCol,
    ),
    s(b'k', &["lesskey-file"], None, Func::Lesskey),
    s(OLETTER_NONE, &["lesskey-content"], None, Func::None),
    s(OLETTER_NONE, &["lesskey-src"], None, Func::LesskeySrc),
    o(
        b'K',
        &["quit-on-intr"],
        Kind::Bool,
        OPT_OFF,
        Var::QuitOnIntr,
    ),
    o(b'L', &["no-lessopen"], Kind::Bool, OPT_ON, Var::UseLessopen),
    o(b'm', &["long-prompt"], Kind::Triple, OPT_OFF, Var::PrType),
    o(b'n', &["line-numbers"], Kind::Triple, OPT_ON, Var::Linenums),
    s(b'o', &["log-file"], None, Func::LogFile),
    s(b'O', &["LOG-FILE"], None, Func::LogFileForce),
    s(b'p', &["pattern"], None, Func::Pattern),
    s(b'P', &["prompt"], None, Func::Prompt),
    o(
        b'q',
        &["quiet", "silent"],
        Kind::Triple,
        OPT_OFF,
        Var::Quiet,
    ),
    o(
        b'r',
        &["raw-control-chars"],
        Kind::Triple,
        OPT_OFF,
        Var::Ctldisp,
    ),
    o(
        b's',
        &["squeeze-blank-lines"],
        Kind::Bool,
        OPT_OFF,
        Var::Squeeze,
    ),
    o(
        b'S',
        &["chop-long-lines"],
        Kind::Bool,
        OPT_OFF,
        Var::Chopline,
    ),
    s(b't', &["tag"], None, Func::Tag),
    s(b'T', &["tag-file"], None, Func::TagFile),
    o(
        b'u',
        &["underline-special"],
        Kind::Triple,
        OPT_OFF,
        Var::BsMode,
    ),
    with_func(
        o(b'V', &["version"], Kind::NoVar, 0, Var::None),
        Func::Version,
    ),
    o(
        OLETTER_NONE,
        &["hilite-target"],
        Kind::Bool,
        OPT_OFF,
        Var::HiliteTarget,
    ),
    o(
        b'w',
        &["hilite-unread"],
        Kind::Triple,
        OPT_OFF,
        Var::ShowAttn,
    ),
    s(b'x', &["tabs"], Some("d,"), Func::Tabs),
    o(b'X', &["no-init"], Kind::Bool, OPT_OFF, Var::NoInit),
    o(
        b'y',
        &["max-forw-scroll"],
        Kind::Number,
        -1,
        Var::ForwScroll,
    ),
    OptDef {
        letter: b'z',
        names: &["window"],
        kind: Kind::Number,
        default: -1,
        negok: true,
        valid: None,
        var: Var::Swindow,
        func: Func::None,
    },
    s(b'"', &["quotes"], Some("s"), Func::Quote),
    o(b'~', &["tilde"], Kind::Bool, OPT_ON, Var::Twiddle),
    with_func(o(b'?', &["help"], Kind::NoVar, 0, Var::None), Func::Help),
    s(b'#', &["shift"], Some(".d"), Func::Shift),
    o(
        OLETTER_NONE,
        &["no-keypad"],
        Kind::Bool,
        OPT_OFF,
        Var::NoKeypad,
    ),
    o(OLETTER_NONE, &["old-bot"], Kind::Bool, OPT_OFF, Var::Oldbot),
    o(
        OLETTER_NONE,
        &["follow-name"],
        Kind::Bool,
        OPT_OFF,
        Var::FollowMode,
    ),
    o(
        OLETTER_NONE,
        &["use-backslash"],
        Kind::Bool,
        OPT_OFF,
        Var::UseBackslash,
    ),
    s(OLETTER_NONE, &["rscroll"], Some("s"), Func::Rscroll),
    o(
        OLETTER_NONE,
        &["no-histdups"],
        Kind::Bool,
        OPT_OFF,
        Var::NoHistDups,
    ),
    o(OLETTER_NONE, &["mouse"], Kind::Triple, OPT_OFF, Var::Xmouse),
    s(OLETTER_NONE, &["emouse"], Some("s"), Func::Emouse),
    o(
        OLETTER_NONE,
        &["rmouse"],
        Kind::Bool,
        OPT_OFF,
        Var::MouseReverse,
    ),
    o(
        OLETTER_NONE,
        &["wheel-lines"],
        Kind::Number,
        0,
        Var::WheelLines,
    ),
    o(
        OLETTER_NONE,
        &["save-marks"],
        Kind::Bool,
        OPT_OFF,
        Var::PermaMarks,
    ),
    with_func(
        o(
            OLETTER_NONE,
            &["line-num-width"],
            Kind::Number,
            MIN_LINENUM_WIDTH,
            Var::LinenumWidth,
        ),
        Func::LinenumWidth,
    ),
    with_func(
        o(
            OLETTER_NONE,
            &["status-col-width"],
            Kind::Number,
            2,
            Var::StatusColWidth,
        ),
        Func::StatusColWidth,
    ),
    o(
        OLETTER_NONE,
        &["incsearch"],
        Kind::Bool,
        OPT_OFF,
        Var::IncrSearch,
    ),
    o(
        OLETTER_NONE,
        &["use-color"],
        Kind::Bool,
        OPT_OFF,
        Var::UseColor,
    ),
    o(
        OLETTER_NONE,
        &["file-size"],
        Kind::Bool,
        OPT_OFF,
        Var::WantFilesize,
    ),
    o(
        OLETTER_NONE,
        &["status-line"],
        Kind::Bool,
        OPT_OFF,
        Var::StatusLine,
    ),
    s(OLETTER_NONE, &["header"], Some("d,"), Func::None),
    o(
        OLETTER_NONE,
        &["no-paste"],
        Kind::Bool,
        OPT_OFF,
        Var::NoPaste,
    ),
    o(
        OLETTER_NONE,
        &["form-feed"],
        Kind::Bool,
        OPT_OFF,
        Var::FormFeed,
    ),
    o(
        OLETTER_NONE,
        &["past-eof"],
        Kind::Bool,
        OPT_OFF,
        Var::PastEof,
    ),
    o(
        OLETTER_NONE,
        &["no-edit-warn", "no-warn-edit"],
        Kind::Bool,
        OPT_OFF,
        Var::NoEditWarn,
    ),
    o(
        OLETTER_NONE,
        &["no-number-headers"],
        Kind::Bool,
        OPT_OFF,
        Var::NonumHeaders,
    ),
    o(
        OLETTER_NONE,
        &["no-search-headers"],
        Kind::Bool,
        OPT_OFF,
        Var::None,
    ),
    o(
        OLETTER_NONE,
        &["no-search-header-lines"],
        Kind::Bool,
        OPT_OFF,
        Var::None,
    ),
    o(
        OLETTER_NONE,
        &["no-search-header-columns"],
        Kind::Bool,
        OPT_OFF,
        Var::None,
    ),
    o(
        OLETTER_NONE,
        &["redraw-on-quit"],
        Kind::Bool,
        OPT_OFF,
        Var::RedrawOnQuit,
    ),
    s(
        OLETTER_NONE,
        &["search-options"],
        Some("s"),
        Func::SearchType,
    ),
    o(
        OLETTER_NONE,
        &["exit-follow-on-close"],
        Kind::Bool,
        OPT_OFF,
        Var::ExitFOnClose,
    ),
    o(
        OLETTER_NONE,
        &["no-vbell"],
        Kind::Bool,
        OPT_OFF,
        Var::NoVbell,
    ),
    o(
        OLETTER_NONE,
        &["modelines"],
        Kind::Number,
        0,
        Var::Modelines,
    ),
    s(OLETTER_NONE, &["intr"], Some("s"), Func::None),
    o(
        OLETTER_NONE,
        &["wordwrap"],
        Kind::Bool,
        OPT_OFF,
        Var::Wordwrap,
    ),
    o(
        OLETTER_NONE,
        &["show-preproc-errors"],
        Kind::Bool,
        OPT_OFF,
        Var::ShowPreprocError,
    ),
    o(
        OLETTER_NONE,
        &["proc-backspace"],
        Kind::Triple,
        OPT_OFF,
        Var::ProcBackspace,
    ),
    o(
        OLETTER_NONE,
        &["proc-tab"],
        Kind::Triple,
        OPT_OFF,
        Var::ProcTab,
    ),
    o(
        OLETTER_NONE,
        &["proc-return"],
        Kind::Triple,
        OPT_OFF,
        Var::ProcReturn,
    ),
    s(OLETTER_NONE, &["cmd"], None, Func::Cmd),
    s(OLETTER_NONE, &["match-shift"], Some(".d"), Func::MatchShift),
    s(OLETTER_NONE, &["autosave"], Some("s"), Func::None),
    s(OLETTER_NONE, &["end-prompt"], Some("s"), Func::EndPrompt),
];

// ---------------------------------------------------------- user text --

const HELP: &str = "\
Usage: less [OPTION]... [FILE]...
View FILEs (or standard input) one screen at a time; when standard output
is not a terminal the input is copied to standard output.

Options are read from the LESS environment variable first, then from the
command line. An unknown or malformed option is reported and ignored.

  -?, --help                  show this help (as the first file)
  -a, -A, --search-skip-screen  where forward searches start
  -b N, --buffers=N           buffer space per file in KiB
  -B, --auto-buffers          do not allocate buffers automatically
  -c, --clear-screen          repaint by clearing the screen
  -d, --dumb                  suppress the dumb-terminal warning
  -D xCOLOR, --color=xCOLOR   set the color of a text type
  -e, --quit-at-eof           quit the second time end of file is reached
  -E, --QUIT-AT-EOF           quit the first time end of file is reached
  -f, --force                 open non-regular files
  -F, --quit-if-one-screen    quit if the file fits on one screen
  -g, -G, --hilite-search     search highlighting
  -h N, --max-back-scroll=N   backward scroll limit
  -i, --ignore-case           ignore case unless the pattern has uppercase
  -I, --IGNORE-CASE           ignore case in all searches
  -j N, --jump-target=N       screen line (or .fraction) of jump targets
  -J, --status-column         display a status column
  -k FILE, --lesskey-file=FILE  use a compiled lesskey file
  -K, --quit-on-intr          exit on interrupt
  -L, --no-lessopen           ignore the LESSOPEN variable
  -m, --long-prompt           medium prompt
  -M, --LONG-PROMPT           long prompt
  -n, --line-numbers          do not track line numbers
  -N, --LINE-NUMBERS          display a line number on each line
  -o FILE, --log-file=FILE    copy piped input to FILE
  -O FILE, --LOG-FILE=FILE    copy piped input to FILE, overwriting it
  -p PATTERN, --pattern=PATTERN  start at the first match of PATTERN
  -P PROMPT, --prompt=PROMPT  define a prompt (prefix s, m, M, = or h)
  -q, -Q, --quiet, --silent   ring the bell less often / never
  -r, -R, --raw-control-chars output control characters / ANSI colors raw
  -s, --squeeze-blank-lines   squeeze multiple blank lines into one
  -S, --chop-long-lines       chop long lines instead of wrapping them
  -t TAG, --tag=TAG           view the file containing TAG
  -T FILE, --tag-file=FILE    use FILE as the tags file
  -u, -U, --underline-special backspace and carriage return handling
  -V, --version               display version information and exit
  -w, -W, --hilite-unread     highlight the first new line after scrolling
  -x N[,...], --tabs=N[,...]  set tab stops
  -X, --no-init               do not send terminal init/deinit strings
  -y N, --max-forw-scroll=N   forward scroll limit
  -z N, --window=N, -N        set the scrolling window size
  -\" CC, --quotes=CC          set the filename quote characters
  -~, --tilde                 do not show tildes after end of file
  -# N, --shift=N             horizontal scroll amount (or .fraction)
      --file-size             determine the file size when it is opened
      --follow-name           F command follows the file by name
      --header=L[,C[,N]]      freeze header lines and columns
      --incsearch             search as the pattern is typed
      --line-num-width=N      width of the line number field (default 7)
      --modelines=N           lines to read looking for vim modelines
      --mouse                 scroll with the mouse wheel
      --no-histdups           drop duplicate search history entries
      --no-keypad             do not send keypad init/deinit strings
      --rscroll=C             character marking chopped lines (default >)
      --status-col-width=N    width of the status column (default 2)
      --status-line           highlight whole lines for marks
      --use-color             enable colored text
      --wordwrap              wrap lines at spaces
  The other less 710 long options are accepted as well: --autosave,
  --cmd, --emouse, --end-prompt, --exit-follow-on-close, --form-feed,
  --hilite-target, --intr, --lesskey-content, --lesskey-src,
  --match-shift, --no-edit-warn, --no-number-headers, --no-paste,
  --no-search-headers, --no-search-header-lines,
  --no-search-header-columns, --no-vbell, --old-bot, --past-eof,
  --proc-backspace, --proc-return, --proc-tab, --redraw-on-quit, --rmouse,
  --save-marks, --search-options, --show-preproc-errors, --use-backslash,
  --wheel-lines.

  +CMD                        run CMD when the first file opens (+G, +/PAT)
  ++CMD                       run CMD whenever a file opens

Pager keys: SPACE f b ENTER j k d u g G p / ? n N :n :p :x = q
";

/// optfunc.c `opt__V`: the version block goes to stdout and less exits.
const VERSION_TEXT: &str = "less 710 (POSIX regular expressions)\n\
Copyright (C) 1984-2026  Mark Nudelman\n\
\n\
less comes with NO WARRANTY, to the extent permitted by law.\n\
For information about the terms of redistribution,\n\
see the file named README in the less distribution.\n\
Home page: https://greenwoodsoftware.com/less\n";

/// prompt.c prototypes. The `?x`/`%x`/`.`/`:` template language is the
/// less prompt language (see `pr_expand`); a translation must keep it.
const S_PROTO: &str = r"?n?f%f .?m(%T %i of %m) ..?e(END) ?x- Next\: %x..%t";
const M_PROTO: &str =
    r"?n?f%f .?m(%T %i of %m) ..?e(END) ?x- Next\: %x.:?pB%pB\%:byte %bB?s/%s...%t";
const BIG_M_PROTO: &str = r"?f%f .?n?m(%T %i of %m) ..?ltlines %lt-%lb?L/%L. :byte %bB?s/%s. .?e(END) ?x- Next\: %x.:?pB%pB\%..?c (column %c).%t";
const E_PROTO: &str = r"?f%f .?m(%T %i of %m) .?ltlines %lt-%lb?L/%L. .byte %bB?s/%s. ?e(END) :?pB%pB\%..?c (column %c).%t";
const H_PROTO: &str =
    r"HELP -- ?eEND -- Press g to see it again:Press RETURN for more., or q when done";

fn value_required(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "command.less.error.value_required",
        "Value is required after {option}",
        option = option
    )
}

fn no_such_option(ctx: &Ctx, option: &str) -> String {
    tr!(
        ctx,
        "command.less.error.no_such_option",
        "There is no {option} option (\"less --help\" for help)",
        option = option
    )
}

fn missing_filename(ctx: &Ctx) -> String {
    tr!(
        ctx,
        "command.less.error.missing_filename",
        "Missing filename (\"less --help\" for help)"
    )
}

fn pattern_not_found(ctx: &Ctx) -> String {
    tr!(
        ctx,
        "command.less.error.pattern_not_found",
        "Pattern not found"
    )
}

// ------------------------------------------------------------ settings --

/// The parsed option state: opttbl.c variables plus what the string
/// option handlers record.
struct Settings {
    vars: [i32; VAR_COUNT],
    unsupported: Vec<bool>,
    prproto: [String; 3],
    eqproto: String,
    hproto: String,
    eprproto: [Option<String>; 3],
    rscroll: Option<char>,
    tabstops: Vec<usize>,
    tabdefault: usize,
    /// ungetsc() queue of first-file commands (`+cmd`, `-p`).
    first_cmds: VecDeque<String>,
    every_first_cmd: Option<String>,
    first_cmd_at_prompt: Option<String>,
    dohelp: bool,
    jump_sline_arg: i32,
    tagoption: Option<String>,
    tags: String,
    logfile: Option<String>,
    force_logfile: bool,
    /// --search-options R (no regex) and W (wrap).
    search_no_regex: bool,
    search_wrap: bool,
}

impl Settings {
    fn new(ctx: &Ctx) -> Settings {
        let mut vars = [0i32; VAR_COUNT];
        for opt in OPTIONS {
            if opt.var != Var::None {
                vars[opt.var as usize] = opt.default;
            }
        }
        Settings {
            vars,
            unsupported: vec![false; OPTIONS.len()],
            prproto: [
                i18n::text(ctx, "command.less.prompt.short", S_PROTO),
                i18n::text(ctx, "command.less.prompt.medium", M_PROTO),
                i18n::text(ctx, "command.less.prompt.long", BIG_M_PROTO),
            ],
            eqproto: i18n::text(ctx, "command.less.prompt.equals", E_PROTO),
            hproto: i18n::text(ctx, "command.less.prompt.help", H_PROTO),
            eprproto: [None, None, None],
            rscroll: Some('>'),
            tabstops: vec![0],
            tabdefault: 8,
            first_cmds: VecDeque::new(),
            every_first_cmd: None,
            first_cmd_at_prompt: None,
            dohelp: false,
            jump_sline_arg: 0,
            tagoption: None,
            tags: "tags".to_string(),
            logfile: None,
            force_logfile: false,
            search_no_regex: false,
            search_wrap: false,
        }
    }

    fn get(&self, v: Var) -> i32 {
        self.vars[v as usize]
    }

    fn set(&mut self, v: Var, value: i32) {
        if v != Var::None {
            self.vars[v as usize] = value;
        }
    }
}

/// less's `error()` outside the pager (output.c): stderr until main.c's
/// `set_output(1)`, stdout after it.
#[derive(Default)]
struct Sink {
    to_stdout: bool,
    errmsgs: usize,
}

impl Sink {
    fn error(&mut self, io: &mut Io, msg: &str) {
        self.errmsgs += 1;
        let w: &mut dyn Write = if self.to_stdout {
            &mut *io.stdout
        } else {
            &mut *io.stderr
        };
        let _ = w.write_all(msg.as_bytes());
        let _ = w.write_all(b"\n");
    }
}

// ------------------------------------------------------------- scanning --

/// charset.c `prchar` for an option byte.
fn prchar(c: u8) -> String {
    if (0x20..0x7f).contains(&c) {
        (c as char).to_string()
    } else if c == 0x1b {
        "ESC".to_string()
    } else if c < 0x80 {
        format!("^{}", (c ^ 0x40) as char)
    } else {
        format!("<{c:02X}>")
    }
}

/// option.c `propt`: the printable name of an option letter.
fn propt(c: u8) -> String {
    format!("-{}", prchar(c))
}

/// option.c `opt_desc`.
fn opt_desc(o: &OptDef) -> String {
    if o.letter == OLETTER_NONE {
        format!("--{}", o.names[0])
    } else {
        format!("-{} (--{})", o.letter as char, o.names[0])
    }
}

fn flip_triple(val: i32, lc: bool) -> i32 {
    if lc {
        if val == OPT_ON {
            OPT_OFF
        } else {
            OPT_ON
        }
    } else if val == OPT_ONPLUS {
        OPT_OFF
    } else {
        OPT_ONPLUS
    }
}

/// opttbl.c `findopt`: by letter, also the uppercase letter of a triple.
fn findopt(c: u8) -> Option<usize> {
    OPTIONS.iter().position(|o| {
        o.letter != OLETTER_NONE
            && (o.letter == c || (o.kind == Kind::Triple && o.letter.to_ascii_uppercase() == c))
    })
}

/// main.c `sprefix`: how many leading characters of the table name `s`
/// the typed `ps` matches (with the uppercase rule of the triple form).
fn sprefix(ps: &[u8], s: &[u8], uppercase: bool) -> usize {
    let mut len = 0usize;
    for (k, &table) in s.iter().enumerate() {
        let mut c = ps.get(k).copied().unwrap_or(0);
        if uppercase {
            if len == 0 && c.is_ascii_lowercase() {
                return 0;
            }
            c = c.to_ascii_lowercase();
        }
        let sc = if len > 0 {
            table.to_ascii_lowercase()
        } else {
            table
        };
        if c != sc {
            break;
        }
        len += 1;
    }
    len
}

fn is_optchar(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'-'
}

/// opttbl.c `findopt_name`: (option, matched length, ambiguous).
fn findopt_name(name: &[u8]) -> (Option<usize>, usize, bool) {
    let mut maxo = None;
    let mut maxlen = 0usize;
    let mut ambig = false;
    let mut exact = false;
    for (idx, opt) in OPTIONS.iter().enumerate() {
        for oname in opt.names {
            for uppercase in [false, true] {
                let len = sprefix(name, oname.as_bytes(), uppercase);
                if len == 0 || is_optchar(name.get(len).copied().unwrap_or(0)) {
                    continue;
                }
                if !exact && len == maxlen {
                    ambig = true;
                } else if len > maxlen {
                    maxo = Some(idx);
                    maxlen = len;
                    ambig = false;
                    exact = len == oname.len();
                }
                if opt.kind != Kind::Triple {
                    break;
                }
            }
        }
    }
    if ambig {
        return (None, 0, true);
    }
    (maxo, maxlen, false)
}

#[derive(Clone, Copy)]
enum NumError {
    Overflow,
    Neg,
    Missing,
}

/// option.c `num_error`.
fn num_error(ctx: &Ctx, io: &mut Io, sink: &mut Sink, printopt: &str, e: NumError) {
    let msg = match e {
        NumError::Overflow => tr!(
            ctx,
            "command.less.error.number_too_large",
            "Number too large in {option}",
            option = printopt
        ),
        NumError::Neg => tr!(
            ctx,
            "command.less.error.negative_number",
            "Negative number not allowed in {option}",
            option = printopt
        ),
        NumError::Missing => tr!(
            ctx,
            "command.less.error.number_required",
            "Number is required after {option}",
            option = printopt
        ),
    };
    sink.error(io, &msg);
}

/// output.c `lstrtoic` (radix 10): (value, end, overflowed).
fn lstrtoic(b: &[u8], start: usize) -> (i32, usize, bool) {
    let mut val: i32 = 0;
    let mut overflow = false;
    let mut p = start;
    while let Some(d) = b.get(p).filter(|c| c.is_ascii_digit()) {
        match val
            .checked_mul(10)
            .and_then(|v| v.checked_add(i32::from(d - b'0')))
        {
            Some(v) if !overflow => val = v,
            _ => overflow = true,
        }
        p += 1;
    }
    (val, p, overflow)
}

/// option.c `getnumc`. `pos` moves past the number on success and on
/// overflow, exactly where less moves `*sp`; on the other errors the scan
/// resumes at the offending characters.
fn getnumc(
    b: &[u8],
    pos: &mut usize,
    printopt: &str,
    neg_ok: bool,
    ctx: &Ctx,
    io: &mut Io,
    sink: &mut Sink,
) -> Option<i32> {
    let mut s = *pos;
    while matches!(b.get(s), Some(b' ' | b'\t')) {
        s += 1;
    }
    let mut neg = false;
    if b.get(s) == Some(&b'-') {
        if !neg_ok {
            num_error(ctx, io, sink, printopt, NumError::Neg);
            return None;
        }
        neg = true;
        s += 1;
    }
    if !matches!(b.get(s), Some(b'0'..=b'9')) {
        num_error(ctx, io, sink, printopt, NumError::Missing);
        return None;
    }
    let (n, end, overflow) = lstrtoic(b, s);
    *pos = end;
    if overflow {
        num_error(ctx, io, sink, printopt, NumError::Overflow);
        return None;
    }
    Some(if neg { -n } else { n })
}

/// option.c `getfraction`: whether the text after `.` holds a fraction.
fn has_fraction(b: &[u8]) -> bool {
    let start = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
    b.get(start).is_some_and(u8::is_ascii_digit)
}

/// option.c `optstring`: the value of a string option, ending at `$`, at
/// the first character the option's validchars reject, or at the end.
#[allow(clippy::too_many_arguments)]
fn optstring(
    b: &[u8],
    start: usize,
    printopt: &str,
    valid: Option<&str>,
    use_backslash: bool,
    ctx: &Ctx,
    io: &mut Io,
    sink: &mut Sink,
) -> Option<(String, usize)> {
    if start >= b.len() {
        sink.error(io, &value_required(ctx, printopt));
        return None;
    }
    let at = |v: &[u8], k: usize| v.get(k).copied().unwrap_or(0);
    let vc = valid.map(str::as_bytes);
    let mut vi = 0usize;
    let mut out: Vec<u8> = Vec::new();
    let mut p = start;
    while p < b.len() {
        let c = b[p];
        if use_backslash && c == b'\\' && p + 1 < b.len() {
            // take the next character literally
            p += 1;
        } else {
            if let Some(v) = vc {
                if at(v, vi) == b's' {
                    if c == b' ' {
                        break;
                    }
                } else if c == b'-' {
                    if at(v, vi) != b'-' {
                        break;
                    }
                    vi += 1;
                } else if c == b'.' {
                    if at(v, vi) == b'-' {
                        vi += 1;
                    }
                    if at(v, vi) != b'.' {
                        break;
                    }
                    vi += 1;
                } else if c == b',' {
                    if at(v, vi) == 0 || at(v, vi + 1) != b',' {
                        break;
                    }
                } else if c.is_ascii_digit() {
                    while at(v, vi) == b'-' || at(v, vi) == b'.' {
                        vi += 1;
                    }
                    if at(v, vi) != b'd' {
                        break;
                    }
                } else {
                    break;
                }
            }
            if c == END_OPTION_STRING {
                break;
            }
        }
        out.push(b[p]);
        p += 1;
    }
    Some((String::from_utf8_lossy(&out).into_owned(), p))
}

/// `Some(rc)` when an option ended the run (`-V`).
type Exit = Option<u32>;

/// option.c `scan_option` and its pending-value state (`pendopt`).
struct Scanner {
    pendopt: Option<usize>,
}

impl Scanner {
    #[allow(clippy::too_many_arguments)]
    fn scan_option(
        &mut self,
        arg: &str,
        is_env: bool,
        st: &mut Settings,
        sink: &mut Sink,
        io: &mut Io,
        ctx: &Ctx,
    ) -> Exit {
        let b = arg.as_bytes();
        if let Some(pi) = self.pendopt.take() {
            // The previous option wanted a value: this whole word is it.
            let opt = &OPTIONS[pi];
            if !st.unsupported[pi] {
                match opt.kind {
                    Kind::Str => return handle(opt.func, Some(arg), st, sink, io, ctx),
                    Kind::Number => {
                        let mut pos = 0usize;
                        let desc = opt_desc(opt);
                        if let Some(n) = getnumc(b, &mut pos, &desc, opt.negok, ctx, io, sink) {
                            st.set(opt.var, n);
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }

        let mut set_default = false;
        let mut optname: Option<usize> = None;
        let mut p = 0usize;
        while p < b.len() {
            let mut optc = b[p];
            p += 1;
            match optc {
                b' ' | b'\t' | END_OPTION_STRING => continue,
                b'-' => {
                    if b.get(p) == Some(&b'-') {
                        p += 1;
                        optname = Some(p);
                    }
                    set_default = b.get(p) == Some(&b'+');
                    if set_default {
                        p += 1;
                    }
                    if optname.is_none() {
                        continue;
                    }
                    optname = Some(p);
                }
                b'+' => {
                    // +cmd: a command run when the first file opens; ++cmd:
                    // when every file opens.
                    let use_backslash = st.get(Var::UseBackslash) != 0;
                    let printopt = propt(b'+');
                    // no value: optstring reported it and this word is done
                    let (cmd, end) =
                        optstring(b, p, &printopt, None, use_backslash, ctx, io, sink)?;
                    p = end;
                    match cmd.strip_prefix('+') {
                        Some(every) => st.every_first_cmd = Some(every.to_string()),
                        None => st.first_cmds.push_back(cmd),
                    }
                    continue;
                }
                b'0'..=b'9' => {
                    // the "more" compatible -<number> spelling of -z
                    p -= 1;
                    optc = b'z';
                }
                _ => {}
            }

            let (oi, printopt, lc) = if let Some(start) = optname.take() {
                let printopt = String::from_utf8_lossy(&b[start..]).into_owned();
                let lc = b.get(start).is_some_and(u8::is_ascii_lowercase);
                let (mut found, len, ambig) = findopt_name(&b[start..]);
                p = start + len;
                match b.get(p) {
                    None | Some(b' ') => {}
                    Some(b'=') => {
                        if let Some(i) = found {
                            if !matches!(OPTIONS[i].kind, Kind::Str | Kind::Number) {
                                let msg = tr!(
                                    ctx,
                                    "command.less.error.option_no_equals",
                                    "The --{option} option should not be followed by =",
                                    option = printopt
                                );
                                sink.error(io, &msg);
                                return None;
                            }
                        }
                        p += 1;
                    }
                    Some(_) => found = None,
                }
                let Some(i) = found else {
                    let option = format!("--{printopt}");
                    let msg = if ambig {
                        tr!(
                            ctx,
                            "command.less.error.ambiguous_option",
                            "{option} is an ambiguous abbreviation (\"less --help\" for help)",
                            option = option
                        )
                    } else {
                        no_such_option(ctx, &option)
                    };
                    sink.error(io, &msg);
                    return None;
                };
                (i, printopt, lc)
            } else {
                let printopt = propt(optc);
                let Some(i) = findopt(optc) else {
                    sink.error(io, &no_such_option(ctx, &printopt));
                    return None;
                };
                (i, printopt, optc.is_ascii_lowercase())
            };

            let opt = &OPTIONS[oi];
            let unsupported = st.unsupported[oi];
            let mut value: Option<String> = None;
            match opt.kind {
                Kind::Bool => {
                    if !unsupported {
                        let v = if set_default {
                            opt.default
                        } else {
                            i32::from(opt.default == 0)
                        };
                        st.set(opt.var, v);
                    }
                }
                Kind::Triple => {
                    if !unsupported {
                        let v = if set_default {
                            opt.default
                        } else if is_env && opt.var == Var::Ctldisp {
                            // -r in an environment variable means -R
                            OPT_ONPLUS
                        } else {
                            flip_triple(opt.default, lc)
                        };
                        st.set(opt.var, v);
                    }
                }
                Kind::Str => {
                    if p >= b.len() {
                        self.pendopt = Some(oi);
                        return None;
                    }
                    while b.get(p) == Some(&b' ') {
                        p += 1;
                    }
                    let use_backslash = st.get(Var::UseBackslash) != 0;
                    let (v, end) =
                        optstring(b, p, &printopt, opt.valid, use_backslash, ctx, io, sink)?;
                    value = Some(v);
                    p = end;
                }
                Kind::Number => {
                    if p >= b.len() {
                        self.pendopt = Some(oi);
                        return None;
                    }
                    if !unsupported {
                        if let Some(n) = getnumc(b, &mut p, &printopt, opt.negok, ctx, io, sink) {
                            st.set(opt.var, n);
                        }
                    }
                }
                Kind::NoVar => {}
            }
            if opt.func != Func::None && !unsupported {
                if let Some(rc) = handle(opt.func, value.as_deref(), st, sink, io, ctx) {
                    return Some(rc);
                }
            }
        }
        None
    }
}

/// optfunc.c `toggle_fraction` at INIT: a number, or a `.fraction`.
fn parse_fraction_or_number(
    s: &str,
    printopt: &str,
    neg_ok: bool,
    ctx: &Ctx,
    io: &mut Io,
    sink: &mut Sink,
) -> Option<i32> {
    let b = s.as_bytes();
    if let Some(rest) = b.strip_prefix(b".") {
        if !has_fraction(rest) {
            let msg = tr!(
                ctx,
                "command.less.error.invalid_fraction",
                "Invalid fraction in {option}",
                option = printopt
            );
            sink.error(io, &msg);
        }
        return None;
    }
    let mut pos = 0usize;
    getnumc(b, &mut pos, printopt, neg_ok, ctx, io, sink)
}

/// optfunc.c `set_tabs`.
fn set_tabs(st: &mut Settings, s: &str) {
    let b = s.as_bytes();
    let mut tabs = vec![0usize];
    let mut p = 0usize;
    loop {
        while b.get(p) == Some(&b' ') {
            p += 1;
        }
        let mut n: usize = 0;
        let mut overflow = false;
        while let Some(d) = b.get(p).filter(|c| c.is_ascii_digit()) {
            match n
                .checked_mul(10)
                .and_then(|v| v.checked_add(usize::from(d - b'0')))
            {
                Some(v) if v <= i32::MAX as usize => n = v,
                _ => overflow = true,
            }
            p += 1;
        }
        if !overflow && n > *tabs.last().unwrap_or(&0) {
            tabs.push(n);
        }
        while b.get(p) == Some(&b' ') {
            p += 1;
        }
        if p >= b.len() || b[p] != b',' {
            break;
        }
        p += 1;
    }
    if tabs.len() < 2 {
        return;
    }
    st.tabdefault = tabs[tabs.len() - 1] - tabs[tabs.len() - 2];
    st.tabstops = tabs;
}

/// optfunc.c `color_from_namechar`: Some(is a color attribute).
fn color_namechar(c: u8) -> Option<bool> {
    match c {
        b'A'
        | b'B'
        | b'C'
        | b'E'
        | b'H'
        | b'J'
        | b'M'
        | b'N'
        | b'O'
        | b'P'
        | b'R'
        | b'S'
        | b'T'
        | b'W'
        | b'1'..=b'5' => Some(true),
        b'n' | b's' | b'd' | b'u' | b'k' => Some(false),
        _ => None,
    }
}

/// screen.c `parse_color` != CT_NULL.
fn parse_color_ok(s: &[u8]) -> bool {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    // strchr("*~_&dsul", c) also matches the terminating NUL
    let is_attr = |c: u8| c == 0 || b"*~_&dsul".contains(&c);
    let color4 = |c: u8| c != 0 && b"krgybmcwKRGYBMCW-".contains(&c);
    let mut i = usize::from(at(0) == b'+');
    if is_attr(at(i)) {
        return true;
    }
    if color4(at(i)) && (is_attr(at(i + 1)) || color4(at(i + 1))) {
        return true;
    }
    // 6-bit colors: N[.N], "-" meaning no change
    let color6 = |i: &mut usize| -> bool {
        match at(*i) {
            0 => true,
            b'-' => {
                *i += 1;
                true
            }
            _ => {
                let (_, end, overflow) = lstrtoic(s, *i);
                let ok = !overflow && end != *i;
                *i = end;
                ok
            }
        }
    };
    let fg_ok = at(i) == b'.' || color6(&mut i);
    if !fg_ok {
        return false;
    }
    if at(i) != b'.' {
        return true;
    }
    i += 1;
    color6(&mut i)
}

/// decode.c `parse_csl_bitmap` for --emouse: report unknown and ambiguous
/// names.
fn check_emouse(s: &str, ctx: &Ctx, io: &mut Io, sink: &mut Sink) {
    const NAMES: [&str; 13] = [
        "hscroll", "vscroll", "hdrag", "vdrag", "lclick", "rclick", "scroll", "drag", "hmove",
        "vmove", "move", "click", "all",
    ];
    if s == "-" {
        return;
    }
    for word in s.split(',') {
        let word = word.trim_matches(' ');
        if word.is_empty() {
            continue;
        }
        let hits = NAMES.iter().filter(|n| n.starts_with(word)).count();
        if hits == 1 {
            continue;
        }
        let msg = if hits > 1 {
            tr!(
                ctx,
                "command.less.error.csl_ambiguous",
                "{option}: ambiguous name \"{name}\"",
                option = "--emouse",
                name = word
            )
        } else {
            tr!(
                ctx,
                "command.less.error.csl_invalid",
                "{option}: invalid name \"{name}\"",
                option = "--emouse",
                name = word
            )
        };
        sink.error(io, &msg);
    }
}

/// The INIT case of the option handlers (optfunc.c).
fn handle(
    func: Func,
    s: Option<&str>,
    st: &mut Settings,
    sink: &mut Sink,
    io: &mut Io,
    ctx: &Ctx,
) -> Exit {
    let text = s.unwrap_or("");
    match func {
        Func::None => {}
        Func::Version => {
            let _ = io.stdout.write_all(VERSION_TEXT.as_bytes());
            return Some(0);
        }
        Func::Help => st.dohelp = true,
        Func::Pattern => st.first_cmds.push_back(format!("/{text}")),
        Func::Prompt => {
            let (slot, rest) = match text.as_bytes().first() {
                Some(b's') => (0, &text[1..]),
                Some(b'm') => (1, &text[1..]),
                Some(b'M') => (2, &text[1..]),
                Some(b'=') => (3, &text[1..]),
                Some(b'h') => (4, &text[1..]),
                Some(b'w') => (5, &text[1..]),
                _ => (0, text),
            };
            match slot {
                0..=2 => st.prproto[slot] = rest.to_string(),
                3 => st.eqproto = rest.to_string(),
                4 => st.hproto = rest.to_string(),
                _ => {} // the F-command wait prompt; there is no F mode here
            }
        }
        Func::EndPrompt => {
            let (slot, rest) = match text.as_bytes().first() {
                Some(b's') => (0, &text[1..]),
                Some(b'm') => (1, &text[1..]),
                Some(b'M') => (2, &text[1..]),
                _ => (0, text),
            };
            st.eprproto[slot] = (rest != "-").then(|| rest.to_string());
        }
        Func::Tabs => set_tabs(st, text),
        Func::Rscroll => {
            // charset.c setfmt with the "*s>" default: an optional "*x"
            // attribute prefix, then the marker ("-" turns it off).
            let fmt = if text.is_empty() { "*s>" } else { text };
            let fmt = if fmt.len() > 1 && fmt.starts_with('*') {
                fmt.get(2..).unwrap_or("")
            } else {
                fmt
            };
            st.rscroll = if fmt == "-" {
                None
            } else {
                Some(fmt.chars().next().unwrap_or('>'))
            };
        }
        Func::Quote => {
            if text.len() > 2 {
                let msg = tr!(
                    ctx,
                    "command.less.error.quotes_length",
                    "-\" must be followed by 1 or 2 chars"
                );
                sink.error(io, &msg);
            }
        }
        Func::LinenumWidth => {
            if st.get(Var::LinenumWidth) > MAX_LINENUM_WIDTH {
                let msg = tr!(
                    ctx,
                    "command.less.error.linenum_width_too_large",
                    "Line number width must not be larger than {max}",
                    max = MAX_LINENUM_WIDTH
                );
                sink.error(io, &msg);
                st.set(Var::LinenumWidth, MIN_LINENUM_WIDTH);
            }
        }
        Func::StatusColWidth => {
            if st.get(Var::StatusColWidth) > MAX_STATUSCOL_WIDTH {
                let msg = tr!(
                    ctx,
                    "command.less.error.status_col_width_too_large",
                    "Status column width must not be larger than {max}",
                    max = MAX_STATUSCOL_WIDTH
                );
                sink.error(io, &msg);
                st.set(Var::StatusColWidth, 2);
            }
        }
        Func::JumpTarget => {
            if let Some(n) = parse_fraction_or_number(text, "-j", true, ctx, io, sink) {
                st.jump_sline_arg = n;
            }
        }
        Func::Shift => {
            let _ = parse_fraction_or_number(text, "-#", false, ctx, io, sink);
        }
        Func::MatchShift => {
            let _ = parse_fraction_or_number(text, "--match-shift", false, ctx, io, sink);
        }
        Func::SearchType => {
            let mut no_regex = false;
            let mut wrap = false;
            for c in text.bytes() {
                match c {
                    b'E'
                    | b'e'
                    | 0x05
                    | b'F'
                    | b'f'
                    | 0x06
                    | b'K'
                    | b'k'
                    | 0x0b
                    | b'N'
                    | b'n'
                    | 0x0e
                    | b'^'
                    | b'1'..=b'5' => {}
                    b'R' | b'r' | 0x12 => no_regex = true,
                    b'W' | b'w' | 0x17 => wrap = true,
                    b'-' => {
                        no_regex = false;
                        wrap = false;
                    }
                    _ => {
                        let msg = tr!(
                            ctx,
                            "command.less.error.invalid_search_option",
                            "invalid search option '{option}'",
                            option = prchar(c)
                        );
                        sink.error(io, &msg);
                        return None;
                    }
                }
            }
            st.search_no_regex = no_regex;
            st.search_wrap = wrap;
        }
        Func::Color => {
            let name = text.as_bytes().first().copied().unwrap_or(0);
            let Some(is_color) = color_namechar(name) else {
                let msg = tr!(
                    ctx,
                    "command.less.error.invalid_color_specifier",
                    "Invalid color specifier '{spec}'",
                    spec = prchar(name)
                );
                sink.error(io, &msg);
                return None;
            };
            if is_color && st.get(Var::UseColor) == 0 {
                let msg = tr!(
                    ctx,
                    "command.less.error.use_color_first",
                    "Set --use-color before changing colors"
                );
                sink.error(io, &msg);
                return None;
            }
            let rest = text.get(1..).unwrap_or("");
            // line.c set_color_map: AT_NORMAL has no color slot, a slot
            // holds 11 bytes, and a non-empty string must parse.
            let ok = name != b'n'
                && rest.len() < 12
                && (rest.is_empty() || parse_color_ok(rest.as_bytes()));
            if !ok {
                let msg = tr!(
                    ctx,
                    "command.less.error.invalid_color_string",
                    "Invalid color string \"{color}\"",
                    color = rest
                );
                sink.error(io, &msg);
            }
        }
        Func::Emouse => check_emouse(text, ctx, io, sink),
        Func::Lesskey => {
            // decode.c lesskey(): a compiled file starts with the
            // "\0M+G" magic; the old format must end with a NUL in one of
            // its last two bytes; anything shorter than 3 bytes is bad.
            let ok = fsutil::read_operand_all(ctx, text)
                .map(|d| {
                    d.len() >= 3
                        && (d.starts_with(b"\0M+G") || d[d.len() - 1] == 0 || d[d.len() - 2] == 0)
                })
                .unwrap_or(false);
            if !ok {
                let msg = tr!(
                    ctx,
                    "command.less.error.lesskey_file",
                    "Cannot use lesskey file \"{file}\"",
                    file = text
                );
                sink.error(io, &msg);
            }
        }
        Func::LesskeySrc => {
            if fsutil::read_operand_all(ctx, text).is_err() {
                let msg = tr!(
                    ctx,
                    "command.less.error.lesskey_src",
                    "Cannot use lesskey source file \"{file}\"",
                    file = text
                );
                sink.error(io, &msg);
            }
        }
        Func::LogFile => st.logfile = Some(text.to_string()),
        Func::LogFileForce => {
            st.force_logfile = true;
            st.logfile = Some(text.to_string());
        }
        Func::Tag => st.tagoption = Some(text.to_string()),
        Func::TagFile => st.tags = text.to_string(),
        Func::Cmd => st.first_cmd_at_prompt = Some(text.to_string()),
    }
    None
}

/// option.c `init_unsupport`: the options named in LESS_UNSUPPORT are
/// still parsed (their arguments consumed) but have no effect.
fn init_unsupport(ctx: &Ctx, io: &mut Io, st: &mut Settings, sink: &mut Sink) {
    let Some(v) = ctx.env.get("LESS_UNSUPPORT") else {
        return;
    };
    let v = v.to_string_lossy().into_owned();
    let b = v.as_bytes();
    let mut p = 0usize;
    loop {
        while matches!(b.get(p), Some(b' ' | b'\t')) {
            p += 1;
        }
        if p >= b.len() {
            break;
        }
        let token_start = p;
        let found = if b[p] == b'-' && b.get(p + 1) == Some(&b'-') {
            p += 2;
            if p >= b.len() {
                None
            } else {
                let (found, len, _) = findopt_name(&b[p..]);
                p += len;
                found
            }
        } else {
            if b[p] == b'-' {
                p += 1;
            }
            match b.get(p) {
                None => None,
                Some(&c) => {
                    p += 1;
                    findopt(c)
                }
            }
        };
        match found {
            Some(i) => st.unsupported[i] = true,
            None => {
                let msg = tr!(
                    ctx,
                    "command.less.error.unsupport_invalid",
                    "invalid option in LESS_UNSUPPORT: {option}",
                    option = String::from_utf8_lossy(&b[token_start..])
                );
                sink.error(io, &msg);
            }
        }
    }
}

/// main.c `isoptstring`.
fn is_optstring(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 1 && (b[0] == b'-' || b[0] == b'+')
}

// --------------------------------------------------------------- inputs --

/// One ifile (ifile.c): a named input, or the built-in help text.
#[derive(Clone)]
struct Ifile {
    name: String,
    is_help: bool,
    /// lrealpath() identity used to merge repeated operands.
    key: String,
}

fn ifile_key(ctx: &Ctx, name: &str) -> String {
    if name == "-" {
        return "-".to_string();
    }
    std::fs::canonicalize(fsutil::resolve(ctx, name))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| name.to_string())
}

fn stdin_ifile() -> Ifile {
    Ifile {
        name: "-".to_string(),
        is_help: false,
        key: "-".to_string(),
    }
}

/// main.c's ifile registration in argv order; a repeated file is one
/// ifile (ifile.c `get_ifile`, keyed by realpath; the shorter name wins).
/// Operands are glob-expanded the way less's MSDOS-family build does.
fn build_ifiles(ctx: &Ctx, st: &Settings, operands: &[String]) -> Vec<Ifile> {
    let mut list: Vec<Ifile> = Vec::new();
    if st.dohelp {
        list.push(Ifile {
            name: "HELP".to_string(),
            is_help: true,
            key: String::new(),
        });
    }
    for arg in operands {
        let names = if glob::contains_wildcard(arg) {
            glob::glob_expand_in(ctx, arg).unwrap_or_else(|| vec![arg.clone()])
        } else {
            vec![arg.clone()]
        };
        for name in names {
            let key = ifile_key(ctx, &name);
            if let Some(existing) = list.iter_mut().find(|f| !f.is_help && f.key == key) {
                if name.len() < existing.name.len() {
                    existing.name = name;
                }
                continue;
            }
            list.push(Ifile {
                name,
                is_help: false,
                key,
            });
        }
    }
    list
}

/// An opened input: standard input, a reader (a file or a synthesized
/// device) or in-memory bytes (the help text, a forced directory).
enum Source {
    Stdin,
    Reader(Box<dyn Read>),
    Bytes(Vec<u8>),
}

fn is_dir_operand(ctx: &Ctx, name: &str) -> bool {
    std::fs::metadata(fsutil::resolve(ctx, name))
        .map(|m| m.is_dir())
        .unwrap_or(false)
}

/// The stat half of filename.c `bad_file`: Ok(regular?) or the stat error.
fn is_regular_operand(ctx: &Ctx, name: &str) -> std::io::Result<bool> {
    if winux_core::path::is_character_device(name) {
        return Ok(false);
    }
    let path = fsutil::resolve(ctx, name);
    if crate::fs_win::is_winux_fifo_path(&path.to_string_lossy()) {
        return Ok(false);
    }
    std::fs::metadata(&path).map(|m| m.is_file())
}

/// edit.c `edit_ifile` up to the open: filename.c `bad_file` (directory,
/// non-regular file unless -f), the open itself (os.c `errno_message`)
/// and the terminal check on standard input.
fn open_ifile(f: &Ifile, st: &Settings, ctx: &Ctx, stdio: &StdioMeta) -> Result<Source, String> {
    if f.is_help {
        return Ok(Source::Bytes(
            i18n::text(ctx, "command.less.usage", HELP).into_bytes(),
        ));
    }
    let force = st.get(Var::ForceOpen) != 0;
    let name = f.name.as_str();
    if name == "-" {
        if !force && stdio.is_tty(0) {
            return Err(tr!(
                ctx,
                "command.less.error.is_terminal",
                "{file} is a terminal (use -f to open it)",
                file = name
            ));
        }
        return Ok(Source::Stdin);
    }
    if !force && is_dir_operand(ctx, name) {
        return Err(tr!(
            ctx,
            "command.less.error.is_directory",
            "{file} is a directory",
            file = name
        ));
    }
    match is_regular_operand(ctx, name) {
        Err(e) => {
            return Err(format!(
                "{name}: {}",
                fsutil::gnu_open_reason(ctx, name, &e, false)
            ))
        }
        Ok(false) if !force => {
            return Err(tr!(
                ctx,
                "command.less.error.not_regular_file",
                "{file} is not a regular file (use -f to see it)",
                file = name
            ));
        }
        Ok(_) => {}
    }
    if is_dir_operand(ctx, name) {
        // -f on a directory: Linux opens it and every read fails, so the
        // input is empty (Windows cannot open a directory as a file).
        return Ok(Source::Bytes(Vec::new()));
    }
    match fsutil::open_read_operand(ctx, name) {
        Ok(r) => Ok(Source::Reader(r)),
        Err(e) => Err(format!(
            "{name}: {}",
            fsutil::gnu_open_reason(ctx, name, &e, false)
        )),
    }
}

fn read_source(src: Source, stdin: &mut dyn Read) -> Vec<u8> {
    let mut buf = Vec::new();
    match src {
        Source::Bytes(b) => return b,
        Source::Stdin => {
            let _ = stdin.read_to_end(&mut buf);
        }
        Source::Reader(mut r) => {
            let _ = r.read_to_end(&mut buf);
        }
    }
    buf
}

/// edit.c `cat_file`, streaming. `false` once stdout refuses bytes (a
/// closed pipe ends less the way SIGPIPE would).
fn copy_source(src: Source, io: &mut Io) -> bool {
    match src {
        Source::Bytes(b) => io.stdout.write_all(&b).is_ok(),
        Source::Stdin => stream(&mut *io.stdin, &mut *io.stdout),
        Source::Reader(mut r) => stream(&mut *r, &mut *io.stdout),
    }
}

fn stream(r: &mut dyn Read, out: &mut dyn Write) -> bool {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => return true,
            Ok(n) => {
                if out.write_all(&buf[..n]).is_err() {
                    return false;
                }
            }
        }
    }
}

// ------------------------------------------------------------- the entry --

pub fn less_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    less_with_meta(args, io, ctx, &StdioMeta::pipe())
}

pub fn less_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> CmdResult {
    let mut st = Settings::new(ctx);
    let mut sink = Sink::default();
    let mut scanner = Scanner { pendopt: None };

    init_unsupport(ctx, io, &mut st, &mut sink);
    if let Some(env) = ctx.env.get("LESS") {
        let env = env.to_string_lossy().into_owned();
        if let Some(rc) = scanner.scan_option(&env, true, &mut st, &mut sink, io, ctx) {
            return Ok(rc);
        }
    }

    // main.c: "--" ends options, POSIXLY_CORRECT (mere presence) ends them
    // at the first file, and a pending value option eats the next word.
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    let mut end_opts = false;
    let mut operands: Vec<String> = Vec::new();
    for arg in args {
        let arg = arg.to_string_lossy().into_owned();
        if arg == "--" {
            end_opts = true;
        } else if !end_opts && (is_optstring(&arg) || scanner.pendopt.is_some()) {
            if let Some(rc) = scanner.scan_option(&arg, false, &mut st, &mut sink, io, ctx) {
                return Ok(rc);
            }
        } else {
            if posixly_correct {
                end_opts = true;
            }
            operands.push(arg);
        }
    }
    if let Some(pi) = scanner.pendopt {
        sink.error(io, &value_required(ctx, &opt_desc(&OPTIONS[pi])));
        return Ok(1);
    }

    let ifiles = build_ifiles(ctx, &st, &operands);
    if !stdio.is_tty(1) {
        return Ok(cat_files(&ifiles, &st, &mut sink, io, ctx, stdio));
    }
    Ok(page(ifiles, st, sink, io, ctx, stdio))
}

/// main.c's not-a-tty branch: `edit_first` (messages on stderr, rc 1 if
/// nothing opens), `set_output(1)`, then `cat_file` / `edit_next` with
/// the later messages in the stdout stream.
fn cat_files(
    ifiles: &[Ifile],
    st: &Settings,
    sink: &mut Sink,
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
) -> u32 {
    let stdin_only = [stdin_ifile()];
    let list: &[Ifile] = if ifiles.is_empty() {
        // edit.c edit_stdin
        if stdio.is_tty(0) {
            sink.error(io, &missing_filename(ctx));
            return 1;
        }
        &stdin_only
    } else {
        ifiles
    };
    let mut opened_any = false;
    for f in list {
        match open_ifile(f, st, ctx, stdio) {
            Err(msg) => sink.error(io, &msg),
            Ok(src) => {
                opened_any = true;
                sink.to_stdout = true;
                if !copy_source(src, io) {
                    return 0;
                }
            }
        }
    }
    if opened_any {
        0
    } else {
        1
    }
}

// ------------------------------------------------------------ the pager --

/// A loaded input: its bytes plus the start offset of every line.
struct Doc {
    data: Vec<u8>,
    starts: Vec<usize>,
}

impl Doc {
    fn new(data: Vec<u8>) -> Doc {
        let mut starts = Vec::new();
        if !data.is_empty() {
            starts.push(0);
            for (i, &c) in data.iter().enumerate() {
                if c == b'\n' && i + 1 < data.len() {
                    starts.push(i + 1);
                }
            }
        }
        Doc { data, starts }
    }

    fn nlines(&self) -> usize {
        self.starts.len()
    }

    fn line(&self, i: usize) -> &[u8] {
        let start = self.starts[i];
        let end = self.starts.get(i + 1).copied().unwrap_or(self.data.len());
        let l = &self.data[start..end];
        l.strip_suffix(b"\n").unwrap_or(l)
    }

    fn len(&self) -> usize {
        self.data.len()
    }

    /// linenum.c `find_linenum`: 1 + the newlines before `pos`.
    fn find_linenum(&self, pos: usize) -> usize {
        1 + self.data[..pos.min(self.data.len())]
            .iter()
            .filter(|&&c| c == b'\n')
            .count()
    }
}

/// One painted screen row and the line it belongs to.
struct Row {
    line: usize,
    text: String,
}

/// Screen size: screen.c `scrsize` falls back to LINES / COLUMNS (the
/// library has no terminal to ask), else 24x80.
fn screen_dim(ctx: &Ctx, var: &str, default: usize) -> usize {
    ctx.env
        .get(var)
        .and_then(|v| v.to_string_lossy().trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(default)
}

/// main.c's tty branch: -t, `edit_first`, the "Press RETURN" pause after
/// startup messages, then the command loop.
fn page(
    mut ifiles: Vec<Ifile>,
    mut st: Settings,
    mut sink: Sink,
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
) -> u32 {
    if let Some(tag) = st.tagoption.clone() {
        if !ifiles.is_empty() {
            let msg = tr!(
                ctx,
                "command.less.error.tag_with_files",
                "No filenames allowed with -t option"
            );
            sink.error(io, &msg);
            return 1;
        }
        match find_tag(ctx, &st.tags, &tag) {
            Ok((file, cmd)) => {
                ifiles.push(Ifile {
                    key: ifile_key(ctx, &file),
                    name: file,
                    is_help: false,
                });
                if let Some(cmd) = cmd {
                    st.first_cmds.push_front(cmd);
                }
            }
            Err(msg) => {
                sink.error(io, &msg);
                return 1;
            }
        }
    }
    if ifiles.is_empty() {
        // edit.c edit_stdin
        if stdio.is_tty(0) {
            sink.error(io, &missing_filename(ctx));
            return 1;
        }
        ifiles.push(stdin_ifile());
    }
    // edit.c edit_first: inputs that do not open are reported (stderr, the
    // screen has not started) and dropped from the list.
    let mut first: Option<Vec<u8>> = None;
    while !ifiles.is_empty() {
        match open_ifile(&ifiles[0], &st, ctx, stdio) {
            Ok(src) => {
                first = Some(read_source(src, &mut *io.stdin));
                break;
            }
            Err(msg) => {
                sink.error(io, &msg);
                ifiles.remove(0);
            }
        }
    }
    let Some(data) = first else {
        return 1;
    };
    let one_screen = st.get(Var::QuitIfOneScreen) != 0 && ifiles.len() == 1;
    let mut pager = Pager {
        st: &st,
        files: ifiles,
        cur: 0,
        doc: Doc::new(data),
        top: 0,
        sc_height: screen_dim(ctx, "LINES", 24).max(2),
        sc_width: screen_dim(ctx, "COLUMNS", 80).max(2),
        swindow: st.get(Var::Swindow),
        half: 0,
        new_file: true,
        one_screen,
        quit: false,
        search: None,
        pending: VecDeque::new(),
        rows: Vec::new(),
    };
    pager.queue_file_commands(true);
    if sink.errmsgs > 0 {
        // main.c: the messages are on the screen; wait before painting over
        let prompt = tr!(
            ctx,
            "command.less.prompt.press_return",
            "Press RETURN to continue "
        );
        let _ = io.stderr.write_all(prompt.as_bytes());
        pager.get_return(io);
        let _ = io.stderr.write_all(b"\n");
    }
    pager.log_input(ctx, io);
    pager.run(io, ctx, stdio)
}

/// tags.c `findctag` over a ctags file: the tagged file and the command
/// that positions on the tag (a line number or a pattern search).
fn find_tag(ctx: &Ctx, tags: &str, tag: &str) -> Result<(String, Option<String>), String> {
    let Ok(data) = fsutil::read_operand_all(ctx, tags) else {
        return Err(tr!(ctx, "command.less.error.no_tags_file", "No tags file"));
    };
    let text = String::from_utf8_lossy(&data);
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(name), Some(file), Some(addr)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if name != tag {
            continue;
        }
        let addr = addr.split(";\"").next().unwrap_or(addr).trim();
        let addr = addr.strip_suffix(';').unwrap_or(addr);
        let cmd = if !addr.is_empty() && addr.bytes().all(|c| c.is_ascii_digit()) {
            Some(format!("{addr}g"))
        } else {
            let pat = addr
                .trim_start_matches(['/', '?'])
                .trim_end_matches(['/', '?']);
            let pat = pat.strip_prefix('^').unwrap_or(pat);
            let pat = pat.strip_suffix('$').unwrap_or(pat);
            let pat = pat.replace("\\/", "/").replace("\\\\", "\\");
            (!pat.is_empty()).then(|| format!("/{}", escape_ere(&pat)))
        };
        return Ok((file.to_string(), cmd));
    }
    Err(tr!(
        ctx,
        "command.less.error.no_such_tag",
        "No such tag in tags file"
    ))
}

fn escape_ere(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\^$.|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// prompt.c `percentage`.
fn percentage(num: usize, den: usize) -> usize {
    if den == 0 {
        0
    } else {
        ((num as u128 * 100) / den as u128) as usize
    }
}

struct Pager<'s> {
    st: &'s Settings,
    files: Vec<Ifile>,
    cur: usize,
    doc: Doc,
    top: usize,
    sc_height: usize,
    sc_width: usize,
    swindow: i32,
    half: usize,
    new_file: bool,
    one_screen: bool,
    quit: bool,
    /// The last search: (pattern, forward).
    search: Option<(String, bool)>,
    /// Ungotten command characters (ungetsc / ungetcc).
    pending: VecDeque<u8>,
    rows: Vec<Row>,
}

impl Pager<'_> {
    fn text_rows(&self) -> usize {
        self.sc_height - 1
    }

    /// screen.c `get_swindow`.
    fn get_swindow(&self) -> usize {
        if self.swindow > 0 {
            self.swindow as usize
        } else {
            (self.sc_height as i64 + i64::from(self.swindow)).max(1) as usize
        }
    }

    fn half_screen(&self) -> usize {
        if self.half > 0 {
            self.half
        } else {
            (self.text_rows() / 2).max(1)
        }
    }

    fn is_help(&self) -> bool {
        self.files[self.cur].is_help
    }

    fn prompt_type(&self) -> usize {
        self.st.get(Var::PrType).clamp(0, 2) as usize
    }

    /// The first-file +cmd / -p commands and the ++cmd every-file command.
    fn queue_file_commands(&mut self, first: bool) {
        let mut cmds: Vec<String> = Vec::new();
        if first {
            cmds.extend(self.st.first_cmds.iter().cloned());
        }
        if let Some(every) = &self.st.every_first_cmd {
            cmds.push(every.clone());
        }
        for c in cmds {
            self.pending.extend(c.bytes());
            self.pending.push_back(END_COMMAND);
        }
    }

    fn getchr(&mut self, io: &mut Io) -> Option<u8> {
        if let Some(c) = self.pending.pop_front() {
            return Some(c);
        }
        let mut b = [0u8; 1];
        match io.stdin.read(&mut b) {
            Ok(1) => Some(b[0]),
            _ => None,
        }
    }

    /// output.c `get_return`: a key other than RETURN/space becomes the
    /// next command.
    fn get_return(&mut self, io: &mut Io) {
        if let Some(c) = self.getchr(io) {
            if !matches!(c, b'\n' | b'\r' | b' ') {
                self.pending.push_front(c);
            }
        }
    }

    /// output.c `error()` on the screen: the message and "(press RETURN)".
    fn interactive_error(&mut self, io: &mut Io, ctx: &Ctx, msg: &str) {
        let press = tr!(
            ctx,
            "command.less.prompt.press_return_short",
            "(press RETURN)"
        );
        let _ = write!(io.stdout, "\r\x1b[K{msg}  {press}");
        self.get_return(io);
        let _ = io.stdout.write_all(b"\r\x1b[K");
    }

    /// edit.c `use_logfile`: -o / -O copy piped standard input to a file.
    fn log_input(&mut self, ctx: &Ctx, io: &mut Io) {
        let Some(name) = self.st.logfile.clone() else {
            return;
        };
        if self.files[self.cur].name != "-" {
            return;
        }
        let exists = std::fs::metadata(fsutil::resolve(ctx, &name)).is_ok();
        let mut append = false;
        if exists && !self.st.force_logfile {
            let question = tr!(
                ctx,
                "command.less.prompt.log_exists",
                "Warning: \"{file}\" exists; Overwrite, Append, Don't log, or Quit? ",
                file = name
            );
            loop {
                let _ = io.stdout.write_all(question.as_bytes());
                let answer = self.getchr(io);
                let _ = io.stdout.write_all(b"\n");
                match answer {
                    Some(b'O' | b'o') => break,
                    Some(b'A' | b'a') => {
                        append = true;
                        break;
                    }
                    Some(b'D' | b'd') => return,
                    Some(b'Q' | b'q') | None => {
                        self.quit = true;
                        return;
                    }
                    _ => {}
                }
            }
        }
        let written = fsutil::open_write_operand(ctx, &name, append)
            .and_then(|mut w| w.write_all(&self.doc.data));
        if written.is_err() {
            let msg = tr!(
                ctx,
                "command.less.error.cannot_write_log",
                "Cannot write to \"{file}\"",
                file = name
            );
            self.interactive_error(io, ctx, &msg);
        }
    }

    /// line.c `plinestart`: the status column, then the line number
    /// right-aligned in --line-num-width columns and one space.
    fn prefix(&self, line: usize, first_row: bool) -> String {
        let mut out = String::new();
        if self.st.get(Var::StatusCol) != 0 {
            let width = self.st.get(Var::StatusColWidth).max(1) as usize;
            out.push_str(&" ".repeat(width));
        }
        if self.st.get(Var::Linenums) == OPT_ONPLUS {
            let width = self.st.get(Var::LinenumWidth).max(0) as usize;
            let num = if first_row {
                (line + 1).to_string()
            } else {
                String::new()
            };
            out.push_str(&format!("{num:>width$} "));
        }
        out
    }

    /// line.c `tab_spaces`.
    fn tab_spaces(&self, col: usize) -> usize {
        let tabs = &self.st.tabstops;
        let last = *tabs.last().unwrap_or(&0);
        if tabs.len() < 2 || col >= last {
            let d = self.st.tabdefault.max(1);
            d - ((col - last) % d)
        } else {
            let i = tabs.iter().rposition(|&t| col >= t).unwrap_or(0);
            tabs[i + 1] - col
        }
    }

    /// The screen rows of line `i`: tabs expanded, control characters in
    /// caret form unless -r/-R, folded at the screen width, or chopped
    /// with the --rscroll marker under -S.
    fn layout_line(&self, i: usize) -> Vec<String> {
        let mut bytes = self.doc.line(i);
        if self.st.get(Var::BsMode) == OPT_OFF {
            // a carriage return before the newline is not shown
            bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        }
        let text = String::from_utf8_lossy(bytes);
        let raw = self.st.get(Var::Ctldisp) != OPT_OFF;
        let mut cells: Vec<char> = Vec::new();
        for ch in text.chars() {
            if ch == '\t' && self.st.get(Var::ProcTab) != OPT_ONPLUS {
                let n = self.tab_spaces(cells.len());
                cells.extend(std::iter::repeat_n(' ', n));
            } else if !raw && ((ch as u32) < 0x20 || ch == '\u{7f}') {
                cells.push('^');
                cells.push(char::from((ch as u8) ^ 0x40));
            } else {
                cells.push(ch);
            }
        }
        let prefix = self.prefix(i, true);
        let width = self.sc_width.saturating_sub(prefix.chars().count()).max(1);
        if self.st.get(Var::Chopline) != 0 {
            let mut row = prefix;
            if cells.len() > width {
                match self.st.rscroll {
                    Some(mark) => {
                        row.extend(&cells[..width - 1]);
                        row.push(mark);
                    }
                    None => row.extend(&cells[..width]),
                }
            } else {
                row.extend(&cells);
            }
            return vec![row];
        }
        if cells.is_empty() {
            return vec![prefix];
        }
        let continuation = self.prefix(i, false);
        let wordwrap = self.st.get(Var::Wordwrap) != 0;
        let mut rows = Vec::new();
        let mut rest = cells.as_slice();
        while !rest.is_empty() {
            let mut end = rest.len().min(width);
            let mut next = end;
            if wordwrap && end < rest.len() {
                if rest[end] == ' ' {
                    // A separator beyond the margin belongs to neither row.
                    while rest.get(next) == Some(&' ') {
                        next += 1;
                    }
                } else if let Some(space) = rest[..end].iter().rposition(|&c| c == ' ') {
                    // Leading indentation alone is not a word boundary.
                    if rest[..space].iter().any(|&c| c != ' ') {
                        end = space + 1;
                        next = end;
                    }
                }
            }
            let mut row = if rows.is_empty() {
                prefix.clone()
            } else {
                continuation.clone()
            };
            row.extend(&rest[..end]);
            rows.push(row);
            rest = &rest[next..];
        }
        rows
    }

    fn is_blank(&self, i: usize) -> bool {
        matches!(self.doc.line(i), b"" | b"\r")
    }

    /// One screen from `top`: the rows and the next undisplayed line.
    fn layout(&self) -> (Vec<Row>, Option<usize>) {
        let mut rows = Vec::new();
        let squeeze = self.st.get(Var::Squeeze) != 0;
        let mut i = self.top;
        let mut prev_blank = false;
        while rows.len() < self.text_rows() && i < self.doc.nlines() {
            let blank = self.is_blank(i);
            if squeeze && blank && prev_blank {
                i += 1;
                continue;
            }
            prev_blank = blank;
            for text in self.layout_line(i) {
                if rows.len() < self.text_rows() {
                    rows.push(Row { line: i, text });
                }
            }
            i += 1;
        }
        let next = (i < self.doc.nlines()).then_some(i);
        (rows, next)
    }

    /// The `top` that puts the last line on the last screen row.
    fn max_top(&self) -> usize {
        let mut used = 0usize;
        let mut t = self.doc.nlines();
        while t > 0 {
            let need = self.layout_line(t - 1).len();
            if used + need > self.text_rows() {
                break;
            }
            used += need;
            t -= 1;
        }
        t
    }

    /// forwback.c `eof_displayed`.
    fn eof_displayed(&self) -> bool {
        self.layout().1.is_none()
    }

    fn entire_file_displayed(&self) -> bool {
        self.top == 0 && self.eof_displayed()
    }

    /// Repaint: the rows, then `~` (or blank, with -~) rows past EOF.
    fn paint(&mut self, io: &mut Io, tildes: bool) {
        let (rows, _) = self.layout();
        let mut out = String::new();
        for r in &rows {
            out.push_str(&r.text);
            out.push('\n');
        }
        if tildes {
            let twiddle = self.st.get(Var::Twiddle) != 0;
            for _ in rows.len()..self.text_rows() {
                if twiddle {
                    out.push('~');
                }
                out.push('\n');
            }
        }
        let _ = io.stdout.write_all(out.as_bytes());
        self.rows = rows;
    }

    /// position.c `position`: the byte offset of the line on screen row
    /// `row`; `row == text_rows()` is BOTTOM_PLUS_ONE (the next line).
    fn position(&self, row: usize) -> Option<usize> {
        if row < self.rows.len() {
            return Some(self.doc.starts[self.rows[row].line]);
        }
        if row == self.text_rows() {
            return self.layout().1.map(|l| self.doc.starts[l]);
        }
        None
    }

    /// prompt.c `curr_byte`.
    fn curr_byte(&self, row: usize) -> usize {
        let mut r = row;
        loop {
            if let Some(p) = self.position(r) {
                return p;
            }
            if r >= self.text_rows() {
                return self.doc.len();
            }
            r += 1;
        }
    }

    /// linenum.c `currline`.
    fn currline(&self, row: usize) -> usize {
        let pos = self.curr_byte(row);
        let n = self.doc.find_linenum(pos);
        if pos == self.doc.len() {
            n.saturating_sub(1)
        } else {
            n
        }
    }

    /// optfunc.c `calc_jump_sline` as a 0-based screen row (-j).
    fn jump_row(&self) -> usize {
        let mut sline = self.st.jump_sline_arg;
        if sline < 0 {
            sline += self.sc_height as i32;
        }
        let sline = sline.max(1).min(self.sc_height as i32 - 1);
        (sline - 1).max(0) as usize
    }

    fn where_row(&self, w: u8) -> usize {
        match w {
            b'm' => (self.sc_height - 1) / 2,
            b'b' => self.text_rows().saturating_sub(1),
            b'B' => self.text_rows(),
            b'j' => self.jump_row(),
            _ => 0,
        }
    }

    fn next_file_name(&self) -> Option<&str> {
        self.files.get(self.cur + 1).map(|f| f.name.as_str())
    }

    /// prompt.c `cond`.
    fn cond(&self, c: u8, row: usize, msg: &str) -> bool {
        let linenums = self.st.get(Var::Linenums) != OPT_OFF;
        match c {
            b'a' => !msg.is_empty(),
            b'b' | b's' | b'B' => true,
            b'e' => self.eof_displayed(),
            b'f' | b'g' => self.files[self.cur].name != "-",
            b'l' | b'd' => linenums && self.currline(row) != 0,
            b'L' | b'D' => linenums,
            b'm' => self.files.len() > 1,
            b'n' => self.new_file,
            b'p' => self.doc.len() > 0,
            b'P' => self.currline(row) != 0 && self.doc.len() > 0,
            b'x' => self.next_file_name().is_some(),
            _ => false,
        }
    }

    /// prompt.c `protochar`.
    fn protochar(&self, c: u8, row: usize, msg: &mut String, ctx: &Ctx) {
        let len = self.doc.len();
        let page_num = |line: usize| line.saturating_sub(1) / (self.sc_height - 1).max(1) + 1;
        let name = self.files[self.cur].name.as_str();
        match c {
            b'b' => msg.push_str(&self.curr_byte(row).to_string()),
            b'c' => msg.push('1'),
            b'C' => msg.push_str(&self.sc_width.to_string()),
            b'd' => match self.currline(row) {
                0 => msg.push('?'),
                l => msg.push_str(&page_num(l).to_string()),
            },
            b'D' => {
                if len == 0 {
                    msg.push('0');
                } else {
                    msg.push_str(&page_num(self.doc.find_linenum(len - 1)).to_string());
                }
            }
            b'E' => {
                let editor = ["VISUAL", "EDITOR"]
                    .iter()
                    .find_map(|v| ctx.env.get(v).filter(|s| !s.is_empty()))
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "vi".to_string());
                msg.push_str(&editor);
            }
            b'f' | b'g' => msg.push_str(&printable(name)),
            b'F' | b'G' => {
                msg.push_str(&printable(name.rsplit(['/', '\\']).next().unwrap_or(name)))
            }
            b'i' => msg.push_str(&(self.cur + 1).to_string()),
            b'l' => match self.currline(row) {
                0 => msg.push('?'),
                l => msg.push_str(&l.to_string()),
            },
            b'L' => {
                let n = self.doc.find_linenum(len);
                if len == 0 || n == 0 {
                    msg.push('?');
                } else {
                    msg.push_str(&(n - 1).to_string());
                }
            }
            b'm' => msg.push_str(&self.files.len().to_string()),
            b'p' => {
                if len > 0 {
                    msg.push_str(&percentage(self.curr_byte(row), len).to_string());
                } else {
                    msg.push('?');
                }
            }
            b'P' => {
                let l = self.currline(row);
                if l == 0 || len == 0 {
                    msg.push('?');
                } else {
                    msg.push_str(&percentage(l, self.doc.find_linenum(len)).to_string());
                }
            }
            b's' | b'B' => msg.push_str(&len.to_string()),
            b't' => {
                let kept = msg.trim_end_matches(' ').len();
                msg.truncate(kept);
            }
            b'T' => msg.push_str(&tr!(ctx, "command.less.prompt.file", "file")),
            b'W' => {
                let w = self
                    .rows
                    .iter()
                    .map(|r| r.text.chars().count())
                    .max()
                    .unwrap_or(0);
                msg.push_str(&w.to_string());
            }
            b'x' => msg.push_str(self.next_file_name().unwrap_or("?")),
            b'%' => msg.push('%'),
            _ => {}
        }
    }

    /// prompt.c `wherechar`: the optional screen-position letter after
    /// b/d/l/p/P; `i` is left on the last consumed byte.
    fn wherechar(&self, p: &[u8], i: &mut usize, c: u8) -> usize {
        if matches!(c, b'b' | b'd' | b'l' | b'p' | b'P') {
            if let Some(&w) = p.get(*i + 1) {
                if matches!(w, b't' | b'm' | b'b' | b'B' | b'j') {
                    *i += 1;
                    return self.where_row(w);
                }
            }
        }
        0
    }

    /// prompt.c `pr_expand`.
    fn pr_expand(&self, proto: &str, ctx: &Ctx) -> String {
        let p = proto.as_bytes();
        let mut msg = String::new();
        let mut i = 0usize;
        while i < p.len() {
            match p[i] {
                b'\\' => {
                    if i + 1 < p.len() {
                        i += 1;
                        push_char(&mut msg, p, &mut i);
                        continue;
                    }
                }
                b'?' => {
                    if i + 1 < p.len() {
                        i += 1;
                        let c = p[i];
                        let row = self.wherechar(p, &mut i, c);
                        if !self.cond(c, row, &msg) {
                            i = skipcond(p, i);
                        }
                    }
                }
                b':' => i = skipcond(p, i),
                b'.' => {}
                b'%' => {
                    if i + 1 < p.len() {
                        i += 1;
                        let c = p[i];
                        let row = self.wherechar(p, &mut i, c);
                        self.protochar(c, row, &mut msg, ctx);
                    }
                }
                _ => {
                    push_char(&mut msg, p, &mut i);
                    continue;
                }
            }
            i += 1;
        }
        msg
    }

    /// prompt.c `pr_string`, with command.c's ":" for an empty prompt.
    fn prompt_text(&self, ctx: &Ctx) -> String {
        let proto = if self.is_help() {
            self.st.hproto.as_str()
        } else {
            self.st.prproto[self.prompt_type()].as_str()
        };
        let p = self.pr_expand(proto, ctx);
        if p.is_empty() {
            ":".to_string()
        } else {
            p
        }
    }

    fn open_doc(
        &mut self,
        idx: usize,
        io: &mut Io,
        ctx: &Ctx,
        stdio: &StdioMeta,
    ) -> Result<(), String> {
        let f = self.files[idx].clone();
        let src = open_ifile(&f, self.st, ctx, stdio)?;
        self.doc = Doc::new(read_source(src, &mut *io.stdin));
        self.cur = idx;
        self.top = 0;
        self.new_file = true;
        // edit.c pos_clear(): nothing of the new file is on the screen yet
        self.rows.clear();
        self.queue_file_commands(false);
        self.log_input(ctx, io);
        Ok(())
    }

    /// edit.c `edit_istep`: the n-th next/previous file; one that fails to
    /// open is reported, dropped, and the step moves on past it.
    fn step_file(
        &mut self,
        n: usize,
        forward: bool,
        io: &mut Io,
        ctx: &Ctx,
        stdio: &StdioMeta,
    ) -> bool {
        let mut skip = n.max(1) - 1;
        let mut idx = self.cur;
        loop {
            let next = if forward {
                idx + 1
            } else {
                match idx.checked_sub(1) {
                    Some(i) => i,
                    None => return false,
                }
            };
            if next >= self.files.len() {
                return false;
            }
            if skip > 0 {
                skip -= 1;
                idx = next;
                continue;
            }
            match self.open_doc(next, io, ctx, stdio) {
                Ok(()) => return true,
                Err(msg) => {
                    self.interactive_error(io, ctx, &msg);
                    self.files.remove(next);
                    if next < self.cur {
                        self.cur -= 1;
                    }
                    if !forward {
                        idx = next;
                    }
                }
            }
        }
    }

    fn quit_at_eof(&self) -> i32 {
        self.st.get(Var::QuitAtEof)
    }

    /// forwback.c `forward`: at end of file -e/-E move to the next file
    /// (or quit); otherwise scroll, stopping with the last line at the
    /// bottom. `false` means quit.
    fn forward(&mut self, n: usize, io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> bool {
        if self.quit_at_eof() != OPT_OFF && self.eof_displayed() && !self.is_help() {
            return self.step_file(1, true, io, ctx, stdio);
        }
        let max_top = self.max_top();
        if self.top < max_top {
            self.top = (self.top + n).min(max_top);
        }
        true
    }

    /// jump.c: the target line lands on the -j jump row.
    fn goto_line(&mut self, line: usize) {
        let target = line
            .saturating_sub(1)
            .min(self.doc.nlines().saturating_sub(1));
        self.top = target.saturating_sub(self.jump_row());
    }

    fn compile(&self, pat: &str) -> Result<Regex, String> {
        let has_upper = pat.bytes().any(|c| c.is_ascii_uppercase());
        let caseless = self.st.get(Var::Caseless);
        let icase = caseless == OPT_ONPLUS || (caseless == OPT_ON && !has_upper);
        let source = if self.st.search_no_regex {
            escape_ere(pat)
        } else {
            pat.to_string()
        };
        let compiled = if icase {
            Regex::compile_ignore_case(Syntax::Extended, &source)
        } else {
            Regex::compile(Syntax::Extended, &source)
        };
        compiled.map_err(|e| e.message().to_string())
    }

    /// search.c: the first matching line from `from` in the direction.
    fn search_from(&self, re: &Regex, from: isize, forward: bool) -> Option<usize> {
        let n = self.doc.nlines() as isize;
        let mut i = from;
        let mut wrapped = false;
        loop {
            if i < 0 || i >= n {
                if !self.st.search_wrap || wrapped || n == 0 {
                    return None;
                }
                wrapped = true;
                i = if forward { 0 } else { n - 1 };
                continue;
            }
            if re.find_at_bytes(self.doc.line(i as usize), 0).is_some() {
                return Some(i as usize);
            }
            i += if forward { 1 } else { -1 };
        }
    }

    /// The search commands: from the line after (before) the jump target,
    /// or from the start (end) of the file when nothing is on the screen
    /// yet (search.c `search_pos`, the case of +/pattern and -p).
    fn do_search(&mut self, same_direction: bool, io: &mut Io, ctx: &Ctx) {
        let Some((pat, dir)) = self.search.clone() else {
            return;
        };
        let forward = if same_direction { dir } else { !dir };
        let re = match self.compile(&pat) {
            Ok(re) => re,
            Err(msg) => {
                self.interactive_error(io, ctx, &msg);
                return;
            }
        };
        let from = if self.rows.is_empty() {
            if forward {
                0
            } else {
                self.doc.nlines() as isize - 1
            }
        } else {
            let target = (self.top + self.jump_row()) as isize;
            if forward {
                target + 1
            } else {
                target - 1
            }
        };
        match self.search_from(&re, from, forward) {
            Some(line) => self.goto_line(line + 1),
            None => self.interactive_error(io, ctx, &pattern_not_found(ctx)),
        }
    }

    /// A search pattern up to RETURN (or a queued command's end); ESC
    /// cancels.
    fn read_pattern(&mut self, io: &mut Io) -> Option<String> {
        let mut text = Vec::new();
        loop {
            match self.getchr(io)? {
                b'\n' | b'\r' | END_COMMAND => break,
                0x1b => return None,
                c => text.push(c),
            }
        }
        Some(String::from_utf8_lossy(&text).into_owned())
    }

    /// The command loop (command.c `commands`).
    fn run(&mut self, io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> u32 {
        let mut number: Option<usize> = None;
        let mut first_prompt = true;
        let mut prompt_cmd = self.st.first_cmd_at_prompt.clone();
        loop {
            if self.quit {
                return 0;
            }
            let c = match self.pending.pop_front() {
                Some(c) => c,
                None => {
                    if number.is_none() {
                        // command.c prompt(): -F and -E end less before the
                        // prompt would appear
                        if first_prompt
                            && self.one_screen
                            && self.entire_file_displayed()
                            && !self.is_help()
                        {
                            self.paint(io, false);
                            return 0;
                        }
                        first_prompt = false;
                        self.paint(io, true);
                        if self.quit_at_eof() == OPT_ONPLUS
                            && self.eof_displayed()
                            && !self.is_help()
                            && self.next_file_name().is_none()
                        {
                            return 0;
                        }
                        if let Some(cmd) = prompt_cmd.take() {
                            self.pending.extend(cmd.bytes());
                            continue;
                        }
                        let prompt = self.prompt_text(ctx);
                        let _ = io.stdout.write_all(prompt.as_bytes());
                        self.new_file = false;
                    }
                    let Some(c) = self.getchr(io) else {
                        return 0;
                    };
                    if number.is_none() {
                        let _ = io.stdout.write_all(b"\r\x1b[K");
                        if let Some(end) = self.st.eprproto[self.prompt_type()].as_deref() {
                            let text = self.pr_expand(end, ctx);
                            let _ = io.stdout.write_all(text.as_bytes());
                        }
                    }
                    c
                }
            };
            if c.is_ascii_digit() {
                let digit = usize::from(c - b'0');
                number = Some(number.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                continue;
            }
            if c == END_COMMAND {
                // "+<number> acts like +<number>g" (less.1)
                if let Some(line) = number.take() {
                    self.goto_line(line);
                }
                continue;
            }
            if !self.command(c, number.take(), io, ctx, stdio) {
                return 0;
            }
        }
    }

    /// One command key with its numeric prefix; `false` means quit.
    fn command(
        &mut self,
        c: u8,
        n: Option<usize>,
        io: &mut Io,
        ctx: &Ctx,
        stdio: &StdioMeta,
    ) -> bool {
        match c {
            b'q' | b'Q' => return false,
            b'Z' => {
                if self.getchr(io) == Some(b'Z') {
                    return false;
                }
            }
            b' ' | b'f' | 0x06 | 0x16 => {
                let amount = n.unwrap_or_else(|| self.get_swindow());
                return self.forward(amount, io, ctx, stdio);
            }
            b'z' => {
                if let Some(n) = n {
                    self.swindow = i32::try_from(n).unwrap_or(i32::MAX);
                }
                let amount = self.get_swindow();
                return self.forward(amount, io, ctx, stdio);
            }
            b'\n' | b'\r' | b'j' | b'e' | 0x05 | 0x0e => {
                return self.forward(n.unwrap_or(1), io, ctx, stdio)
            }
            b'b' | 0x02 => {
                let amount = n.unwrap_or_else(|| self.get_swindow());
                self.top = self.top.saturating_sub(amount);
            }
            b'w' => {
                if let Some(n) = n {
                    self.swindow = i32::try_from(n).unwrap_or(i32::MAX);
                }
                self.top = self.top.saturating_sub(self.get_swindow());
            }
            b'y' | b'k' | 0x19 | 0x10 | 0x0b => self.top = self.top.saturating_sub(n.unwrap_or(1)),
            b'd' | 0x04 => {
                if let Some(n) = n {
                    self.half = n;
                }
                let h = self.half_screen();
                return self.forward(h, io, ctx, stdio);
            }
            b'u' | 0x15 => {
                if let Some(n) = n {
                    self.half = n;
                }
                self.top = self.top.saturating_sub(self.half_screen());
            }
            b'g' | b'<' => self.goto_line(n.unwrap_or(1)),
            b'G' | b'>' => match n {
                Some(line) => self.goto_line(line),
                None => self.top = self.max_top(),
            },
            b'p' | b'%' => {
                let pct = n.unwrap_or(0).min(100);
                let line = self.doc.find_linenum(self.doc.len() * pct / 100);
                self.goto_line(line);
            }
            b'/' | b'?' => {
                if let Some(pat) = self.read_pattern(io) {
                    let forward = c == b'/';
                    if !pat.is_empty() {
                        self.search = Some((pat, forward));
                    } else if let Some((_, dir)) = &mut self.search {
                        *dir = forward;
                    }
                    self.do_search(true, io, ctx);
                }
            }
            b'n' => self.do_search(true, io, ctx),
            b'N' => self.do_search(false, io, ctx),
            b':' => match self.getchr(io) {
                Some(b'n') => {
                    if !self.step_file(n.unwrap_or(1), true, io, ctx, stdio) {
                        if self.quit_at_eof() != OPT_OFF && self.eof_displayed() && !self.is_help()
                        {
                            return false;
                        }
                        let msg = tr!(ctx, "command.less.error.no_next_file", "No next file");
                        self.interactive_error(io, ctx, &msg);
                    }
                }
                Some(b'p') => {
                    if !self.step_file(n.unwrap_or(1), false, io, ctx, stdio) {
                        let msg = tr!(
                            ctx,
                            "command.less.error.no_previous_file",
                            "No previous file"
                        );
                        self.interactive_error(io, ctx, &msg);
                    }
                }
                Some(b'x') => {
                    let idx = n.unwrap_or(1).max(1) - 1;
                    if idx < self.files.len() {
                        if let Err(msg) = self.open_doc(idx, io, ctx, stdio) {
                            self.interactive_error(io, ctx, &msg);
                        }
                    }
                }
                Some(b'q' | b'Q') => return false,
                Some(b'f') => self.show_file_info(io, ctx),
                _ => {}
            },
            b'=' | 0x07 => self.show_file_info(io, ctx),
            _ => {}
        }
        true
    }

    /// The `=` command: the equals prompt as a message.
    fn show_file_info(&mut self, io: &mut Io, ctx: &Ctx) {
        let msg = self.pr_expand(&self.st.eqproto, ctx);
        self.interactive_error(io, ctx, &msg);
    }
}

/// Append the UTF-8 character at `p[*i]` and move past it.
fn push_char(msg: &mut String, p: &[u8], i: &mut usize) {
    let rest = &p[*i..];
    let len = match rest[0] {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
    .min(rest.len());
    msg.push_str(&String::from_utf8_lossy(&rest[..len]));
    *i += len;
}

/// prompt.c `skipcond`: from a false IF (or an ELSE) to its ELSE/ENDIF.
fn skipcond(p: &[u8], mut i: usize) -> usize {
    let mut level = 1;
    loop {
        i += 1;
        match p.get(i) {
            Some(b'?') => level += 1,
            Some(b':') if level == 1 => return i,
            Some(b'.') => {
                level -= 1;
                if level == 0 {
                    return i;
                }
            }
            Some(b'\\') => {
                if i + 1 < p.len() {
                    i += 1;
                }
            }
            Some(_) => {}
            None => return i - 1,
        }
    }
}

/// prompt.c `ap_estr` with nprt: control characters in caret form.
fn printable(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if (ch as u32) < 0x20 || ch == '\u{7f}' {
            out.push('^');
            out.push(char::from((ch as u8) ^ 0x40));
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{less_cmd, less_with_meta};
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::StdioMeta;

    /// (rc, stdout, stderr) of `less ARGS` with `stdin` and the console
    /// facts in `tty` (stdin, stdout, stderr), in a scratch cwd holding
    /// a.txt ("hello\n") and the directory sub/.
    fn run(sc: &ScratchCtx, args: &[&str], stdin: &str, tty: [bool; 3]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(stdin);
        let rc = less_with_meta(
            &owned,
            &mut io.split(),
            &sc.ctx(),
            &StdioMeta::with_tty(tty),
        )
        .unwrap();
        (rc, io.out(), io.err())
    }

    fn scratch(tag: &str) -> ScratchCtx {
        let sc = ScratchCtx::new(tag);
        fs::write(sc.path("a.txt"), b"hello\n").unwrap();
        fs::create_dir(sc.path("sub")).unwrap();
        sc
    }

    const PIPE: [bool; 3] = [false, false, false];
    const TTY_OUT: [bool; 3] = [true, true, false];

    #[test]
    fn non_tty_stdin_and_file_passthrough() {
        let sc = scratch("less_pipe");
        let mut io = MemIo::new("alpha\nbeta\n");
        let rc = less_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!((rc, io.out()), (0, "alpha\nbeta\n".to_string()));
        assert_eq!(
            run(&sc, &["a.txt"], "", PIPE),
            (0, "hello\n".into(), String::new())
        );
        // "-" is standard input
        assert_eq!(
            run(&sc, &["-"], "in\n", PIPE),
            (0, "in\n".into(), String::new())
        );
    }

    #[test]
    fn lowercase_n_suppresses_and_uppercase_n_shows_line_numbers() {
        // #1999 items 1+2: -n turns line numbers off; -N shows them right
        // aligned in --line-num-width (default 7) followed by a SPACE.
        let sc = scratch("less_linenums");
        fs::write(sc.path("two.txt"), b"first\nsecond\n").unwrap();
        assert_eq!(
            run(&sc, &["-F", "-n", "two.txt"], "", TTY_OUT),
            (0, "first\nsecond\n".into(), String::new())
        );
        assert_eq!(
            run(&sc, &["-F", "-N", "two.txt"], "", TTY_OUT),
            (0, "      1 first\n      2 second\n".into(), String::new())
        );
        assert_eq!(
            run(&sc, &["-FN", "--line-num-width=3", "two.txt"], "", TTY_OUT),
            (0, "  1 first\n  2 second\n".into(), String::new())
        );
        // the long spellings follow the triple-option case rule
        assert_eq!(
            run(&sc, &["-F", "--LINE-NUMBERS", "two.txt"], "", TTY_OUT).1,
            "      1 first\n      2 second\n"
        );
        assert_eq!(
            run(&sc, &["-F", "-N", "--line-numbers", "two.txt"], "", TTY_OUT).1,
            "first\nsecond\n"
        );
    }

    #[test]
    fn open_errors_use_less_wording() {
        // #1999 items 3+4+10: errno_message / bad_file wording, rc 1 when
        // nothing opens.
        let sc = scratch("less_open_err");
        assert_eq!(
            run(&sc, &["missing.txt"], "", PIPE),
            (
                1,
                String::new(),
                "missing.txt: No such file or directory\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["sub"], "", PIPE),
            (1, String::new(), "sub is a directory\n".into())
        );
        assert_eq!(
            run(&sc, &["/dev/null"], "", PIPE),
            (
                1,
                String::new(),
                "/dev/null is not a regular file (use -f to see it)\n".into()
            )
        );
        // -f / --force opens it (empty input)
        assert_eq!(
            run(&sc, &["-f", "/dev/null"], "", PIPE),
            (0, String::new(), String::new())
        );
        assert_eq!(
            run(&sc, &["--force", "sub"], "", PIPE),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn later_open_errors_go_to_stdout_and_do_not_fail() {
        // #1999 item 5: after the first input is open, less's error() writes
        // to the output stream; the run still succeeds.
        let sc = scratch("less_multi");
        assert_eq!(
            run(&sc, &["a.txt", "missing.txt"], "", PIPE),
            (
                0,
                "hello\nmissing.txt: No such file or directory\n".into(),
                String::new()
            )
        );
        // a failure before the first good input is still on stderr
        assert_eq!(
            run(&sc, &["missing.txt", "a.txt"], "", PIPE),
            (
                0,
                "hello\n".into(),
                "missing.txt: No such file or directory\n".into()
            )
        );
        // the same file named twice is one input (ifile.c get_ifile)
        assert_eq!(run(&sc, &["a.txt", "./a.txt"], "", PIPE).1, "hello\n");
    }

    #[test]
    fn unknown_options_warn_and_continue() {
        // #1999 item 6
        let sc = scratch("less_unknown");
        assert_eq!(
            run(&sc, &["--bogus", "a.txt"], "", PIPE),
            (
                0,
                "hello\n".into(),
                "There is no --bogus option (\"less --help\" for help)\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["-Y", "a.txt"], "", PIPE),
            (
                0,
                "hello\n".into(),
                "There is no -Y option (\"less --help\" for help)\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["--line-num", "a.txt"], "", PIPE).2,
            "--line-num is an ambiguous abbreviation (\"less --help\" for help)\n"
        );
        assert_eq!(
            run(&sc, &["--quit-at-eof=1", "a.txt"], "", PIPE).2,
            "The --quit-at-eof=1 option should not be followed by =\n"
        );
        // unambiguous abbreviations work silently
        assert_eq!(
            run(&sc, &["--quit-at", "--chop", "a.txt"], "", PIPE),
            (0, "hello\n".into(), String::new())
        );
    }

    #[test]
    fn number_errors_are_warnings() {
        // #1999 items 7+8: the scan resumes on the rejected characters, so
        // "abc" is re-read as -a -b(c) and draws a second message.
        let sc = scratch("less_numbers");
        assert_eq!(
            run(&sc, &["--line-num-width=-1", "a.txt"], "", PIPE),
            (
                0,
                "hello\n".into(),
                "Negative number not allowed in line-num-width=-1\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["--line-num-width=abc", "a.txt"], "", PIPE),
            (
                0,
                "hello\n".into(),
                "Number is required after line-num-width=abc\nNumber is required after -b\n".into()
            )
        );
        // a detached value is the next word; its error names the option
        assert_eq!(
            run(&sc, &["--line-num-width", "-1", "a.txt"], "", PIPE),
            (
                0,
                "hello\n".into(),
                "Negative number not allowed in --line-num-width\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["--line-num-width=99", "a.txt"], "", PIPE).2,
            "Line number width must not be larger than 16\n"
        );
        assert_eq!(
            run(&sc, &["-z99999999999", "a.txt"], "", PIPE).2,
            "Number too large in -z\n"
        );
    }

    #[test]
    fn dangling_value_options_fail() {
        // #1999 item 9
        let sc = scratch("less_dangling");
        assert_eq!(
            run(&sc, &["a.txt", "-z"], "", PIPE),
            (
                1,
                String::new(),
                "Value is required after -z (--window)\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["a.txt", "--rscroll"], "", PIPE),
            (
                1,
                String::new(),
                "Value is required after --rscroll\n".into()
            )
        );
        // "--" is never a value: the option stays pending
        assert_eq!(run(&sc, &["-P", "--", "a.txt"], "", PIPE).0, 1);
        // #1999 item 15: -h is --max-back-scroll and takes a number
        assert_eq!(
            run(&sc, &["-h"], "", PIPE),
            (
                1,
                String::new(),
                "Value is required after -h (--max-back-scroll)\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["-h", "5", "a.txt"], "", PIPE),
            (0, "hello\n".into(), String::new())
        );
    }

    #[test]
    fn less_environment_variable_is_parsed_first() {
        // #1999 item 11
        let mut sc = scratch("less_env");
        sc.env.set("LESS", "-f --bogus");
        assert_eq!(
            run(&sc, &["/dev/null"], "", PIPE),
            (
                0,
                String::new(),
                "There is no --bogus option (\"less --help\" for help)\n".into()
            )
        );
        // a long name takes the rest of the string: an unknown one swallows
        // the options after it, exactly like less
        let mut sc = scratch("less_env_rest");
        sc.env.set("LESS", "--bogus -f");
        assert_eq!(
            run(&sc, &["/dev/null"], "", PIPE),
            (
                1,
                String::new(),
                "There is no --bogus -f option (\"less --help\" for help)\n\
                 /dev/null is not a regular file (use -f to see it)\n"
                    .into()
            )
        );
        // a value option left pending by LESS takes the first argument
        let mut sc = scratch("less_env_pending");
        sc.env.set("LESS", "-P");
        assert_eq!(
            run(&sc, &["prompt", "a.txt"], "", PIPE),
            (0, "hello\n".into(), String::new())
        );
        // LESS_UNSUPPORT disables an option but still consumes it
        let mut sc = scratch("less_unsupport");
        sc.env.set("LESS_UNSUPPORT", "-f");
        assert_eq!(run(&sc, &["-f", "/dev/null"], "", PIPE).0, 1);
    }

    #[test]
    fn missing_filename_with_console_stdin() {
        // #1999 item 12
        let sc = scratch("less_missing_name");
        assert_eq!(
            run(&sc, &[], "", [true, false, false]),
            (
                1,
                String::new(),
                "Missing filename (\"less --help\" for help)\n".into()
            )
        );
        assert_eq!(
            run(&sc, &[], "", [true, true, false]),
            (
                1,
                String::new(),
                "Missing filename (\"less --help\" for help)\n".into()
            )
        );
        // "-" on a console stdin is the terminal check of edit_ifile
        assert_eq!(
            run(&sc, &["-"], "", [true, false, false]),
            (
                1,
                String::new(),
                "- is a terminal (use -f to open it)\n".into()
            )
        );
    }

    #[test]
    fn upstream_options_are_accepted() {
        // #1999 item 13: every option of the less 710 table parses
        let sc = scratch("less_accept");
        let args = [
            "-a",
            "-b8",
            "-B",
            "-c",
            "-d",
            "-e",
            "-E",
            "-f",
            "-F",
            "-g",
            "-G",
            "-h5",
            "-i",
            "-I",
            "-j3",
            "-J",
            "-K",
            "-L",
            "-m",
            "-M",
            "-n",
            "-N",
            "-pfoo",
            "-Pfoo",
            "-q",
            "-Q",
            "-r",
            "-R",
            "-s",
            "-S",
            "-tfoo",
            "-Ttags",
            "-u",
            "-U",
            "-w",
            "-W",
            "-x4,8",
            "-X",
            "-y5",
            "-z5",
            "-\"''",
            "-~",
            "-#8",
            "--header=1",
            "--use-color",
            "--wordwrap",
            "--status-line",
            "--modelines=5",
            "--incsearch",
            "--mouse",
            "--MOUSE",
            "--rmouse",
            "--emouse=scroll,click",
            "--wheel-lines=3",
            "--save-marks",
            "--status-col-width=3",
            "--file-size",
            "--no-paste",
            "--form-feed",
            "--past-eof",
            "--no-edit-warn",
            "--no-number-headers",
            "--no-search-headers",
            "--redraw-on-quit",
            "--search-options=W",
            "--exit-follow-on-close",
            "--no-vbell",
            "--intr=^X",
            "--show-preproc-errors",
            "--proc-backspace",
            "--PROC-TAB",
            "--proc-return",
            "--cmd=g",
            "--match-shift=.5",
            "--autosave=m",
            "--end-prompt=-",
            "--hilite-target",
            "--old-bot",
            "--follow-name",
            "--use-backslash",
            "--no-histdups",
            "--no-keypad",
            "--rscroll=-",
            "--lesskey-content=x",
            "-o",
            "log.txt",
            "-O",
            "log.txt",
            "a.txt",
        ];
        assert_eq!(
            run(&sc, &args, "", PIPE),
            (0, "hello\n".into(), String::new())
        );
    }

    #[test]
    fn option_value_validation_matches_optfunc() {
        let sc = scratch("less_values");
        let err = |args: &[&str]| run(&sc, args, "", PIPE).2;
        assert_eq!(err(&["-jx", "a.txt"]), "Number is required after -j\n");
        assert_eq!(err(&["-j.", "a.txt"]), "Invalid fraction in -j\n");
        assert_eq!(
            err(&["--search-options=Z", "a.txt"]),
            "invalid search option 'Z'\n"
        );
        assert_eq!(
            err(&["-\"abc", "a.txt"]),
            "-\" must be followed by 1 or 2 chars\n"
        );
        assert_eq!(
            err(&["-DSkr", "a.txt"]),
            "Set --use-color before changing colors\n"
        );
        assert_eq!(err(&["-D!", "a.txt"]), "Invalid color specifier '!'\n");
        assert_eq!(
            err(&["--use-color", "-DSxx", "a.txt"]),
            "Invalid color string \"xx\"\n"
        );
        assert_eq!(err(&["--use-color", "-DSkr", "-Dd+5.7", "a.txt"]), "");
        assert_eq!(
            err(&["--emouse=h", "a.txt"]),
            "--emouse: ambiguous name \"h\"\n"
        );
        assert_eq!(
            err(&["--status-col-width=9", "a.txt"]),
            "Status column width must not be larger than 4\n"
        );
        assert_eq!(
            err(&["-kmissing", "a.txt"]),
            "Cannot use lesskey file \"missing\"\n"
        );
    }

    #[test]
    fn version_and_help() {
        let sc = scratch("less_version");
        let (rc, out, _) = run(&sc, &["-V"], "", PIPE);
        assert_eq!(rc, 0);
        assert!(out.starts_with("less 710 (POSIX regular expressions)\n"));
        assert_eq!(run(&sc, &["--version", "a.txt"], "", PIPE).1, out);
        // -?/--help is a help "file" ahead of the others
        let (rc, out, err) = run(&sc, &["--help", "a.txt"], "", PIPE);
        assert_eq!((rc, err.as_str()), (0, ""));
        assert!(out.starts_with("Usage: less [OPTION]... [FILE]...\n"));
        assert!(out.ends_with("hello\n"));
        // no "Missing filename" when the help file is the only input
        assert_eq!(run(&sc, &["-?"], "", [true, false, false]).0, 0);
    }

    #[test]
    fn argv_order_rules() {
        let mut sc = scratch("less_argv");
        fs::write(sc.path("-N"), b"dash\n").unwrap();
        // "--" ends options
        assert_eq!(run(&sc, &["--", "-N"], "", PIPE).1, "dash\n");
        // options after operands still apply (no POSIXLY_CORRECT)
        assert_eq!(
            run(&sc, &["a.txt", "-X"], "", PIPE),
            (0, "hello\n".into(), String::new())
        );
        sc.env.set("POSIXLY_CORRECT", "");
        assert_eq!(run(&sc, &["a.txt", "-N"], "", PIPE).1, "hello\ndash\n");
    }

    fn tty_lines(sc: &ScratchCtx, args: &[&str], keys: &str) -> (u32, String) {
        let (rc, out, _) = run(sc, args, keys, TTY_OUT);
        (rc, out)
    }

    #[test]
    fn prompts_use_the_less_prompt_language() {
        // #1999 item 14: the short prompt shows the file name on the first
        // screen, ":" afterwards and "(END)" at end of file.
        let mut sc = scratch("less_prompt");
        sc.env.set("LINES", "4");
        let body: String = (1..=10).map(|i| format!("l{i}\n")).collect();
        fs::write(sc.path("ten.txt"), body).unwrap();
        let (rc, out) = tty_lines(&sc, &["ten.txt"], "  q");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "l1\nl2\nl3\nten.txt\r\x1b[Kl4\nl5\nl6\n:\r\x1b[Kl7\nl8\nl9\n:\r\x1b[K"
        );
        let (_, out) = tty_lines(&sc, &["ten.txt"], "Gq");
        assert!(out.ends_with("l8\nl9\nl10\n(END)\r\x1b[K"), "{out:?}");
        // two files: "(file 1 of 2)" and "- Next: a.txt"
        let (_, out) = tty_lines(&sc, &["ten.txt", "a.txt"], "Gq");
        assert!(out.contains("ten.txt (file 1 of 2)"), "{out:?}");
        assert!(out.contains("(END) - Next: a.txt"), "{out:?}");
        // medium and long prompts: the byte percentage of the first
        // undisplayed line (9 of 31 bytes, then 18 of 31)
        let (_, out) = tty_lines(&sc, &["-m", "ten.txt"], "q");
        assert!(out.ends_with("ten.txt 29%\r\x1b[K"), "{out:?}");
        let (_, out) = tty_lines(&sc, &["-m", "ten.txt"], " q");
        assert!(out.ends_with("l6\n58%\r\x1b[K"), "{out:?}");
        let (_, out) = tty_lines(&sc, &["-M", "ten.txt"], "q");
        assert!(out.ends_with("ten.txt lines 1-3/10 29%\r\x1b[K"), "{out:?}");
        // without line numbers the long prompt falls back to bytes
        let (_, out) = tty_lines(&sc, &["-M", "-n", "ten.txt"], "q");
        assert!(out.ends_with("ten.txt byte 9/31 29%\r\x1b[K"), "{out:?}");
        // a custom prompt and "=" information
        let (_, out) = tty_lines(&sc, &["-Ps%lt-%lb", "ten.txt"], "q");
        assert!(out.ends_with("1-3\r\x1b[K"), "{out:?}");
    }

    #[test]
    fn pager_keys_search_and_files() {
        let mut sc = scratch("less_keys");
        sc.env.set("LINES", "3");
        fs::write(sc.path("w.txt"), b"one\ntwo\nthree\nfour\nfive\n").unwrap();
        // /pattern puts the match on the top line
        let (_, out) = tty_lines(&sc, &["w.txt"], "/fo\nq");
        assert!(out.contains("four\nfive\n"), "{out:?}");
        // +cmd runs before the first prompt; -p is +/pattern
        let (_, out) = tty_lines(&sc, &["+3g", "w.txt"], "q");
        assert!(out.starts_with("three\nfour\n"), "{out:?}");
        let (_, out) = tty_lines(&sc, &["-pfive", "w.txt"], "q");
        assert!(out.starts_with("five\n~\n"), "{out:?}");
        // Pattern not found
        let (_, out) = tty_lines(&sc, &["w.txt"], "/zzz\n\nq");
        assert!(out.contains("Pattern not found  (press RETURN)"), "{out:?}");
        // :n moves to the next file
        let (_, out) = tty_lines(&sc, &["w.txt", "a.txt"], ":nq");
        assert!(
            out.contains("hello\n~\na.txt (file 2 of 2) (END)"),
            "{out:?}"
        );
        // -E quits as soon as the last screen is shown
        let (rc, out) = tty_lines(&sc, &["-E", "a.txt"], "");
        assert_eq!((rc, out.as_str()), (0, "hello\n~\n"));
        // -e quits at the second end of file
        let (rc, _) = tty_lines(&sc, &["-e", "a.txt"], " ");
        assert_eq!(rc, 0);
        // -s squeezes blank lines, -S chops with the rscroll marker
        sc.env.set("LINES", "10");
        fs::write(sc.path("blank.txt"), b"a\n\n\n\nb\n").unwrap();
        let (_, out) = tty_lines(&sc, &["-Fs", "blank.txt"], "");
        assert_eq!(out, "a\n\nb\n");
        sc.env.set("COLUMNS", "5");
        fs::write(sc.path("long.txt"), b"abcdefgh\n").unwrap();
        let (_, out) = tty_lines(&sc, &["-FS", "long.txt"], "");
        assert_eq!(out, "abcd>\n");
        let (_, out) = tty_lines(&sc, &["-F", "long.txt"], "");
        assert_eq!(out, "abcde\nfgh\n");
        // -x sets the tab stops
        fs::write(sc.path("tab.txt"), b"\tx\n").unwrap();
        sc.env.set("COLUMNS", "80");
        let (_, out) = tty_lines(&sc, &["-F", "-x4", "tab.txt"], "");
        assert_eq!(out, "    x\n");
        // -~ blanks the rows past end of file
        let (_, out) = tty_lines(&sc, &["-~", "a.txt"], "q");
        assert!(out.starts_with("hello\n\n"), "{out:?}");
    }

    #[test]
    fn wordwrap_breaks_after_spaces_only_when_needed() {
        let mut sc = scratch("less_wordwrap");
        sc.env.set("COLUMNS", "10");
        sc.env.set("LINES", "20");
        for (input, expected) in [
            ("abc defghij hello", "abc \ndefghij \nhello\n"),
            ("abc   defghij", "abc   \ndefghij\n"),
            ("abc defghi   hello", "abc defghi\nhello\n"),
            ("  abcdefghijkl", "  abcdefgh\nijkl\n"),
            ("abcdefghijklm", "abcdefghij\nklm\n"),
            ("abc defghi", "abc defghi\n"),
            ("", "\n"),
        ] {
            fs::write(sc.path("a.txt"), format!("{input}\n")).unwrap();
            let (rc, out, err) = run(&sc, &["-F", "--wordwrap", "a.txt"], "", TTY_OUT);
            assert_eq!((rc, out.as_str(), err.as_str()), (0, expected, ""), "{input:?}");
        }
        fs::write(sc.path("a.txt"), b"abc defghij\n").unwrap();
        assert_eq!(tty_lines(&sc, &["-F", "a.txt"], "").1, "abc defghi\nj\n");
        assert_eq!(
            tty_lines(&sc, &["-FS", "--wordwrap", "a.txt"], "").1,
            "abc defgh>\n"
        );
        assert_eq!(
            run(&sc, &["--wordwrap", "a.txt"], "", PIPE).1,
            "abc defghij\n"
        );
    }
}
