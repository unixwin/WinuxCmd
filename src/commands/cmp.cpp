// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for cmp.
/// @Version: 0.2.0
/// @License: MIT

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr CMP_OPTIONS = std::array{
    OPTION("-b", "--print-bytes", "print differing bytes", BOOL_TYPE),
    OPTION("-c", "", "print differing bytes", BOOL_TYPE),
    OPTION("-i", "--ignore-initial", "skip specified number of initial bytes",
           STRING_TYPE),
    OPTION("-l", "--verbose", "output byte numbers of differing bytes",
           BOOL_TYPE),
    OPTION("-n", "--bytes", "compare specified number of bytes", STRING_TYPE),
    OPTION("-s", "--quiet", "silent mode", BOOL_TYPE),
    OPTION("", "--silent", "silent mode", BOOL_TYPE)};

REGISTER_COMMAND(
    cmp, "cmp", "cmp [OPTION]... FILE1 [FILE2 [SKIP1 [SKIP2]]]",
    "Compare two files byte by byte.\n"
    "\n"
    "Compare FILE1 with FILE2.\n"
    "If FILE1 or FILE2 is -, read standard input.\n"
    "\n"
    "Exit status is 0 if inputs are the same, 1 if different, 2 if trouble.\n"
    "\n"
    "FILE1 FILE2 may be followed by SKIP1 and SKIP2 for GNU-compatible\n"
    "initial byte skipping.",
    "  cmp file1 file2\n"
    "  cmp -l file1 file2\n"
    "  cmp -b file1 file2\n"
    "  cmp -n 100 file1 file2\n"
    "  cmp -s file1 file2 && echo 'files are equal'",
    "diff(1), comm(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", CMP_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("cmp", ctx.raw_args);
}
