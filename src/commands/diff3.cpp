// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for diff3 command.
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

auto constexpr DIFF3_OPTIONS = std::array{
    OPTION("-A", "--show-all", "output all changes, bracketing conflicts"),
    OPTION("-a", "--text", "treat all files as text"),
    OPTION("-e", "--ed",
           "output ed script incorporating changes from OLDFILE "
           "to YOURFILE into MYFILE"),
    OPTION("-E", "--show-overlap", "like -e, but bracket conflicts"),
    OPTION("-3", "--easy-only",
           "like -e, but incorporate only nonoverlapping changes"),
    OPTION("-x", "--overlap-only",
           "like -e, but incorporate only overlapping changes"),
    OPTION("-X", "", "like -x, but bracket conflicts"),
    OPTION("-i", "", "append 'w' and 'q' commands to ed scripts"),
    OPTION("-m", "--merge",
           "output actual merged file, according to -A if no "
           "other options are given"),
    OPTION("", "--diff-program", "use PROGRAM to compare files", STRING_TYPE),
    OPTION("", "--strip-trailing-cr",
           "strip trailing carriage return on input"),
    OPTION("-T", "--initial-tab", "make tabs line up by prepending a tab"),
    OPTION("-L", "--label",
           "use LABEL instead of file name (can be repeated up "
           "to three times)",
           STRING_TYPE),
    // [GNU] diff3 owns --help/-v/--version (argp): the rust2 body answers
    // `--version` with the GNU diffutils 3.10 banner byte-for-byte
    // (gnuhelp::diffutils_version, #2000 row 2), and the dispatcher's
    // own-help policy (same group as find/less) hands --help to the
    // handler. The declared --version entry keeps the core argv parser
    // from rejecting the token before the verb runs and drives the
    // abbreviation classification (`--ver`).
    OPTION("-v", "--version", "output version information and exit")};

REGISTER_COMMAND(diff3,
                 "diff3",
                 "diff3 [OPTION]... MYFILE OLDFILE YOURFILE",
                 "Compare three files line by line.\n",
                 "  diff3 -m mine.txt older.txt yours.txt    Merge with "
                 "conflict brackets\n"
                 "  diff3 -A mine older yours    ed script bracketing "
                 "conflicts\n"
                 "  diff3 mine older yours    Default change report",
                 "diff(1), sdiff(1), patch(1)",
                 "WinuxCmd",
                 "Copyright © 2026 WinuxCmd",
                 DIFF3_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("diff3", ctx.raw_args);
}
