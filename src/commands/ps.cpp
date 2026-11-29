// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for ps.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright ©  2026 WinuxCmd
#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr PS_OPTIONS = std::array{
    OPTION("-e", "", "select all processes (same as -A)"),
    OPTION("-A", "", "select all processes"),
    OPTION("-a", "",
           "select all processes except session leaders and not associated "
           "with a terminal"),
    OPTION("-f", "", "do full-format listing"),
    OPTION("-l", "", "long format"),
    OPTION("-u", "", "display user-oriented format"),
    OPTION("-p", "--pid", "select processes by process ID", STRING_TYPE),
    OPTION("-o", "--format", "select output fields", STRING_TYPE),
    OPTION("", "--user", "filter processes by user name", STRING_TYPE),
    OPTION("-x", "", "lift the BSD-style \"must have a tty\" restriction"),
    OPTION("-w", "", "wide output (do not truncate command lines)"),
    OPTION("", "--no-headers", "print no header line"),
    OPTION("-W", "--windows",
           "show Windows processes, including those outside the shell session"),
    OPTION("", "--sort", "sort by column (e.g., +pid, -rss)", STRING_TYPE),
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(ps, "ps", "ps [options]",
                 "Report a snapshot of the current processes.\n"
                 "Shows information about running processes on Windows.",
                 "  ps\n"
                 "  ps -W\n"
                 "  ps -ef\n"
                 "  ps aux\n"
                 "  ps | grep explorer",
                 "top(1), kill(1), pgrep(1)", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", PS_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/ps.rs, ps_cmd).
  return winux::rust2::run_command("ps", ctx.raw_args);
}
