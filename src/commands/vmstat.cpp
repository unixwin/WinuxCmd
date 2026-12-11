// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for vmstat.
/// @Version: 0.2.0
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

auto constexpr VMSTAT_OPTIONS = std::array{
    OPTION("-a", "--active", "show active and inactive memory"),
    OPTION("-d", "--disk", "display disk statistics"),
    OPTION("-D", "--disk-sum", "display disk summary"),
    OPTION("-f", "--forks", "display the number of forks since boot"),
    OPTION("-m", "--slabs", "display slabinfo"),
    OPTION("-n", "--one-header", "do not redisplay the header"),
    OPTION("-p", "--partition", "display partition statistics", STRING_TYPE),
    OPTION("-s", "--stats", "display event counter statistics"),
    OPTION("-S", "--unit", "define display unit (b, k, K, m or M)",
           STRING_TYPE),
    OPTION("-t", "--timestamp", "show timestamp"),
    OPTION("-w", "--wide", "use wide output"),
    OPTION("-y", "--no-first", "skips first line of output"),
    // [GNU] -V: version shorthand (probed: `vmstat -V`).
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(vmstat, "vmstat", "vmstat [OPTION]... [delay [count]]",
                 "Report virtual memory statistics.",
                 "  vmstat\n"
                 "  vmstat 1 5\n"
                 "  vmstat -s\n"
                 "  vmstat -d",
                 "free(1), ps(1), top(1)", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", VMSTAT_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/vmstat.rs, vmstat_cmd).
  return winux::rust2::run_command("vmstat", ctx.raw_args);
}
