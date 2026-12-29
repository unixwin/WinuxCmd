// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Windows-native logger command.
/// @Version: 0.1.0
/// @License: MIT

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr LOGGER_OPTIONS = std::array{
    OPTION("-i", "--id", "log the logger command's PID"),
    OPTION("-f", "--file", "log the contents of this file", STRING_TYPE),
    OPTION("-e", "--skip-empty",
           "do not log empty lines when processing files"),
    OPTION("-p", "--priority", "message priority", STRING_TYPE),
    OPTION("-s", "--stderr", "also write the message to standard error"),
    OPTION("-t", "--tag", "mark every line with this tag", STRING_TYPE),
    OPTION("-n", "--server", "write to this remote syslog server", STRING_TYPE),
    OPTION("-P", "--port", "use this port for UDP or TCP connection",
           STRING_TYPE),
    OPTION("-T", "--tcp", "use TCP only"),
    OPTION("-d", "--udp", "use UDP only"),
    OPTION("", "--prio-prefix",
           "look for a prefix on every line read from stdin"),
    OPTION("", "--no-act", "do everything except the write the log"),
    OPTION("-S", "--size", "maximum size for a single message", STRING_TYPE),
    OPTION("", "--rfc3164", "use the obsolete BSD syslog protocol"),
    OPTION("", "--rfc5424", "use the syslog protocol (default for remote)"),
    OPTION("", "--msgid", "set the RFC 5424 message id", STRING_TYPE),
    OPTION("", "--sd-id", "add structured data with this id", STRING_TYPE),
    OPTION("", "--sd-param", "add a parameter to the last structured data id",
           STRING_TYPE),
    OPTION("", "--octet-count", "use RFC 6587 octet counting for TCP"),
    OPTION("-u", "--socket", "write to this Unix socket", STRING_TYPE),
    OPTION("", "--socket-errors",
           "print connection errors when using Unix sockets", STRING_TYPE),
    OPTION("", "--journald", "write to the systemd journal"),
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(logger, "logger", "logger [OPTION]... [MESSAGE]",
                 "Write messages to the Windows event/logging facilities.",
                 "  logger -t build finished\n"
                 "  echo finished | logger -s",
                 "eventcreate(1), regtool(1)", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", LOGGER_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/logger.rs, logger_cmd). The library owns
  // util-linux logger's whole getopt_long grammar (#1960: --id[=<id>],
  // --rfc5424[=<snip>], -h/-V inside clusters, option side effects in argv
  // order, util-linux usage/version text), so ctx.raw_args reaches it
  // verbatim (option_policy_for_command "logger":
  // all_args_are_positionals). stdin is pulled through the streaming
  // entry: lines are logged as they arrive (logger_stdin), and a message
  // given on the command line never touches fd 0.
  return winux::rust2::run_command_with_stdin_streaming("logger",
                                                        ctx.raw_args);
}
