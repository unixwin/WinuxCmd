// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for sdiff command.
/// @Version: 0.3.0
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

auto constexpr SDIFF_OPTIONS = std::array{
    OPTION("-o", "--output", "operate interactively, sending output to FILE",
           STRING_TYPE),
    OPTION("-i", "--ignore-case",
           "consider upper- and lower-case to be the same"),
    OPTION("-E", "--ignore-tab-expansion",
           "ignore changes due to tab expansion"),
    OPTION("-Z", "--ignore-trailing-space", "ignore white space at line end"),
    OPTION("-b", "--ignore-space-change",
           "ignore changes in the amount of white space"),
    OPTION("-W", "--ignore-all-space", "ignore all white space"),
    OPTION("-B", "--ignore-blank-lines",
           "ignore changes whose lines are all blank"),
    OPTION("-I", "--ignore-matching-lines",
           "ignore changes all whose lines match RE", STRING_TYPE),
    OPTION("", "--strip-trailing-cr",
           "strip trailing carriage return on input"),
    OPTION("-a", "--text", "treat all files as text"),
    OPTION("-w", "--width", "output at most NUM (default 130) print columns",
           INT_TYPE),
    OPTION("-l", "--left-column",
           "output only the left column of common lines"),
    OPTION("-s", "--suppress-common-lines", "do not output common lines"),
    OPTION("-t", "--expand-tabs", "expand tabs to spaces in output"),
    OPTION("", "--tabsize", "tab stops at every NUM (default 8) print columns",
           INT_TYPE),
    OPTION("-d", "--minimal", "try hard to find a smaller set of changes"),
    OPTION("-H", "--speed-large-files",
           "assume large files, many scattered small changes"),
    OPTION("", "--diff-program", "use PROGRAM to compare files", STRING_TYPE)};

// #1488 / #2001: the rust2 body owns sdiff's whole argument language
// (command_context.cppm hands every token through) and runs diff -y the
// way GNU sdiff does; this table only feeds man pages and completion.
REGISTER_COMMAND(
    sdiff,
    "sdiff",
    "sdiff [OPTION]... FILE1 FILE2",
    "Side-by-side merge of differences between FILE1 and FILE2.\n",
    "  sdiff -w 80 file1.txt file2.txt    Two columns, 80 print columns\n"
    "  sdiff -o merged.txt l.txt r.txt    Write auto-merged file\n"
    "  sdiff -s l.txt r.txt               Skip common lines",
    "diff(1), diff3(1), cmp(1), patch(1)",
    "Thomas Lord",
    "Copyright © 2026 WinuxCmd",
    SDIFF_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("sdiff", ctx.raw_args);
}
