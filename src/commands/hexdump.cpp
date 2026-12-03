// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for hexdump.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr HEXDUMP_OPTIONS = std::array{
    // [GNU]
    OPTION("-b", "", "one-byte octal display"),
    // [GNU]
    OPTION("-c", "", "one-byte character display"),
    // [GNU]
    OPTION("-C", "", "canonical hex+ASCII display"),
    // [GNU]
    OPTION("-d", "", "two-byte decimal display"),
    // [GNU]
    OPTION("-o", "", "two-byte octal display"),
    // [GNU]
    OPTION("-x", "", "two-byte hex display"),
    // [GNU]
    OPTION("-e", "", "format string", STRING_TYPE),
    // [GNU]
    OPTION("-f", "", "format file", STRING_TYPE),
    // [GNU]
    OPTION("-n", "", "interpret only LENGTH bytes of input", STRING_TYPE),
    // [GNU]
    OPTION("-s", "", "skip offset bytes from the beginning", STRING_TYPE),
    // [GNU]
    OPTION("-v", "", "display all input, no squeeze"),
    // [GNU] -L, --color: interpret color formatting specifiers
    OPTION("-L", "--color", "interpret color formatting specifiers"),
    // [GNU] -V: version shorthand (probed: `hexdump -V`).
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(
    hexdump, "hexdump", "hexdump [OPTION]... [FILE]...",
    "Display file contents in hexadecimal, decimal, octal, or ascii.\n"
    "\n"
    "The hexdump utility is a filter which displays the specified files,\n"
    "or standard input, in a user-specified format.\n"
    "\n"
    "Mandatory arguments to long options are mandatory for short options too.\n"
    "\n"
    "  -b               one-byte octal display\n"
    "  -c               one-byte character display\n"
    "  -C               canonical hex+ASCII display\n"
    "  -d               two-byte decimal display\n"
    "  -e FORMAT        format string\n"
    "  -f FORMAT_FILE   format file\n"
    "  -n LENGTH        interpret only LENGTH bytes of input\n"
    "  -o               two-byte octal display\n"
    "  -s OFFSET        skip OFFSET bytes from the beginning\n"
    "  -v               display all input, no squeeze\n"
    "  -x               two-byte hex display",
    "  hexdump -C file.bin     canonical hex+ASCII display\n"
    "  hexdump -x file.bin     two-byte hex display\n"
    "  hexdump -c file.bin     one-byte character display\n"
    "  hexdump -n 16 file.bin  display first 16 bytes\n"
    "  hexdump -s 64 file.bin  skip first 64 bytes",
    "od(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", HEXDUMP_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("hexdump", ctx.raw_args);
}
