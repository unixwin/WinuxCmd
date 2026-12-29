// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for cygpath command.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr CYGPATH_OPTIONS = std::array{
    // [EXT]
    OPTION("-u", "--unix", "print Unix form of NAME"),
    // [EXT]
    OPTION("-w", "--windows", "print Windows form of NAME"),
    // [EXT]
    OPTION("-m", "--mixed", "print Windows form, with regular slashes"),
    // [EXT]
    OPTION("-p", "--path", "NAME is a PATH list"),
    // [EXT]
    OPTION("-t", "--type", "print TYPE form: dos, mixed, unix, or windows",
           STRING_TYPE),
    // [EXT]
    OPTION("-d", "--dos", "print DOS short form of NAMEs"),
    // [EXT]
    OPTION("-a", "--absolute", "output absolute path"),
    // [EXT]
    OPTION("-i", "--ignore", "ignore missing or empty arguments"),
    // [EXT]
    OPTION("-f", "--file", "read input paths from FILE", STRING_TYPE),
    // [EXT]
    OPTION("-o", "--option", "read options from FILE as well (use with -f)"),
    // [EXT]
    OPTION("-l", "--long-name", "print Windows long form (with -w or -m)"),
    // [EXT]
    OPTION("-r", "--root-local",
           "print Windows path with \\\\?\\ prefix (with -w)"),
    // [EXT]
    OPTION("-s", "--short-name", "print DOS short form (with -w or -m)"),
    // [EXT]
    OPTION("-c", "--close", "close HANDLE (for use in captured process)",
           STRING_TYPE),
    // [EXT]
    OPTION("-U", "--proc-cygdrive", "emit /proc/cygdrive paths"),
    // [EXT]
    OPTION("-C", "--codepage",
           "print Windows path in codepage CP (number, ANSI, OEM, or UTF8)",
           STRING_TYPE),
    // [EXT]
    OPTION("-M", "--mode", "report file text/binary mode"),
    // [EXT]
    OPTION("-A", "--allusers", "use All Users for special folders"),
    // [EXT]
    OPTION("-D", "--desktop", "output Desktop directory"),
    // [EXT]
    OPTION("-H", "--homeroot", "output Profiles directory"),
    // [EXT]
    OPTION("-O", "--mydocs", "output My Documents directory"),
    // [EXT]
    OPTION("-P", "--smprograms", "output Start Menu Programs directory"),
    // [EXT]
    OPTION("-S", "--sysdir", "output system directory"),
    // [EXT]
    OPTION("-W", "--windir", "output Windows directory"),
    // [EXT]
    OPTION("-F", "--folder", "output special folder with numeric ID",
           STRING_TYPE)};

REGISTER_COMMAND(cygpath,
                 /* name */
                 "cygpath",

                 /* synopsis */
                 "cygpath [OPTION] NAME...",

                 /* description */
                 "Convert path names between Windows and Unix formats.\n"
                 "Convert path names between Windows and Unix/Cygwin formats.\n"
                 "Default is to convert Windows paths to Unix paths.",

                 /* examples */
                 "  cygpath -u C:\\Users\\John\\Documents\n"
                 "  cygpath -w /home/user/file.txt\n"
                 "  cygpath -m /c/Users/John/Documents",

                 /* see_also */
                 "realpath(1), pwd(1)",

                 /* author */
                 "WinuxCmd",

                 /* copyright */
                 "Copyright © 2026 WinuxCmd",

                 /* options */
                 CYGPATH_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/cygpath.rs, cygpath_cmd).
  for (std::size_t i = 0; i < ctx.raw_args.size(); ++i) {
    const auto a = ctx.raw_args[i];
    if (a == "--file=-" || a == "-f-") {
      return winux::rust2::run_command_with_stdin_streaming("cygpath", ctx.raw_args);
    }
    if ((a == "-f" || a == "--file") && i + 1 < ctx.raw_args.size() &&
        ctx.raw_args[i + 1] == "-") {
      return winux::rust2::run_command_with_stdin_streaming("cygpath", ctx.raw_args);
    }
  }
  return winux::rust2::run_command("cygpath", ctx.raw_args);
}
