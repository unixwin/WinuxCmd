//! `less` — opposite of more (`#1488`).
//!
//! Ported from `src/commands/less.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).
//!
//! The port keeps two faces distinct, because they answer to different
//! specs:
//!
//! * the **non-tty face** (stdout redirected or captured) is a byte-exact
//!   passthrough — GNU `less file` with a redirected stdout is `cat file`,
//!   options accepted and ignored. This is the face the differential gate
//!   compares against the WSL oracle.
//! * the **interactive face** (stdout is a console) is the pager. GNU drives
//!   a real tty through termcap and a `ReadConsoleInputW` key-event loop,
//!   which the library shape cannot reproduce (no process handles — and the
//!   C++ FFI bridge buffers stdout until exit, so a live screen is only
//!   observable in-process). Its command set is therefore held to the
//!   predecessor C++, and the unit tests pin that contract.
//!
//! Pager lines are `&[u8]`, never `String`: GNU passes file bytes through
//! untouched, so a non-UTF-8 line (0xFF) must reach the terminal unchanged
//! and `-S` must chop at a byte column without a UTF-8 boundary panic.
//!
//! Help/version text is GNU less 710's, byte-for-byte (probed against the
//! official tarball build; see `HELP`/`VERSION`). Like `find`, the Rust body
//! owns both tokens, so they are plain constants: the catalog keys the
//! *product metadata* surface (`command.less.description`, `.option.*`), not
//! GNU's own help stream.
//!
//! Documented halves on the interactive face (the review's R3(g)): the
//! cluster-command set is restored (`?`/`N`/`:n`/`:p`/`=`/Ctrl-G/`r`/`R`/
//! `F`/marks/`NUMg`/`NUM%`), but three things need console-event injection
//! the library does not have — arrow/Home/End/PgUp/PgDn keys (they arrive as
//! `KEY_EVENT` records, not bytes), mouse-wheel events, and the 250 ms
//! follow timer behind `F` (no clock). `--incsearch` preview is likewise a
//! keystroke-by-keystroke redraw, so it is accepted but only reported at
//! pattern completion.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;

use winux_core::{tr, CmdResult, ConsoleSize, Ctx, Io, StdioMeta};

use crate::argopt::OptSpec;
use crate::pager_key::{read_event, Event};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('e'),
        long: "quit-at-eof",
        takes_value: false,
    },
    OptSpec {
        short: Some('E'),
        long: "QUIT-AT-EOF",
        takes_value: false,
    },
    OptSpec {
        short: Some('F'),
        long: "quit-if-one-screen",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-case",
        takes_value: false,
    },
    OptSpec {
        short: Some('I'),
        long: "IGNORE-CASE",
        takes_value: false,
    },
    OptSpec {
        short: Some('K'),
        long: "quit-on-intr",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "line-numbers",
        takes_value: false,
    },
    OptSpec {
        short: Some('N'),
        long: "LINE-NUMBERS",
        takes_value: false,
    },
    OptSpec {
        short: Some('S'),
        long: "chop-long-lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('q'),
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: Some('Q'),
        long: "QUIET",
        takes_value: false,
    },
    OptSpec {
        short: Some('r'),
        long: "raw-control-chars",
        takes_value: false,
    },
    OptSpec {
        short: Some('R'),
        long: "RAW-CONTROL-CHARS",
        takes_value: false,
    },
    OptSpec {
        short: Some('o'),
        long: "log-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('O'),
        long: "LOG-FILE",
        takes_value: true,
    },
    OptSpec {
        short: Some('t'),
        long: "tag",
        takes_value: true,
    },
    OptSpec {
        short: Some('T'),
        long: "tag-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('#'),
        long: "shift",
        takes_value: true,
    },
    OptSpec {
        short: Some('u'),
        long: "underline-special",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "hilite-unread",
        takes_value: false,
    },
    OptSpec {
        short: Some('~'),
        long: "tilde",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "header",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "modelines",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "wordwrap",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "status-line",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "use-color",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "squeeze-blank-lines",
        takes_value: false,
    },
    OptSpec {
        short: Some('J'),
        long: "status-column",
        takes_value: false,
    },
    OptSpec {
        short: Some('L'),
        long: "no-lessopen",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "long-prompt",
        takes_value: false,
    },
    OptSpec {
        short: Some('d'),
        long: "dumb",
        takes_value: false,
    },
    OptSpec {
        short: Some('x'),
        long: "tabs",
        takes_value: true,
    },
    OptSpec {
        short: Some('p'),
        long: "pattern",
        takes_value: true,
    },
    OptSpec {
        short: Some('P'),
        long: "prompt",
        takes_value: true,
    },
    OptSpec {
        short: Some('j'),
        long: "jump-target",
        takes_value: true,
    },
    OptSpec {
        short: Some('h'),
        long: "max-back-scroll",
        takes_value: true,
    },
    OptSpec {
        short: Some('y'),
        long: "max-forw-scroll",
        takes_value: true,
    },
    OptSpec {
        short: Some('X'),
        long: "no-init",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "window",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "file-size",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "follow-name",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "incsearch",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "line-num-width",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "mouse",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "no-histdups",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "no-keypad",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "rscroll",
        takes_value: true,
    },
    OptSpec {
        short: Some('f'),
        long: "force",
        takes_value: false,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
];

/// GNU less 710 `--version` output, probed byte-for-byte from the official
/// 710 tarball build (`less --version`, rc 0, stderr empty). less is
/// standalone upstream (Mark Nudelman), not coreutils/util-linux/procps, so
/// this is the whole block — there is no `(GNU coreutils)` suite line.
pub const VERSION: &str = "less 710 (POSIX regular expressions)
Copyright (C) 1984-2026  Mark Nudelman

less comes with NO WARRANTY, to the extent permitted by law.
For information about the terms of redistribution,
see the file named README in the less distribution.
Home page: https://greenwoodsoftware.com/less
";

/// GNU less 710 `--help` output (17499 bytes: the `SUMMARY OF LESS
/// COMMANDS` screen, overstriking backspaces included), probed from the
/// same build; `--hel` prints the identical bytes at rc 0.
pub const HELP: &str = concat!(
    "\n",
    "                   S\u{8}SU\u{8}UM\u{8}MM\u{8}MA\u{8}AR\u{8}RY\u{8}Y O\u{8}OF\u{8}F L\u{8}LE\u{8}ES\u{8}SS\u{8}S C\u{8}CO\u{8}OM\u{8}MM\u{8}MA\u{8}AN\u{8}ND\u{8}DS\u{8}S\n",
    "\n",
    "      Commands marked with * may be preceded by a number, _\u{8}N.\n",
    "      Notes in parentheses indicate the behavior if _\u{8}N is given.\n",
    "      A key preceded by a caret indicates the Ctrl key; thus ^K is ctrl-K.\n",
    "\n",
    "  h  H                 Display this help.\n",
    "  q  :q  Q  :Q  ZZ     Exit.\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                           M\u{8}MO\u{8}OV\u{8}VI\u{8}IN\u{8}NG\u{8}G\n",
    "\n",
    "  e  ^E  j  ^N  CR  *  Forward  one line   (or _\u{8}N lines).\n",
    "  y  ^Y  k  ^K  ^P  *  Backward one line   (or _\u{8}N lines).\n",
    "  J                 *  Forward  one line, but don't stop at end-of-file.\n",
    "  K  Y              *  Backward one line, but don't stop at beginning-of-file.\n",
    "  ESC-j             *  Forward  one file line (or _\u{8}N file lines).\n",
    "  ESC-k             *  Backward one file line (or _\u{8}N file lines).\n",
    "  f  ^F  ^V  SPACE  *  Forward  one window (or _\u{8}N lines).\n",
    "  b  ^B  ESC-v      *  Backward one window (or _\u{8}N lines).\n",
    "  z                 *  Forward  one window (and set window to _\u{8}N).\n",
    "  w                 *  Backward one window (and set window to _\u{8}N).\n",
    "  ESC-SPACE         *  Forward  one window, but don't stop at end-of-file.\n",
    "  ESC-b             *  Backward one window, but don't stop at beginning-of-file.\n",
    "  d  ^D             *  Forward  one half-window (and set half-window to _\u{8}N).\n",
    "  u  ^U             *  Backward one half-window (and set half-window to _\u{8}N).\n",
    "  ESC-)  RightArrow *  Right one half screen width (or _\u{8}N positions).\n",
    "  ESC-(  LeftArrow  *  Left  one half screen width (or _\u{8}N positions).\n",
    "  ESC-]  ESC-RArrow *  Right like ESC-) but stop at longest line.\n",
    "  ESC-}  ^RightArrow   Right to last column displayed.\n",
    "  ESC-{  ^LeftArrow    Left  to first column.\n",
    "  F                    Forward forever; like \"tail -f\".\n",
    "  ESC-F                Like F but stop when search pattern is found.\n",
    "  ESC-f                Like F but ring the bell when search pattern is found.\n",
    "  r  ^R  ^L            Repaint screen.\n",
    "  R                    Repaint screen, discarding buffered input.\n",
    "        ---------------------------------------------------\n",
    "        Default \"window\" is the screen height.\n",
    "        Default \"half-window\" is half of the screen height.\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                          S\u{8}SE\u{8}EA\u{8}AR\u{8}RC\u{8}CH\u{8}HI\u{8}IN\u{8}NG\u{8}G\n",
    "\n",
    "  /_\u{8}p_\u{8}a_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}n          *  Search forward for (_\u{8}N-th) matching line.\n",
    "  ?_\u{8}p_\u{8}a_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}n          *  Search backward for (_\u{8}N-th) matching line.\n",
    "  n                 *  Repeat previous search (for _\u{8}N-th occurrence).\n",
    "  N                 *  Repeat previous search in reverse direction.\n",
    "  ESC-n             *  Repeat previous search, spanning files.\n",
    "  ESC-N             *  Repeat previous search, reverse dir. & spanning files.\n",
    "  ^O^N  ^On         *  Search forward for (_\u{8}N-th) OSC8 hyperlink.\n",
    "  ^O^P  ^Op         *  Search backward for (_\u{8}N-th) OSC8 hyperlink.\n",
    "  ^O^L  ^Ol            Jump to the currently selected OSC8 hyperlink.\n",
    "  ESC-u                Undo (toggle) search highlighting.\n",
    "  ESC-U                Clear search highlighting.\n",
    "  &_\u{8}p_\u{8}a_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}n          *  Display only matching lines.\n",
    "        ---------------------------------------------------\n",
    "        Search is case-sensitive unless changed with -i or -I.\n",
    "        A search pattern may begin with one or more of:\n",
    "        ^N or !  Search for NON-matching lines.\n",
    "        ^E or *  Search multiple files (pass thru END OF FILE).\n",
    "        ^F or @  Start search at FIRST file (for /) or last file (for ?).\n",
    "        ^K       Highlight matches, but don't move (KEEP position).\n",
    "        ^R       Don't use REGULAR EXPRESSIONS.\n",
    "        ^S _\u{8}n     Search for match in _\u{8}n-th parenthesized subpattern.\n",
    "        ^W       WRAP search if no match found.\n",
    "        ^L       Enter next character literally into pattern.\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                           J\u{8}JU\u{8}UM\u{8}MP\u{8}PI\u{8}IN\u{8}NG\u{8}G\n",
    "\n",
    "  g  <  ESC-<  HOME *  Go to first line in file (or line _\u{8}N).\n",
    "  G  >  ESC->  END  *  Go to last line in file (or line _\u{8}N).\n",
    "  p  %              *  Go to beginning of file (or _\u{8}N percent into file).\n",
    "  t                 *  Go to the (_\u{8}N-th) next tag.\n",
    "  T                 *  Go to the (_\u{8}N-th) previous tag.\n",
    "  {  (  [           *  Find close bracket } ) ].\n",
    "  }  )  ]           *  Find open bracket { ( [.\n",
    "  ESC-^F _\u{8}<_\u{8}c_\u{8}1_\u{8}> _\u{8}<_\u{8}c_\u{8}2_\u{8}>  *  Find close bracket _\u{8}<_\u{8}c_\u{8}2_\u{8}>.\n",
    "  ESC-^B _\u{8}<_\u{8}c_\u{8}1_\u{8}> _\u{8}<_\u{8}c_\u{8}2_\u{8}>  *  Find open bracket _\u{8}<_\u{8}c_\u{8}1_\u{8}>.\n",
    "        ---------------------------------------------------\n",
    "        Each \"find close bracket\" command goes forward to the close bracket \n",
    "          matching the (_\u{8}N-th) open bracket in the top line.\n",
    "        Each \"find open bracket\" command goes backward to the open bracket \n",
    "          matching the (_\u{8}N-th) close bracket in the bottom line.\n",
    "\n",
    "  m_\u{8}<_\u{8}l_\u{8}e_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}>         *  Mark the top line (or line _\u{8}N) with <letter>.\n",
    "  M_\u{8}<_\u{8}l_\u{8}e_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}>         *  Mark the bottom line (or line _\u{8}N) with <letter>.\n",
    "  '_\u{8}<_\u{8}l_\u{8}e_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}>         *  Go to a previously marked position (put on position _\u{8}N).\n",
    "  ''                *  Go to the previous position.\n",
    "  ^X^X              *  Same as '.\n",
    "  ESC-m_\u{8}<_\u{8}l_\u{8}e_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}>        Clear a mark.\n",
    "        ---------------------------------------------------\n",
    "        A mark is any upper-case or lower-case letter.\n",
    "        Certain marks are predefined:\n",
    "             ^  means  beginning of the file\n",
    "             $  means  end of the file\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                        C\u{8}CH\u{8}HA\u{8}AN\u{8}NG\u{8}GI\u{8}IN\u{8}NG\u{8}G F\u{8}FI\u{8}IL\u{8}LE\u{8}ES\u{8}S\n",
    "\n",
    "  :e [_\u{8}f_\u{8}i_\u{8}l_\u{8}e]            Examine a new file.\n",
    "  ^X^V                 Same as :e.\n",
    "  :n                *  Examine the (_\u{8}N-th) next file from the command line.\n",
    "  :p                *  Examine the (_\u{8}N-th) previous file from the command line.\n",
    "  :x                *  Examine the first (or _\u{8}N-th) file from the command line.\n",
    "  ^O^O                 Open the currently selected OSC8 hyperlink.\n",
    "  :d                   Delete the current file from the command line list.\n",
    "  =  ^G  :f            Print current file name.\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                    M\u{8}MI\u{8}IS\u{8}SC\u{8}CE\u{8}EL\u{8}LL\u{8}LA\u{8}AN\u{8}NE\u{8}EO\u{8}OU\u{8}US\u{8}S C\u{8}CO\u{8}OM\u{8}MM\u{8}MA\u{8}AN\u{8}ND\u{8}DS\u{8}S\n",
    "\n",
    "  -_\u{8}<_\u{8}f_\u{8}l_\u{8}a_\u{8}g_\u{8}>              Toggle a command line option [see OPTIONS below].\n",
    "  --_\u{8}<_\u{8}n_\u{8}a_\u{8}m_\u{8}e_\u{8}>             Toggle a command line option, by name.\n",
    "  __\u{8}<_\u{8}f_\u{8}l_\u{8}a_\u{8}g_\u{8}>              Display the setting of a command line option.\n",
    "  ___\u{8}<_\u{8}n_\u{8}a_\u{8}m_\u{8}e_\u{8}>             Display the setting of an option, by name.\n",
    "  +_\u{8}c_\u{8}m_\u{8}d                 Execute the less cmd each time a new file is examined.\n",
    "\n",
    "  !_\u{8}c_\u{8}o_\u{8}m_\u{8}m_\u{8}a_\u{8}n_\u{8}d             Execute the shell command with $SHELL.\n",
    "  #_\u{8}c_\u{8}o_\u{8}m_\u{8}m_\u{8}a_\u{8}n_\u{8}d             Execute the shell command, expanded like a prompt.\n",
    "  |X\u{8}X_\u{8}c_\u{8}o_\u{8}m_\u{8}m_\u{8}a_\u{8}n_\u{8}d            Pipe file between current pos & mark X\u{8}X to shell command.\n",
    "  ||X\u{8}XY\u{8}Y_\u{8}c_\u{8}o_\u{8}m_\u{8}m_\u{8}a_\u{8}n_\u{8}d          Pipe file between mark X\u{8}X and mark Y\u{8}Y to shell command.\n",
    "  s _\u{8}f_\u{8}i_\u{8}l_\u{8}e               Save input to a file.\n",
    "  v                    Edit the current file with $VISUAL or $EDITOR.\n",
    "  V                    Print version number of \"less\".\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                           O\u{8}OP\u{8}PT\u{8}TI\u{8}IO\u{8}ON\u{8}NS\u{8}S\n",
    "\n",
    "        Most options may be changed either on the command line,\n",
    "        or from within less by using the - or -- command.\n",
    "        Options may be given in one of two forms: either a single\n",
    "        character preceded by a -, or a name preceded by --.\n",
    "\n",
    "  -?  ........  --help\n",
    "                  Display help (from command line).\n",
    "  -a  ........  --search-skip-screen\n",
    "                  Search skips current screen.\n",
    "  -A  ........  --SEARCH-SKIP-SCREEN\n",
    "                  Search starts just after target line.\n",
    "  -b [_\u{8}N]  ....  --buffers=[_\u{8}N]\n",
    "                  Number of buffers.\n",
    "  -B  ........  --auto-buffers\n",
    "                  Don't automatically allocate buffers for pipes.\n",
    "  -c  ........  --clear-screen\n",
    "                  Repaint by clearing rather than scrolling.\n",
    "  -d  ........  --dumb\n",
    "                  Dumb terminal.\n",
    "  -D x\u{8}x_\u{8}c_\u{8}o_\u{8}l_\u{8}o_\u{8}r  .  --color=x\u{8}x_\u{8}c_\u{8}o_\u{8}l_\u{8}o_\u{8}r\n",
    "                  Set screen colors.\n",
    "  -e  -E  ....  --quit-at-eof  --QUIT-AT-EOF\n",
    "                  Quit at end of file.\n",
    "  -f  ........  --force\n",
    "                  Force open non-regular files.\n",
    "  -F  ........  --quit-if-one-screen\n",
    "                  Quit if entire file fits on first screen.\n",
    "  -g  ........  --hilite-search\n",
    "                  Highlight only last match for searches.\n",
    "  -G  ........  --HILITE-SEARCH\n",
    "                  Don't highlight any matches for searches.\n",
    "  -h [_\u{8}N]  ....  --max-back-scroll=[_\u{8}N]\n",
    "                  Backward scroll limit.\n",
    "  -i  ........  --ignore-case\n",
    "                  Ignore case in searches that do not contain uppercase.\n",
    "  -I  ........  --IGNORE-CASE\n",
    "                  Ignore case in all searches.\n",
    "  -j [_\u{8}N]  ....  --jump-target=[_\u{8}N]\n",
    "                  Screen position of target lines.\n",
    "  -J  ........  --status-column\n",
    "                  Display a status column at left edge of screen.\n",
    "  -k _\u{8}f_\u{8}i_\u{8}l_\u{8}e  ...  --lesskey-file=_\u{8}f_\u{8}i_\u{8}l_\u{8}e\n",
    "                  Use a compiled lesskey file.\n",
    "  -K  ........  --quit-on-intr\n",
    "                  Exit less in response to ctrl-C.\n",
    "  -L  ........  --no-lessopen\n",
    "                  Ignore the LESSOPEN environment variable.\n",
    "  -m  -M  ....  --long-prompt  --LONG-PROMPT\n",
    "                  Set prompt style.\n",
    "  -n .........  --line-numbers\n",
    "                  Suppress line numbers in prompts and messages.\n",
    "  -N .........  --LINE-NUMBERS\n",
    "                  Display line number at start of each line.\n",
    "  -o [_\u{8}f_\u{8}i_\u{8}l_\u{8}e] ..  --log-file=[_\u{8}f_\u{8}i_\u{8}l_\u{8}e]\n",
    "                  Copy to log file (standard input only).\n",
    "  -O [_\u{8}f_\u{8}i_\u{8}l_\u{8}e] ..  --LOG-FILE=[_\u{8}f_\u{8}i_\u{8}l_\u{8}e]\n",
    "                  Copy to log file (unconditionally overwrite).\n",
    "  -p _\u{8}p_\u{8}a_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}n .  --pattern=[_\u{8}p_\u{8}a_\u{8}t_\u{8}t_\u{8}e_\u{8}r_\u{8}n]\n",
    "                  Start at pattern (from command line).\n",
    "  -P [_\u{8}p_\u{8}r_\u{8}o_\u{8}m_\u{8}p_\u{8}t]   --prompt=[_\u{8}p_\u{8}r_\u{8}o_\u{8}m_\u{8}p_\u{8}t]\n",
    "                  Define new prompt.\n",
    "  -q  -Q  ....  --quiet  --QUIET  --silent --SILENT\n",
    "                  Quiet the terminal bell.\n",
    "  -r  -R  ....  --raw-control-chars  --RAW-CONTROL-CHARS\n",
    "                  Output \"raw\" control characters.\n",
    "  -s  ........  --squeeze-blank-lines\n",
    "                  Squeeze multiple blank lines.\n",
    "  -S  ........  --chop-long-lines\n",
    "                  Chop (truncate) long lines rather than wrapping.\n",
    "  -t _\u{8}t_\u{8}a_\u{8}g  ....  --tag=[_\u{8}t_\u{8}a_\u{8}g]\n",
    "                  Find a tag.\n",
    "  -T [_\u{8}t_\u{8}a_\u{8}g_\u{8}s_\u{8}f_\u{8}i_\u{8}l_\u{8}e] --tag-file=[_\u{8}t_\u{8}a_\u{8}g_\u{8}s_\u{8}f_\u{8}i_\u{8}l_\u{8}e]\n",
    "                  Use an alternate tags file.\n",
    "  -u  -U  ....  --underline-special  --UNDERLINE-SPECIAL\n",
    "                  Change handling of backspaces, tabs and carriage returns.\n",
    "  -V  ........  --version\n",
    "                  Display the version number of \"less\".\n",
    "  -w  ........  --hilite-unread\n",
    "                  Highlight first new line after full screen movement.\n",
    "  -W  ........  --HILITE-UNREAD\n",
    "                  Highlight first new line after any movement.\n",
    "  -x [_\u{8}N[,...]]  --tabs=[_\u{8}N[,...]]\n",
    "                  Set tab stops.\n",
    "  -X  ........  --no-init\n",
    "                  Don't use termcap init/deinit strings.\n",
    "  -y [_\u{8}N]  ....  --max-forw-scroll=[_\u{8}N]\n",
    "                  Forward scroll limit.\n",
    "  -z [_\u{8}N]  ....  --window=[_\u{8}N]\n",
    "                  Set size of window.\n",
    "  -\" [_\u{8}c[_\u{8}c]]  .  --quotes=[_\u{8}c[_\u{8}c]]\n",
    "                  Set shell quote characters.\n",
    "  -~  ........  --tilde\n",
    "                  Don't display tildes after end of file.\n",
    "  -# [_\u{8}N]  ....  --shift=[_\u{8}N]\n",
    "                  Set horizontal scroll amount (0 = one half screen width).\n",
    "\n",
    "                --autosave=[_\u{8}m_\u{8}/_\u{8}!_\u{8}*]\n",
    "                  Actions which cause the history file to be saved.\n",
    "                --emouse=[_\u{8}v_\u{8}s_\u{8}c_\u{8}r_\u{8}o_\u{8}l_\u{8}l,_\u{8}v_\u{8}d_\u{8}r_\u{8}a_\u{8}g,_\u{8}h_\u{8}s_\u{8}c_\u{8}r_\u{8}o_\u{8}l_\u{8}l,_\u{8}h_\u{8}d_\u{8}r_\u{8}a_\u{8}g,_\u{8}l_\u{8}c_\u{8}l_\u{8}i_\u{8}c_\u{8}k,_\u{8}r_\u{8}c_\u{8}l_\u{8}i_\u{8}c_\u{8}k]\n",
    "                  Enable mouse features.\n",
    "                --end-prompt=[_\u{8}s_\u{8}t_\u{8}r_\u{8}i_\u{8}n_\u{8}g]\n",
    "                  String to be printed after erasing the prompt.\n",
    "                --exit-follow-on-close\n",
    "                  Exit F command on a pipe when writer closes pipe.\n",
    "                --file-size\n",
    "                  Automatically determine the size of the input file.\n",
    "                --follow-name\n",
    "                  The F command changes files if the input file is renamed.\n",
    "                --form-feed\n",
    "                  Stop scrolling when a form feed character is reached.\n",
    "                --header=[_\u{8}L[,_\u{8}C[,_\u{8}N]]]\n",
    "                  Use _\u{8}L lines (starting at line _\u{8}N) and _\u{8}C columns as headers.\n",
    "                --hilite-target\n",
    "                  Highlight the target line.\n",
    "                --incsearch\n",
    "                  Search file as each pattern character is typed in.\n",
    "                --intr=[_\u{8}C]\n",
    "                  Use _\u{8}C instead of ^X to interrupt a read.\n",
    "                --lesskey-context=_\u{8}t_\u{8}e_\u{8}x_\u{8}t\n",
    "                  Use lesskey source file contents.\n",
    "                --lesskey-src=_\u{8}f_\u{8}i_\u{8}l_\u{8}e\n",
    "                  Use a lesskey source file.\n",
    "                --line-num-width=[_\u{8}N]\n",
    "                  Set the width of the -N line number field to _\u{8}N characters.\n",
    "                --match-shift=[_\u{8}N]\n",
    "                  Show at least _\u{8}N characters to the left of a search match.\n",
    "                --modelines=[_\u{8}N]\n",
    "                  Read _\u{8}N lines from the input file and look for vim modelines.\n",
    "                --mouse\n",
    "                  Enable mouse clicking and vertical scrolling.\n",
    "                --no-edit-warn\n",
    "                  Don't warn when using v command on a file opened via LESSOPEN.\n",
    "                --no-keypad\n",
    "                  Don't send termcap keypad init/deinit strings.\n",
    "                --no-histdups\n",
    "                  Remove duplicates from command history.\n",
    "                --no-number-headers\n",
    "                  Don't give line numbers to header lines.\n",
    "                --no-paste\n",
    "                  Ignore pasted input.\n",
    "                --no-search-header-lines\n",
    "                  Searches do not include header lines.\n",
    "                --no-search-header-columns\n",
    "                  Searches do not include header columns.\n",
    "                --no-search-headers\n",
    "                  Searches do not include header lines or columns.\n",
    "                --no-vbell\n",
    "                  Disable the terminal's visual bell.\n",
    "                --redraw-on-quit\n",
    "                  Redraw final screen when quitting.\n",
    "                --rscroll=[_\u{8}C]\n",
    "                  Set the character used to mark truncated lines.\n",
    "                --save-marks\n",
    "                  Retain marks across invocations of less.\n",
    "                --search-options=[EFKNRW-]\n",
    "                  Set default options for every search.\n",
    "                --show-preproc-errors\n",
    "                  Display a message if preprocessor exits with an error status.\n",
    "                --past-eof\n",
    "                  Scrolling commands continue past end of file.\n",
    "                --proc-backspace\n",
    "                  Process backspaces for bold/underline.\n",
    "                --PROC-BACKSPACE\n",
    "                  Treat backspaces as control characters.\n",
    "                --proc-return\n",
    "                  Delete carriage returns before newline.\n",
    "                --PROC-RETURN\n",
    "                  Treat carriage returns as control characters.\n",
    "                --proc-tab\n",
    "                  Expand tabs to spaces.\n",
    "                --PROC-TAB\n",
    "                  Treat tabs as control characters.\n",
    "                --status-col-width=[_\u{8}N]\n",
    "                  Set the width of the -J status column to _\u{8}N characters.\n",
    "                --status-line\n",
    "                  Highlight or color the entire line containing a mark.\n",
    "                --use-backslash\n",
    "                  Subsequent options use backslash as escape char.\n",
    "                --use-color\n",
    "                  Enables colored text.\n",
    "                --wheel-lines=[_\u{8}N]\n",
    "                  Each click of the mouse wheel moves _\u{8}N lines.\n",
    "                --wordwrap\n",
    "                  Wrap lines at spaces.\n",
    "\n",
    "\n",
    " ---------------------------------------------------------------------------\n",
    "\n",
    "                          L\u{8}LI\u{8}IN\u{8}NE\u{8}E E\u{8}ED\u{8}DI\u{8}IT\u{8}TI\u{8}IN\u{8}NG\u{8}G\n",
    "\n",
    "        These keys can be used to edit text being entered \n",
    "        on the \"command line\" at the bottom of the screen.\n",
    "\n",
    " RightArrow ..................... ESC-l ... Move cursor right one character.\n",
    " LeftArrow ...................... ESC-h ... Move cursor left one character.\n",
    " ctrl-RightArrow  ESC-RightArrow  ESC-w ... Move cursor right one word.\n",
    " ctrl-LeftArrow   ESC-LeftArrow   ESC-b ... Move cursor left one word.\n",
    " HOME ........................... ESC-0 ... Move cursor to start of line.\n",
    " END ............................ ESC-$ ... Move cursor to end of line.\n",
    " BACKSPACE ................................ Delete char to left of cursor.\n",
    " DELETE ......................... ESC-x ... Delete char under cursor.\n",
    " ctrl-BACKSPACE   ESC-BACKSPACE ........... Delete word to left of cursor.\n",
    " ctrl-DELETE .... ESC-DELETE .... ESC-X ... Delete word under cursor.\n",
    " ctrl-U ......... ESC (MS-DOS only) ....... Delete entire line.\n",
    " UpArrow ........................ ESC-k ... Retrieve previous command line.\n",
    " DownArrow ...................... ESC-j ... Retrieve next command line.\n",
    " TAB ...................................... Complete filename & cycle.\n",
    " SHIFT-TAB ...................... ESC-TAB   Complete filename & reverse cycle.\n",
    " ctrl-L ................................... Complete filename, list all.\n",
    "",
);

