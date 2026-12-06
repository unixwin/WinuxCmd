// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

constexpr auto TIME_OPTIONS = std::array{
    OPTION("-p", "--portability",
           "use the portable output format (POSIX 1003.2 "
           "style: real, user and sys, in seconds)"),
    OPTION("", "--posix", "same as --portability"),
    OPTION("-f", "--format",
           "use FORMAT to format the report instead of the "
           "default",
           STRING_TYPE),
    OPTION("-o", "--output",
           "write the report to FILE instead of standard error", STRING_TYPE),
    OPTION("-a", "--append",
           "with -o, append to the output file instead of "
           "overwriting it"),
    OPTION("-v", "--verbose",
           "print a verbose report with all available fields"),
    OPTION("-q", "--quiet",
           "do not report abnormal termination of the command"),
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(
    time_cmd, "time", "time [OPTION]... COMMAND [ARG]...",
    "Run COMMAND, then print system resource usage.\n"
    "\n"
    "The command is executed as a child process; its exit status is returned\n"
    "unchanged.  After the command finishes, a resource report is written\n"
    "to standard error, or to the file named by -o/--output:\n"
    "\n"
    "  real <elapsed wall clock time in seconds>\n"
    "  user <user cpu time in seconds>\n"
    "  sys  <system cpu time in seconds>\n"
    "\n"
    "With -p/--portability, the same three lines use the POSIX 1003.2\n"
    "style required by GNU time's --portability option.  Times are\n"
    "printed in seconds with three decimal places; the default format\n"
    "appends 's' to each value, the -p format does not.\n"
    "\n"
    "With -f/--format, FORMAT selects the output instead: the\n"
    "resource specifiers %e (real), %E (real, [h:]m:ss), %U (user), %S\n"
    "(system), %P (percent of CPU), %M (maximum resident set size in\n"
    "Kbytes), %Z (page size), %R (minor page faults), %x (exit status)\n"
    "and %C (command line) are expanded; specifiers whose counters have\n"
    "no Windows source (%K %D %p %X %F %W %c %w %I %O %r %s %k) expand\n"
    "to 0.  With -v/--verbose, a full field-by-field report is printed.\n"
    "\n"
    "The exit status is that of COMMAND if it was invoked; otherwise 127\n"
    "if COMMAND could not be found, 126 if it could be found but could\n"
    "not be invoked, and 125 if time itself failed.",
    "  time true\n"
    "  time -p cmd.exe /c exit 7\n"
    "  time -o report.txt -f \"elapsed %e, status %x\" dir",
    "bash(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", TIME_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/time.rs, time_cmd).
  return winux::rust2::run_command("time", ctx.raw_args);
}
