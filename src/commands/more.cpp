// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for more.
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

auto constexpr MORE_OPTIONS = std::array{
    OPTION("-d", "--silent", "display help instead of ring bell", BOOL_TYPE),
    OPTION("-f", "--logical", "count logical lines, not screen lines",
           BOOL_TYPE),
    OPTION("-l", "--no-pause", "suppress pause after form feeds", BOOL_TYPE),
    OPTION("-c", "--print-over", "clear line ends before each page", BOOL_TYPE),
    OPTION("-p", "--clean-print",
           "do not scroll, clean screen and display text", BOOL_TYPE),
    OPTION("-e", "--exit-on-eof", "exit on end-of-file", BOOL_TYPE),
    OPTION("-s", "--squeeze", "squeeze multiple blank lines", BOOL_TYPE),
    OPTION("-u", "--plain",
           "accepted placeholder; underlining and bold are already plain",
           BOOL_TYPE),
    OPTION("-n", "--lines", "number of lines per screenful", INT_TYPE),
    OPTION("-NUM", "", "same as -n NUM", INT_TYPE),
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(
    more, "more", "more [OPTION]... [FILE]...",
    "Display the contents of a file, one screenful at a time.\n"
    "\n"
    "The more command is a filter for paging through text one screen at a "
    "time.\n"
    "\n"
    "Start modifiers:\n"
    "  +NUM       display file beginning from line number\n"
    "  +/PATTERN  display file beginning from pattern match\n"
    "\n"
    "Interactive commands:\n"
    "  SPACE/z     display next screenful; z also sets screen size\n"
    "  ENTER       display next line\n"
    "  d/s/f/b     scroll, skip lines, skip screens, or go back\n"
    "  / and n     search and repeat search\n"
    "  :n/:p/:f    next file, previous file, or file status\n"
    "  .           repeat previous command\n"
    "  h or ?      show interactive help\n"
    "  q           quit\n"
    "\n"
    "Note: On Windows, more uses the console for interactive paging.",
    "  more file.txt         display file one page at a time\n"
    "  more -s file.txt      squeeze blank lines\n"
    "  more -n 40 file.txt   use 40 lines per page\n"
    "  cat file | more       page through piped input",
    "less(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", MORE_OPTIONS) {
  // #2127: more is an interactive screen command — see less.cpp.
  return winux::rust2::run_command_pager("more", ctx.raw_args);
}