#[derive(Default)]
struct DisplayOptions {
    tabs: Vec<usize>,
    pattern: Option<String>,
    prompt: Option<String>,
    jump: Option<usize>,
    squeeze: bool,
    status_column: bool,
    long_prompt: bool,
    log: Option<(String, bool)>,
    tag: Option<String>,
    tag_file: Option<String>,
    initial_line: usize,
    shift: usize,
    header: usize,
    modelines: usize,
    wordwrap: bool,
    status_line: bool,
    hilite_unread: bool,
    use_color: bool,
}

struct Config {
    display: DisplayOptions,
    quit_at_eof: bool,
    quit_first_eof: bool,
    quit_one_screen: bool,
    ignore_case: bool,
    ignore_case_all: bool,
    show_line_numbers: bool,
    suppress_line_numbers: bool,
    chop_long_lines: bool,
    window_size: usize,
    file_size: bool,
    line_num_width: usize,
    rscroll: String,
    force: bool,
    default_stdin: bool,
    files: Vec<String>,
}

/// GNU less 710's number reader (`option.c` `getnumc`): skip blanks, an
/// optional `-` when the option allows it, then one or more digits;
/// trailing junk is left for the scanner to rescan (`-z 5x` is 5, and
/// the `x` is then read as an option letter). A leading `+` is NOT a
/// number. On failure the cursor is left at the first character of the
/// would-be value, because GNU resumes scanning there — that rescan is
/// what makes `-z abc` warn about `-b` as well. A magnitude past
/// `i32::MAX` is GNU's NUM_ERR_OVERFLOW ("Number too large in ..."):
/// the value is not stored, but the digits are consumed.
#[derive(Clone, Copy, PartialEq)]
enum NumErr {
    Missing,
    Negative,
    /// Past C `int` range: GNU's `lstrtoic` fails and `getnumc`
    /// reports NUM_ERR_OVERFLOW without storing the value — but the
    /// digits ARE consumed, so callers resume after them (no rescan).
    Overflow,
}

fn getnumc(chars: &[char], pos: &mut usize, neg_ok: bool) -> Result<i64, NumErr> {
    let mut i = *pos;
    while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
        i += 1;
    }
    let start = i;
    let mut neg = false;
    if i < chars.len() && chars[i] == '-' {
        if !neg_ok {
            *pos = start;
            return Err(NumErr::Negative);
        }
        neg = true;
        i += 1;
    }
    let digits_start = i;
    let mut val: i64 = 0;
    while i < chars.len() && chars[i].is_ascii_digit() {
        val = val
            .saturating_mul(10)
            .saturating_add(chars[i] as i64 - '0' as i64);
        i += 1;
    }
    if i == digits_start {
        *pos = start;
        return Err(NumErr::Missing);
    }
    if val > i64::from(i32::MAX) {
        *pos = i;
        return Err(NumErr::Overflow);
    }
    *pos = i;
    Ok(if neg { -val } else { val })
}

fn getnumc_str(s: &str, neg_ok: bool) -> Result<i64, NumErr> {
    let chars: Vec<char> = s.chars().collect();
    let mut pos = 0;
    getnumc(&chars, &mut pos, neg_ok)
}

fn read_word(chars: &[char], i: &mut usize) -> String {
    let start = *i;
    while *i < chars.len() && chars[*i] != ' ' && chars[*i] != '\t' {
        *i += 1;
    }
    chars[start..*i].iter().collect()
}

#[derive(Clone, Copy, PartialEq)]
enum OptKind {
    Flag,
    Number { neg_ok: bool },
    Str,
}

#[derive(Clone, Copy)]
struct OptDef {
    short: Option<char>,
    long: &'static str,
    kind: OptKind,
    /// GNU's `opt_desc`: how the option is named when its value arrived
    /// (or failed to arrive) through the pending carry.
    desc: &'static str,
}

/// What a dangling value option at the end of a scan string consumes
/// from the next string.
#[derive(Clone, Copy)]
enum Pending {
    /// One of this port's value options (index into `Scanner::defs`).
    Real(usize),
    /// A GNU number option this port does not implement: the value is
    /// parsed (and its failure reported, under this `opt_desc`) and
    /// discarded.
    DiscardNumber(&'static str),
    /// A GNU string option this port does not implement: the value
    /// is discarded unread, but a value that never arrives is the
    /// scan's fatal outcome, reported under this `opt_desc`.
    DiscardStr(&'static str),
}

#[derive(Clone, Copy, PartialEq)]
enum ScanOutcome {
    Ok,
    Help,
    Version,
}

/// How a scan fragment ended: keep going, abandon the rest of this
/// string (GNU's behaviour after an unknown option), or stop scanning
/// entirely (help/version were reached).
#[derive(Clone, Copy, PartialEq)]
enum Flow {
    Continue,
    Abandon,
    Stop,
}

struct LessScan {
    outcome: ScanOutcome,
    missing_value_desc: Option<&'static str>,
    flags: Vec<&'static str>,
    show_line_numbers: bool,
    suppress_line_numbers: bool,
    quit_at_eof: bool,
    quit_first_eof: bool,
    ignore_case: bool,
    ignore_case_all: bool,
    window: Option<i64>,
    line_num_width: Option<i64>,
    rscroll: Option<String>,
    display: DisplayOptions,
    files: Vec<String>,
}

/// GNU 710 `opttbl.c` classes for the letters this port does not
/// implement. They are reachable in fresh clusters and when the scanner
/// rescans a failed number's tail: silent entries are tri-state or
/// boolean toggles with no output, number entries demand a number of
/// their own, string entries swallow the rest of the string.
enum GnuLetter {
    Silent,
    Number(&'static str),
    Str(&'static str),
    Unknown,
}

fn gnu_letter(c: char) -> GnuLetter {
    match c {
        // TRIPLE (with their case flips) and BOOL entries.
        'a' | 'A' | 'B' | 'c' | 'C' | 'd' | 'J' | 'L' | 'm' | 'M' | 's' | 'u' | 'U' | 'w' | 'W'
        | 'X' | '~' => GnuLetter::Silent,
        'b' => GnuLetter::Number("-b (--buffers)"),
        'h' => GnuLetter::Number("-h (--max-back-scroll)"),
        'y' => GnuLetter::Number("-y (--max-forw-scroll)"),
        // String options, with their GNU `opt_desc` strings
        // (probed from the 710 oracle's dangling-value messages).
        'D' => GnuLetter::Str("-D (--color)"),
        'j' => GnuLetter::Str("-j (--jump-target)"),
        'k' => GnuLetter::Str("-k (--lesskey-file)"),
        'o' => GnuLetter::Str("-o (--log-file)"),
        'O' => GnuLetter::Str("-O (--LOG-FILE)"),
        'p' => GnuLetter::Str("-p (--pattern)"),
        'P' => GnuLetter::Str("-P (--prompt)"),
        't' => GnuLetter::Str("-t (--tag)"),
        'T' => GnuLetter::Str("-T (--tag-file)"),
        'x' => GnuLetter::Str("-x (--tabs)"),
        '"' => GnuLetter::Str("-\" (--quotes)"),
        '#' => GnuLetter::Str("-# (--shift)"),
        _ => GnuLetter::Unknown,
    }
}

/// The scanner proper (#1999 items 6-9, 11). One instance walks the
/// `LESS` string and then every argv token as a single continuous scan,
/// exactly like GNU's `scan_option` + `pendopt` pair: warnings are
/// written to stderr as they happen, an unknown option abandons only
/// the rest of its string, and a value option left dangling at the end
/// of one string silently consumes the next string whole. The shared
/// getopt-shaped `argopt` cannot express any of this (it hard-fails
/// unknown options), so less no longer uses it; item 15's `-h` hijack
/// is preserved by the first-letter rule in `scan_letters`.
struct Scanner<'a, 'e> {
    ctx: &'a Ctx<'e>,
    defs: Vec<OptDef>,
    pending: Option<Pending>,
    after_dd: bool,
    set_default: bool,
    outcome: ScanOutcome,
    flags: Vec<&'static str>,
    show_line_numbers: bool,
    suppress_line_numbers: bool,
    quit_at_eof: bool,
    quit_first_eof: bool,
    ignore_case: bool,
    ignore_case_all: bool,
    window: Option<i64>,
    line_num_width: Option<i64>,
    rscroll: Option<String>,
    display: DisplayOptions,
    files: Vec<String>,
}

impl<'a, 'e> Scanner<'a, 'e> {
    fn new(ctx: &'a Ctx<'e>) -> Self {
        // The scanner's option universe is the port's own OPTS table
        // (plus the virtual `help` the shared parser used to inject):
        // kinds refine `takes_value` per option.
        let mut defs: Vec<OptDef> = OPTS
            .iter()
            .map(|spec| {
                let (kind, desc) = match spec.long {
                    "window" => (OptKind::Number { neg_ok: true }, "-z (--window)"),
                    "line-num-width" => (OptKind::Number { neg_ok: false }, "--line-num-width"),
                    "log-file" => (OptKind::Str, "-o (--log-file)"),
                    "LOG-FILE" => (OptKind::Str, "-O (--LOG-FILE)"),
                    "tag" => (OptKind::Str, "-t (--tag)"),
                    "tag-file" => (OptKind::Str, "-T (--tag-file)"),
                    "shift" => (OptKind::Str, "-# (--shift)"),
                    "header" => (OptKind::Str, "--header"),
                    "modelines" => (OptKind::Number { neg_ok: false }, "--modelines"),
                    "tabs" => (OptKind::Str, "-x (--tabs)"),
                    "pattern" => (OptKind::Str, "-p (--pattern)"),
                    "prompt" => (OptKind::Str, "-P (--prompt)"),
                    "jump-target" => (OptKind::Str, "-j (--jump-target)"),
                    "max-back-scroll" => {
                        (OptKind::Number { neg_ok: false }, "-h (--max-back-scroll)")
                    }
                    "max-forw-scroll" => {
                        (OptKind::Number { neg_ok: false }, "-y (--max-forw-scroll)")
                    }
                    "rscroll" => (OptKind::Str, "--rscroll"),
                    _ if spec.takes_value => (OptKind::Str, ""),
                    _ => (OptKind::Flag, ""),
                };
                OptDef {
                    short: spec.short,
                    long: spec.long,
                    kind,
                    desc,
                }
            })
            .collect();
        defs.push(OptDef {
            short: Some('h'),
            long: "help",
            kind: OptKind::Flag,
            desc: "",
        });
        Scanner {
            ctx,
            defs,
            pending: None,
            after_dd: false,
            set_default: false,
            outcome: ScanOutcome::Ok,
            flags: Vec::new(),
            show_line_numbers: false,
            suppress_line_numbers: false,
            quit_at_eof: false,
            quit_first_eof: false,
            ignore_case: false,
            ignore_case_all: false,
            window: None,
            line_num_width: None,
            rscroll: None,
            display: DisplayOptions::default(),
            files: Vec::new(),
        }
    }

    fn warn_no_such(&self, io: &mut Io, printopt: &str) {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                self.ctx,
                "command.less.error.no_such_option",
                "There is no {option} option (\"less --help\" for help)",
                option = printopt
            )
        );
    }

    fn warn_number(&self, io: &mut Io, err: NumErr, printopt: &str) {
        let _ = writeln!(
            io.stderr,
            "{}",
            match err {
                NumErr::Missing => tr!(
                    self.ctx,
                    "command.less.error.number_required",
                    "Number is required after {option}",
                    option = printopt
                ),
                NumErr::Negative => tr!(
                    self.ctx,
                    "command.less.error.negative_number",
                    "Negative number not allowed in {option}",
                    option = printopt
                ),
                NumErr::Overflow => tr!(
                    self.ctx,
                    "command.less.error.number_too_large",
                    "Number too large in {option}",
                    option = printopt
                ),
            }
        );
    }

    fn warn_value(&self, io: &mut Io, printopt: &str) {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                self.ctx,
                "command.less.error.value_required",
                "Value is required after {option}",
                option = printopt
            )
        );
    }

