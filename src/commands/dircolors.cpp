// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for dircolors.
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

auto constexpr DIRCOLORS_OPTIONS = std::array{
    // [GNU]
    OPTION("-b", "--sh", "output Bourne shell code to set LS_COLORS"),
    // [GNU]
    OPTION("", "--bourne-shell", "output Bourne shell code to set LS_COLORS"),
    // [GNU]
    OPTION("-c", "--csh", "output C shell code to set LS_COLORS"),
    // [GNU]
    OPTION("", "--c-shell", "output C shell code to set LS_COLORS"),
    // [GNU]
    OPTION("-p", "--print-database", "output defaults"),
    // [GNU]
    OPTION("", "--print-ls-colors", "output fully escaped colors for display")};

REGISTER_COMMAND(
    dircolors, "dircolors", "dircolors [OPTION]... [FILE]",
    "Output commands to set the LS_COLORS environment variable.\n"
    "\n"
    "Determine format of output:\n"
    "  -b, --sh           output Bourne shell code to set LS_COLORS (default)\n"
    "  -c, --csh          output C shell code to set LS_COLORS\n"
    "  -p, --print-database  output defaults\n"
    "      --print-ls-colors  output fully escaped colors for display\n"
    "\n"
    "If FILE is specified, read it to determine which colors to use for which\n"
    "file types and extensions.  Otherwise, a precompiled database is used.\n"
    "\n"
    "Note: On Windows, dircolors outputs color codes compatible with ls "
    "--color.",
    "  dircolors         output Bourne shell code (default)\n"
    "  dircolors -c      output C shell code\n"
    "  dircolors -p      print default color database\n"
    "  eval \"$(dircolors)\"  set LS_COLORS in current shell",
    "ls(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", DIRCOLORS_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("dircolors", ctx.raw_args);
}
