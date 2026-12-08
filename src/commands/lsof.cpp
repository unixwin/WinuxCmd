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

// lsof 4.99.7 options (WinuxCmd#1966). The '+' forms (+c, +d, +D, +e, +f,
// +L, +r, +w) are described with their '-' twins; the dispatcher hands
// every token to the rust2 body (option_policy_for_command), so this
// table only feeds man pages and completion.
// The pre-2.0 long spellings the rust2 body still accepts (--pid,
// --descriptor, --internet, --field, --user, --no-port-translation) stay
// on their entries: the option key is the long name, so keeping it is what
// keeps those options' catalog translations in use.
auto constexpr LSOF_OPTIONS = std::array{
    OPTION("-a", "", "AND the selections (default: OR)"),
    OPTION("-b", "", "avoid kernel functions that might block"),
    OPTION("-c", "",
           "select commands by name prefix, ^name or /regex/[bix]; "
           "+c w sets the COMMAND width",
           STRING_TYPE),
    OPTION("-d", "--descriptor",
           "select by file descriptor set; +d DIR and +D DIR select the "
           "files of a directory or a tree",
           STRING_TYPE),
    OPTION("-e", "", "exempt a file system from blocking queries", STRING_TYPE),
    OPTION("-f", "", "treat names as files (+f: as file systems)"),
    OPTION("-F", "--field", "field output; -F? lists the fields",
           OPTIONAL_STRING_TYPE),
    OPTION("-g", "", "exclude or select process group IDs and print them",
           OPTIONAL_STRING_TYPE),
    OPTION("-h", "", "list help"),
    OPTION("-H", "", "human readable sizes"),
    OPTION("-i", "--internet",
           "select Internet files: "
           "[46][proto][@host|addr][:svc_list|port_list]",
           OPTIONAL_STRING_TYPE),
    OPTION("-J", "", "JSON output"),
    OPTION("-j", "", "JSON Lines output"),
    OPTION("-l", "", "list UID numbers"),
    OPTION("-L", "", "suppress link counts (+L [l]: list them)",
           OPTIONAL_STRING_TYPE),
    OPTION("-n", "", "no host names"),
    OPTION("-N", "", "select files on network shares"),
    OPTION("-o", "", "list file offsets; -o N sets the 0t offset digits",
           OPTIONAL_STRING_TYPE),
    OPTION("-O", "", "no overhead"),
    OPTION("-p", "--pid", "exclude or select process IDs", STRING_TYPE),
    OPTION("-P", "--no-port-translation", "no port names"),
    OPTION("-Q", "", "allow failed search"),
    OPTION("-r", "", "repeat every t seconds (+r: until no files)",
           OPTIONAL_STRING_TYPE),
    OPTION("-R", "", "list parent PIDs"),
    OPTION("-s", "", "list file sizes; -s TCP:states selects TCP states",
           OPTIONAL_STRING_TYPE),
    OPTION("-S", "", "stat timeout in seconds", OPTIONAL_STRING_TYPE),
    OPTION("-t", "", "terse listing: process IDs only"),
    OPTION("-T", "", "disable TCP state info", OPTIONAL_STRING_TYPE),
    OPTION("-u", "--user", "exclude or select logins or UIDs", STRING_TYPE),
    OPTION("-U", "", "select Unix sockets"),
    OPTION("-v", "", "list version info"),
    OPTION("-V", "", "verbose search"),
    OPTION("-w", "", "suppress warnings (+w: enable them)"),
    OPTION("-x", "", "cross over +d/+D file systems or symbolic links",
           OPTIONAL_STRING_TYPE),
    OPTION("", "--no-headers", "print no header line"),
    OPTION("", "--timeout-ms", "per-handle query timeout in milliseconds",
           INT_TYPE)};

REGISTER_COMMAND(lsof, "lsof", "lsof [OPTION]... [NAME]...",
                 "List open files.\n"
                 "lsof 4.99.7 semantics over Windows handles, mapped files "
                 "and the TCP/UDP tables.",
                 "  lsof\n"
                 "  lsof -p 1234\n"
                 "  lsof -i :8080\n"
                 "  lsof -t -c node\n"
                 "  lsof -F pcn",
                 "ps(1), netstat(8)", "WinuxCmd", "Copyright (c) 2026 WinuxCmd",
                 LSOF_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/lsof.rs, lsof_cmd).
  return winux::rust2::run_command("lsof", ctx.raw_args);
}
