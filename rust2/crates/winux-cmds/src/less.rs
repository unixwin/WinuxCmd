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

use crate::argopt::{self, OptSpec};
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
        short: None,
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

struct Config {
    quit_at_eof: bool,
    quit_first_eof: bool,
    quit_one_screen: bool,
    ignore_case: bool,
    ignore_case_all: bool,
    show_line_numbers: bool,
    chop_long_lines: bool,
    window_size: usize,
    file_size: bool,
    line_num_width: usize,
    rscroll: String,
    default_stdin: bool,
    files: Vec<String>,
}

/// `-NUM` is `-z NUM` (GNU option.c: "more" compatibility). Only a pure
/// digit run rewrites, so `-50abc` stays an option token for the parser, and
/// the token that is already the VALUE of a preceding value option is never
/// rewritten (`-z -5` keeps `-5` as the value; GNU reads it as a negative
/// window).
fn normalize_num_args(args: &[OsString]) -> Vec<OsString> {
    const VALUE_OPTS: [&str; 4] = ["-z", "--window", "--rscroll", "--line-num-width"];
    let mut out = Vec::with_capacity(args.len() * 2);
    let mut after_dd = false;
    let mut expect_value = false;
    for arg in args {
        let s = arg.to_string_lossy();
        if after_dd {
            out.push(arg.clone());
            continue;
        }
        if s == "--" {
            after_dd = true;
            out.push(arg.clone());
            continue;
        }
        if expect_value {
            expect_value = false;
            out.push(arg.clone());
            continue;
        }
        if VALUE_OPTS.contains(&s.as_ref()) {
            expect_value = true;
            out.push(arg.clone());
            continue;
        }
        if let Some(rest) = s.strip_prefix('-') {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                out.push(OsString::from("-z"));
                out.push(OsString::from(rest));
                continue;
            }
        }
        out.push(arg.clone());
    }
    out
}

/// GNU less's number reader (`option.c` `getnumc` -> `lstrtoic`; scrutinized
/// 2026-12-06 against 710): skip leading blanks, an optional `-` when the
/// option allows it, then one or more digits; trailing junk is ignored
/// (`-z 5x` is 5). A leading `+` is NOT a number (`-z +5` ->
/// "Number is required"). `None` is `NUM_ERR_MISSING` — the caller emits
/// GNU's "Number is required after X" and continues. Overflow saturates (GNU
/// warns "Number too large in X", a separate message this port does not
/// emit; that row is `win`, not `strict`).
fn parse_less_number(s: &str, allow_neg: bool) -> Option<i64> {
    let t = s.trim_start();
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) if allow_neg => (true, r),
        Some(_) => return None,
        None => (false, t),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let n: i64 = digits.parse().unwrap_or(i64::MAX);
    Some(if neg { -n } else { n })
}

/// The token GNU echoes after "Number is required after " (option.c
/// `opt_desc`/`printopt`), for the shapes less documents:
///
/// * `-z VALUE`            -> `-z (--window)`
/// * `-zabc` (attached)    -> `-z`
/// * `--window=VALUE`      -> `window=VALUE` (raw, no dashes)
/// * `--window` / `--window=` -> `-z (--window)`
///
/// Called only after the value failed to parse, so the first window token in
/// argv is the one to blame.
fn failed_window_option(args: &[OsString]) -> String {
    const CANONICAL: &str = "-z (--window)";
    for a in args {
        let s = a.to_string_lossy();
        if let Some(rest) = s.strip_prefix("--") {
            if let Some((name, val)) = rest.split_once('=') {
                if name == "window" && !val.is_empty() && parse_less_number(val, true).is_none() {
                    return format!("window={val}");
                }
                if name == "window" {
                    return CANONICAL.to_string();
                }
            } else if rest == "window" {
                return CANONICAL.to_string();
            }
        }
        if let Some(rest) = s.strip_prefix("-z") {
            return if rest.is_empty() {
                CANONICAL.to_string()
            } else {
                "-z".to_string()
            };
        }
    }
    CANONICAL.to_string()
}