    fn warn_eq(&self, io: &mut Io, printopt: &str) {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                self.ctx,
                "command.less.error.should_not_be_followed_by_eq",
                "The {option} option should not be followed by =",
                option = printopt
            )
        );
    }

    /// Apply a flag option. Returns true when scanning must stop
    /// (help/version reached — GNU validates nothing after them).
    fn apply_flag(&mut self, def: OptDef) -> bool {
        if self.set_default {
            // The `-+X` / `--+name` reset prefix (option.c's
            // set_default, consulted only for O_BOOL/O_TRIPLE):
            // the modeled triple pairs return to their joint
            // default and a plain flag is dropped from the set.
            // help/version carry no state to reset and still
            // answer (oracle: `--+help` prints the help text).
            match def.long {
                "help" => {
                    self.outcome = ScanOutcome::Help;
                    return true;
                }
                "version" => {
                    self.outcome = ScanOutcome::Version;
                    return true;
                }
                "line-numbers" | "LINE-NUMBERS" => {
                    self.show_line_numbers = false;
                    self.suppress_line_numbers = false;
                }
                "quit-at-eof" | "QUIT-AT-EOF" => {
                    self.quit_at_eof = false;
                    self.quit_first_eof = false;
                }
                "ignore-case" | "IGNORE-CASE" => {
                    self.ignore_case = false;
                    self.ignore_case_all = false;
                }
                long => {
                    self.flags.retain(|f| *f != long);
                }
            }
            return false;
        }
        match def.long {
            "help" => {
                self.outcome = ScanOutcome::Help;
                true
            }
            "version" => {
                self.outcome = ScanOutcome::Version;
                true
            }
            "line-numbers" => {
                self.show_line_numbers = false;
                self.suppress_line_numbers = true;
                false
            }
            "LINE-NUMBERS" => {
                self.show_line_numbers = true;
                self.suppress_line_numbers = false;
                false
            }
            // GNU's O_TRIPLE pairs share ONE variable per pair
            // (opttbl.c: &quit_at_eof, &caseless): a later spelling
            // replaces the earlier one outright, across the LESS ->
            // argv boundary too — the flags Vec must not accumulate
            // both spellings.
            "quit-at-eof" => {
                self.quit_at_eof = true;
                self.quit_first_eof = false;
                false
            }
            "QUIT-AT-EOF" => {
                self.quit_first_eof = true;
                self.quit_at_eof = false;
                false
            }
            "ignore-case" => {
                self.ignore_case = true;
                self.ignore_case_all = false;
                false
            }
            "IGNORE-CASE" => {
                self.ignore_case_all = true;
                self.ignore_case = false;
                false
            }
            long => {
                if !self.flags.contains(&long) {
                    self.flags.push(long);
                }
                false
            }
        }
    }

    fn apply_number(&mut self, io: &mut Io, def: OptDef, value: i64) {
        match def.long {
            "modelines" => self.display.modelines = value.max(0) as usize,
            "window" => self.window = Some(value),
            "line-num-width" => {
                // GNU's opt_linenum_width handler (optfunc.c): a
                // stored width over MAX_LINENUM_WIDTH (16) is
                // rejected with a warning and reset to the default
                // (MIN_LINENUM_WIDTH, 7).
                if value > 16 {
                    let _ = writeln!(
                        io.stderr,
                        "{}",
                        tr!(
                            self.ctx,
                            "command.less.error.line_num_width_too_large",
                            "Line number width must not be larger than 16"
                        )
                    );
                    self.line_num_width = Some(7);
                } else {
                    self.line_num_width = Some(value);
                }
            }
            _ => {}
        }
    }

    fn apply_string(&mut self, def: OptDef, value: &str) {
        match def.long {
            "tag" => self.display.tag = Some(value.to_owned()),
            "tag-file" => self.display.tag_file = Some(value.to_owned()),
            "log-file" | "LOG-FILE" => {
                self.display.log = Some((value.to_owned(), def.long == "LOG-FILE"))
            }
            "shift" => self.display.shift = value.parse().unwrap_or_default(),
            "header" => {
                self.display.header = value
                    .split(',')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or_default()
            }
            "rscroll" => self.rscroll = Some(value.to_owned()),
            "prompt" => self.display.prompt = Some(value.to_owned()),
            "pattern" => self.display.pattern = Some(value.to_owned()),
            "jump-target" => {
                self.display.jump = value.parse::<usize>().ok().map(|n| n.saturating_sub(1))
            }
            "tabs" => {
                let mut stops = Vec::new();
                for stop in value.split(',').filter_map(|v| v.parse::<usize>().ok()) {
                    if stop > stops.last().copied().unwrap_or(0) && stop <= 65536 {
                        stops.push(stop);
                    }
                }
                self.display.tabs = stops;
            }
            _ => {}
        }
    }

    /// The whole next string is the pending option's value; a failure
    /// here is reported under the option's `opt_desc` and the value is
    /// NOT rescanned (GNU consumes it as-is).
    fn consume_pending(&mut self, io: &mut Io, s: &str) {
        match self.pending.take() {
            Some(Pending::Real(idx)) => {
                let def = self.defs[idx];
                match def.kind {
                    OptKind::Number { neg_ok } => match getnumc_str(s, neg_ok) {
                        Ok(n) => self.apply_number(io, def, n),
                        Err(e) => self.warn_number(io, e, def.desc),
                    },
                    OptKind::Str => self.apply_string(def, s),
                    OptKind::Flag => {}
                }
            }
            Some(Pending::DiscardNumber(desc)) => {
                if let Err(e) = getnumc_str(s, true) {
                    self.warn_number(io, e, desc);
                }
            }
            Some(Pending::DiscardStr(_)) | None => {}
        }
    }

    /// Feed one string to the scan: the whole `LESS` value (top =
    /// false) or one argv token (top = true).
    fn scan(&mut self, io: &mut Io, s: &str, top: bool) {
        if top && s == "--" {
            // GNU's main loop checks the exact `--` token BEFORE the
            // pending-option check (main.c): it is never consumed as
            // a pending value and never becomes an operand itself —
            // it only ends option scanning, and a second one is
            // swallowed the same way.
            self.after_dd = true;
            return;
        }
        if top && self.after_dd {
            // Past the marker every token is an operand, even while
            // an option is still pending (GNU checks end_opts first;
            // the dangling option is reported by finish()).
            self.files.push(s.to_string());
            return;
        }
        if self.pending.is_some() {
            self.consume_pending(io, s);
            return;
        }
        if self.outcome != ScanOutcome::Ok {
            return;
        }
        if top {
            // Both the FFI document predicate and the actual run must
            // consume startup commands. Pending values and -- take priority.
            if let Some(cmd) = s.strip_prefix('+').filter(|cmd| !cmd.is_empty()) {
                match cmd {
                    "G" => self.display.initial_line = usize::MAX,
                    "g" => self.display.initial_line = 0,
                    _ if cmd.starts_with('/') => self.display.pattern = Some(cmd[1..].to_owned()),
                    _ => {
                        if let Ok(n) = cmd.parse::<usize>() {
                            self.display.initial_line = n.saturating_sub(1);
                        }
                    }
                }
                return;
            }
            if !s.starts_with('-') || s == "-" {
                self.files.push(s.to_string());
                return;
            }
        }
        let chars: Vec<char> = s.chars().collect();
        self.scan_string(io, &chars, top);
    }

    fn scan_string(&mut self, io: &mut Io, chars: &[char], top: bool) {
        let mut i = 0usize;
        while i < chars.len() {
            if self.outcome != ScanOutcome::Ok {
                return;
            }
            let c = chars[i];
            if c == ' ' || c == '\t' {
                i += 1;
                continue;
            }
            if c != '-' {
                // A bare word: inside the LESS string it carries no
                // meaning and is skipped (argv operands are claimed
                // whole by `scan` before reaching here).
                let _ = read_word(chars, &mut i);
                continue;
            }
            if i + 1 < chars.len() && chars[i + 1] == '-' {
                // A long name. GNU's scan_option recomputes the
                // reset state at every '-': "--+name" resets the
                // option, "--name" sets it. A bare "--" word is
                // NOT an end-of-options marker inside a string
                // (only an exact "--" argv token is one, handled
                // in `scan`): the empty name is looked up like any
                // other and warned about, with the rest of the
                // string as the printopt.
                i += 2;
                self.set_default = i < chars.len() && chars[i] == '+';
                if self.set_default {
                    i += 1;
                }
                match self.scan_long(io, chars, &mut i) {
                    Flow::Continue => continue,
                    Flow::Abandon | Flow::Stop => return,
                }
            } else if i + 1 >= chars.len() || chars[i + 1] == ' ' || chars[i + 1] == '\t' {
                // A lone "-": the stdin operand.
                if top {
                    self.files.push("-".to_string());
                }
                i += 1;
            } else {
                i += 1; // consume '-'
                        // A '+' right after the dash is GNU's reset prefix
                        // ("-+X"): it recomputes the reset state for this
                        // word, and a word that is only "-+" is silently
                        // done. The reset path scans with first = false:
                        // the letter after '+' is not "immediately after
                        // a '-'", so 'h' there is GNU's numeric
                        // --max-back-scroll, not the port's help (item 15).
                self.set_default = i < chars.len() && chars[i] == '+';
                if self.set_default {
                    i += 1;
                    if i >= chars.len() || chars[i] == ' ' || chars[i] == '\t' {
                        continue;
                    }
                    if chars[i].is_ascii_digit() {
                        // "-+NUM" still hits GNU's digit case (the
                        // more-compat window form); set_default is
                        // ignored for O_NUMBER, so the value is
                        // read and applied as usual.
                        let mut pos = i;
                        match getnumc(chars, &mut pos, true) {
                            Ok(n) => {
                                self.window = Some(n);
                                i = pos;
                            }
                            Err(e) => {
                                self.warn_number(io, e, "-z");
                                return;
                            }
                        }
                        if i >= chars.len() || chars[i] == ' ' || chars[i] == '\t' {
                            continue;
                        }
                        match self.scan_letters(io, chars, &mut i, false) {
                            Flow::Continue => continue,
                            Flow::Abandon | Flow::Stop => return,
                        }
                    }
                }
                match self.scan_letters(io, chars, &mut i, !self.set_default) {
                    Flow::Continue => continue,
                    Flow::Abandon | Flow::Stop => return,
                }
            }
        }
    }

    /// Scan one long option; `*i` is at the first name character.
    fn scan_long(&mut self, io: &mut Io, chars: &[char], i: &mut usize) -> Flow {
        let name_start = *i;
        let mut j = *i;
        while j < chars.len() && chars[j] != '=' && chars[j] != ' ' && chars[j] != '\t' {
            j += 1;
        }
        let name: String = chars[name_start..j].iter().collect();
        // The raw text from the name to the end of the string:
        // GNU's `printopt` for long-option diagnostics
        // ("--bogus=x", "window=abc", "line-num-width=abc -N").
        // Collected lazily — only the diagnostic branches below
        // use it, and copying the whole remaining string for every
        // recognized long option makes startup quadratic in a
        // long LESS/argv string.
        let rest = || -> String { chars[name_start..].iter().collect() };
        let has_eq = j < chars.len() && chars[j] == '=';
        let Some(idx) = self.match_long(&name) else {
            if !name.is_empty()
                && self
                    .defs
                    .iter()
                    .filter(|opt| opt.long.starts_with(&name))
                    .count()
                    > 1
            {
                let message = tr!(
                    self.ctx,
                    "command.less.error.ambiguous_prefix",
                    "{name} is an ambiguous abbreviation (\"less --help\" for help)",
                    name = name
                );
                let _ = writeln!(io.stderr, "{message}");
            } else {
                self.warn_no_such(io, &format!("--{}", rest()));
            }
            return Flow::Abandon;
        };
        let def = self.defs[idx];
        match def.kind {
            OptKind::Flag => {
                if has_eq {
                    self.warn_eq(io, &format!("--{}", rest()));
                    return Flow::Abandon;
                }
                *i = j;
                if self.apply_flag(def) {
                    Flow::Stop
                } else {
                    Flow::Continue
                }
            }
            OptKind::Number { neg_ok } => {
                // The value is read from the rest of this string
                // (after '=' or after blanks). The pending carry is
                // decided by GNU's `*s == '\0'` check on the character
                // immediately after the name/'=' — BEFORE getnumc
                // skips blanks: only a string that ends right there
                // carries; a blanks-only remainder fails inside this
                // string instead ("Number is required after window ").
                let vstart = if has_eq {
                    let v = j + 1;
                    if v >= chars.len() {
                        self.pending = Some(Pending::Real(idx));
                        return Flow::Abandon;
                    }
                    v
                } else {
                    if j >= chars.len() {
                        self.pending = Some(Pending::Real(idx));
                        return Flow::Abandon;
                    }
                    j
                };
                let mut pos = vstart;
                match getnumc(chars, &mut pos, neg_ok) {
                    Ok(n) => {
                        self.apply_number(io, def, n);
                        *i = pos;
                        Flow::Continue
                    }
                    Err(e) => {
                        self.warn_number(io, e, &rest());
                        if e == NumErr::Overflow {
                            // The digits were consumed; resume
                            // after them, do not rescan them.
                            *i = pos;
                            return Flow::Continue;
                        }
                        *i = pos;
                        self.rescan_tail(io, chars, i)
                    }
                }
            }
            OptKind::Str => {
                // Same carry rule as the number path; after the
                // blanks, GNU's optstring fails with "Value is
                // required" when nothing is left (no carry then).
                let vstart = if has_eq {
                    let v = j + 1;
                    if v >= chars.len() {
                        self.pending = Some(Pending::Real(idx));
                        return Flow::Abandon;
                    }
                    v
                } else {
                    if j >= chars.len() {
                        self.pending = Some(Pending::Real(idx));
                        return Flow::Abandon;
                    }
                    j
                };
                let mut k = vstart;
                while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
                    k += 1;
                }
                if k >= chars.len() {
                    self.warn_value(io, &rest());
                    return Flow::Abandon;
                }
                let word = read_word(chars, &mut k);
                self.apply_string(def, &word);
                *i = k;
                Flow::Continue
            }
        }
    }

    /// Exact long name, else a unique prefix of one (GNU's own table
    /// walk; an ambiguous prefix matches nothing).
    fn match_long(&self, name: &str) -> Option<usize> {
        if let Some(idx) = self.defs.iter().position(|d| d.long == name) {
            return Some(idx);
        }
        let mut found: Option<usize> = None;
        for (idx, d) in self.defs.iter().enumerate() {
            if d.long.starts_with(name) {
                if found.is_some() {
                    return None;
                }
                found = Some(idx);
            }
        }
        found
    }

    /// After a failed in-string number, GNU resumes scanning at the
    /// failed value itself: a leading '-' starts a fresh option word
    /// (the caller's main loop handles it), anything else is read as a
    /// run of option letters.
    fn rescan_tail(&mut self, io: &mut Io, chars: &[char], i: &mut usize) -> Flow {
        if *i < chars.len() && chars[*i] != '-' && chars[*i] != ' ' && chars[*i] != '\t' {
            self.scan_letters(io, chars, i, false)
        } else {
            Flow::Continue
        }
    }

    /// Scan a run of short-option letters starting at `*i` (just past
    /// the '-' of a short word, or at a rescanned value when `first`
    /// is false). `first` marks the letter immediately after a real
    /// '-': only there does 'h' keep the port's help meaning (item
    /// 15's hijack, preserved); anywhere else 'h' is GNU's numeric
    /// --max-back-scroll, as the rescan probes show.
    fn scan_letters(
        &mut self,
        io: &mut Io,
        chars: &[char],
        i: &mut usize,
        mut first: bool,
    ) -> Flow {
        // Freshly typed letters vs a failed value's rescanned tail:
        // the rescan follows GNU's option-table classes silently,
        // while a fresh letter this port does not implement warns
        // (item 6's compromise) and abandons the string — it must
        // not swallow a following operand as its value. A number
        // failure inside this run switches the rest of the run to
        // rescan mode.
        let mut fresh_letters = first;
        while *i < chars.len() && chars[*i] != ' ' && chars[*i] != '\t' {
            if self.outcome != ScanOutcome::Ok {
                return Flow::Stop;
            }
            let c = chars[*i];
            let was_first = first;
            first = false;
            if c == 'h' && was_first && *i + 1 == chars.len() {
                let idx = self.defs.iter().position(|d| d.long == "help").unwrap();
                let def = self.defs[idx];
                self.apply_flag(def);
                return Flow::Stop;
            }
            if c.is_ascii_digit() {
                if !was_first {
                    self.warn_no_such(io, &format!("-{c}"));
                    return Flow::Abandon;
                }
                // `-NUM` is `-z NUM` ("more" compatibility).
                let mut pos = *i;
                match getnumc(chars, &mut pos, true) {
                    Ok(n) => {
                        self.window = Some(n);
                        *i = pos;
                        continue;
                    }
                    Err(e) => {
                        self.warn_number(io, e, "-z");
                        return Flow::Abandon;
                    }
                }
            }
            // The framework reserves bare -h. Attached numbers and
            // clustered h use the same scanner as --max-back-scroll.
            if let Some(idx) = self
                .defs
                .iter()
                .position(|d| d.short == Some(c) && d.long != "help")
            {
                let def = self.defs[idx];
                match def.kind {
                    OptKind::Flag => {
                        if self.apply_flag(def) {
                            return Flow::Stop;
                        }
                        *i += 1;
                        continue;
                    }
                    OptKind::Number { neg_ok } => {
                        // The value is read from the rest of the
                        // string. GNU's pending carry turns on the
                        // character immediately after the letter
                        // (`*s == '\0'`), before blanks are skipped:
                        // only a letter at the very end of the string
                        // goes pending; a blanks-only remainder fails
                        // here instead of eating the next string.
                        if *i + 1 >= chars.len() {
                            self.pending = Some(Pending::Real(idx));
                            *i = chars.len();
                            return Flow::Continue;
                        }
                        let mut pos = *i + 1;
                        match getnumc(chars, &mut pos, neg_ok) {
                            Ok(n) => {
                                self.apply_number(io, def, n);
                                *i = pos;
                                continue;
                            }
                            Err(e) => {
                                self.warn_number(io, e, &format!("-{c}"));
                                if e == NumErr::Overflow {
                                    *i = pos;
                                    continue;
                                }
                                *i = pos;
                                if *i < chars.len() && chars[*i] == '-' {
                                    return Flow::Continue;
                                }
                                // Rescan the failed value as letters.
                                fresh_letters = false;
                                continue;
                            }
                        }
                    }
                    OptKind::Str => {
                        *i += 1;
                        if *i == chars.len() {
                            self.pending = Some(Pending::Real(idx));
                        } else {
                            let value = read_word(chars, i);
                            self.apply_string(def, &value);
                        }
                        return Flow::Continue;
                    }
                }
            }
            if c == '+' {
                // GNU's plus-option (option.c's `case '+'`): the
                // rest of the string is an initial-command string,
                // demanded like a value — with nothing at all after
                // the '+', GNU warns "Value is required after -+"
                // and abandons the string; otherwise the text is
                // swallowed whole. This port has no initial-command
                // face, so the text is discarded; the consumption
                // shape and the warning are GNU's. (The "-+X" reset
                // prefix is handled in scan_string, before this
                // loop is entered.)
                if *i + 1 >= chars.len() {
                    self.warn_value(io, "-+");
                }
                *i = chars.len();
                return Flow::Continue;
            }
            if fresh_letters && c != 'h' {
                // (A non-first `h` is exempt: it is GNU's numeric
                // --max-back-scroll by the rule documented at this
                // function's head, not an unsupported fresh letter.)
                self.warn_no_such(io, &format!("-{c}"));
                return Flow::Abandon;
            }
            match gnu_letter(c) {
                GnuLetter::Silent => {
                    *i += 1;
                    continue;
                }
                GnuLetter::Str(desc) => {
                    // String options swallow the rest of the string;
                    // at the very end the next string is the value.
                    if *i + 1 >= chars.len() {
                        self.pending = Some(Pending::DiscardStr(desc));
                    }
                    *i = chars.len();
                    return Flow::Continue;
                }
                GnuLetter::Number(desc) => {
                    // Same carry rule as the defs number path: only
                    // a letter at the very end of the string goes
                    // pending; a blanks-only remainder fails here.
                    if *i + 1 >= chars.len() {
                        self.pending = Some(Pending::DiscardNumber(desc));
                        *i = chars.len();
                        return Flow::Continue;
                    }
                    let mut pos = *i + 1;
                    match getnumc(chars, &mut pos, true) {
                        Ok(_) => {
                            *i = pos;
                            continue;
                        }
                        Err(e) => {
                            self.warn_number(io, e, &format!("-{c}"));
                            if e == NumErr::Overflow {
                                *i = pos;
                                continue;
                            }
                            *i = pos;
                            if *i < chars.len() && chars[*i] == '-' {
                                return Flow::Continue;
                            }
                            continue;
                        }
                    }
                }
                GnuLetter::Unknown => {
                    self.warn_no_such(io, &format!("-{c}"));
                    return Flow::Abandon;
                }
            }
        }
        Flow::Continue
    }

    fn finish(mut self) -> LessScan {
        // A value option still dangling after the last string is the
        // scan's one fatal outcome (item 9).
        let missing_value_desc = match self.pending.take() {
            Some(Pending::Real(idx)) => Some(self.defs[idx].desc),
            Some(Pending::DiscardNumber(desc)) => Some(desc),
            Some(Pending::DiscardStr(desc)) => Some(desc),
            None => None,
        };
        LessScan {
            outcome: self.outcome,
            missing_value_desc,
            flags: self.flags,
            show_line_numbers: self.show_line_numbers,
            suppress_line_numbers: self.suppress_line_numbers,
            quit_at_eof: self.quit_at_eof,
            quit_first_eof: self.quit_first_eof,
            ignore_case: self.ignore_case,
            ignore_case_all: self.ignore_case_all,
            window: self.window,
            line_num_width: self.line_num_width,
            rscroll: self.rscroll,
            display: self.display,
            files: self.files,
        }
    }
}

/// Read the whole document as bytes. The stdin branch keeps the two
/// shared `common.error.*` payloads the C++ product path already
/// translates. File operands get GNU's own diagnostics (#1999 items
/// 3, 4, 10): the returned message is the whole line, with no `less:`
/// prefix — `<name>: <reason>` for an open failure, `<name> is a
/// directory` for a directory operand, and a non-regular file is
/// refused unless `-f`/`--force` was given.
fn read_file_content(
    ctx: &Ctx,
    io: &mut Io,
    filename: &str,
    force: bool,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    if filename.is_empty() || filename == "-" {
        io.stdin.read_to_end(&mut buf).map_err(|_| {
            tr!(
                ctx,
                "common.error.read_stdin",
                "error reading from standard input"
            )
        })?;
        return Ok(buf);
    }
    let resolved = fsutil::resolve(ctx, filename);
    #[cfg(unix)]
    let resolved = if filename == "/dev/null" {
        std::path::PathBuf::from(filename)
    } else {
        resolved
    };
    let not_regular = || {
        tr!(
            ctx,
            "command.less.error.not_regular_file",
            "{file} is not a regular file (use -f to see it)",
            file = filename
        )
    };
    match std::fs::metadata(&resolved) {
        Ok(md) if md.is_dir() => {
            return Err(tr!(
                ctx,
                "command.less.error.is_a_directory",
                "{file} is a directory",
                file = filename
            ));
        }
        Ok(md) if !md.is_file() && !force => return Err(not_regular()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("{filename}: {}", fsutil::reason(&e)));
        }
        // A metadata failure by itself establishes nothing about
        // regularity, so any other error keeps its filesystem reason
        // (an invalid name, a permission failure, ...). The one
        // exception is the narrowly identified Windows device class:
        // a resolved path denoting a DOS device (NUL & friends)
        // cannot be described by metadata() at all, opens fine, and
        // is certainly not a regular file.
        Err(_) if !force && is_bare_device_path(&resolved) => {
            return Err(not_regular());
        }
        Err(e) if !force => {
            return Err(format!("{filename}: {}", fsutil::reason(&e)));
        }
        Err(_) => {}
    }
    let mut f = File::open(&resolved).map_err(|e| format!("{filename}: {}", fsutil::reason(&e)))?;
    f.read_to_end(&mut buf)
        .map_err(|_| tr!(ctx, "common.error.read_file", "error reading from file"))?;
    Ok(buf)
}

/// Whether the resolved path denotes a Windows device through
/// its final component: the name must be one of the reserved DOS
/// device names AND the parent must resolve to a real directory.
/// The leaf alone does not make a device path — `adir\NUL` opens
/// the null device, but `regular\NUL` with `regular` a plain file
/// is an ordinary bad path (GNU's face for that shape is the
/// filesystem reason: `regular/NUL: Not a directory`).
fn is_bare_device_path(resolved: &std::path::Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Some(name) = resolved.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let upper = name.to_ascii_uppercase();
    if !winux_core::path::DOS_DEVICES.contains(&upper.as_str()) {
        return false;
    }
    match resolved.parent() {
        None => true,
        Some(parent) if parent.as_os_str().is_empty() => true,
        Some(parent) => std::fs::metadata(parent).is_ok_and(|md| md.is_dir()),
    }
}

/// Split a document into display lines, GNU-style: a trailing newline does
/// not open an empty last line, and an empty document has no lines. A CR
/// before the LF is dropped for display (the predecessor's
/// `split_text_lines`), while the non-tty face still passes raw bytes.
fn split_lines(content: &[u8], squeeze: bool) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < content.len() {
        match content[start..].iter().position(|&b| b == b'\n') {
            Some(off) => {
                let mut end = start + off;
                if end > start && content[end - 1] == b'\r' {
                    end -= 1;
                }
                lines.push(content[start..end].to_vec());
                start += off + 1;
            }
            None => {
                let mut end = content.len();
                if end > start && content[end - 1] == b'\r' {
                    end -= 1;
                }
                lines.push(content[start..end].to_vec());
                break;
            }
        }
    }
    if squeeze {
        lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    }
    lines
}

/// Render one pager line to bytes. `-S` chops at `width` bytes and marks the
/// last column with the `--rscroll` character (default `>`), exactly the
/// predecessor's `rendered.resize(width)` + `back() = rscroll`, which never
/// consults a UTF-8 boundary — a multibyte line chopped mid-sequence is
/// valid output because the bytes are copied, not re-encoded.
fn render_line(cfg: &Config, line_index: usize, line: &[u8], width: usize) -> Vec<u8> {
    render_shifted(cfg, line_index, line, width, 0)
}

