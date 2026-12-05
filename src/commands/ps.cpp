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

// procps-ng 4.0.4 options (WinuxCmd#1965). BSD options ("aux", "f", a
// bare PID list) have no '-' and are described by the procps help the
// rust2 body prints; the dispatcher hands every token to that body
// (option_policy_for_command), so this table only feeds man pages and
// completion.
auto constexpr PS_OPTIONS = std::array{
    OPTION("-A", "", "all processes"),
    OPTION("-e", "", "all processes"),
    OPTION("-a", "", "all with tty, except session leaders"),
    OPTION("-d", "", "all except session leaders"),
    OPTION("-N", "--deselect", "negate selection"),
    OPTION("-T", "", "all processes on this terminal"),
    OPTION("-r", "", "only running processes"),
    OPTION("-C", "", "command name", STRING_TYPE),
    OPTION("-G", "--Group", "real group id or name", STRING_TYPE),
    OPTION("-g", "--group", "session or effective group name", STRING_TYPE),
    OPTION("-p", "--pid", "process id", STRING_TYPE),
    OPTION("", "--ppid", "parent process id", STRING_TYPE),
    OPTION("-q", "--quick-pid", "process id (quick mode)", STRING_TYPE),
    OPTION("-s", "--sid", "session id", STRING_TYPE),
    OPTION("-t", "--tty", "terminal", STRING_TYPE),
    OPTION("-u", "--user", "effective user id or name", STRING_TYPE),
    OPTION("-U", "--User", "real user id or name", STRING_TYPE),
    OPTION("-F", "", "extra full"),
    OPTION("-f", "", "full-format, including command lines"),
    OPTION("-j", "", "jobs format"),
    OPTION("-l", "", "long format"),
    OPTION("-o", "--format", "user-defined format", STRING_TYPE),
    OPTION("-O", "", "preloaded user-defined format", STRING_TYPE),
    OPTION("-y", "", "do not show flags, show rss vs. addr (used with -l)"),
    OPTION("-H", "", "show process hierarchy"),
    OPTION("", "--forest", "ASCII art process tree"),
    OPTION("", "--sort", "specify sort order", STRING_TYPE),
    OPTION("-L", "", "show threads, possibly with LWP and NLWP columns"),
    OPTION("-m", "", "show threads after processes"),
    OPTION("-w", "", "unlimited output width"),
    OPTION("", "--headers", "repeat header lines, one per page"),
    OPTION("", "--no-headers", "do not print header at all"),
    OPTION("-W", "--windows",
           "the Windows face (PID PPID PGID WINPID TTY UID STIME COMMAND) "
           "of every process"),
    OPTION("-V", "--version", "display version information and exit")};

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
