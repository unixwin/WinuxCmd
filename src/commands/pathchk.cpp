// SPDX-License-Identifier: MIT
/// @Description: Thin rust2_bridge wrapper for pathchk.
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

auto constexpr PATHCHK_OPTIONS = std::array{
    // [GNU] -p: check for most POSIX systems (no long form in GNU)
    OPTION("-p", "", "check for most POSIX systems"),
    // [GNU] -P: check for empty names and leading dash (no long form in GNU)
    OPTION("-P", "", "check for empty names and leading dash"),
    // [GNU] --portability: equivalent to -p -P combined (no short form in GNU)
    OPTION("", "--portability",
           "check for all POSIX systems (equivalent to -p -P)")};

REGISTER_COMMAND(
    pathchk,
    /* cmd_name */ "pathchk",
    /* cmd_synopsis */ "pathchk [OPTION] NAME...",
    /* cmd_desc */
    "Check whether file names are valid or portable.\n"
    "Check that each file name is valid for the current filesystem,\n"
    "and optionally check for POSIX portability.",
    /* examples */
    "  pathchk myfile.txt\n"
    "  pathchk -p /tmp/test\n"
    "  pathchk -P -p filename",
    /* see_also */ "ln, mkdir",
    /* author */ "WinuxCmd",
    /* copyright */ "Copyright © 2026 WinuxCmd",
    /* options */ PATHCHK_OPTIONS) {
  return winux::rust2::run_command("pathchk", ctx.raw_args);
}