fn render_shifted(
    cfg: &Config,
    line_index: usize,
    line: &[u8],
    width: usize,
    shift: usize,
) -> Vec<u8> {
    // Reserve the number field only when numbering is on: an unused
    // (and possibly huge) width must not drive the allocation.
    let mut rendered = Vec::with_capacity(
        line.len()
            + if cfg.show_line_numbers {
                cfg.line_num_width + 2
            } else {
                0
            },
    );
    if cfg.display.status_column {
        rendered.push(b' ');
    }
    if cfg.show_line_numbers {
        let num = (line_index + 1).to_string();
        for _ in num.len()..cfg.line_num_width {
            rendered.push(b' ');
        }
        rendered.extend_from_slice(num.as_bytes());
        rendered.push(b' ');
    }
    let margin = rendered.len();
    let mut stops = cfg.display.tabs.as_slice();
    if shift > 0 && stops.is_empty() {
        stops = &[8];
    }
    if let Some(&last) = stops.last() {
        let interval = last - stops.iter().rev().nth(1).copied().unwrap_or(0);
        let mut col = 0;
        for part in line.split_inclusive(|b| *b == b'\t') {
            if let Some(text) = part.strip_suffix(b"\t") {
                rendered.extend_from_slice(text);
                col += String::from_utf8_lossy(text)
                    .chars()
                    .map(char_display_width)
                    .sum::<usize>();
                let next = stops
                    .get(stops.partition_point(|&stop| stop <= col))
                    .copied()
                    .unwrap_or_else(|| col + interval - (col - last) % interval);
                rendered.resize(rendered.len() + next - col, b' ');
                col = next;
            } else {
                rendered.extend_from_slice(part);
            }
        }
    } else {
        rendered.extend_from_slice(line);
    }
    // Shift in terminal cells after expanding tabs. Keep the gutter fixed
    // and leave malformed input byte-preserving.
    if shift > 0 {
        let body = &rendered[margin..];
        let mut cut = shift.min(body.len());
        let mut pad = false;
        if let Ok(text) = std::str::from_utf8(body) {
            let mut cells = 0;
            cut = body.len();
            for (offset, ch) in text.char_indices() {
                let size = crate::col_unicode::wcwidth(ch).max(0) as usize;
                if cells >= shift && size > 0 {
                    cut = offset;
                    break;
                }
                cells += size;
            }
            pad = cells > shift;
        }
        rendered.drain(margin..margin + cut);
        if pad {
            rendered.insert(margin, b' ');
        }
    }
    if cfg.display.wordwrap && !cfg.chop_long_lines && width > 0 && rendered.is_ascii() {
        // Fill to a terminal wrap boundary before a word that fits on its
        // own row. Layout and drawing both use the same rendered bytes.
        let mut wrapped = Vec::new();
        for part in rendered.split_inclusive(|b| *b == b' ') {
            let col = wrapped.len() % width;
            let word = part.strip_suffix(b" ").unwrap_or(part).len();
            if col > 0 && word <= width && col + word > width {
                wrapped.resize(wrapped.len() + width - col, b' ');
            }
            wrapped.extend_from_slice(part);
        }
        rendered = wrapped;
    }
    if cfg.chop_long_lines && width > 0 && rendered.len() > width {
        rendered.truncate(width);
        if let Some(marker) = cfg.rscroll.as_bytes().first() {
            if let Some(last) = rendered.last_mut() {
                *last = *marker;
            }
        }
    }
    rendered
}

/// ASCII lowercasing only — the predecessor's `to_ascii_lowercase`, and the
/// reason search stays byte-wise instead of re-encoding the line.
fn ascii_lower(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().map(|b| b.to_ascii_lowercase()).collect()
}

fn has_upper(bytes: &[u8]) -> bool {
    bytes.iter().any(|b| b.is_ascii_uppercase())
}

/// Where a search landed: line index, plus the byte range of the match.
#[derive(Clone, Copy)]
struct MatchLocation {
    line: usize,
}

/// Find `needle` in a line under the case rule.
fn find_in_line(line: &[u8], needle: &[u8], icase: bool) -> bool {
    if needle.is_empty() || needle.len() > line.len() {
        return false;
    }
    let hay = if icase {
        ascii_lower(line)
    } else {
        line.to_vec()
    };
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Forward search from `anchor + 1` wrapping to the top; backward from
/// `anchor - 1` wrapping to the bottom — the predecessor's
/// `find_search_match` walk, byte-based so a non-ASCII pattern is matched,
/// not mangled (the R3 `b[0] as char` defect).
fn find_match(
    lines: &[Vec<u8>],
    needle: &[u8],
    icase: bool,
    anchor: usize,
    forward: bool,
) -> Option<MatchLocation> {
    let n = lines.len();
    if n == 0 || needle.is_empty() {
        return None;
    }
    if forward {
        let start = anchor.saturating_add(1).min(n);
        for idx in start..n {
            if find_in_line(&lines[idx], needle, icase) {
                return Some(MatchLocation { line: idx });
            }
        }
        for idx in 0..start {
            if find_in_line(&lines[idx], needle, icase) {
                return Some(MatchLocation { line: idx });
            }
        }
    } else {
        let start = if anchor == 0 {
            n - 1
        } else {
            (anchor - 1).min(n - 1)
        };
        for idx in (0..=start).rev() {
            if find_in_line(&lines[idx], needle, icase) {
                return Some(MatchLocation { line: idx });
            }
        }
        for idx in (start + 1..n).rev() {
            if find_in_line(&lines[idx], needle, icase) {
                return Some(MatchLocation { line: idx });
            }
        }
    }
    None
}

/// Top line that shows a match with the predecessor's page/3 context,
/// measured in screen rows. The context never takes rows the matching
/// line needs, so a tall match is not cut before its text.
fn top_for_match(rows: &[usize], match_line: usize, max_top: usize, page_size: usize) -> usize {
    let context = if page_size > 4 { page_size / 3 } else { 0 };
    let need = rows.get(match_line).copied().unwrap_or(1);
    let context = context.min(page_size.saturating_sub(need));
    top_back(rows, match_line, context, false).min(max_top)
}

/// Byte length of the escape sequence at the start of `bytes` (which
/// begins with ESC): CSI (`ESC [ ... final`), OSC (`ESC ] ... BEL` or
/// `ESC ] ... ESC \`), or any other two-byte escape. An unterminated
/// sequence runs to the end of the line, as the terminal swallows it.
fn escape_len(bytes: &[u8]) -> usize {
    match bytes.get(1) {
        Some(b'[') => bytes[2..]
            .iter()
            .position(|b| (0x40..=0x7E).contains(b))
            .map_or(bytes.len(), |p| p + 3),
        Some(b']') => {
            let body = &bytes[2..];
            match body.iter().position(|&b| b == 0x07 || b == 0x1B) {
                Some(p) if body[p] == 0x07 => p + 3,
                Some(p) => (p + 4).min(bytes.len()),
                None => bytes.len(),
            }
        }
        Some(_) => 2,
        None => 1,
    }
}

/// Screen rows a rendered line occupies on a terminal `width` columns
/// wide, and the byte length that fits into the first `limit` rows.
///
/// The terminal wraps, not the pager, so this mirrors what it does: a
/// tab advances to the next multiple of 8, a wide character that does
/// not fit in the last column moves to the next row, and a line that
/// ends exactly at the right edge stays on one row (VT delayed wrap).
/// Escape sequences (colors) take no columns and are never split; CR
/// returns to column 0 and BS steps back one, as the terminal moves the
/// cursor. Widths are glibc's wcwidth; undecodable bytes count one
/// column each, as the console shows U+FFFD.
fn wrap_rows(bytes: &[u8], width: usize, limit: usize) -> (usize, usize) {
    if width == 0 {
        return (1, bytes.len());
    }
    let (mut rows, mut col, mut cut) = (1usize, 0usize, bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let lead = bytes[i];
        match lead {
            0x1B => {
                i += escape_len(&bytes[i..]);
                continue;
            }
            b'\r' => {
                col = 0;
                i += 1;
                continue;
            }
            0x08 => {
                col = col.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {}
        }
        let len = match lead {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 1,
        };
        let (ch, len) = bytes
            .get(i..i + len)
            .and_then(|s| std::str::from_utf8(s).ok())
            .and_then(|s| s.chars().next())
            .map_or(('\u{FFFD}', 1), |c| (c, len));
        let w = match ch {
            '\t' => 8 - col % 8,
            c => crate::col_unicode::wcwidth(c).max(0) as usize,
        };
        if w > 0 {
            if col + w > width && !(ch == '\t' && col < width) {
                if rows == limit && cut == bytes.len() {
                    cut = i;
                }
                rows += 1;
                col = 0;
            }
            col = (col + w).min(width);
        }
        i += len;
    }
    (rows, cut)
}

/// Rows each line takes on screen: always one under `-S`, which chops.
fn layout_rows(cfg: &Config, lines: &[Vec<u8>], width: usize, shift: usize) -> Vec<usize> {
    if cfg.chop_long_lines {
        return vec![1; lines.len()];
    }
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| wrap_rows(&render_shifted(cfg, i, l, width, shift), width, usize::MAX).0)
        .collect()
}

/// The first line reached by moving forward from `top` over at most
/// `budget` rows; always at least one line, so a line taller than the
/// page cannot pin the pager in place.
fn top_forward(rows: &[usize], top: usize, budget: usize) -> usize {
    let (mut t, mut acc) = (top, 0usize);
    while t < rows.len() {
        if t > top && acc + rows[t] > budget {
            break;
        }
        acc += rows[t];
        t += 1;
    }
    t
}

/// The earliest line whose rows up to `from` (exclusive) fit `budget`.
/// With `at_least_one` a nonzero budget always moves one line, so a line
/// taller than the page is still reachable backward.
fn top_back(rows: &[usize], from: usize, budget: usize, at_least_one: bool) -> usize {
    if budget == 0 {
        return from;
    }
    let (mut t, mut acc) = (from, 0usize);
    while t > 0 {
        let r = rows[t - 1];
        if (t < from || !at_least_one) && acc + r > budget {
            break;
        }
        acc += r;
        t -= 1;
    }
    t
}

/// The last top line that still fills the page down to the end; the
/// final line on its own when that alone is taller than the page.
fn max_top_for(rows: &[usize], page_size: usize) -> usize {
    let mut t = rows.len();
    let mut acc = 0usize;
    while t > 0 && acc + rows[t - 1] <= page_size {
        acc += rows[t - 1];
        t -= 1;
    }
    if t == rows.len() {
        rows.len().saturating_sub(1)
    } else {
        t
    }
}

/// What the pager wants to do with the file it was showing.
enum PagerExit {
    /// Leave less entirely (`q`, ESC, quit-at-eof).
    Quit,
    /// `:n` — advance by N files (1 when bare).
    NextFile(usize),
    /// `:p` — go back by N files.
    PrevFile(usize),
}

struct SearchState {
    needle: Vec<u8>,
    icase: bool,
    forward: bool,
}

fn read_pager_command_key(io: &mut Io, resize: &mut Option<ConsoleSize>) -> Option<u8> {
    loop {
        match read_event(io)? {
            Event::Byte(b) => return Some(b),
            Event::Resize(size) => {
                *resize = Some(size);
                return Some(0x0c); // repaint
            }
            Event::Nav(tag) => match tag {
                b'U' => return Some(b'k'),
                b'D' => return Some(b'j'),
                b'P' => return Some(b'b'),
                b'N' => return Some(b' '),
                b'H' => return Some(b'g'),
                b'E' => return Some(b'G'),
                b'L' => return Some(b'['),
                b'R' => return Some(b']'),
                0x81 => return Some(b'h'), // F1. F2..F24 have no default action.
                _ => continue,
            },
        }
    }
}

// Mark names accept text only. Keep a pending resize for
// the next draw, without leaking its payload into the text.
fn read_text_key(io: &mut Io, resize: &mut Option<ConsoleSize>) -> Option<u8> {
    loop {
        match read_event(io)? {
            Event::Byte(b) => return Some(b),
            Event::Nav(_) => continue,
            Event::Resize(size) => *resize = Some(size),
        }
    }
}

/// Approximate terminal column width of a Unicode scalar for prompt backspace.
fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    if matches!(
        cp,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE20..=0xFE2F
    ) {
        return 0;
    }
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F9FF
            | 0x20000..=0x3FFFF
    ) {
        return 2;
    }
    1
}

/// Push a prompt byte and echo only complete UTF-8 characters so the host
/// console writer never receives split multi-byte sequences (#2153).
fn push_prompt_byte(io: &mut Io, out: &mut Vec<u8>, pending_utf8: &mut Vec<u8>, b: u8) {
    out.push(b);
    pending_utf8.push(b);
    match std::str::from_utf8(pending_utf8) {
        Ok(s) => {
            let _ = io.stdout.write_all(s.as_bytes());
            pending_utf8.clear();
        }
        Err(e) if e.error_len().is_none() && pending_utf8.len() < 4 => {}
        Err(_) => {
            let _ = io.stdout.write_all(pending_utf8);
            pending_utf8.clear();
        }
    }
}

/// Pop one complete UTF-8 character (or single invalid byte) from `out` and
/// erase its displayed column width on stdout (#2153).
fn pop_prompt_char(io: &mut Io, out: &mut Vec<u8>, pending_utf8: &mut Vec<u8>) {
    if out.is_empty() {
        return;
    }
    if pending_utf8.pop().is_some() {
        out.pop();
        return;
    }
    let mut start = out.len() - 1;
    while start > 0 && (out[start] & 0xC0) == 0x80 && out.len() - start < 4 {
        start -= 1;
    }
    if let Ok(s) = std::str::from_utf8(&out[start..]) {
        if let Some(ch) = s.chars().next() {
            let w = char_display_width(ch);
            out.truncate(start);
            for _ in 0..w {
                let _ = io.stdout.write_all(b"\x08 \x08");
            }
            return;
        }
    }
    out.pop();
    let _ = io.stdout.write_all(b"\x08 \x08");
}

// The text to the left stays in the existing byte buffer so ordinary
// typing and Backspace keep their incremental echo. The suffix is a
// stack of complete characters, nearest first when popped.
fn move_prompt_chars(from: &mut Vec<char>, to: &mut Vec<char>, word: bool) {
    if word {
        while from.last().is_some_and(|c| c.is_whitespace()) {
            to.push(from.pop().unwrap());
        }
        while from.last().is_some_and(|c| !c.is_whitespace()) {
            to.push(from.pop().unwrap());
        }
    } else if let Some(ch) = from.pop() {
        to.push(ch);
    }
}

fn redraw_suffix(io: &mut Io, right: &[char]) {
    let suffix: String = right.iter().rev().collect();
    let _ = io.stdout.write_all(suffix.as_bytes());
    let _ = io.stdout.write_all(b"\x1b[K");
    let cells: usize = right.iter().copied().map(char_display_width).sum();
    if cells > 0 {
        let _ = write!(io.stdout, "\x1b[{cells}D");
    }
}

fn read_prompt_bytes(io: &mut Io, prompt: u8, resize: &mut Option<ConsoleSize>) -> Option<Vec<u8>> {
    let _ = io.stdout.write_all(&[prompt]);
    let mut out = Vec::new();
    let mut right = Vec::new();
    let mut pending_utf8 = Vec::new();
    let mut overwrite = false;
    let mut got_any = false;
    loop {
        match read_event(io) {
            None if !got_any || prompt == b':' => return None,
            None | Some(Event::Byte(b'\n' | b'\r')) => break,
            Some(Event::Byte(0x03 | 0x1b)) => return None,
            Some(Event::Resize(size)) => *resize = Some(size),
            Some(Event::Nav(tag)) => {
                if !pending_utf8.is_empty() {
                    continue;
                }
                let Ok(text) = std::str::from_utf8(&out) else {
                    continue;
                };
                let mut left: Vec<char> = text.chars().collect();
                match tag {
                    b'L' | b'l' => move_prompt_chars(&mut left, &mut right, tag == b'l'),
                    b'R' | b'r' => move_prompt_chars(&mut right, &mut left, tag == b'r'),
                    b'H' => right.extend(left.drain(..).rev()),
                    b'E' => left.extend(right.drain(..).rev()),
                    b'X' | b'x' => move_prompt_chars(&mut right, &mut Vec::new(), tag == b'x'),
                    b'B' => move_prompt_chars(&mut left, &mut Vec::new(), true),
                    b'I' => {
                        overwrite = !overwrite;
                        continue;
                    }
                    _ => continue,
                }
                out = left.into_iter().collect::<String>().into_bytes();
                let _ = io.stdout.write_all(&[b'\r', prompt]);
                let _ = io.stdout.write_all(&out);
                redraw_suffix(io, &right);
            }
            Some(Event::Byte(byte)) => {
                got_any = true;
                if matches!(byte, 0x08 | 0x7f) {
                    pop_prompt_char(io, &mut out, &mut pending_utf8);
                } else {
                    push_prompt_byte(io, &mut out, &mut pending_utf8, byte);
                    if !pending_utf8.is_empty() {
                        continue;
                    }
                    if overwrite && !right.is_empty() {
                        right.pop();
                        redraw_suffix(io, &right);
                        continue;
                    }
                }
                if !right.is_empty() {
                    redraw_suffix(io, &right);
                }
            }
        }
    }
    if !pending_utf8.is_empty() {
        let _ = io.stdout.write_all(&pending_utf8);
    }
    out.extend(right.into_iter().rev().collect::<String>().bytes());
    Some(out)
}

fn read_colon_command(
    io: &mut Io,
    number: usize,
    resize: &mut Option<ConsoleSize>,
) -> Option<PagerExit> {
    let text = read_prompt_bytes(io, b':', resize)?;
    let count = if number == 0 { 1 } else { number };
    match text.as_slice() {
        b"n" => Some(PagerExit::NextFile(count)),
        b"p" => Some(PagerExit::PrevFile(count)),
        _ => None,
    }
}

/// The interactive pager for one document.
#[allow(clippy::too_many_arguments)]
/// Byte offset in `content` just past the end of display line `idx`
/// (0-based), counting that line's terminating newline; a final
/// unterminated line ends at the content length. GNU's `%bB` in the
/// equals message is this through-the-bottom-line offset.
fn byte_offset_after_line(content: &[u8], idx: usize) -> usize {
    let mut line = 0usize;
    let mut i = 0usize;
    while i < content.len() {
        if content[i] == b'\n' {
            i += 1;
            if line == idx {
                return i;
            }
            line += 1;
        } else {
            i += 1;
        }
    }
    content.len()
}

/// GNU 710's equals message — what `=` and Ctrl-G print (prompt.c's
/// `e_proto`, expanded with the values this pager knows): the file
/// name (unless the input is stdin), the position in the file list,
/// the visible line range over the total, the byte offset through
/// the bottom line over the file size, and finally `(END)` at end of
/// file or the percentage otherwise. The line range is gated on
/// GNU's `linenums` (prompt.c's %l condition): `-n` omits it but
/// keeps the byte segment (oracle pty: `big.txt byte 194/1492
/// 13%`). Oracle pty captures: first
/// screen `big.txt lines 1-29/200 byte 194/1492 13%`; at EOF
/// `big.txt lines 172-200/200 byte 1492/1492 (END)`; empty file
/// `empty.txt byte 0/0 (END)` (no lines segment).
fn eq_status_text(
    name: &str,
    file_index: usize,
    file_count: usize,
    top_line: usize,
    bottom_line: usize,
    total_lines: usize,
    byte_through_bottom: usize,
    size: usize,
    at_eof: bool,
    show_lines: bool,
) -> String {
    let mut out = String::new();
    if name != "-" {
        out.push_str(name);
        out.push(' ');
    }
    if file_count > 1 {
        out.push_str(&format!("(file {} of {}) ", file_index + 1, file_count));
    }
    if total_lines > 0 && show_lines {
        out.push_str(&format!(
            "lines {}-{}/{} ",
            top_line + 1,
            bottom_line + 1,
            total_lines
        ));
    }
    out.push_str(&format!("byte {byte_through_bottom}/{size}"));
    if at_eof {
        out.push_str(" (END)");
    } else if size > 0 {
        out.push_str(&format!(" {}%", byte_through_bottom * 100 / size));
    }
    out
}

// Keep help navigation separate from the document and its marks. Calling
// run_pager recursively on F1 would allow unbounded nesting.
fn show_help(io: &mut Io, mut page: usize, resize: &mut Option<ConsoleSize>) {
    let lines: Vec<_> = HELP.lines().collect();
    let mut top = 0usize;
    loop {
        let _ = io.stdout.write_all(b"\r\x1b[K");
        for line in lines.iter().skip(top).take(page) {
            let _ = writeln!(io.stdout, "{line}");
        }
        let _ = io.stdout.write_all(b":");
        match read_pager_command_key(io, resize) {
            Some(b' ' | b'f') if top + page < lines.len() => top += page,
            Some(b'b') => top = top.saturating_sub(page),
            Some(b'g') => top = 0,
            Some(b'G') => top = lines.len().saturating_sub(page),
            Some(0x0c) => {
                if let Some(size) = resize.as_ref() {
                    page = size.height - 1;
                }
            }
            _ => break,
        }
    }
}