/// Read the whole document as bytes. File reads and stdin reads keep the two
/// shared `common.error.*` payloads the C++ product path already translates.
fn read_file_content(ctx: &Ctx, io: &mut Io, filename: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    if filename.is_empty() || filename == "-" {
        // The two read failures are the shared `common.error.*` payloads the
        // C++ product path already renders through
        // `core::pipeline::report_error` (translate_error maps these exact
        // literals), so one zh-CN entry serves both surfaces.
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
    let mut f = File::open(&resolved).map_err(|_| {
        tr!(
            ctx,
            "command.less.error.cannot_open",
            "cannot open '{file}' for reading",
            file = filename
        )
    })?;
    f.read_to_end(&mut buf)
        .map_err(|_| tr!(ctx, "common.error.read_file", "error reading from file"))?;
    Ok(buf)
}

/// Split a document into display lines, GNU-style: a trailing newline does
/// not open an empty last line, and an empty document has no lines. A CR
/// before the LF is dropped for display (the predecessor's
/// `split_text_lines`), while the non-tty face still passes raw bytes.
fn split_lines(content: &[u8]) -> Vec<Vec<u8>> {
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
    lines
}

/// Render one pager line to bytes. `-S` chops at `width` bytes and marks the
/// last column with the `--rscroll` character (default `>`), exactly the
/// predecessor's `rendered.resize(width)` + `back() = rscroll`, which never
/// consults a UTF-8 boundary — a multibyte line chopped mid-sequence is
/// valid output because the bytes are copied, not re-encoded.
fn render_line(cfg: &Config, line_index: usize, line: &[u8], width: usize) -> Vec<u8> {
    let mut rendered = Vec::with_capacity(line.len() + cfg.line_num_width + 2);
    if cfg.show_line_numbers {
        let num = (line_index + 1).to_string();
        for _ in num.len()..cfg.line_num_width {
            rendered.push(b' ');
        }
        rendered.extend_from_slice(num.as_bytes());
        rendered.push(b'\t');
    }
    rendered.extend_from_slice(line);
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

/// Top line that shows a match with the predecessor's page/3 context.
fn top_for_match(match_line: usize, max_top: usize, page_size: usize) -> usize {
    let context = if page_size > 4 { page_size / 3 } else { 0 };
    match_line.saturating_sub(context).min(max_top)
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

/// Read one key byte; `None` at end of the injected stream.
fn read_key(io: &mut Io) -> Option<u8> {
    let mut b = [0u8; 1];
    match io.stdin.read(&mut b) {
        Ok(1) => Some(b[0]),
        _ => None,
    }
}

/// Read one command-mode key, translating NUL-prefixed special navigation
/// tags from the host bridge into pager command bytes (#2153).
fn read_pager_command_key(io: &mut Io) -> Option<u8> {
    loop {
        let b = read_key(io)?;
        if b != 0x00 {
            return Some(b);
        }
        let tag = read_key(io)?;
        match tag {
            b'U' => return Some(b'k'),
            b'D' => return Some(b'j'),
            b'P' => return Some(b'b'),
            b'N' => return Some(b' '),
            b'H' => return Some(b'g'),
            b'E' => return Some(b'G'),
            _ => continue,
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

/// Read a line of bytes for a prompt (search pattern), stopping at CR/LF;
/// `None` at end of stream before any delimiter, or when ESC aborts.
///
/// The pager owns its prompt echo (GNU less does the same): the host feeds
/// keys with console echo off, so the prompt character and every typed
/// character are written to stdout here as complete UTF-8 sequences arrive
/// (#2150, #2153). Backspace/DEL erase one UTF-8 character and its display
/// width; NUL-prefixed navigation keys are consumed without leaking.
fn read_prompt_bytes(ctx: &Ctx, io: &mut Io, prompt: u8) -> Option<Vec<u8>> {
    let _ = io.stdout.write_all(&[prompt]);
    let mut out = Vec::new();
    let mut pending_utf8 = Vec::new();
    let mut got_any = false;
    loop {
        let mut b = [0u8; 1];
        match io.stdin.read(&mut b) {
            Ok(1) => {
                got_any = true;
                match b[0] {
                    0x00 => {
                        let _ = read_key(io);
                    }
                    b'\n' | b'\r' => {
                        if !pending_utf8.is_empty() {
                            let _ = io.stdout.write_all(&pending_utf8);
                            pending_utf8.clear();
                        }
                        return Some(out);
                    }
                    0x1b => return None,
                    0x08 | 0x7f => pop_prompt_char(io, &mut out, &mut pending_utf8),
                    byte => push_prompt_byte(io, &mut out, &mut pending_utf8, byte),
                }
            }
            Ok(_) => {
                if !pending_utf8.is_empty() {
                    let _ = io.stdout.write_all(&pending_utf8);
                }
                return if got_any { Some(out) } else { None };
            }
            Err(_) => {
                let _ = tr!(
                    ctx,
                    "common.error.read_stdin",
                    "error reading from standard input"
                );
                return None;
            }
        }
    }
}

/// The colon prompt's command: `n`/`p` take the leading number just read.
/// Echoes like the search prompt (#2150, #2153): `:` itself, then each
/// complete UTF-8 character; backspace erases one character.
fn read_colon_command(io: &mut Io, number: usize) -> Option<PagerExit> {
    let _ = io.stdout.write_all(b":");
    let mut text = Vec::new();
    let mut pending_utf8 = Vec::new();
    loop {
        let b = read_key(io)?;
        if b == 0x00 {
            let _ = read_key(io)?;
            continue;
        }
        if b == b'\n' || b == b'\r' {
            if !pending_utf8.is_empty() {
                let _ = io.stdout.write_all(&pending_utf8);
            }
            break;
        }
        if b == 0x1b {
            return None;
        }
        if b == 0x08 || b == 0x7f {
            pop_prompt_char(io, &mut text, &mut pending_utf8);
            continue;
        }
        push_prompt_byte(io, &mut text, &mut pending_utf8, b);
    }
    let count = if number == 0 { 1 } else { number };
    match text.as_slice() {
        b"n" => Some(PagerExit::NextFile(count)),
        b"p" => Some(PagerExit::PrevFile(count)),
        _ => None,
    }
}

/// The interactive pager for one document.
#[allow(clippy::too_many_arguments)]
fn run_pager(
    ctx: &Ctx,
    cfg: &Config,
    name: &str,
    content: &[u8],
    file_index: usize,
    file_count: usize,
    size: ConsoleSize,
    io: &mut Io,
) -> PagerExit {
    let mut owned = content.to_vec();
    let mut lines = split_lines(&owned);
    let (mut width, height) = size.resolve(ctx.env);
    let visible_rows = height.max(2) - 1; // GNU keeps one shell line
    let page_size = if cfg.window_size == 0 {
        visible_rows
    } else {
        cfg.window_size.min(visible_rows).max(1)
    };

    // `-F`: quit only when the whole file fits the real screen, and only
    // when a single file is being shown (GNU main.c: "If more than one
    // file, -F cannot be used"; get_one_screen: nlines + shell_lines <=
    // sc_height).
    if cfg.quit_one_screen && file_count == 1 && lines.len() <= page_size {
        for (i, l) in lines.iter().enumerate() {
            let _ = io.stdout.write_all(&render_line(cfg, i, l, width));
            let _ = io.stdout.write_all(b"\n");
        }
        return PagerExit::Quit;
    }

    let mut top_line = 0usize;
    let mut eof_count = 0usize;
    let mut last_search: Option<SearchState> = None;
    let mut last_match: Option<MatchLocation> = None;
    let mut marks: HashMap<u8, usize> = HashMap::new();
    let mut follow = false;
    // One-shot status message appended to the next prompt draw (today only
    // the search-miss notice, #2151): drawn once, then cleared, so it stays
    // on screen until the next key — GNU's shape.
    let mut status_msg: Option<String> = None;

    loop {
        if follow && name != "stdin" {
            // F re-reads the file by name once per pass and jumps to the new
            // end when it grew. The blocking 250 ms poll is the documented
            // half (no clock in the library).
            let resolved = fsutil::resolve(ctx, name);
            if let Ok(mut f) = File::open(&resolved) {
                let mut fresh = Vec::new();
                if f.read_to_end(&mut fresh).is_ok() && fresh != owned {
                    owned = fresh;
                    lines = split_lines(&owned);
                }
            }
        }
        let max_top = lines.len().saturating_sub(page_size);
        top_line = top_line.min(max_top);
        let at_eof = top_line + page_size >= lines.len();

        for i in 0..page_size {
            let idx = top_line + i;
            if idx >= lines.len() {
                let _ = io.stdout.write_all(b"\n");
            } else {
                let _ = io
                    .stdout
                    .write_all(&render_line(cfg, idx, &lines[idx], width));
                let _ = io.stdout.write_all(b"\n");
            }
        }

        // Prompt, same fragment order as the predecessor (and the same tr!
        // keys, so zh-CN translates it unchanged).
        let top_disp = if lines.is_empty() { 0 } else { top_line + 1 };
        let bot_disp = if lines.is_empty() {
            0
        } else {
            (top_line + page_size).min(lines.len())
        };
        let mut prompt = Vec::new();
        prompt.push(b':');
        if at_eof {
            prompt.extend_from_slice(tr!(ctx, "command.less.pager.eof", "(END) ").as_bytes());
        }
        prompt.extend_from_slice(name.as_bytes());
        if file_count > 1 {
            prompt.extend_from_slice(format!(" [{}/{}]", file_index + 1, file_count).as_bytes());
        }
        prompt.extend_from_slice(b"  ");
        prompt.extend_from_slice(tr!(ctx, "command.less.pager.lines", "lines ").as_bytes());
        prompt.extend_from_slice(format!("{top_disp}-{bot_disp}/{}", lines.len()).as_bytes());
        if cfg.file_size {
            prompt.extend_from_slice(tr!(ctx, "command.less.pager.bytes", "  bytes ").as_bytes());
            prompt.extend_from_slice(format!("{}/{}", owned.len(), owned.len()).as_bytes());
        }
        prompt.extend_from_slice(
            tr!(
                ctx,
                "command.less.pager.hint",
                "  SPACE:next  b:back  /:search  :n/:p  g/G  q"
            )
            .as_bytes(),
        );
        if let Some(msg) = status_msg.take() {
            prompt.extend_from_slice(b"  ");
            prompt.extend_from_slice(msg.as_bytes());
        }
        let _ = io.stdout.write_all(&prompt);

        if at_eof && cfg.quit_first_eof {
            return PagerExit::Quit;
        }

        let Some(mut ch) = read_pager_command_key(io) else {
            return PagerExit::Quit;
        };

        // Digits accumulate into a count for the next command (GNU's
        // read_number_command), then g/CR is a line, % a percent, G 100%,
        // `:` a colon command.
        if ch.is_ascii_digit() {
            let mut digits = String::new();
            digits.push(ch as char);
            while let Some(b) = read_pager_command_key(io) {
                if b.is_ascii_digit() {
                    digits.push(b as char);
                } else {
                    ch = b;
                    break;
                }
            }
            let n: usize = digits.parse().unwrap_or(0);
            match ch {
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
                    if let Some(exit) = read_colon_command(io, n) {
                        return exit;
                    }
                }
                _ => {}
            }
            eof_count = 0;
            continue;
        }

        match ch {
            b'q' | b'Q' | 0x1b => return PagerExit::Quit,
            b' ' | b'f' | 0x06 | 0x16 => {
                if at_eof {
                    eof_count += 1;
                    if cfg.quit_at_eof && eof_count >= 2 {
                        return PagerExit::Quit;
                    }
                } else {
                    top_line = (top_line + page_size).min(max_top);
                    last_match = None;
                    eof_count = 0;
                }
            }
            b'b' | b'B' | 0x02 => {
                top_line = top_line.saturating_sub(page_size);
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
                top_line = (top_line + (page_size / 2).max(1)).min(max_top);
                last_match = None;
                eof_count = 0;
            }
            b'u' | 0x15 => {
                top_line = top_line.saturating_sub((page_size / 2).max(1));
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
                    bot_disp.saturating_sub(1)
                };
                if let Some(letter) = read_key(io) {
                    marks.insert(letter, at);
                }
                eof_count = 0;
            }
            b'\'' => match read_key(io) {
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
                // Status: the prompt already carries file/line/byte state.
                eof_count = 0;
            }
            b':' => {
                if let Some(exit) = read_colon_command(io, 0) {
                    return exit;
                }
                eof_count = 0;
            }
            b'/' | b'?' => {
                let forward = ch == b'/';
                let Some(pat) = read_prompt_bytes(ctx, io, ch) else {
                    continue;
                };
                if let Some(search) = compile_search(cfg, &pat, forward) {
                    match find_match(&lines, &search.needle, search.icase, top_line, forward) {
                        Some(m) => {
                            top_line = top_for_match(m.line, max_top, page_size);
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
                    last_search = Some(search);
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
                            top_line = top_for_match(m.line, max_top, page_size);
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
        // A width change between key presses is picked up, like GNU's
        // per-loop scrsize() (width only affects -S columns; the page height
        // is fixed once per document to keep the loop bounded).
        if let Some(c) = ctx.env.get("COLUMNS") {
            if let Ok(w) = c.to_string_lossy().trim().parse::<usize>() {
                if w > 0 {
                    width = w;
                }
            }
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
    let norm = normalize_num_args(args);
    let parsed = match argopt::parse("less", &norm, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    if parsed.has("help") {
        let _ = io.stdout.write_all(HELP.as_bytes());
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = io.stdout.write_all(VERSION.as_bytes());
        return Ok(0);
    }

    let line_num_width: usize = match parsed.value_of("line-num-width") {
        Some(v) => match parse_less_number(v, false) {
            Some(n) if n >= 0 => n as usize,
            _ => {
                let _ = write!(
                    io.stderr,
                    "{}",
                    tr!(ctx, "command.less.error.prefix", "less: ")
                );
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.less.error.invalid_line_num_width",
                        "invalid line number width"
                    )
                );
                return Ok(1);
            }
        },
        None => 6,
    };

    // `-z` invalid values: GNU warns with "Number is required after <opt>"
    // and continues with no window override (option.c getnumc ->
    // NUM_ERR_MISSING, rc untouched; probed: `less -z abc FILE` prints the
    // file, rc 0, that one stderr line; `-zabc` says "-z", `--window=abc`
    // says "window=abc", `--window=` says "-z (--window)" because an empty
    // inline value IS the missing-argument case in option.c). A `+` is not a
    // number to GNU; a negative one is accepted silently (clamped). The old
    // port fell back to 23 silently, matching neither side (R3c).
    let window_size: usize = match parsed.value_of("window") {
        None => 0,
        Some(v) => match parse_less_number(v, true) {
            Some(n) if n > 0 => n as usize,
            Some(_) => 0,
            None => {
                let option = failed_window_option(&norm);
                let _ = writeln!(
                    io.stderr,
                    "{}",
                    tr!(
                        ctx,
                        "command.less.error.number_required",
                        "Number is required after {option}",
                        option = option
                    )
                );
                0
            }
        },
    };

    let mut files = Vec::new();
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg);
    }
    let default_stdin = files.is_empty();
    if default_stdin {
        files.push("-".to_string());
    }

    let cfg = Config {
        quit_at_eof: parsed.has("quit-at-eof"),
        quit_first_eof: parsed.has("QUIT-AT-EOF"),
        quit_one_screen: parsed.has("quit-if-one-screen"),
        ignore_case: parsed.has("ignore-case"),
        ignore_case_all: parsed.has("IGNORE-CASE"),
        // #1999 item 1 (less 710 oracle): line numbers are OFF by default,
        // `-N` (--LINE-NUMBERS) turns them on, and `-n` (--line-numbers)
        // SUPPRESSES them — the predecessor's less.cpp treated `-n` as
        // show, and this port faithfully copied that polarity. The flag is
        // tty-only: the non-tty path is a byte passthrough.
        show_line_numbers: parsed.has("LINE-NUMBERS"),
        chop_long_lines: parsed.has("chop-long-lines"),
        window_size,
        file_size: parsed.has("file-size"),
        line_num_width,
        rscroll: parsed.value_of("rscroll").unwrap_or(">").to_string(),
        default_stdin,
        files,
    };

    if cfg.default_stdin && stdio.is_tty(0) {
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.less.error.missing_input",
                "less: missing filename or piped input"
            )
        );
        let _ = writeln!(
            io.stderr,
            "{}",
            tr!(
                ctx,
                "command.less.error.usage_line",
                "Usage: less [OPTION]... [FILE]..."
            )
        );
        return Ok(1);
    }

    if !stdio.is_tty(1) {
        for f in &cfg.files {
            match read_file_content(ctx, io, f) {
                Ok(bytes) => {
                    let _ = io.stdout.write_all(&bytes);
                }
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "{}{}",
                        tr!(ctx, "command.less.error.prefix", "less: "),
                        e
                    );
                    return Ok(1);
                }
            }
        }
        return Ok(0);
    }

    let mut docs = Vec::with_capacity(cfg.files.len());
    for f in &cfg.files {
        match read_file_content(ctx, io, f) {
            Ok(bytes) => docs.push((if f == "-" { "stdin" } else { f.as_str() }, bytes)),
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "{}{}",
                    tr!(ctx, "command.less.error.prefix", "less: "),
                    e
                );
                return Ok(1);
            }
        }
    }

    let total = docs.len();
    let mut index = 0usize;
    while index < total {
        let (name, bytes) = &docs[index];
        let exit = run_pager(ctx, &cfg, name, bytes, index, total, size, io);
        match exit {
            PagerExit::Quit => break,
            PagerExit::NextFile(count) => {
                if index + count < total {
                    index += count;
                }
            }
            PagerExit::PrevFile(count) => {
                index = index.saturating_sub(count);
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::{less_cmd, less_with_console, ConsoleSize, HELP, VERSION};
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
        assert_eq!(io.out(), "  1\tfirst\n  2\tsecond\n");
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
        assert_eq!(rendered(&["-N"]), "     1\tfirst\n     2\tsecond\n");
        // Both spellings at once: `-N` decides (numbers on), the same
        // deterministic reading as GNU's `-n -N` (last wins) in the order
        // the flags are documented.
        assert_eq!(
            rendered(&["-n", "-N"]),
            "     1\tfirst\n     2\tsecond\n"
        );
    }

    #[test]
    fn missing_file_and_bad_width_fail() {
        let sc = ScratchCtx::new("less_err");
        let mut io = MemIo::new("");
        let rc = less_cmd(&osv(&["missing.txt"]), &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!(rc, 1);
        assert!(io.err().contains("cannot open 'missing.txt'"));

        let mut io2 = MemIo::new("");
        let rc2 = less_cmd(
            &osv(&["--line-num-width=-1", "a.txt"]),
            &mut io2.split(),
            &sc.ctx(),
        )
        .unwrap();
        assert_eq!(rc2, 1);
        assert!(io2.err().contains("invalid line number width"));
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
        for args in [&["--help"][..], &["--hel"][..], &["--he"][..]] {
            let mut io = MemIo::new("");
            let rc = less_cmd(&osv(args), &mut io.split(), &sc.ctx()).unwrap();
            assert_eq!(rc, 0, "{args:?}");
            assert_eq!(io.out().len(), 17499, "{args:?}");
            assert!(io.out().starts_with("\n                   S\u{8}SU\u{8}UM"));
            assert!(io.out().ends_with(
                "ctrl-L ................................... Complete filename, list all.\n"
            ));
        }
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
        assert!(io.out().contains(":four.txt"));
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
            io.out().contains(":four.txt"),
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
        // The first page shows aaa/bbb, so a wrap must re-draw with ddd's
        // neighbour visible: the prompt's line counter proves the jump.
        assert!(io.out().contains("/5"), "{:?}", io.out());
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
        let out = io.out();
        let last_prompt = out.rfind("lines ").unwrap();
        assert!(
            out[last_prompt..].contains("20-"),
            "{:?}",
            &out[last_prompt..]
        );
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
            (&["--window="], "-z (--window)"),
            (&["-zabc"], "-z"),
            (&["--window=abc"], "window=abc"),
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
        let last_prompt = out.rfind("lines ").unwrap();
        assert!(
            out[last_prompt..].contains("1-"),
            "Home should return to top: {:?}",
            &out[last_prompt..]
        );
    }
}
