// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for top - display dynamic real-time
///   information about running processes.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright ? 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

/**
 * @brief TOP command options (procps top.c option set; the historical
 * WinuxCmd long spellings --batch/--command/--threads/--User/--field-sort
 * stay as help-invisible aliases)
 */
constexpr auto TOP_OPTIONS = std::array{
    OPTION("-1", "--single-cpu-toggle", "toggle single/separate CPU display"),
    OPTION("-b", "--batch-mode",
           "batch mode: don't accept input, run until -n iterations"),
    OPTION("-c", "--cmdline-toggle",
           "show command line instead of process name"),
    OPTION("-d", "--delay", "delay between updates, in seconds", STRING_TYPE),
    OPTION("-E", "--scale-summary-mem",
           "set the memory scale for the summary (k, m, g, t, p, e)",
           STRING_TYPE),
    OPTION("-e", "--scale-task-mem",
           "set the memory scale for task columns (k, m, g, t, p)",
           STRING_TYPE),
    OPTION("-H", "--threads-show", "show threads as if they were processes"),
    OPTION("-i", "--idle-toggle", "start with idle processes hidden"),
    OPTION("-n", "--iterations", "number of iterations before exiting",
           INT_TYPE),
    OPTION("-O", "--list-fields", "list the available fields and exit"),
    OPTION("-o", "--sort-override", "override sort field", STRING_TYPE),
    OPTION("-p", "--pid", "monitor only processes with given PIDs",
           STRING_TYPE),
    OPTION("-S", "--accum-time-toggle",
           "accumulate child CPU time in TIME+ (child times are not "
           "accumulated on Windows)"),
    OPTION("-s", "--secure-mode", "secure mode: disables some features"),
    OPTION("-U", "--filter-any-user",
           "monitor only processes with given real user ID/name", STRING_TYPE),
    OPTION("-u", "--filter-only-euser",
           "monitor only processes with given user", STRING_TYPE),
    // [GNU] -V, --version: procps top.c's version spelling (probed:
    // `top -V` prints "top from procps-ng ...")
    OPTION("-V", "--version", "output version information and exit"),
    // [EXT] -v: historical WinuxCmd alias of -V; kept hidden. procps top
    // rejects -v ("top: invalid option -- 'v'") but dropping the alias
    // would break existing WinuxCmd scripts.
    OPTION("-v", "", "", BOOL_TYPE),
    OPTION("-w", "--width", "override output width", OPTIONAL_INT_TYPE),
    OPTION("", "--rows", "limit number of processes displayed", INT_TYPE),
    OPTION("", "--help", "display this help"),
    // Compatibility aliases (parser sentinels, not shown in help).
    OPTION("", "--batch", "", BOOL_TYPE),
    OPTION("", "--command", "", BOOL_TYPE),
    OPTION("", "--threads", "", BOOL_TYPE),
    OPTION("", "--user", "", STRING_TYPE),
    OPTION("", "--User", "", STRING_TYPE),
    OPTION("", "--field-sort", "", STRING_TYPE)};

namespace top_brand {

// The product keeps the sole-argument --help/-V surface (the dispatcher's
// shared interception), which is why the branded help text is answered here
// rather than in the library: moving it per command would fork the help
// system (REPLACEMENT-RECIPE.md section 1). Everything else - parsing,
// sampling, sorting, the batch frame - is the rust2 body.
constexpr std::string_view kHelp =
    "Usage: top [options]\n"
    "\n"
    "The top program provides a dynamic real-time view of a running\n"
    "system.  It can display system summary information as well as a\n"
    "list of processes or threads currently being managed.  The types\n"
    "of information shown, and the order and size of the process list,\n"
    "are controlled by the options below.\n"
    "\n"
    "Options:\n"
    " -1, --single-cpu-toggle\n"
    "                    toggle single/separate CPU display\n"
    " -b, --batch-mode   run in non-interactive batch mode; run until\n"
    "                    the -n iteration limit is reached\n"
    " -c, --cmdline-toggle\n"
    "                    show command line instead of process name\n"
    " -d, --delay SECS   iterative delay as SECS (fractional seconds\n"
    "                    are accepted)\n"
    " -E, --scale-summary-mem UNIT\n"
    "                    set the summary memory scale (k, m, g, t, p,\n"
    "                    e)\n"
    " -e, --scale-task-mem UNIT\n"
    "                    set the task memory scale (k, m, g, t, p)\n"
    " -H, --threads-show show tasks plus all their threads\n"
    " -i, --idle-toggle  start with idle processes hidden\n"
    " -n, --iterations N exit on maximum iterations NUMBER\n"
    " -O, --list-fields  list the available fields, then exit\n"
    " -o, --sort-override FIELD\n"
    "                    force sorting on this named FIELD, with an\n"
    "                    optional + (natural) or - (reversed) prefix\n"
    "                    (%CPU|%MEM|TIME+|PID|USER|PR|VIRT|RES|\n"
    "                    COMMAND)\n"
    " -p, --pid PIDS     monitor only the tasks in PIDLIST\n"
    " -S, --accum-time-toggle\n"
    "                    accumulate child CPU time in TIME+ (child\n"
    "                    times are not accumulated on Windows)\n"
    " -s, --secure-mode  run with secure mode restrictions (disables\n"
    "                    kill/renice)\n"
    " -u, --filter-only-euser USER\n"
    "                    show only processes owned by USER\n"
    " -U, --filter-any-user USER\n"
    "                    show only processes owned by USER (real user\n"
    "                    ID/name)\n"
    " -w, --width WIDTH  change print width [,use WIDTH]\n"
    "     --rows N       limit number of displayed processes\n"
    "\n"
    "     --help         display this help text, then exit\n"
    " -V, --version      output version information & exit\n"
    "\n"
    "For more details see top(1).\n";

constexpr std::string_view kVersion =
    "top (WinuxCmd) 0.1.0\n"
    "Copyright (c) 2026 WinuxCmd\n";

// -O/--list-fields prints the field names and exits (top.c case 'O').
// The library also answers this, but the product's surface is the one
// users see through the dispatcher, so it stays byte-identical here.
constexpr std::string_view kFields =
    "PID\nUSER\nPR\nNI\nVIRT\nRES\nSHR\nS\n%CPU\n%MEM\nTIME+\n"
    "COMMAND\n";

}  // namespace top_brand

