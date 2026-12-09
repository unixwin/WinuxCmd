// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for less.
/// @Version: 0.2.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr LESS_OPTIONS = std::array{
    OPTION("-e", "--quit-at-eof", "quit after second EOF", BOOL_TYPE),
    OPTION("-E", "--QUIT-AT-EOF", "quit after first EOF", BOOL_TYPE),
    OPTION("-F", "--quit-if-one-screen",
           "quit if entire file fits on first screen", BOOL_TYPE),
    OPTION("-i", "--ignore-case",
           "ignore case in searches that do not contain uppercase", BOOL_TYPE),
    OPTION("-I", "--IGNORE-CASE", "ignore case in all searches", BOOL_TYPE),
    OPTION("-K", "--quit-on-intr", "exit less in response to Ctrl+C",
           BOOL_TYPE),
    OPTION("-n", "--line-numbers", "display line number at start of each line",
           BOOL_TYPE),
    OPTION("-N", "--LINE-NUMBERS", "display line number at start of each line",
           BOOL_TYPE),
    OPTION("-S", "--chop-long-lines", "chop long lines (do not wrap)",
           BOOL_TYPE),
    OPTION("-q", "--quiet", "accepted placeholder; terminal bell is not used",
           BOOL_TYPE),
    OPTION("-Q", "--QUIET", "accepted placeholder; terminal bell is not used",
           BOOL_TYPE),
    OPTION("-r", "--raw-control-chars",
           "accepted placeholder; control chars are passed through", BOOL_TYPE),
    OPTION("-R", "--RAW-CONTROL-CHARS",
           "accepted placeholder; ANSI SGR color sequences are passed through",
           BOOL_TYPE),
    OPTION("", "--no-init",
           "accepted placeholder; terminal init/deinit sequences are not used",
           BOOL_TYPE),
    OPTION("-z", "--window", "set scrolling window size", STRING_TYPE),
    OPTION("-NUM", "", "same as -z NUM", INT_TYPE),
    OPTION("", "--file-size", "display the size of the file in the prompt",
           BOOL_TYPE),
    OPTION("", "--follow-name", "follow the file by name in follow mode",
           BOOL_TYPE),
    OPTION("", "--incsearch", "incremental search", BOOL_TYPE),
    OPTION("", "--line-num-width", "set the width of the line number field",
           STRING_TYPE),
    OPTION("", "--mouse", "enable mouse support (wheel scrolling)", BOOL_TYPE),
    OPTION("", "--no-histdups",
           "do not keep duplicate entries in the search history", BOOL_TYPE),
    OPTION("", "--no-keypad",
           "accepted placeholder; no keypad init strings are sent", BOOL_TYPE),
    OPTION("", "--rscroll", "set the character used to mark chopped lines",
           STRING_TYPE),
    // [GNU] less owns --help and --version (the SUMMARY OF LESS COMMANDS
    // screen and the 710 version block the rust2 body embeds). The
    // dispatcher's own-help policy (#1997 R3b, same as find) hands both
    // tokens to the handler, so no extra --help row is declared here: the
    // virtual --help/--version entries already drive abbreviation
    // classification (`--hel`/`--ver`), and a real row would add a
    // command.less.option.help catalog key with no distinct meaning.
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(
    less, "less", "less [OPTION]... [FILE]...",
    "A pager for viewing files, similar to more but with more features.\n"
    "Allows backward movement in the file as well as forward movement.\n"
    "\n"
    "Interactive commands include SPACE/f, ENTER/j/e, k/y, b, d/u, g/G, "
    "NUMg, NUM%, /, ?, n, N, :n, :p, :f, =, Ctrl-G, r/R, F, and q.\n"
    "F waits for more data at end-of-file (follow mode); with\n"
    "--follow-name a replaced file is picked up by name.  --file-size\n"
    "adds byte counts to the prompt, --line-num-width sets the width\n"
    "of the -N number field, --rscroll picks the character shown at\n"
    "the edge of a chopped (-S) line, --mouse enables wheel scrolling,\n"
    "--incsearch reports the match line while a pattern is typed, and\n"
    "--no-histdups keeps the search history free of duplicates.",
    "  less file.txt\n"
    "  less -N file.txt          # Show line numbers\n"
    "  less -E file.txt          # Quit at end of file\n"
    "  less -F file.txt          # Quit if fits on one screen\n"
    "  less -K file.txt          # Quit on Ctrl+C",
    "more(1), most(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", LESS_OPTIONS) {
  // #2127: less is an interactive screen command — real console facts,
  // live output and raw keys, not the buffered streaming entry.
  return winux::rust2::run_command_pager("less", ctx.raw_args);
}
