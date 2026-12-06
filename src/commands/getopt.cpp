// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for getopt.
/// @Version: 0.3.0
/// @License: MIT

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr GETOPT_OPTIONS = std::array{
    OPTION("-o", "--options", "short option specification", STRING_TYPE),
    OPTION("-l", "--longoptions", "long options to be recognized", STRING_TYPE),
    OPTION("-n", "--name", "name used in diagnostics", STRING_TYPE),
    OPTION("-q", "--quiet", "disable error reporting by getopt"),
    OPTION("-Q", "--quiet-output", "no normal output"),
    OPTION("-s", "--shell", "set quoting conventions to those of <shell>",
           STRING_TYPE),
    OPTION("-T", "--test", "test for getopt(1) version"),
    OPTION("-u", "--unquoted", "do not quote the output"),
    OPTION("-a", "--alternative", "allow long options starting with single -"),
    OPTION("-h", "--help", "display this help and exit"),
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(getopt, "getopt", "getopt <optstring> <parameters>",
                 "Parse command options.\n"
                 "The enhanced getopt(1) normalizes its parameter list and "
                 "prints a shell-compatible argument list.\n"
                 "Supports short options, long options, required ':' "
                 "arguments, and optional '::' arguments.",
                 "  getopt ab:c -- -a -b value file\n"
                 "  getopt -o ab:c -l alpha -- -a -b value --alpha file",
                 "env(1), xargs(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd",
                 GETOPT_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/getopt.rs, getopt_cmd).
  return winux::rust2::run_command("getopt", ctx.raw_args);
}