REGISTER_COMMAND(
    top,
    /* cmd_name */ "top",
    /* cmd_synopsis */ "display Linux processes",
    /* cmd_desc */
    "The top program provides a dynamic real-time view of a running system.\n"
    "It can display system summary information as well as a list of processes\n"
    "or threads currently being managed by the Linux kernel.\n"
    "\n"
    "The types of system summary information shown and the types, order and\n"
    "size of information displayed for processes are all user configurable\n"
    "and that configuration can be made persistent across restarts.\n"
    "\n"
    "The program provides a limited interactive interface for process\n"
    "manipulation as well as a much more extensive interface for personal\n"
    "configuration - encompassing every aspect of its operation. And while\n"
    "top is referred to throughout this document, you are free to name the\n"
    "program anything you wish. That new name, possibly an alias, will then\n"
    "be reflected on top's display and used when reading and writing a\n"
    "configuration file.\n",
    /* examples */
    "  top                      Show all processes\n"
    "  top -d 5                 Refresh every 5 seconds\n"
    "  top -n 10                Exit after 10 iterations\n"
    "  top -p 1234,5678         Monitor specific PIDs\n"
    "  top -o MEM --rows 12     Show the largest memory consumers",
    /* see_also */ "ps(1), kill(1), nice(1)",
    /* author */ "caomengxuan666",
    /* copyright */ "Copyright ? 2026 WinuxCmd",
    /* options */
    TOP_OPTIONS) {
  // #1488 mechanical replacement: the sampling, parsing, sorting and frame
  // rendering live in the rust2 library (rust2/crates/winux-cmds/src/top.rs,
  // top_cmd); the C++ Windows enumeration pipeline is deleted.
  //
  // Windows has no /proc, so this port's data source is its own. What the
  // library can therefore pin on the differential gate is the deterministic
  // surface: the batch header layout, the column widths, the sort ordering,
  // the argument grammar and its diagnostics (see gate/cases/top.tsv).
  //
  // The product keeps its sole-argument --help/--version/field-list surface
  // byte-identical, because the dispatcher's shared interception owns it and
  // moving it per command would fork the help system.
  const bool sole_help =
      ctx.raw_args.size() == 1 && ctx.raw_args[0] == "--help";
  const bool sole_version =
      ctx.raw_args.size() == 1 &&
      (ctx.raw_args[0] == "-V" || ctx.raw_args[0] == "--version");
  const bool sole_fields =
      ctx.raw_args.size() == 1 &&
      (ctx.raw_args[0] == "-O" || ctx.raw_args[0] == "--list-fields");
  if (sole_help) {
    safePrint(cmd::meta::format_custom_help(
        "top", winux::i18n::translate("command.top.custom_help",
                                      std::string(top_brand::kHelp))));
    return 0;
  }
  if (sole_version) {
    safePrint(std::string(top_brand::kVersion));
    return 0;
  }
  if (sole_fields) {
    safePrint(std::string(top_brand::kFields));
    return 0;
  }

  // procps top reads batch frames from stdin-independent state; the library
  // never touches fd 0, so the pass-nothing entry is the right one.
  return winux::rust2::run_command("top", ctx.raw_args);
}