fn run_pager(
    ctx: &Ctx,
    cfg: &Config,
    name: &str,
    content: &[u8],
    file_index: usize,
    file_count: usize,
    next_name: Option<&str>,
    size: ConsoleSize,
    io: &mut Io,
) -> PagerExit {
    let mut snapshot = std::borrow::Cow::Borrowed(content);
    let mut lines = split_lines(&snapshot, cfg.display.squeeze);
    // Only recognize the tabstop setting. Modelines cannot run commands.
    if cfg.display.modelines > 0 && cfg.display.tabs.is_empty() {
        let mut tab = None;
        for line in lines.iter().take(cfg.display.modelines) {
            let text = String::from_utf8_lossy(line);
            if let Some((_, options)) = text.split_once("vim:") {
                tab = options
                    .split([' ', '\t', ':'])
                    .filter_map(|opt| {
                        opt.strip_prefix("ts=")
                            .or_else(|| opt.strip_prefix("tabstop="))
                    })
                    .filter_map(|n| n.parse::<usize>().ok())
                    .find(|n| (1..=256).contains(n));
                if tab.is_some() {
                    break;
                }
            }
        }
        if let Some(interval) = tab {
            for line in &mut lines {
                let mut out = Vec::new();
                for &byte in line.iter() {
                    if byte == b'\t' {
                        out.resize(out.len() + interval - out.len() % interval, b' ');
                    } else {
                        out.push(byte);
                    }
                }
                *line = out;
            }
        }
    }
    let (mut width, height) = size.resolve(ctx.env);
    let page_rows = |height: usize| {
        let visible = height.max(2) - 1;
        if cfg.window_size == 0 {
            visible
        } else {
            cfg.window_size.min(visible).max(1)
        }
    };
    let mut page_size = page_rows(height);
    let mut resize: Option<ConsoleSize> = None;

    // Screen rows per line at the current width: paging counts rows,
    // because a line wider than the terminal wraps, and counting lines
    // made every page overflow and scroll its first lines away.
    let mut rows = layout_rows(cfg, &lines, width, 0);
    let mut rows_width = width;

    // `-F`: quit only when the whole file fits the real screen, and only
    // when a single file is being shown (GNU main.c: "If more than one
    // file, -F cannot be used"; get_one_screen: nlines + shell_lines <=
    // sc_height).
    if cfg.quit_one_screen && file_count == 1 && rows.iter().sum::<usize>() <= page_size {
        for (i, l) in lines.iter().enumerate() {
            let _ = io.stdout.write_all(&render_line(cfg, i, l, width));
            let _ = io.stdout.write_all(b"\n");
        }
        return PagerExit::Quit;
    }

    let mut top_line = cfg.display.initial_line;
    let mut horizontal = 0usize;
    let mut eof_count = 0usize;
    let mut last_search: Option<SearchState> = None;
    let mut last_match: Option<MatchLocation> = None;
    let mut marks: HashMap<u8, usize> = HashMap::new();
    let mut follow = false;
    // One-shot status message appended to the next prompt draw (today only
    // the search-miss notice, #2151): drawn once, then cleared, so it stays
    // on screen until the next key — GNU's shape.
    let mut status_msg: Option<String> = None;
    // One-shot request for the equals message (`=` / Ctrl-G) at
    // the next draw. Only the request is stored, never a formatted
    // string: the text is built at draw time from the page being
    // drawn, so a follow-mode reload between the key press and the
    // draw cannot leave it describing a stale snapshot.
    let mut status_request = false;
    if let Some(pattern) = &cfg.display.pattern {
        if let Some(search) = compile_search(cfg, pattern.as_bytes(), true) {
            if let Some(line) = lines
                .iter()
                .position(|l| find_in_line(l, &search.needle, search.icase))
            {
                top_line = line.saturating_sub(cfg.display.jump.unwrap_or(0));
                last_match = Some(MatchLocation { line });
            }
            last_search = Some(search);
        }
    }
    let mut unread = None;
    let mut first_draw = true;

    loop {
        if let Some(size) = resize.take() {
            width = size.width;
            page_size = page_rows(size.height);
        }
        if follow && name != "-" {
            // F re-reads the file by name once per pass and jumps to the new
            // end when it grew. The blocking 250 ms poll is the documented
            // half (no clock in the library).
            let resolved = fsutil::resolve(ctx, name);
            if let Ok(mut f) = File::open(&resolved) {
                let mut fresh = Vec::new();
                if f.read_to_end(&mut fresh).is_ok() && fresh.as_slice() != snapshot.as_ref() {
                    snapshot = std::borrow::Cow::Owned(fresh);
                    lines = split_lines(&snapshot, cfg.display.squeeze);
                    rows = layout_rows(cfg, &lines, width, horizontal);
                }
            }
        }
        if rows_width != width {
            rows = layout_rows(cfg, &lines, width, horizontal);
            rows_width = width;
        }
        let header = cfg.display.header.min(page_size.saturating_sub(1));
        let max_top = if header > 0 && rows.iter().sum::<usize>() <= page_size {
            0
        } else {
            max_top_for(&rows, page_size - header)
        };
        top_line = top_line.min(max_top);

        // The previous prompt sits on the current row; erase it so the
        // page does not start glued to it (`more` does the same).
        if !first_draw {
            let _ = io.stdout.write_all(b"\r\x1b[K");
        }
        first_draw = false;

        // Fill exactly page_size screen rows. A line that does not fit
        // the rows left is cut at a row boundary, as GNU shows it.
        let mut used = 0usize;
        let pinned = cfg
            .display
            .header
            .min(page_size.saturating_sub(1))
            .min(top_line);
        for (i, line) in lines.iter().take(pinned).enumerate() {
            let header = render_shifted(cfg, i, line, width, horizontal);
            let (_, end) = wrap_rows(&header, width, 1);
            io.stdout.write_all(&header[..end]).ok();
            io.stdout.write_all(b"\n").ok();
            used += 1;
        }
        let mut idx = top_line;
        let mut bottom = top_line;
        let mut partial = false;
        while used < page_size && idx < lines.len() {
            let line = &lines[idx];
            let mut rendered = render_shifted(cfg, idx, line, width, horizontal);
            let fresh = unread == Some(idx);
            if fresh || last_match.is_some_and(|m| m.line == idx) {
                if cfg.display.status_column {
                    rendered[0] = b'*';
                }
                if cfg.display.status_line || fresh {
                    let style = if cfg.display.use_color {
                        b"\x1b[36m".as_slice()
                    } else {
                        b"\x1b[7m".as_slice()
                    };
                    rendered = [style, &rendered, b"\x1b[0m"].concat();
                }
            }
            let left = page_size - used;
            let row_count = rows[idx];
            if row_count <= left {
                let _ = io.stdout.write_all(&rendered);
                used += row_count;
            } else {
                let (_, cut) = wrap_rows(&rendered, width, left);
                let _ = io.stdout.write_all(&rendered[..cut]);
                // The line's own color reset may lie past the cut; never
                // let its rendition leak into the prompt.
                if rendered[..cut].contains(&0x1B) {
                    let _ = io.stdout.write_all(b"\x1b[0m");
                }
                used = page_size;
                partial = true;
            }
            let _ = io.stdout.write_all(b"\n");
            bottom = idx;
            idx += 1;
        }
        unread = None;
        for _ in used..page_size {
            let _ = io.stdout.write_all(b"\n");
        }
        // A cut final line is the end only when it alone fills the page:
        // it can never be shown further (rows are paged by whole lines),
        // and without this the pager could never reach EOF on it.
        let at_eof = idx >= lines.len() && (!partial || top_line == bottom);

        // Prompt (#1999 item 14, GNU 710 shape): the bare filename,
        // then only the suffixes GNU shows — the position in the file
        // list, the end-of-file marker, and at EOF the next file's
        // name. The predecessor's `:name lines a-b/c <key hints>`
        // prompt has no GNU counterpart; GNU's default prompt carries
        // no line counter and no hints.
        let disp = if name == "-" { "" } else { name };
        let mut prompt = Vec::new();
        prompt.extend_from_slice(disp.as_bytes());
        if file_count > 1 {
            prompt.extend_from_slice(
                format!(" (file {} of {})", file_index + 1, file_count).as_bytes(),
            );
        }
        if at_eof {
            prompt.extend_from_slice(tr!(ctx, "command.less.pager.eof", " (END)").as_bytes());
            if let Some(next) = next_name {
                prompt.extend_from_slice(
                    tr!(
                        ctx,
                        "command.less.pager.next",
                        " - Next: {file}",
                        file = next
                    )
                    .as_bytes(),
                );
            }
        }
        if cfg.file_size {
            prompt.extend_from_slice(tr!(ctx, "command.less.pager.bytes", "  bytes ").as_bytes());
            prompt.extend_from_slice(format!("{}/{}", snapshot.len(), snapshot.len()).as_bytes());
        }
        // Without a name (piped input) GNU's short prompt has no
        // leading filename to separate from, and falls back to a bare
        // ":" — never a blank last row.
        if disp.is_empty() {
            let trimmed = prompt
                .iter()
                .position(|&b| b != b' ')
                .unwrap_or(prompt.len());
            prompt.drain(..trimmed);
            if prompt.is_empty() {
                prompt.push(b':');
            }
        }
        if cfg.display.long_prompt && !snapshot.is_empty() && !at_eof {
            let percent =
                byte_offset_after_line(&snapshot, bottom).saturating_mul(100) / snapshot.len();
            prompt.extend_from_slice(format!(" {percent}%").as_bytes());
        }
        if let Some(custom) = &cfg.display.prompt {
            prompt = custom.replace("%f", disp).into_bytes();
        }
        if let Some(msg) = status_msg.take() {
            prompt.extend_from_slice(b"  ");
            prompt.extend_from_slice(msg.as_bytes());
        }
        if status_request {
            status_request = false;
            prompt = eq_status_text(
                name,
                file_index,
                file_count,
                top_line,
                bottom,
                lines.len(),
                byte_offset_after_line(&snapshot, bottom),
                snapshot.len(),
                at_eof,
                !cfg.suppress_line_numbers,
            )
            .into_bytes();
        }
        let _ = io.stdout.write_all(&prompt);
        let _ = io.stdout.flush();

        if at_eof && cfg.quit_first_eof {
            return PagerExit::Quit;
        }

        let Some(mut ch) = read_pager_command_key(io, &mut resize) else {
            return PagerExit::Quit;
        };

        // Digits accumulate into a count for the next command (GNU's
        // read_number_command), then g/CR is a line, % a percent, G 100%,
        // `:` a colon command.
        if ch.is_ascii_digit() {
            let mut digits = String::new();
            digits.push(ch as char);
            while let Some(b) = read_pager_command_key(io, &mut resize) {
                if b.is_ascii_digit() {
                    digits.push(b as char);
                } else {
                    ch = b;
                    break;
                }
            }
            let n: usize = digits.parse().unwrap_or(0);
            match ch {
                3 => return PagerExit::Quit,
                b'g' | b'\n' | b'\r' => {
                    top_line = if n > 0 { (n - 1).min(max_top) } else { 0 };
                    last_match = None;
                }
                b'%' => {
                    top_line = (lines.len().saturating_mul(n.min(100)) / 100).min(max_top);
                    last_match = None;
                }
                b'G' => {
                    top_line = max_top;
                    last_match = None;
                }
                b':' => {
                    if let Some(exit) = read_colon_command(io, n, &mut resize) {
                        return exit;
                    }
                }
                _ => {}
            }
            eof_count = 0;
            continue;
        }

        match ch {
            b'q' | b'Q' | 0x03 | 0x1b => return PagerExit::Quit,
            b'h' | b'H' => show_help(io, page_size, &mut resize),
            b'[' | b']' => {
                let delta = if cfg.display.shift == 0 {
                    (width / 2).max(1)
                } else {
                    cfg.display.shift
                };
                horizontal = if ch == b']' {
                    horizontal.saturating_add(delta)
                } else {
                    horizontal.saturating_sub(delta)
                };
                rows = layout_rows(cfg, &lines, width, horizontal);
            }
            b' ' | b'f' | 0x06 | 0x16 => {
                if at_eof {
                    eof_count += 1;
                    if cfg.quit_at_eof && eof_count >= 2 {
                        return PagerExit::Quit;
                    }
                } else {
                    if cfg.display.hilite_unread {
                        unread = Some(bottom + 1);
                    }
                    top_line = top_forward(&rows, top_line, page_size - pinned).min(max_top);
                    last_match = None;
                    eof_count = 0;
                }
            }
            b'b' | b'B' | 0x02 => {
                top_line = top_back(&rows, top_line, page_size - pinned, true);
                last_match = None;
                eof_count = 0;
            }
            b'\n' | b'\r' | b'e' | b'j' | 0x05 | 0x0e => {
                if top_line >= max_top {
                    eof_count += 1;
                    if cfg.quit_at_eof && eof_count >= 2 {
                        return PagerExit::Quit;
                    }
                } else {
                    top_line += 1;
                    last_match = None;
                    eof_count = 0;
                }
            }
            b'k' | b'y' | 0x19 | 0x10 => {
                top_line = top_line.saturating_sub(1);
                last_match = None;
                eof_count = 0;
            }
            b'd' | 0x04 => {
                top_line = top_forward(&rows, top_line, (page_size / 2).max(1)).min(max_top);
                last_match = None;
                eof_count = 0;
            }
            b'u' | 0x15 => {
                top_line = top_back(&rows, top_line, (page_size / 2).max(1), true);
                last_match = None;
                eof_count = 0;
            }
            b'g' | b'<' => {
                top_line = 0;
                last_match = None;
                eof_count = 0;
            }
            b'G' | b'>' => {
                top_line = max_top;
                last_match = None;
                eof_count = 0;
            }
            b'p' | b'%' => {
                top_line = 0;
                last_match = None;
                eof_count = 0;
            }
            b'm' | b'M' => {
                let at = if ch == b'm' {
                    top_line
                } else {
                    // 'M' marks the last displayed line (0-based).
                    bottom
                };
                if let Some(letter) = read_text_key(io, &mut resize) {
                    marks.insert(letter, at);
                }
                eof_count = 0;
            }
            b'\'' => match read_text_key(io, &mut resize) {
                Some(b'\'') => {
                    top_line = top_line.min(max_top);
                }
                Some(letter) => {
                    if let Some(&at) = marks.get(&letter) {
                        top_line = at.min(max_top);
                        last_match = None;
                    }
                }
                None => return PagerExit::Quit,
            },
            b'r' | b'R' | 0x0c | 0x12 => {
                // Repaint: the loop redraws the page; there is no separate
                // clear sequence on an injected stream.
                eof_count = 0;
            }
            b'=' | 0x07 => {
                // Status: GNU answers with the equals message — the
                // file position as its own prompt-shaped line (see
                // eq_status_text). The standing prompt stays
                // position-free (item 14); the position is reported
                // only when the user asks for it. Only the request
                // is recorded here; the text is built at the next
                // draw from the page drawn there, so it always
                // describes what is on screen.
                status_request = true;
                eof_count = 0;
            }
            b':' => {
                if let Some(exit) = read_colon_command(io, 0, &mut resize) {
                    return exit;
                }
                eof_count = 0;
            }
            b'/' | b'?' => {
                let forward = ch == b'/';
                let Some(pat) = read_prompt_bytes(io, ch, &mut resize) else {
                    continue;
                };
                // An empty / or ? reuses the last pattern, but sets a new
                // direction for n/N. Start after the hit, not its context.
                let anchor = if let Some(search) = compile_search(cfg, &pat, forward) {
                    last_search = Some(search);
                    top_line
                } else {
                    last_match.map(|m| m.line).unwrap_or(top_line)
                };
                if let Some(search) = &mut last_search {
                    search.forward = forward;
                    match find_match(&lines, &search.needle, search.icase, anchor, forward) {
                        Some(m) => {
                            top_line = cfg.display.jump.map_or_else(
                                || top_for_match(&rows, m.line, max_top, page_size),
                                |n| m.line.saturating_sub(n).min(max_top),
                            );
                            last_match = Some(m);
                        }
                        None => {
                            status_msg = Some(tr!(
                                ctx,
                                "command.less.pager.pattern_not_found",
                                "Pattern not found"
                            ));
                        }
                    }
                }
                eof_count = 0;
            }
            b'n' | b'N' => {
                if let Some(search) = &last_search {
                    let forward = if ch == b'n' {
                        search.forward
                    } else {
                        !search.forward
                    };
                    let anchor = last_match.map(|m| m.line).unwrap_or(top_line);
                    match find_match(&lines, &search.needle, search.icase, anchor, forward) {
                        Some(m) => {
                            top_line = cfg.display.jump.map_or_else(
                                || top_for_match(&rows, m.line, max_top, page_size),
                                |n| m.line.saturating_sub(n).min(max_top),
                            );
                            last_match = Some(m);
                        }
                        None => {
                            status_msg = Some(tr!(
                                ctx,
                                "command.less.pager.pattern_not_found",
                                "Pattern not found"
                            ));
                        }
                    }
                }
                eof_count = 0;
            }
            b'F' => {
                // Follow: jump to the end now; each subsequent pass re-reads
                // the file (the loop head). The blocking poll is the
                // documented half.
                follow = true;
                top_line = max_top;
                last_match = None;
                eof_count = 0;
            }
            _ => {}
        }
    }
}

fn compile_search(cfg: &Config, pat: &[u8], forward: bool) -> Option<SearchState> {
    if pat.is_empty() {
        return None;
    }
    let icase = cfg.ignore_case_all || (cfg.ignore_case && !has_upper(pat));
    let needle = if icase {
        ascii_lower(pat)
    } else {
        pat.to_vec()
    };
    Some(SearchState {
        needle,
        icase,
        forward,
    })
}

fn scan_options(args: &[OsString], io: &mut Io, ctx: &Ctx) -> LessScan {
    let mut scanner = Scanner::new(ctx);
    if let Some(less) = ctx.env.get("LESS") {
        scanner.scan(io, &less.to_string_lossy(), false);
    }
    for arg in args {
        scanner.scan(io, &arg.to_string_lossy(), true);
    }
    scanner.finish()
}

pub fn stdin_document(args: &[OsString], io: &mut Io, ctx: &Ctx) -> bool {
    let scan = scan_options(args, io, ctx);
    scan.files.is_empty() || scan.files.iter().any(|file| file.is_empty() || file == "-")
}

pub fn less_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    less_with_console(args, io, ctx, &ctx.host.stdio(), ctx.host.console_size())
}

