// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for man command.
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

auto constexpr MAN_OPTIONS = std::array{
    // [EXT]
    OPTION("-l", "--list", "list all available commands"),
    // [GNU]
    OPTION("-w", "--where",
           "do not display the manual page, but print the location of "
           "the page that would be displayed"),
    // [GNU] -a, --all: display all matching manual pages
    OPTION("-a", "--all", "display all matching manual pages"),
    // [GNU] -k, --apropos: search the manual page names and descriptions
    OPTION("-k", "--apropos", "search the manual page names and descriptions"),
    // [GNU] -7, --ascii: display ASCII translation of certain characters
    OPTION("-7", "--ascii", "display ASCII translation of certain characters"),
    // [GNU] --catman: create or update the pre-formatted manual pages
    OPTION("", "--catman",
           "create or update the pre-formatted manual pages [DIFFERS: not "
           "available on Windows]"),
    // [GNU] -C, --config-file: use this user configuration file
    OPTION("-C", "--config-file", "use this user configuration file",
           STRING_TYPE),
    // [GNU] -d, --debug: emit debugging messages
    OPTION("-d", "--debug", "emit debugging messages"),
    // [GNU] -D, --default: reset options to their default values
    OPTION("-D", "--default", "reset options to their default values"),
    // [GNU]
    OPTION("-P", "--pager",
           "use program PAGER to display output [DIFFERS: accepted, but "
           "the built-in pager is always used]",
           STRING_TYPE),
    // [GNU]
    OPTION("-t", "--troff",
           "use groff -mandoc to format the manual page to stdout "
           "[DIFFERS: not available on Windows]"),
    // [GNU]
    OPTION("-T", "--troff-device",
           "change groff output to be suitable for a device other than "
           "the default; implies -t [DIFFERS: not available on Windows]"),
    // [GNU] -Z, --ditroff: groff with -Tps output
    OPTION("-Z", "--ditroff",
           "use groff and force ps output [DIFFERS: not available on "
           "Windows]"),
    // [GNU]
    OPTION("-H", "--html",
           "have groff produce HTML output and display it in a web "
           "browser [DIFFERS: not available on Windows]"),
    // [GNU] -V: version shorthand (probed: `man -V`).
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(man,
                 /* cmd_name */ "man",
                 /* cmd_synopsis */ "man [OPTION]... [COMMAND]...",
                 /* cmd_desc */
                 "man is the manual pager for WinuxCmd.  Each page argument "
                 "given to\n"
                 "man is normally the name of a command.  WinuxCmd ships one "
                 "manual\n"
                 "page per supported command in a built-in registry; the "
                 "requested\n"
                 "page is formatted and displayed through the built-in "
                 "pager.\n"
                 "\n"
                 "The default action is to display the manual page in the "
                 "terminal;\n"
                 "every page argument is shown in turn.  With -l/--list, "
                 "man lists\n"
                 "every command that has a manual page and exits.  With "
                 "-w/--where,\n"
                 "man prints the physical location of each requested page "
                 "instead of\n"
                 "displaying it.  With -k/--apropos, each argument is a "
                 "keyword and\n"
                 "man prints the registered pages whose name or description "
                 "contains\n"
                 "it.  -C/--config-file names a configuration file that "
                 "must exist;\n"
                 "its settings do not apply to the built-in registry.  "
                 "-d/--debug\n"
                 "traces page lookups on standard error.  -7/--ascii and "
                 "-D/--default\n"
                 "are accepted; the built-in pages are already plain ASCII "
                 "text.\n"
                 "\n"
                 "Mandatory or optional arguments to long options are also "
                 "mandatory\n"
                 "or optional for any corresponding short options.\n"
                 "\n"
                 "[DIFFERS] man-db options that need a system man tree or "
                 "external\n"
                 "formatters are not implemented: section selection,\n"
                 "-f/--whatis, -K/--global-apropos,\n"
                 "-l/--local-file (WinuxCmd rebinds -l to --list),\n"
                 "--regex, --wildcard, --names-only, -M/--manpath,\n"
                 "-m/--systems, -S/--sections, -e/--extension, -i/-I case "
                 "control,\n"
                 "-L/--locale, -u/--update, -r/--prompt,\n"
                 "-E/--encoding, --nh, --nj, -p/--preprocessor,\n"
                 "-X/--gxditview and --usage.  -P/--pager is\n"
                 "accepted; the built-in pager is always used.  -t/--troff,\n"
                 "-T/--troff-device, -H/--html, -Z/--ditroff and --catman "
                 "report an error.",
                 /* examples */ "man ls\nman grep\nman --list\nman -w ls",
                 /* see_also */ "help(1)",
                 /* author */ "WinuxCmd",
                 /* copyright */ "Copyright © 2026 WinuxCmd",
                 /* options */ MAN_OPTIONS) {
  // Mechanical replacement (#1488 man lane): the body is the rust2 library.
  // The REGISTER metadata above stays - it is the help surface and the man
  // page source. The page lookup is handed to the bridge as a callback so the
  // bridge module never has to import `core`.
  auto page_lookup = [](void*, std::string_view name,
                        std::string* out) -> bool {
    auto page = CommandRegistry::getManPage(name);
    if (page.empty()) return false;
    *out = std::move(page);
    return true;
  };
  return winux::rust2::run_man_with_pages(ctx.raw_args, page_lookup, nullptr);
}
