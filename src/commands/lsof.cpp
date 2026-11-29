// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for lsof.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr LSOF_OPTIONS = std::array{
    OPTION("-p", "--pid", "list files opened by process id", INT_TYPE),
    OPTION("-a", "--all", "include non-file handles and unnamed entries"),
    OPTION("-d", "--descriptor", "filter by file descriptor number", INT_TYPE),
    OPTION("-i", "--internet",
           "show internet connections; optional spec ':PORT', 'PROTO', "
           "'PROTO:PORT'",
           OPTIONAL_STRING_TYPE),
    OPTION("-F", "--field", "machine-readable field output"),
    OPTION("-n", "--numeric", "do not convert native paths to DOS paths"),
    OPTION("", "--no-headers", "print no header line"),
    OPTION("-P", "--no-port-translation", "do not translate port numbers"),
    OPTION("-t", "--timeout-ms", "NtQueryObject timeout in milliseconds",
           INT_TYPE),
    OPTION("-u", "--user", "filter by user (UID or name)", STRING_TYPE)};

REGISTER_COMMAND(lsof, "lsof", "lsof [options]",
                 "List open files for running processes on Windows.\n"
                 "This command enumerates kernel handles and prints entries "
                 "that map to files.",
                 "  lsof\n"
                 "  lsof -p 1234\n"
                 "  lsof -i :8080\n"
                 "  lsof -i -F",
                 "ps(1), handle.exe", "WinuxCmd", "Copyright (c) 2026 WinuxCmd",
                 LSOF_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/lsof.rs, lsof_cmd).
  return winux::rust2::run_command("lsof", ctx.raw_args);
}
