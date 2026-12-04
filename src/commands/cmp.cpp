// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for cmp.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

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
    "Exit status is 0 if inputs are the same, 1 if different, 2 if trouble.",
    "  cmp file1 file2\n"
    "  cmp -l file1 file2",
    "diff(1), comm(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", CMP_OPTIONS) {
  // #1488 mechanical replacement: the semantics live in the rust2 library
  // (rust2/crates/winux-cmds/src/cmp.rs); the C++ side keeps only this
  // registration. stdin goes through the streaming ABI: GNU cmp reads fd 0
  // only for a "-" operand, and the host pull path switches stdin to binary
  // before the first read, so 0x1A is data and CRLF is not translated
  // (#1212: `cmp - FILE` compared an empty text-mode stdin and reported EOF).
  return winux::rust2::run_command_with_stdin_streaming("cmp", ctx.raw_args);
}