fn less_with_console(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
    size: ConsoleSize,
) -> CmdResult {
    // #1999 items 6-12: GNU less 710's own scanner walks the LESS
    // string and then argv as one continuous scan (see `Scanner`):
    // unknown options and bad numbers are warnings, never parse
    // failures; the only fatal parse outcome is a value option still
    // dangling after the last string. The shared getopt-shaped
    // `argopt` cannot express any of that, so it is no longer used
    // here (its `-h` -> help hijack, item 15, is preserved by the
    // scanner's first-letter rule).
    let scan = scan_options(args, io, ctx);
    if let Some(desc) = scan.missing_value_desc {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.less.error.value_required",
                "Value is required after {option}",
                option = desc
            )
        );
        return Ok(1);
    }
    match scan.outcome {
        ScanOutcome::Help => {
            let _ = io.stdout.write_all(HELP.as_bytes());
            return Ok(0);
        }
        ScanOutcome::Version => {
            let _ = io.stdout.write_all(VERSION.as_bytes());
            return Ok(0);
        }
        ScanOutcome::Ok => {}
    }

    let mut files = Vec::new();
    for pos in &scan.files {
        if glob::contains_wildcard(pos) {
            if let Some(expanded) = glob::glob_expand_in(ctx, pos) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(pos.clone());
    }
    let mut display = scan.display;
    // A tags entry names a file and either a 1-based line or an ex
    // search. Treat the search as data, never as an editor command.
    if stdio.is_tty(1) {
        if let Some(tag) = &display.tag {
            let table = display.tag_file.as_deref().unwrap_or("tags");
            let records = std::fs::read_to_string(fsutil::resolve(ctx, table)).unwrap_or_default();
            let found = records.lines().find_map(|line| {
                let mut parts = line.split('\t');
                if parts.next()? != tag {
                    return None;
                }
                Some((parts.next()?, parts.next()?.trim_end_matches(";\"")))
            });
            let Some((path, address)) = found else {
                writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.less.error.tag_missing",
                        "Tag is not defined: {tag}",
                        tag = tag
                    )
                )?;
                return Ok(1);
            };
            files = vec![path.to_owned()];
            if let Ok(line) = address.parse::<usize>() {
                display.initial_line = line.saturating_sub(1);
            } else {
                display.pattern = Some(
                    address
                        .trim_matches(['/', '?'])
                        .trim_start_matches('^')
                        .trim_end_matches('$')
                        .to_owned(),
                );
            }
        }
    }
    let default_stdin = files.is_empty();
    if default_stdin {
        files.push("-".to_string());
    }

    let cfg = Config {
        display: DisplayOptions {
            squeeze: scan.flags.contains(&"squeeze-blank-lines"),
            status_column: scan.flags.contains(&"status-column"),
            wordwrap: scan.flags.contains(&"wordwrap"),
            hilite_unread: scan.flags.contains(&"hilite-unread"),
            status_line: scan.flags.contains(&"status-line"),
            use_color: scan.flags.contains(&"use-color"),
            long_prompt: scan.flags.contains(&"long-prompt"),
            ..display
        },
        quit_at_eof: scan.quit_at_eof,
        quit_first_eof: scan.quit_first_eof,
        quit_one_screen: scan.flags.contains(&"quit-if-one-screen"),
        ignore_case: scan.ignore_case,
        ignore_case_all: scan.ignore_case_all,
        // #1999 item 1 (less 710 oracle): line numbers are OFF by
        // default, `-N` (--LINE-NUMBERS) turns them on, and `-n`
        // (--line-numbers) SUPPRESSES them — the scanner applies the
        // two sequentially, so the last one seen wins, as in GNU.
        show_line_numbers: scan.show_line_numbers,
        suppress_line_numbers: scan.suppress_line_numbers,
        chop_long_lines: scan.flags.contains(&"chop-long-lines"),
        window_size: match scan.window {
            Some(n) if n > 0 => n as usize,
            _ => 0,
        },
        file_size: scan.flags.contains(&"file-size"),
        // GNU's default width is 7 (item 2).
        line_num_width: scan.line_num_width.map(|n| n as usize).unwrap_or(7),
        rscroll: scan.rscroll.clone().unwrap_or_else(|| ">".to_string()),
        force: scan.flags.contains(&"force"),
        default_stdin,
        files,
    };

    if cfg.default_stdin && stdio.is_tty(0) {
        // Item 12: GNU's one-liner, no usage text.
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.less.error.missing_filename",
                "Missing filename (\"less --help\" for help)"
            )
        );
        return Ok(1);
    }

    if !stdio.is_tty(1) {
        // Items 3-5: GNU processes every operand; a failure never
        // aborts the rest. Diagnostics for operands before the first
        // successfully shown file go to stderr; once one file has
        // been shown, later diagnostics join stdout behind its
        // content. The exit status is 0 iff at least one file was
        // shown (all operands failing keeps rc 1).
        let mut any_ok = false;
        for f in &cfg.files {
            match read_file_content(ctx, io, f, cfg.force) {
                Ok(bytes) => {
                    // any_ok is earned only by a write stdout
                    // accepted: it routes later diagnostics to
                    // stdout and makes the exit status 0. A failed
                    // write (broken pipe) leaves the file unshown,
                    // so diagnostics keep to stderr and rc stays 1.
                    // An empty file's empty write still counts.
                    if io.stdout.write_all(&bytes).is_ok() {
                        any_ok = true;
                    }
                }
                Err(e) => {
                    if any_ok {
                        let _ = writeln!(io.stdout, "{e}");
                    } else {
                        let _ = writeln!(io.stderr, "{e}");
                    }
                }
            }
        }
        return Ok(if any_ok { 0 } else { 1 });
    }

    // #2214: don't open later operands until navigation reaches them.
    // Retain visited snapshots so a forced FIFO never needs a second
    // writer. Each entry keeps its name until a read actually fails.
    let mut docs: Vec<_> = cfg.files.iter().map(|name| (name.as_str(), None)).collect();
    // run_command_pager shares a stream between the stdin document and
    // keys. Drain the document once before reading keys, even if "-" is
    // later in argv. Defer reporting a read error until that visit.
    let mut read_stdin = false;
    for (name, cached) in &mut docs {
        if *name == "-" || name.is_empty() {
            *cached = Some(if read_stdin {
                Ok(Vec::new())
            } else {
                read_stdin = true;
                let input = read_file_content(ctx, io, "-", cfg.force);
                if let (Some((path, overwrite)), Ok(data)) = (&cfg.display.log, &input) {
                    let mut dest = std::fs::OpenOptions::new();
                    dest.write(true)
                        .create_new(!overwrite)
                        .create(*overwrite)
                        .truncate(*overwrite);
                    if let Err(err) = dest
                        .open(fsutil::resolve(ctx, path))
                        .and_then(|mut f| std::io::Write::write_all(&mut f, data))
                    {
                        writeln!(io.stderr, "{path}: {}", fsutil::reason(&err))?;
                    }
                }
                input
            });
        }
    }

    let mut current: Option<usize> = None;
    let mut index = 0usize;
    let mut backwards = false;
    loop {
        let total = docs.len();
        let next_name = docs.get(index + 1).map(|d| d.0);
        let (name, cached) = &mut docs[index];
        let result = cached.get_or_insert_with(|| read_file_content(ctx, io, name, cfg.force));
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(e) => {
                if current.is_some() {
                    let _ = writeln!(io.stdout, "{e}");
                } else {
                    let _ = writeln!(io.stderr, "{e}");
                }
                // GNU drops the failed name, renumbering prompts and
                // counted jumps. Continue in the requested direction,
                // falling back to the last good file at a boundary.
                docs.remove(index);
                current = current.map(|i| if i > index { i - 1 } else { i });
                if backwards && index > 0 {
                    index -= 1;
                } else if backwards || index == docs.len() {
                    let Some(previous) = current else {
                        return Ok(1);
                    };
                    index = previous;
                }
                continue;
            }
        };

        current = Some(index);
        match run_pager(ctx, &cfg, name, bytes, index, total, next_name, size, io) {
            PagerExit::Quit => return Ok(0),
            PagerExit::NextFile(count) => {
                backwards = false;
                if count < total - index {
                    index += count;
                }
            }
            PagerExit::PrevFile(count) => {
                backwards = true;
                index = index.saturating_sub(count);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        less_cmd, less_with_console, max_top_for, top_back, top_for_match, top_forward, wrap_rows,
        ConsoleSize, HELP, VERSION,
    };
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::{Ctx, MapEnv, StdioMeta};

    fn osv(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// MemIo's `out()` is lossy, so byte-exact assertions read the raw
    /// buffer instead.
    fn raw(io: &MemIo) -> &[u8] {
        &io.output
    }

    fn tty() -> StdioMeta {
        StdioMeta::with_tty([true, true, false])
    }

    #[test]
    fn non_tty_stdin_and_file_passthrough() {
        let sc = ScratchCtx::new("less_pipe");
        let mut io = MemIo::new("alpha\nbeta\n");
        let rc = less_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");

        fs::write(sc.path("f.txt"), b"hello\n").unwrap();
        let mut io2 = MemIo::new("");
        let rc2 = less_cmd(&osv(&["f.txt"]), &mut io2.split(), &sc.ctx()).unwrap();
        assert_eq!(rc2, 0);
        assert_eq!(io2.out(), "hello\n");
    }

    #[test]
    fn prompt_editing_keeps_scalars_and_command_keys_separate() {
        for (keys, expected) in [
            ("a😀b\0L\0L\0X\r", "ab"),
            ("ab\0H\0I界\0I!\0Ec\r", "界!bc"),
            ("one two\0l\0x\r", "one "),
            ("one two\0H\0r\0X\r", "onetwo"),
            ("one two\0B\r", "one "),
            ("abc\0H\0R\x08\r", "bc"),
            ("abc\0N\0P\r", "abc"),
        ] {
            let mut io = MemIo::new(keys);
            let result = super::read_prompt_bytes(&mut io.split(), b'/', &mut None).unwrap();
            assert_eq!(result, expected.as_bytes(), "{keys:?}");
            assert!(!io.out().contains('\u{fffd}'));
        }
        let mut io = MemIo::new("xn\0H\0X\r");
        assert!(matches!(
            super::read_colon_command(&mut io.split(), 2, &mut None),
            Some(super::PagerExit::NextFile(2))
        ));
        let mut io = MemIo::new("");
        io.input
            .get_mut()
            .extend([0, 0x82, 0, 0x98, 0, 0x81, b'q', b'j']);
        let mut stream = io.split();
        assert_eq!(
            super::read_pager_command_key(&mut stream, &mut None),
            Some(b'h')
        );
        super::show_help(&mut stream, 3, &mut None);
        assert_eq!(
            super::read_pager_command_key(&mut stream, &mut None),
            Some(b'j')
        );
        assert!(io.out().contains(HELP.lines().next().unwrap()));
    }

    #[test]
    fn audit_startup_and_resize() {
        let sc = ScratchCtx::new("less_startup_resize");
        let mut io = MemIo::new("first\nsecond\nthird\nlast\n");
        for args in [&["-p", "foo"][..], &["+G"], &["+3"], &["+/third"]] {
            assert!(super::stdin_document(
                &osv(args),
                &mut io.split(),
                &sc.ctx()
            ));
        }
        for args in [&["--", "+G"][..], &["+G", "file"]] {
            assert!(!super::stdin_document(
                &osv(args),
                &mut io.split(),
                &sc.ctx()
            ));
        }
        let stdio = StdioMeta::with_tty([false, true, false]);
        less_with_console(
            &osv(&["+G"]),
            &mut io.split(),
            &sc.ctx(),
            &stdio,
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(
            io.out().contains("last") && !io.out().contains("first"),
            "{:?}",
            io.out()
        );

        fs::write(sc.path("rows"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
        let mut io = MemIo::new("\0S\x50\0\x05\0\x03 ");
        less_with_console(
            &osv(&["rows"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(
            io.out().contains("four") && !io.out().contains("five"),
            "{:?}",
            io.out()
        );
        let mut io = MemIo::new("a\0S\x50\0\x05\0\0Rb\r");
        let mut resize = None;
        assert_eq!(
            super::read_prompt_bytes(&mut io.split(), b'/', &mut resize).unwrap(),
            b"ab"
        );
        assert_eq!(resize.unwrap().height, 5);
        let mut io = MemIo::new("\0L\0R\0S\x50");
        for expected in [Some(b'['), Some(b']'), None] {
            assert_eq!(
                super::read_pager_command_key(&mut io.split(), &mut None),
                expected
            );
        }
    }

    #[test]
    fn display_options_are_applied_only_to_the_pager() {
        let sc = ScratchCtx::new("less_display");
        fs::write(sc.path("a"), b"a\tb\tc\n\n\nlast\n").unwrap();
        let mut io = MemIo::new("");
        let args = osv(&["-FsX", "--tabs=3,7", "a"]);
        let rc = less_with_console(
            &args,
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "a  b   c\n\nlast\n");
        let mut io = MemIo::new("");
        less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(io.out(), "a\tb\tc\n\n\nlast\n");
        let mut io = MemIo::new("q");
        let args = osv(&["-p", "last", "-P", "reading %f", "a"]);
        less_with_console(
            &args,
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 2),
        )
        .unwrap();
        assert!(io.out().starts_with("last\nreading a"), "{}", io.out());
    }

    #[test]
    fn shift_uses_cells_and_reflows_the_page() {
        let sc = ScratchCtx::new("less-shift");
        fs::write(sc.path("src"), "界abcde\nxxnext\nxxlast\n").unwrap();
        let mut io = MemIo::new("]q");
        less_with_console(
            &osv(&["-#2", "src"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(5, 3),
        )
        .unwrap();
        assert!(io.out().contains("abcde\nnext\n"), "{:?}", io.out());
    }

    #[test]
    fn stdin_logging_and_tag_navigation() {
        let sc = ScratchCtx::new("less-log");
        let mut io = MemIo::new("hello\n");
        let stdio = StdioMeta::with_tty([false, true, false]);
        let size = ConsoleSize::new(80, 4);
        less_with_console(
            &osv(&["-F", "-o", "saved"]),
            &mut io.split(),
            &sc.ctx(),
            &stdio,
            size,
        )
        .unwrap();
        assert_eq!(fs::read(sc.path("saved")).unwrap(), b"hello\n");
        let mut io = MemIo::new("again\n");
        less_with_console(
            &osv(&["-F", "-O", "saved"]),
            &mut io.split(),
            &sc.ctx(),
            &stdio,
            size,
        )
        .unwrap();
        assert_eq!(fs::read(sc.path("saved")).unwrap(), b"again\n");
        fs::write(sc.path("tags"), "label\tsrc\t2;\"\n").unwrap();
        fs::write(sc.path("src"), "before\nhere\nafter\n").unwrap();
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["-tlabel"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 2),
        )
        .unwrap();
        assert!(io.out().starts_with("here\n"), "{}", io.out());
    }

    #[test]
    fn header_survives_a_page_forward_and_wordwrap_preserves_text() {
        let sc = ScratchCtx::new("less-header");
        fs::write(sc.path("src"), "title\nfirst\nsecond\nlast\n").unwrap();
        let mut io = MemIo::new(" q");
        less_with_console(
            &osv(&["--header=1", "src"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(io.out().contains("title\nsecond\n"), "{}", io.out());
        fs::write(sc.path("src"), "abc defg\n").unwrap();
        let mut io = MemIo::new("");
        less_with_console(
            &osv(&["-F", "--wordwrap", "src"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(6, 6),
        )
        .unwrap();
        assert_eq!(io.out(), "abc   defg\n");
    }

    #[test]
    fn tty_one_screen_with_line_numbers_and_chop() {
        let sc = ScratchCtx::new("less_tty");
        fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
        let mut io = MemIo::new("");
        let rc = less_with_console(
            &osv(&["-F", "-N", "--line-num-width=3", "a.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "  1 first\n  2 second\n");
    }

    /// #1999 item 1 (less 710 oracle): numbers are OFF by default, `-N`
    /// turns them on, and `-n` SUPPRESSES them — it must not enable them
    /// the way the predecessor's less.cpp did. Tty-only face: the nontty
    /// gate rows (ls14/ls17) are a byte passthrough and cannot pin this.
    #[test]
    fn line_number_flag_polarity_is_gnu() {
        let sc = ScratchCtx::new("less_polarity");
        fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
        let rendered = |flags: &[&str]| {
            let mut args: Vec<OsString> = osv(flags);
            args.push(OsString::from("-F"));
            args.push(OsString::from("a.txt"));
            let mut io = MemIo::new("");
            let rc = less_with_console(
                &args,
                &mut io.split(),
                &sc.ctx(),
                &tty(),
                ConsoleSize::new(80, 24),
            )
            .unwrap();
            assert_eq!(rc, 0, "{flags:?}");
            io.out()
        };
        assert_eq!(rendered(&[]), "first\nsecond\n");
        assert_eq!(rendered(&["-n"]), "first\nsecond\n");
        assert_eq!(rendered(&["-N"]), "      1 first\n      2 second\n");
        // Both spellings at once: `-N` decides (numbers on), the same
        // deterministic reading as GNU's `-n -N` (last wins) in the order
        // the flags are documented.
        assert_eq!(rendered(&["-n", "-N"]), "      1 first\n      2 second\n");
    }

    #[test]
    fn missing_file_and_bad_width_fail() {
        let sc = ScratchCtx::new("less_err");
        // Item 3: GNU wording, no "less:" prefix, rc 1.
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["missing.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.err(), "missing.txt: No such file or directory\n");
        assert_eq!(io.out(), "");

        // Item 7: a negative width warns in GNU's words and continues.
        fs::write(sc.path("a.txt"), b"alpha\nbeta\n").unwrap();
        let mut io2 = MemIo::new("");
        let rc2 = less_cmd(
            &osv(&["--line-num-width=-1", "a.txt"]),
            &mut io2.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc2, 0);
        assert_eq!(io2.out(), "alpha\nbeta\n");
        assert_eq!(
            io2.err(),
            "Negative number not allowed in line-num-width=-1\n"
        );

        // Item 8: a non-numeric width warns twice (the failed value is
        // rescanned by GNU's scanner and its `b` demands a number too).
        let mut io3 = MemIo::new("");
        let rc3 = less_cmd(
            &osv(&["--line-num-width=abc", "a.txt"]),
            &mut io3.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc3, 0);
        assert_eq!(io3.out(), "alpha\nbeta\n");
        assert_eq!(
            io3.err(),
            "Number is required after line-num-width=abc\n\
             Number is required after -b\n"
        );
    }

    /// R3(a): the product `less --version` must print the less block, not a
    /// `(WinuxCmd)` banner. Bytes probed from the official 710 build.
    #[test]
    fn version_is_the_less_710_block() {
        let sc = ScratchCtx::new("less_ver");
        for args in [
            &["--version"][..],
            &["-V"][..],
            &["--v"][..],
            &["--vers"][..],
        ] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(args), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(io.out(), VERSION, "{args:?}");
        }
        assert_eq!(
            VERSION,
            "less 710 (POSIX regular expressions)\n\
             Copyright (C) 1984-2026  Mark Nudelman\n\
             \n\
             less comes with NO WARRANTY, to the extent permitted by law.\n\
             For information about the terms of redistribution,\n\
             see the file named README in the less distribution.\n\
             Home page: https://greenwoodsoftware.com/less\n"
        );
    }

    /// R3(b): `--help`/`--hel` print GNU's SUMMARY OF LESS COMMANDS text.
    /// The length and the overstrike shape are the probe's signature.
    #[test]
    fn help_is_the_less_710_summary() {
        let sc = ScratchCtx::new("less_help");
        for args in [&["--help"][..], &["--hel"][..]] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(args), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(io.out().len(), 17499, "{args:?}");
            assert!(io.out().starts_with("\n                   S\u{8}SU\u{8}UM"));
            assert!(io.out().ends_with(
                "ctrl-L ................................... Complete filename, list all.\n"
            ));
        }
        // --header and --help now both match --he.
        let mut io = MemIo::new("");
        less_cmd(&osv(&["--he"]), &mut io.split(), &sc.ctx()).unwrap();
        assert!(io.err().contains("ambiguous abbreviation"));
        assert_eq!(HELP.len(), 17499);
    }

    /// R3(e): `-S` on a line whose byte column lands inside a multibyte
    /// character must chop bytes, not panic on a UTF-8 boundary (the old
    /// `String::truncate` did, rc 101). Width 3 with the 4-byte emoji at
    /// column 1 lands inside the sequence.
    #[test]
    fn chop_never_panics_on_multibyte() {
        let sc = ScratchCtx::new("less_chop");
        fs::write(sc.path("mb.txt"), "a\u{1F600}bcdef\n").unwrap();
        let mut io = MemIo::new("q");
        let rc = less_with_console(
            &osv(&["-S", "-3", "mb.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(3, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        // First 3 bytes of "a<emoji>bcdef" are 0x61 F0 9F; the last visible
        // column carries the rscroll marker '>' in place of the 0x9F byte.
        assert!(raw(&io).starts_with(&[b'a', 0xF0, b'>']), "{:?}", raw(&io));
    }

    /// R3(d): the tty path must pass non-UTF-8 bytes through unchanged; the
    /// old `String::from_utf8_lossy` rewrote 0xFF to U+FFFD. Asserted on the
    /// raw buffer (MemIo::out decodes lossily for display).
    #[test]
    fn tty_path_keeps_non_utf8_bytes() {
        let sc = ScratchCtx::new("less_highbyte");
        fs::write(sc.path("hi.bin"), b"a\xffb\n").unwrap();
        for extra in [&[][..], &["-F"][..]] {
            let mut args: Vec<OsString> = osv(extra);
            args.push(OsString::from("hi.bin"));
            let mut io = MemIo::new("q");
            let rc = less_with_console(
                &args,
                &mut io.split(),
                &sc.ctx(),
                &tty(),
                ConsoleSize::new(80, 24),
            )
            .unwrap();
            assert_eq!(rc, 0);
            let out = raw(&io);
            assert!(out.contains(&0xFF), "{extra:?} -> {out:?}");
            // U+FFFD is EF BF BD; the lossy rewrite would have emitted it.
            assert!(
                !out.windows(3).any(|w| w == [0xEF, 0xBF, 0xBD]),
                "{extra:?} -> {out:?}"
            );
        }
    }

    /// R3(h): `-F` compares against the real screen height, not the fixed
    /// 23-line window. A 4-line file fits a 5-row screen exactly (GNU keeps
    /// one shell line: page_size = 5 - 1 = 4), so it quits and prints the
    /// file; a 3-row screen gives page_size 2 and pages instead.
    #[test]
    fn quit_if_one_screen_uses_console_height() {
        let sc = ScratchCtx::new("less_f_height");
        fs::write(sc.path("four.txt"), b"l1\nl2\nl3\nl4\n").unwrap();

        let mut io = MemIo::new("");
        less_with_console(
            &osv(&["-F", "four.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 5),
        )
        .unwrap();
        assert_eq!(io.out(), "l1\nl2\nl3\nl4\n");

        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["-F", "four.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(io.out().starts_with("l1\nl2\n"), "{:?}", io.out());
        assert!(io.out().contains("four.txt"));
    }

    /// LINES/COLUMNS are the documented fallback when no console size is
    /// injected (GNU screen.c scrsize()), so the gate and unit tests can pin
    /// the -F boundary without a real console.
    #[test]
    fn quit_if_one_screen_reads_lines_env() {
        let sc = ScratchCtx::new("less_f_env");
        fs::write(sc.path("four.txt"), b"l1\nl2\nl3\nl4\n").unwrap();

        let mut short = MapEnv::new();
        short.set("LINES", "3");
        let ctx = Ctx::new(sc.path(""), &short);
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["-F", "four.txt"]),
            &mut io.split(),
            &ctx,
            &tty(),
            ConsoleSize::unknown(),
        )
        .unwrap();
        assert!(
            io.out().contains("four.txt"),
            "LINES=3 must page: {:?}",
            io.out()
        );

        let mut tall = MapEnv::new();
        tall.set("LINES", "10");
        let ctx = Ctx::new(sc.path(""), &tall);
        let mut io = MemIo::new("");
        less_with_console(
            &osv(&["-F", "four.txt"]),
            &mut io.split(),
            &ctx,
            &tty(),
            ConsoleSize::unknown(),
        )
        .unwrap();
        assert_eq!(io.out(), "l1\nl2\nl3\nl4\n");
    }

    /// R3(g): the restored go-to commands. A counted `g` jumps to that line;
    /// `%` to the percentage; both are the predecessor's read_number_command.
    #[test]
    fn pager_commands_goto_line_and_percent() {
        let sc = ScratchCtx::new("less_goto");
        let body: String = (1..=20).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();

        let mut io = MemIo::new("10gq");
        less_with_console(
            &osv(&["n.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 6),
        )
        .unwrap();
        assert!(io.out().contains("line10"), "{:?}", io.out());

        let mut io = MemIo::new("50%q");
        less_with_console(
            &osv(&["n.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 6),
        )
        .unwrap();
        assert!(io.out().contains("line11"), "{:?}", io.out());
    }

    /// R3(g): backward search `?` wraps from the top to the last match, and
    /// `N` reverses the last direction. The old stub had neither.
    #[test]
    fn pager_commands_backward_search_and_reverse() {
        let sc = ScratchCtx::new("less_search");
        fs::write(sc.path("m.txt"), b"aaa\nbbb\nccc\nbbb\nddd\n").unwrap();
        // ?bbb from line 0 wraps to the LAST bbb (line index 3).
        let mut io = MemIo::new("?bbb\rq");
        less_with_console(
            &osv(&["m.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(io.out().contains("bbb"), "{:?}", io.out());
        // The first page shows aaa/bbb; ddd is only reachable once the
        // wrap lands on the last match, so its presence proves the jump.
        assert!(io.out().contains("ddd"), "{:?}", io.out());
    }

    #[test]
    fn empty_search_repeats_the_pattern_in_the_requested_direction() {
        let sc = ScratchCtx::new("less_repeat_search");
        // Leave enough context above each hit that searching from the top
        // of the screen would find the same hit again.
        let mut body = String::new();
        for marker in ["first", "second", "third"] {
            body.push_str(&"filler\n".repeat(8));
            body.push_str(&format!("HIT {marker}\n"));
        }
        body.push_str(&"filler\n".repeat(8));
        fs::write(sc.path("hits.txt"), body).unwrap();

        // less 710: empty / and ? reuse the pattern (including -i), and
        // n follows the new direction after the empty backward search.
        let mut io = MemIo::new("/hit\r/\r/\r?\rnNq");
        less_with_console(
            &osv(&["-i", "hits.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 7),
        )
        .unwrap();
        let out = io.out();
        let hits: Vec<_> = out
            .lines()
            .filter_map(|line| line.strip_prefix("HIT "))
            .collect();
        assert_eq!(
            hits,
            ["first", "second", "third", "second", "first", "second"]
        );
    }

    /// #2150/#2151: the prompt echoes (`/` plus the typed pattern, as GNU
    /// less shows while typing), and a search miss reports
    /// `Pattern not found` on the next prompt instead of silence.
    #[test]
    fn search_prompt_echoes_and_miss_is_reported() {
        let sc = ScratchCtx::new("less_echo");
        fs::write(sc.path("m.txt"), b"aaa\nbbb\nccc\n").unwrap();

        // Hit: the echoed prompt line `/bbb` must appear in the output.
        let mut io = MemIo::new("/bbb\rq");
        less_with_console(
            &osv(&["m.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(io.out().contains("/bbb"), "{:?}", io.out());

        // Miss: `Pattern not found` is drawn with the following prompt.
        let mut io = MemIo::new("/zzz\rq");
        less_with_console(
            &osv(&["m.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        assert!(io.out().contains("/zzz"), "{:?}", io.out());
        assert!(io.out().contains("Pattern not found"), "{:?}", io.out());
    }

    /// R3(g): `:n` / `:p` walk the file list (the predecessor's NextFile /
    /// PrevFile actions).
    #[test]
    fn colon_next_and_prev_file() {
        let sc = ScratchCtx::new("less_nextfile");
        fs::write(sc.path("a.txt"), b"AAA\n").unwrap();
        fs::write(sc.path("b.txt"), b"BBB\n").unwrap();

        let mut io = MemIo::new(":n\rq");
        less_with_console(
            &osv(&["a.txt", "b.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert!(io.out().contains("AAA"), "{:?}", io.out());
        assert!(io.out().contains("BBB"), "{:?}", io.out());

        let mut io = MemIo::new(":n\r:p\rq");
        less_with_console(
            &osv(&["a.txt", "b.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        // `:n` then `:p` returns to the first file; the last prompt drawn
        // names it again.
        let out = io.out();
        let b_at = out.find("BBB").expect("second file drawn");
        let a_again = out[b_at..].find("AAA").map(|i| i + b_at);
        assert!(a_again.is_some(), "back on the first file: {out:?}");
    }

    #[test]
    fn tty_reads_only_visited_operands() {
        let sc = ScratchCtx::new("less_lazy");
        fs::write(sc.path("a"), b"AAA\n").unwrap();
        fs::write(sc.path("b"), b"BBB\n").unwrap();
        let run = |keys: &str| {
            let mut io = MemIo::new(keys);
            let rc = less_with_console(
                &osv(&["a", "missing", "b"]),
                &mut io.split(),
                &sc.ctx(),
                &tty(),
                ConsoleSize::new(80, 24),
            )
            .unwrap();
            assert_eq!(rc, 0);
            io
        };
        let quit = run("q");
        assert!(quit.out().contains("a (file 1 of 3) (END) - Next: missing"));
        assert_eq!(quit.err(), "");
        let jump = run("2:n\rq");
        assert!(jump.out().contains("BBB"));
        assert_eq!(jump.err(), "");
        for keys in [":n\r:p\rq", "2:n\r:p\rq"] {
            let io = run(keys);
            assert!(io.out().split_once("BBB").unwrap().1.contains("AAA"));
            assert_eq!(io.err(), "");
            assert_eq!(
                io.out()
                    .matches("missing: No such file or directory")
                    .count(),
                1
            );
            assert!(io.out().ends_with("a (file 1 of 2) (END) - Next: b"));
        }
    }

    #[test]
    fn tty_later_stdin_is_document_before_keys() {
        // A single zero-length read separates the bridge's two phases.
        struct Feed(Option<std::io::Cursor<Vec<u8>>>, std::io::Cursor<Vec<u8>>);
        impl std::io::Read for Feed {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if let Some(doc) = &mut self.0 {
                    let n = doc.read(buf)?;
                    if n == 0 {
                        self.0 = None;
                    }
                    return Ok(n);
                }
                self.1.read(buf)
            }
        }
        let sc = ScratchCtx::new("less_stdin_keys");
        fs::write(sc.path("a"), b"FIRST\n").unwrap();
        let mut feed = Feed(
            Some(std::io::Cursor::new(b"qDOCUMENT\n".to_vec())),
            std::io::Cursor::new(b":n\r:p\r:n\rq".to_vec()),
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let rc = less_with_console(
            &osv(&["a", "-", "-"]),
            &mut winux_core::Io::new(&mut feed, &mut out, &mut err),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.matches("qDOCUMENT").count(), 2);
        assert_eq!(text.matches("FIRST").count(), 2);
    }

    /// R3(g): marks — `m`/`M` set, `'`+letter returns, `''` returns to the
    /// previous position.
    #[test]
    fn pager_marks_round_trip() {
        let sc = ScratchCtx::new("less_marks");
        let body: String = (1..=30).map(|i| format!("row{i}\n")).collect();
        fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();
        // Go to line 20, mark 'a', go to line 1, jump back to 'a'.
        let mut io = MemIo::new("20gma g1g'aq");
        less_with_console(
            &osv(&["n.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 4),
        )
        .unwrap();
        // The mark jump redraws with row20 at the top and the bare
        // filename prompt after it (item 14: no line counter any more).
        let out = io.out();
        assert!(out.ends_with("row20\nrow21\nrow22\nn.txt"), "{:?}", out);
    }

    /// R3(c): an invalid `-z` value warns with GNU's wording and keeps going
    /// (rc 0, file still printed), instead of silently falling back to 23.
    #[test]
    fn invalid_window_value_warns_and_continues() {
        let sc = ScratchCtx::new("less_zwarn");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        // (args, the token GNU echoes)
        let bad: &[(&[&str], &str)] = &[
            (&["-z", "abc"], "-z (--window)"),
            (&["-z", "+5"], "-z (--window)"),
        ];
        for (argv, token) in bad {
            let mut args = osv(argv);
            args.push(OsString::from("f.txt"));
            let mut io = MemIo::new("");
            let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
            assert_eq!(
                io.err(),
                format!("Number is required after {token}\n"),
                "{argv:?}"
            );
        }
        // Attached bad values: GNU's scanner rescans the tail of the
        // failed argument, so the `b` of "abc" demands a number as well.
        for (argv, token) in [
            (&["-zabc"][..], "-z"),
            (&["--window=abc"][..], "window=abc"),
        ] {
            let mut args = osv(argv);
            args.push(OsString::from("f.txt"));
            let mut io = MemIo::new("");
            let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
            assert_eq!(
                io.err(),
                format!("Number is required after {token}\nNumber is required after -b\n"),
                "{argv:?}"
            );
        }
        // `--window=` ends the token with a pending option: GNU consumes
        // the NEXT token as its value, so f.txt is eaten and the (empty)
        // stdin is what gets shown.
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["--window=", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "Number is required after -z (--window)\n");

        // GNU accepts a negative window silently (option.c allows `-` for
        // `-z`) and ignores trailing junk after the digits (`-z 5x` is 5).
        for ok in [
            &["-z", "-5"][..],
            &["-z", "5x"][..],
            &["-z", "0"][..],
            &["-z", "5"][..],
        ] {
            let mut args = osv(ok);
            args.push(OsString::from("f.txt"));
            let mut io = MemIo::new("");
            let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{ok:?}");
            assert_eq!(io.out(), "alpha\nbeta\n", "{ok:?}");
            assert!(io.err().is_empty(), "{ok:?} -> {:?}", io.err());
        }
    }

    #[test]
    fn prompt_utf8_backspace_echo_and_nav_key_isolation() {
        let sc = ScratchCtx::new("less_prompt_utf8_nav");
        fs::write(sc.path("u.txt"), "café\nnext\nend\n".as_bytes()).unwrap();

        // Search for `caf` + `é` + Backspace + `é`, plus an Up arrow (`\x00U`)
        // inside the prompt which must be ignored rather than appending `k`.
        let mut io = MemIo::new("/café\x08é\x00U\rq");
        less_with_console(
            &osv(&["u.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 3),
        )
        .unwrap();
        let out = io.out();
        // Should match "café" (not "Pattern not found" from leaked `k` or broken UTF-8).
        assert!(
            !out.contains("Pattern not found"),
            "search should succeed without leaked nav key or corrupt UTF-8: {out:?}"
        );
        assert!(out.contains("\x08 \x08"), "backspace should erase: {out:?}");
    }

    /// Item 6: an unknown option is a warning in GNU's words, never a
    /// fatal error; the file still displays and rc stays 0.
    #[test]
    fn unknown_option_warns_and_continues() {
        let sc = ScratchCtx::new("less_unknown");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        for (argv, msg) in [
            (
                &["--bogus"][..],
                "There is no --bogus option (\"less --help\" for help)\n",
            ),
            (
                &["-Y"][..],
                "There is no -Y option (\"less --help\" for help)\n",
            ),
        ] {
            let mut args = osv(argv);
            args.push(OsString::from("f.txt"));
            let mut io = MemIo::new("");
            let rc = less_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
            assert_eq!(io.err(), msg, "{argv:?}");
        }
    }

    /// Item 9: a value option left dangling at end of argv is the one
    /// fatal parse error (rc 1, GNU's "Value is required after ..."),
    /// and it pre-empts files that were already scanned. A flag given
    /// an inline `=value` it cannot take is a warning, not help.
    #[test]
    fn missing_option_value_is_fatal() {
        let sc = ScratchCtx::new("less_noval");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        for (argv, msg) in [
            (&["-z"][..], "Value is required after -z (--window)\n"),
            (&["--window"][..], "Value is required after -z (--window)\n"),
            (&["--rscroll"][..], "Value is required after --rscroll\n"),
            (
                &["--line-num-width"][..],
                "Value is required after --line-num-width\n",
            ),
            (
                &["f.txt", "-z"][..],
                "Value is required after -z (--window)\n",
            ),
        ] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(argv), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 1, "{argv:?}");
            assert_eq!(io.out(), "", "{argv:?}");
            assert_eq!(io.err(), msg, "{argv:?}");
        }
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["--help=1"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "");
        assert_eq!(
            io.err(),
            "The --help=1 option should not be followed by =\n"
        );
    }

    /// Item 11: the LESS environment variable is scanned as option text
    /// before argv (a dangling value option there consumes the first
    /// argv token, exactly like GNU's continuous scanner).
    #[test]
    fn less_env_var_is_scanned_before_argv() {
        let sc = ScratchCtx::new("less_env");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let run = |less: &str| {
            let mut env = MapEnv::new();
            env.set("LESS", less);
            let ctx = Ctx::new(sc.path(""), &env);
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&["f.txt"]), &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };
        let (rc, out, err) = run("--bogus");
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(
            err,
            "There is no --bogus option (\"less --help\" for help)\n"
        );

        let (rc, out, err) = run("-z abc");
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(
            err,
            "Number is required after -z\nNumber is required after -b\n"
        );

        // f.txt is eaten as the pending -z value; stdin (empty) is shown.
        let (rc, out, err) = run("-z");
        assert_eq!(rc, 0);
        assert_eq!(out, "");
        assert_eq!(err, "Number is required after -z (--window)\n");
    }

    /// Items 4+5: multi-operand processing never aborts. Diagnostics for
    /// operands before the first successful file go to stderr; once one
    /// file has been shown, later diagnostics join stdout behind the
    /// content. rc is 0 iff at least one file was shown.
    #[test]
    fn multi_file_failures_route_like_gnu() {
        let sc = ScratchCtx::new("less_multi");
        fs::write(sc.path("good.txt"), b"alpha\nbeta\n").unwrap();
        fs::create_dir(sc.path("adir")).unwrap();

        let mut io = MemIo::new("");
        let rc = less_cmd(
            &osv(&["good.txt", "missing.txt"]),
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(
            io.out(),
            "alpha\nbeta\nmissing.txt: No such file or directory\n"
        );
        assert_eq!(io.err(), "");

        let mut io = MemIo::new("");
        let rc = less_cmd(
            &osv(&["missing.txt", "good.txt"]),
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "missing.txt: No such file or directory\n");

        let mut io = MemIo::new("");
        let rc = less_cmd(
            &osv(&["missing.txt", "missing2.txt"]),
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(
            io.err(),
            "missing.txt: No such file or directory\nmissing2.txt: No such file or directory\n"
        );

        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["good.txt", "adir"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\nadir is a directory\n");
        assert_eq!(io.err(), "");
    }

    /// Item 4: a lone directory operand gets GNU's sentence, rc 1.
    #[test]
    fn directory_operand_message_is_gnu() {
        let sc = ScratchCtx::new("less_dir");
        fs::create_dir(sc.path("adir")).unwrap();
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["adir"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "adir is a directory\n");
    }

    /// Item 10: a non-regular file is refused unless -f/--force is given.
    #[test]
    fn non_regular_file_needs_force() {
        let sc = ScratchCtx::new("less_nonreg");
        #[cfg(windows)]
        let (dev, msg) = ("NUL", "NUL is not a regular file (use -f to see it)\n");
        #[cfg(not(windows))]
        let (dev, msg) = (
            "/dev/null",
            "/dev/null is not a regular file (use -f to see it)\n",
        );
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&[dev]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.err(), msg);
        for flag in ["-f", "--force"] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&[flag, dev]), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{flag}");
            assert_eq!(io.out(), "", "{flag}");
            assert_eq!(io.err(), "", "{flag}");
        }
    }

    /// Item 12: no operand on a tty is GNU's one-liner, rc 1, no usage.
    #[test]
    fn missing_filename_message_is_gnu() {
        let sc = ScratchCtx::new("less_noname");
        let mut io = MemIo::new("");
        let rc = less_with_console(
            &osv(&[]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "Missing filename (\"less --help\" for help)\n");
    }

    /// Item 14: the first-screen prompt is the bare filename (plus the
    /// GNU suffixes only): no ':', no line counter, no key hints.
    #[test]
    fn prompt_is_gnu_short_form() {
        let sc = ScratchCtx::new("less_prompt");
        let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();
        fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
        fs::write(sc.path("b.txt"), b"four\nfive\n").unwrap();

        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["n.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 6),
        )
        .unwrap();
        let out = io.out();
        assert!(out.ends_with("n.txt"), "{out:?}");
        assert!(!out.contains("lines "), "{out:?}");
        assert!(!out.contains(":n.txt"), "{out:?}");

        // Whole file on screen: the prompt gains only " (END)".
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["a.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert!(io.out().ends_with("a.txt (END)"), "{:?}", io.out());

        // Multi-file at EOF of a non-final file: position and Next join.
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["a.txt", "b.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert!(
            io.out().contains("a.txt (file 1 of 2) (END) - Next: b.txt"),
            "{:?}",
            io.out()
        );
    }

    /// Item 2: a user-set width pads to that width plus one space.
    #[test]
    fn line_num_width_four_uses_space_separator() {
        let sc = ScratchCtx::new("less_width4");
        fs::write(sc.path("a.txt"), b"first\nsecond\n").unwrap();
        let mut io = MemIo::new("");
        let rc = less_with_console(
            &osv(&["-F", "-N", "--line-num-width=4", "a.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "   1 first\n   2 second\n");
    }

    #[test]
    fn command_mode_special_navigation_keys_move() {
        let sc = ScratchCtx::new("less_nav_keys");
        let body: String = (1..=10).map(|i| format!("row{i}\n")).collect();
        fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();

        // Down (`\x00D`), End (`\x00E`), Home (`\x00H`), Quit (`q`)
        let mut io = MemIo::new("\x00D\x00E\x00Hq");
        less_with_console(
            &osv(&["n.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 4),
        )
        .unwrap();
        let out = io.out();
        assert!(out.contains("row10"), "End should reach last line: {out:?}");
        // Home redraws from row1; the draw ends with the bare prompt.
        assert!(
            out.ends_with("row1\nrow2\nrow3\nn.txt"),
            "Home should return to top: {out:?}"
        );
    }

    /// REWORK (CodeRabbit Major-adjacent Minor 2): GNU's main loop checks
    /// for the exact `--` token BEFORE the pending-option check, so a
    /// dangling value option is never fed `--` as its value; the option
    /// stays pending and the run ends with "Value is required" (rc 1,
    /// nothing shown). A second `--` is swallowed the same way (main.c
    /// checks every argv token), never treated as an operand.
    #[test]
    fn dashdash_is_never_a_pending_value() {
        let sc = ScratchCtx::new("less_dd_pending");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();

        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-z", "--", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "Value is required after -z (--window)\n");

        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["--", "--", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "");

        // A satisfied pending option before `--` is unaffected.
        let mut io = MemIo::new("");
        let rc = less_cmd(
            &osv(&["-z", "5", "--", "f.txt"]),
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "");
    }

    /// REWORK (Minor 3): GNU decides the pending carry on the character
    /// immediately after the option (`*s == '\0'` in option.c), BEFORE
    /// getnumc skips blanks. A value option followed only by blanks
    /// therefore fails inside its own string — warning, no carry — and
    /// the next argv token stays an operand. Bare end-of-string still
    /// carries (pinned by less_env_var_is_scanned_before_argv).
    #[test]
    fn trailing_blanks_do_not_carry_a_pending_value() {
        let sc = ScratchCtx::new("less_trailblank");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let run = |less: &str| {
            let mut env = MapEnv::new();
            env.set("LESS", less);
            let ctx = Ctx::new(sc.path(""), &env);
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&["f.txt"]), &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };
        let (rc, out, err) = run("-z ");
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(err, "Number is required after -z\n");

        let (rc, out, err) = run("--window ");
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(err, "Number is required after window \n");

        let (rc, out, err) = run("--rscroll ");
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(err, "Value is required after rscroll \n");

        // Same shape as an argv token (a quoted "-z " is one token).
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-z ", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "Number is required after -z\n");
    }

    #[test]
    fn back_scroll_limit_does_not_trigger_help_or_consume_the_file() {
        let sc = ScratchCtx::new("less_back_scroll");
        fs::write(sc.path("input"), b"one\ntwo\n").unwrap();
        for arg in ["-h2", "--max-back-scroll=2", "-Nh2"] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&[arg, "input"]), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(
                (rc, io.out(), io.err()),
                (0, "one\ntwo\n".into(), "".into())
            );
        }
    }

    /// REWORK (Minor 4): the virtual help entry may only answer a
    /// cluster's FIRST letter (item 15's preserved hijack). A non-first
    /// `h` is GNU's numeric --max-back-scroll: `-Nh f.txt` consumes
    /// f.txt as its value and warns, exactly like the 710 oracle.
    #[test]
    fn non_first_h_is_max_back_scroll_not_help() {
        let sc = ScratchCtx::new("less_nh");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-Nh", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "");
        assert_eq!(
            io.err(),
            "Number is required after -h (--max-back-scroll)\n"
        );

        // First-letter `-h` keeps the port's help face (item 15).
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-h"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().contains("Display this help"), "{:?}", io.out());
    }

    /// REWORK (Minor 5): a freshly typed short option this port does not
    /// implement warns per item 6 and abandons its string — it must not
    /// silently swallow the following operand as its value (the way the
    /// failed-value rescan does, whose behaviour is pinned separately by
    /// invalid_window_value_warns_and_continues).
    #[test]
    fn fresh_unsupported_short_options_warn_and_keep_operands() {
        let sc = ScratchCtx::new("less_fresh_unsupported");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        for argv in [
            &["-X", "f.txt"][..],
            &["-Np", "alpha", "f.txt"],
            &["-palpha", "f.txt"],
        ] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(argv), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
            assert_eq!(io.err(), "", "{argv:?}");
        }
        // `-b` warns too; its would-be value `5` then stands as an
        // operand in its own right (and is reported missing), while the
        // real file still displays.
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-b", "5", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(
            io.err(),
            "There is no -b option (\"less --help\" for help)\n5: No such file or directory\n"
        );
    }

    /// REWORK (Minor 1): -e/-E and -i/-I are single tri-state settings in
    /// GNU (opttbl.c: one ovar per pair); a later spelling REPLACES the
    /// earlier one across the LESS -> argv boundary, it does not add to
    /// it. Pinned behaviourally: with a file that exactly fills one
    /// screen, -E quits before reading any key, -e does not.
    #[test]
    fn triple_pairs_replace_across_less_and_argv() {
        let sc = ScratchCtx::new("less_triple");
        fs::write(sc.path("f.txt"), b"l1\nl2\nl3\nl4\nl5\n").unwrap();
        let run = |less: &str, argv: &[&str]| {
            let mut env = MapEnv::new();
            env.set("LESS", less);
            let ctx = Ctx::new(sc.path(""), &env);
            let mut io = MemIo::new("j");
            less_with_console(
                &osv(argv),
                &mut io.split(),
                &ctx,
                &tty(),
                ConsoleSize::new(80, 6),
            )
            .unwrap();
            io.input.position()
        };
        // LESS=-E replaced by argv -e: the pager reads the `j` key.
        assert_eq!(run("-E", &["-e", "f.txt"]), 1);
        // LESS=-e replaced by argv -E: quits at first EOF, key unread.
        assert_eq!(run("-e", &["-E", "f.txt"]), 0);
    }

    /// REWORK (Minor 1, search half): LESS=-I replaced by argv -i means
    /// smart case: an uppercase pattern no longer matches lowercase text.
    #[test]
    fn triple_pair_search_case_replacement() {
        let sc = ScratchCtx::new("less_triple_search");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let mut env = MapEnv::new();
        env.set("LESS", "-I");
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("/ALPHA\rq");
        less_with_console(
            &osv(&["-i", "f.txt"]),
            &mut io.split(),
            &ctx,
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert!(
            io.out().contains("Pattern not found"),
            "smart-case -i must not match ALPHA against alpha: {:?}",
            io.out()
        );
    }

    /// REWORK (Minor 6): a metadata failure that is not "not found" and
    /// does not identify a Windows device keeps its filesystem reason;
    /// the not-a-regular-file refusal is only for confirmed non-regular
    /// files and narrowly identified devices.
    #[test]
    fn metadata_errors_keep_reason_unless_device() {
        let sc = ScratchCtx::new("less_meta_reason");
        fs::create_dir(sc.path("adir")).unwrap();
        // An invalid filename character: metadata fails with
        // ERROR_INVALID_NAME on Windows — not a device, not a
        // non-regular file; GNU's face is the reason string.
        #[cfg(windows)]
        {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&["foo|bar"]), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 1);
            assert_eq!(io.out(), "");
            assert_eq!(io.err(), "foo|bar: Invalid argument\n");
            // A device name in a non-final position still refuses.
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&["adir/NUL"]), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 1);
            assert_eq!(
                io.err(),
                "adir/NUL is not a regular file (use -f to see it)\n"
            );
        }
    }

    /// REWORK (Minor 7): `=` and Ctrl-G report the file position in GNU
    /// 710's equals-message shape (prompt.c e_proto), separately from
    /// the short prompt: name, file position in the list, line range,
    /// byte range, then (END) at EOF or the percentage otherwise.
    /// Oracle captures (pty, 80x30): first screen of a 200-line file
    /// "big.txt lines 1-29/200 byte 194/1492 13%", at EOF
    /// "big.txt lines 172-200/200 byte 1492/1492 (END)".
    #[test]
    fn eq_key_reports_file_position() {
        let sc = ScratchCtx::new("less_eq");
        let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();

        let mut io = MemIo::new("=q");
        less_with_console(
            &osv(&["many.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 30),
        )
        .unwrap();
        assert!(
            io.out().contains("many.txt lines 1-29/60 byte 194/411 47%"),
            "{:?}",
            io.out()
        );

        let mut io = MemIo::new("G=q");
        less_with_console(
            &osv(&["many.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 30),
        )
        .unwrap();
        assert!(
            io.out()
                .contains("many.txt lines 32-60/60 byte 411/411 (END)"),
            "{:?}",
            io.out()
        );
    }

    /// REWORK (Minor 7, constructor pins): the equals message's exact
    /// composition, including the segments GNU omits — no name for
    /// stdin, no lines segment for an empty file.
    #[test]
    fn eq_status_text_shapes() {
        assert_eq!(
            super::eq_status_text("a.txt", 0, 2, 0, 2, 3, 17, 17, true, true),
            "a.txt (file 1 of 2) lines 1-3/3 byte 17/17 (END)"
        );
        assert_eq!(
            super::eq_status_text("big.txt", 0, 1, 0, 28, 200, 194, 1492, false, true),
            "big.txt lines 1-29/200 byte 194/1492 13%"
        );
        assert_eq!(
            super::eq_status_text("empty.txt", 0, 1, 0, 0, 0, 0, 0, true, true),
            "empty.txt byte 0/0 (END)"
        );
        assert_eq!(
            super::eq_status_text("-", 0, 1, 0, 2, 3, 17, 17, true, true),
            "lines 1-3/3 byte 17/17 (END)"
        );
        // With the range suppressed (`-n`), only the byte segment
        // remains (oracle pty shape for -n).
        assert_eq!(
            super::eq_status_text("big.txt", 0, 1, 0, 28, 200, 194, 1492, false, false),
            "big.txt byte 194/1492 13%"
        );
        assert_eq!(
            super::eq_status_text("-", 0, 1, 0, 2, 3, 17, 17, true, false),
            "byte 17/17 (END)"
        );
        // Byte offsets run through each line's newline; a final
        // unterminated line ends at the content length.
        let content = b"a\nbb\nccc";
        assert_eq!(super::byte_offset_after_line(content, 0), 2);
        assert_eq!(super::byte_offset_after_line(content, 1), 5);
        assert_eq!(super::byte_offset_after_line(content, 2), 8);
        assert_eq!(super::byte_offset_after_line(b"", 0), 0);
    }

    /// REWORK (Minor 8): GNU's getnumc rejects a number past INT_MAX
    /// ("Number too large in ...") and does not store it; the
    /// --line-num-width handler additionally resets a stored width over
    /// 16 to the default 7 with its own warning (optfunc.c). And
    /// rendering must not reserve line-number padding capacity when
    /// numbering is off.
    #[test]
    fn oversized_numbers_are_rejected_gnu_style() {
        let sc = ScratchCtx::new("less_bignum");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        for (argv, err) in [
            (
                &["--line-num-width=999999999999999999999", "f.txt"][..],
                "Number too large in line-num-width=999999999999999999999\n",
            ),
            (
                &["--line-num-width", "999999999999999999999", "f.txt"][..],
                "Number too large in --line-num-width\n",
            ),
            (
                &["-z", "999999999999999999999", "f.txt"][..],
                "Number too large in -z (--window)\n",
            ),
        ] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(argv), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{argv:?}");
            assert_eq!(io.out(), "alpha\nbeta\n", "{argv:?}");
            assert_eq!(io.err(), err, "{argv:?}");
        }

        // Width 20 is stored by getnumc but reset to the default 7 by
        // the option handler, with GNU's warning; rendering uses 7.
        let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("n.txt"), body.as_bytes()).unwrap();
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["-N", "--line-num-width=20", "n.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert_eq!(io.err(), "Line number width must not be larger than 16\n");
        assert_eq!(io.out().split('\n').next(), Some("      1 line1"));

        // render_line with numbering off must not reserve the width.
        let cfg = super::Config {
            quit_at_eof: false,
            quit_first_eof: false,
            quit_one_screen: false,
            ignore_case: false,
            ignore_case_all: false,
            show_line_numbers: false,
            suppress_line_numbers: false,
            chop_long_lines: false,
            window_size: 0,
            file_size: false,
            line_num_width: usize::MAX,
            rscroll: ">".to_string(),
            display: super::DisplayOptions::default(),
            force: false,
            default_stdin: false,
            files: vec![],
        };
        assert_eq!(super::render_line(&cfg, 0, b"raw", 80), b"raw".to_vec());
    }

    /// REWORK (Minor 9): `any_ok` (which routes later diagnostics to
    /// stdout and makes rc 0) may only be set after stdout actually
    /// accepted the file. With a broken stdout, the missing-file
    /// diagnostic stays on stderr and rc stays 1 — the pre-#2213 face.
    #[test]
    fn stdout_failure_does_not_flip_diagnostic_routing() {
        struct FailWrite;
        impl std::io::Write for FailWrite {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "closed",
                ))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sc = ScratchCtx::new("less_broken_stdout");
        fs::write(sc.path("good.txt"), b"alpha\nbeta\n").unwrap();
        let mut stdin = std::io::Cursor::new(Vec::new());
        let mut out = FailWrite;
        let mut err: Vec<u8> = Vec::new();
        let mut io = winux_core::Io::new(&mut stdin, &mut out, &mut err);
        let rc = less_cmd(&osv(&["good.txt", "missing.txt"]), &mut io, &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(
            String::from_utf8_lossy(&err),
            "missing.txt: No such file or directory\n"
        );
    }

    /// REWORK (Minor 10): the EOF prompt's Next segment names the next
    /// operand as given — `-` for stdin stays `-` (GNU prompt.c uses
    /// the operand's filename); only the CURRENT stdin document hides
    /// its own name.
    #[test]
    fn next_operand_dash_is_shown_verbatim() {
        let sc = ScratchCtx::new("less_next_dash");
        fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
        let mut io = MemIo::new("stdin\n");
        less_with_console(
            &osv(&["a.txt", "-"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 24),
        )
        .unwrap();
        assert!(
            io.out().contains("a.txt (file 1 of 2) (END) - Next: -"),
            "{:?}",
            io.out()
        );
    }

    /// REWORK-2 (item 1): an in-string `--` word is not an
    /// end-of-options marker. GNU's scan_option looks the empty long
    /// name up and warns (`There is no -- option`, with the rest of
    /// the string as the printopt); only an exact `--` argv token
    /// ends option scanning (main.c). A `--` inside LESS must
    /// therefore neither pass silently nor poison the argv scan.
    #[test]
    fn in_string_dashdash_is_an_unknown_option_not_a_marker() {
        let sc = ScratchCtx::new("less_dd_word");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let run = |less: &str, argv: &[&str]| {
            let mut env = MapEnv::new();
            env.set("LESS", less);
            let ctx = Ctx::new(sc.path(""), &env);
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(argv), &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };
        // LESS='--': GNU warns about the empty name; argv -N is
        // still scanned as an option (no "-N: No such file" line).
        let (rc, out, err) = run("--", &["-N", "f.txt"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(err, "There is no -- option (\"less --help\" for help)\n");
        // The printopt is the whole remainder of the string.
        let (rc, out, err) = run("-- --bogus", &["f.txt"]);
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\n");
        assert_eq!(
            err,
            "There is no -- --bogus option (\"less --help\" for help)\n"
        );
        // Same shape inside a single multi-word argv token.
        let mut io = MemIo::new("");
        let rc = less_cmd(
            &osv(&["-N -- --bogus", "f.txt"]),
            &mut io.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(
            io.err(),
            "There is no -- --bogus option (\"less --help\" for help)\n"
        );
    }

    /// REWORK-2 (item 3): GNU's `-+X` / `--+name` reset prefix
    /// (option.c's set_default). Flags and triple pairs return to
    /// their defaults; number/string options ignore set_default in
    /// 710 (option.c consults it only for O_BOOL/O_TRIPLE, and the
    /// -z scroll size was pty-verified), so `-+z5` must behave
    /// exactly like `-z5`.
    #[test]
    fn dash_plus_resets_flags_and_triples() {
        let sc = ScratchCtx::new("less_plus_reset");
        let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
        let first_line = |env_less: Option<&str>, argv: &[&str]| {
            let mut env = MapEnv::new();
            if let Some(l) = env_less {
                env.set("LESS", l);
            }
            let ctx = Ctx::new(sc.path(""), &env);
            let mut io = MemIo::new("q");
            less_with_console(
                &osv(argv),
                &mut io.split(),
                &ctx,
                &tty(),
                ConsoleSize::new(80, 30),
            )
            .unwrap();
            (
                io.out().split('\n').next().unwrap_or("").to_string(),
                io.err(),
            )
        };
        // LESS=-N, then -+N in argv: numbering is back off.
        let (first, err) = first_line(Some("-N"), &["-+N", "many.txt"]);
        assert_eq!(first, "line1");
        assert_eq!(err, "");
        // Same within argv alone, and the long spelling.
        let (first, err) = first_line(None, &["-N", "-+N", "many.txt"]);
        assert_eq!(first, "line1");
        assert_eq!(err, "");
        let (first, err) = first_line(Some("-N"), &["--+LINE-NUMBERS", "many.txt"]);
        assert_eq!(first, "line1");
        assert_eq!(err, "");
        // A set AFTER the reset wins.
        let (first, err) = first_line(None, &["-+N", "-N", "many.txt"]);
        assert_eq!(first, "      1 line1");
        assert_eq!(err, "");
    }

    /// REWORK-2 (item 3, shapes): a bare `-+` is silent (oracle);
    /// a `+` in letter position is GNU's plus-option, which demands
    /// a value string (`Value is required after -+`) and otherwise
    /// swallows the rest of the string silently; `-+z5` is
    /// indistinguishable from `-z5` on the scroll face.
    #[test]
    fn dash_plus_value_and_plus_option_shapes() {
        let sc = ScratchCtx::new("less_plus_shapes");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
        // Bare `-+` is silent.
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-+", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "");
        // `+` in letter position with nothing after it warns for a
        // value; with a value it swallows it silently.
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-N+", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "Value is required after -+\n");
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["-N+G", "f.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "alpha\nbeta\n");
        assert_eq!(io.err(), "");
        // `-+z5` scrolls exactly like `-z5`, unlike the default.
        let scroll_out = |argv: &[&str]| {
            let mut io = MemIo::new(" q");
            less_with_console(
                &osv(argv),
                &mut io.split(),
                &sc.ctx(),
                &tty(),
                ConsoleSize::new(80, 30),
            )
            .unwrap();
            io.out()
        };
        assert_eq!(
            scroll_out(&["-+z5", "many.txt"]),
            scroll_out(&["-z5", "many.txt"])
        );
        assert_ne!(scroll_out(&["-z5", "many.txt"]), scroll_out(&["many.txt"]));
    }

    /// REWORK-2 (item 4): a rescanned string option left dangling
    /// is the scan's fatal missing-value outcome, reported under
    /// its GNU opt_desc (oracle: `less f.txt -zp` -> "Number is
    /// required after -z" + "Value is required after -p
    /// (--pattern)", rc 1, nothing shown). A value actually
    /// supplied through the carry still just clears it (oracle:
    /// LESS='-zp' eats the next argv token as the pattern).
    #[test]
    fn rescanned_string_option_missing_value_is_fatal() {
        let sc = ScratchCtx::new("less_zp");
        fs::write(sc.path("f.txt"), b"alpha\nbeta\n").unwrap();
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["f.txt", "-zp"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(io.out(), "");
        assert_eq!(
            io.err(),
            "Number is required after -z\nValue is required after -p (--pattern)\n"
        );
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["f.txt", "-zP"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert_eq!(
            io.err(),
            "Number is required after -z\nValue is required after -P (--prompt)\n"
        );
        // The carry satisfies it: LESS='-zp' consumes f.txt as the
        // pattern value; stdin (empty) is shown instead.
        let mut env = MapEnv::new();
        env.set("LESS", "-zp");
        let ctx = Ctx::new(sc.path(""), &env);
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["f.txt"]), &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(io.out(), "");
        assert_eq!(io.err(), "Number is required after -z\n");
    }

    /// REWORK-2 (item 5): a reserved name as the leaf under a
    /// plain FILE is not a device path — Win32 device magic
    /// reaches the leaf only when the parent resolves to a
    /// directory. GNU's face for the same shape is the filesystem
    /// reason (`regular/NUL: Not a directory` on the oracle); the
    /// port keeps its reason instead of the "use -f" diagnostic.
    /// A leaf under a real directory (adir/NUL, pinned above)
    /// still refuses as a device.
    #[test]
    fn device_leaf_under_a_plain_file_keeps_reason() {
        let sc = ScratchCtx::new("less_dev_leaf");
        #[cfg(windows)]
        {
            fs::write(sc.path("regular"), b"x\n").unwrap();
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(&["regular/NUL"]), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 1);
            assert_eq!(io.out(), "");
            let err = io.err();
            assert!(err.starts_with("regular/NUL: "), "{err:?}");
            assert!(!err.contains("is not a regular file"), "{err:?}");
        }
    }

    /// REWORK-2 (item 6): `-n` suppresses the line range in the
    /// equals message but keeps the byte position (GNU prompt.c:
    /// the %lt-%lb segment is gated on `linenums`; oracle pty:
    /// default "big.txt lines 1-29/200 byte 194/1492 13%", with
    /// -n "big.txt byte 194/1492 13%"). -N and the default keep
    /// the range (pinned by eq_key_reports_file_position).
    #[test]
    fn eq_prompt_omits_lines_segment_with_dash_n() {
        let sc = ScratchCtx::new("less_eq_nonum");
        let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
        let mut io = MemIo::new("=q");
        less_with_console(
            &osv(&["-n", "many.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 30),
        )
        .unwrap();
        assert!(
            io.out().contains("many.txt byte 194/411 47%"),
            "{:?}",
            io.out()
        );
        assert!(!io.out().contains("lines 1-29/60"), "{:?}", io.out());
    }

    /// REWORK-2 (item 7): the equals status is built from the
    /// page actually drawn, not from the snapshot at key-press
    /// time. In follow mode the file is reloaded at the top of
    /// the next pass; if it shrank after `=` was pressed, the
    /// status must describe the reloaded page. The key reader
    /// truncates the file as it delivers the `=` byte — exactly
    /// "between the key press and the next reload".
    #[test]
    fn eq_status_is_built_from_the_drawn_page() {
        struct TruncateOnEq {
            keys: std::io::Cursor<Vec<u8>>,
            path: std::path::PathBuf,
            done: bool,
        }
        impl std::io::Read for TruncateOnEq {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if !self.done {
                    let pos = self.keys.position() as usize;
                    if self.keys.get_ref().get(pos) == Some(&b'=') {
                        let body: String = (1..=10).map(|i| format!("line{i}\n")).collect();
                        fs::write(&self.path, body.as_bytes()).unwrap();
                        self.done = true;
                    }
                }
                self.keys.read(buf)
            }
        }
        let sc = ScratchCtx::new("less_eq_stale");
        let body: String = (1..=60).map(|i| format!("line{i}\n")).collect();
        fs::write(sc.path("many.txt"), body.as_bytes()).unwrap();
        let mut stdin = TruncateOnEq {
            keys: std::io::Cursor::new(b"F=q".to_vec()),
            path: sc.path("many.txt"),
            done: false,
        };
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let mut io = winux_core::Io::new(&mut stdin, &mut out, &mut err);
        less_with_console(
            &osv(&["many.txt"]),
            &mut io,
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(80, 30),
        )
        .unwrap();
        let out = String::from_utf8_lossy(&out).into_owned();
        assert!(
            out.contains("many.txt lines 1-10/10 byte 61/61 (END)"),
            "{out:?}"
        );
        assert!(!out.contains("lines 32-60/60"), "{out:?}");
    }

    /// REWORK-2 (item 8, oracle-checked rebuttal pin): GNU 710
    /// does not re-judge a file by delivery. Probes on the 710
    /// oracle: a small no-trailing-newline file under a zero
    /// file-size limit (its bytes fail only at flush) and a
    /// 40 KB file written to /dev/full (write syscalls fail
    /// outright) both exit 0, with the next missing-file
    /// diagnostic routed to stdout — a file counts as shown once
    /// less has processed it, and the exit flush is as unchecked
    /// there as the Io contract leaves it here. Routing therefore
    /// follows write() results only (previous round's pin); a
    /// writer whose write succeeds but whose flush fails keeps
    /// GNU's routing and rc.
    #[test]
    fn flush_failure_after_accepted_write_keeps_gnu_routing() {
        struct FlushFailWrite {
            sink: Vec<u8>,
        }
        impl std::io::Write for FlushFailWrite {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.sink.extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "flush failed",
                ))
            }
        }
        let sc = ScratchCtx::new("less_flush_fail");
        fs::write(sc.path("good.txt"), b"alpha\nbeta").unwrap();
        let mut stdin = std::io::Cursor::new(Vec::new());
        let mut out = FlushFailWrite { sink: Vec::new() };
        let mut err: Vec<u8> = Vec::new();
        let mut io = winux_core::Io::new(&mut stdin, &mut out, &mut err);
        let rc = less_cmd(&osv(&["good.txt", "missing.txt"]), &mut io, &sc.ctx()).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(String::from_utf8_lossy(&err), "");
        assert_eq!(
            String::from_utf8_lossy(&out.sink),
            "alpha\nbetamissing.txt: No such file or directory\n"
        );
    }

    #[test]
    fn wrap_rows_follows_the_terminal() {
        // Exactly the width stays on one row (delayed wrap); one more wraps.
        assert_eq!(wrap_rows(b"abcd", 4, usize::MAX), (1, 4));
        assert_eq!(wrap_rows(b"abcde", 4, usize::MAX), (2, 5));
        assert_eq!(wrap_rows(b"", 4, usize::MAX), (1, 0));
        // The cut is the byte length of the first `limit` rows.
        assert_eq!(wrap_rows(b"abcdefghij", 4, 2), (3, 8));
        // A tab runs to the next stop of 8 and never wraps by itself.
        assert_eq!(wrap_rows(b"a\tb", 10, usize::MAX), (1, 3));
        assert_eq!(wrap_rows(b"a\tb", 8, usize::MAX), (2, 3));
        // A wide character that misses the last column moves down.
        assert_eq!(wrap_rows("abc\u{4E2D}".as_bytes(), 4, usize::MAX), (2, 6));
        // Undecodable bytes count one column each.
        assert_eq!(wrap_rows(b"\xff\xfe\xfd", 2, usize::MAX), (2, 3));
    }

    #[test]
    fn row_navigation_helpers() {
        let rows = [1, 3, 1, 1, 2];
        assert_eq!(top_forward(&rows, 0, 4), 2);
        // A line taller than the budget still advances one line.
        assert_eq!(top_forward(&rows, 1, 2), 2);
        assert_eq!(top_back(&rows, 4, 2, true), 2);
        assert_eq!(top_back(&rows, 2, 2, true), 1);
        assert_eq!(top_back(&rows, 2, 2, false), 2);
        assert_eq!(top_back(&rows, 3, 0, true), 3);
        assert_eq!(max_top_for(&rows, 4), 2);
        assert_eq!(max_top_for(&[9], 4), 0);
        assert_eq!(max_top_for(&[], 4), 0);
    }

    /// Wrapped lines take several screen rows; a page counted in lines
    /// overflowed the screen and scrolled its first lines away.
    #[test]
    fn wrapped_lines_keep_the_first_page_on_screen() {
        let sc = ScratchCtx::new("less_wrap");
        let body: String = (1..=30)
            .map(|i| format!("L{i:02} {}\n", "x".repeat(60)))
            .collect();
        fs::write(sc.path("long.txt"), body.as_bytes()).unwrap();
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["long.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(40, 10),
        )
        .unwrap();
        let out = io.out();
        // 9 rows: L01-L04 take two rows each, L05 is cut to its first row.
        let (page, prompt) = out.rsplit_once('\n').unwrap();
        assert_eq!(prompt, "long.txt");
        let screen_rows: usize = page
            .split('\n')
            .map(|l| wrap_rows(l.as_bytes(), 40, usize::MAX).0)
            .sum();
        assert_eq!(screen_rows, 9, "{out:?}");
        assert!(out.starts_with("L01 "), "{out:?}");
        assert!(out.contains("\nL05 "), "{out:?}");
        assert!(!out.contains("L06"), "{out:?}");

        // `-F` counts rows too: three lines that wrap into 6 rows do not
        // fit a 5-row screen, so the pager stays.
        fs::write(
            sc.path("three.txt"),
            "x".repeat(70) + "\n" + &"y".repeat(70) + "\nz\n",
        )
        .unwrap();
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["-F", "three.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(40, 5),
        )
        .unwrap();
        assert!(io.out().ends_with("three.txt"), "{:?}", io.out());
    }

    /// Paging forward resumes at the first line not fully shown, and
    /// each redraw first erases the previous prompt.
    #[test]
    fn page_forward_over_wrapped_lines_clears_the_prompt() {
        let sc = ScratchCtx::new("less_wrap_page");
        let body: String = (1..=30)
            .map(|i| format!("L{i:02} {}\n", "x".repeat(60)))
            .collect();
        fs::write(sc.path("long.txt"), body.as_bytes()).unwrap();
        let mut io = MemIo::new(" q");
        less_with_console(
            &osv(&["long.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(40, 10),
        )
        .unwrap();
        let out = io.out();
        assert!(out.contains("long.txt\r\x1b[KL05 "), "{out:?}");
    }

    /// Piped input has no name; the prompt is GNU's bare ":" and
    /// "(END)" without a separating space.
    #[test]
    fn stdin_prompt_is_a_colon() {
        let sc = ScratchCtx::new("less_stdin_prompt");
        let body: String = (1..=30).map(|i| format!("line{i}\n")).collect();
        let mut io = MemIo::new(&(body + "q"));
        less_with_console(
            &[],
            &mut io.split(),
            &sc.ctx(),
            &StdioMeta::with_tty([false, true, false]),
            ConsoleSize::new(80, 6),
        )
        .unwrap();
        assert!(io.out().ends_with("line5\n:"), "{:?}", io.out());

        let mut io = MemIo::new("one\ntwo\nq");
        less_with_console(
            &[],
            &mut io.split(),
            &sc.ctx(),
            &StdioMeta::with_tty([false, true, false]),
            ConsoleSize::new(80, 6),
        )
        .unwrap();
        assert!(io.out().ends_with("\n(END)"), "{:?}", io.out());
    }

    #[test]
    fn wrap_rows_skips_escapes_and_follows_cursor_controls() {
        // Colors take no columns and a sequence is never cut apart.
        assert_eq!(wrap_rows(b"\x1b[31mabcd\x1b[0m", 4, usize::MAX), (1, 13));
        assert_eq!(wrap_rows(b"\x1b[31mabcde\x1b[0m", 4, 1), (2, 9));
        assert_eq!(wrap_rows(b"\x1b]0;title\x07ab", 4, usize::MAX), (1, 12));
        // CR returns to column 0, BS steps back (man-page overstrike).
        assert_eq!(wrap_rows(b"abcd\rX", 4, usize::MAX), (1, 6));
        assert_eq!(
            wrap_rows(b"a\x08ab\x08bc\x08cd\x08d", 4, usize::MAX),
            (1, 12)
        );
        // East Asian Wide symbols outside the CJK blocks count two.
        assert_eq!(wrap_rows("abc\u{2705}".as_bytes(), 4, usize::MAX), (2, 6));
    }

    /// Search context never takes the rows the matching line needs.
    #[test]
    fn search_context_leaves_room_for_a_tall_match() {
        // Lines: 3 rows, 8 rows (the match), then ten short lines.
        let mut rows = vec![3, 8];
        rows.extend([1; 10]);
        let max_top = max_top_for(&rows, 9);
        assert_eq!(top_for_match(&rows, 1, max_top, 9), 1);
        // A short match keeps its page/3 context.
        assert_eq!(top_for_match(&rows, 5, max_top, 9), 2);
    }

    /// A single line taller than the page still reaches EOF, so `-E`
    /// quits and the prompt shows (END).
    #[test]
    fn oversized_final_line_reaches_eof() {
        let sc = ScratchCtx::new("less_tall_eof");
        fs::write(sc.path("one.txt"), "y".repeat(41) + "\n").unwrap();
        let mut io = MemIo::new("");
        let rc = less_with_console(
            &osv(&["-E", "one.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(10, 5),
        )
        .unwrap();
        assert_eq!(rc, 0);
        assert!(io.out().ends_with("one.txt (END)"), "{:?}", io.out());
    }

    /// A colored line cut at the page bottom resets the rendition
    /// before the prompt.
    #[test]
    fn cut_colored_line_resets_rendition() {
        let sc = ScratchCtx::new("less_cut_color");
        let line = format!("\x1b[31m{}\x1b[0m\nnext\n", "x".repeat(50));
        fs::write(sc.path("c.txt"), line.as_bytes()).unwrap();
        let mut io = MemIo::new("q");
        less_with_console(
            &osv(&["c.txt"]),
            &mut io.split(),
            &sc.ctx(),
            &tty(),
            ConsoleSize::new(10, 5),
        )
        .unwrap();
        let out = io.out();
        assert!(out.contains("\x1b[0m\n"), "{out:?}");
        assert!(out.ends_with("c.txt"), "{out:?}");
    }
}
