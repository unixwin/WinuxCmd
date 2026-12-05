// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for look (display lines beginning with a
/// string).
/// @Version: 0.2.0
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

// util-linux look owns its whole option surface inside the rust2 body, and the
// dispatcher's shared --help/--version interception keys off what this table
// declares. Declaring -V here made the dispatcher answer `look -V` from this
// C++ metadata ("look (WinuxCmd) 1.2.3") instead of running the port, which
// diverged from the GNU oracle on `look -V`, `look --help` and `look -h`. Only
// the four semantics options are advertised (same shape as rev.cpp); -t/-V/-h
// reach the handler, so every surface comes from
// rust2/crates/winux-cmds/src/look.rs.
auto constexpr LOOK_OPTIONS = std::array{
    OPTION("-d", "--alphanum", "compare only blanks and alphanumeric characters"),
    OPTION("-f", "--ignore-case", "ignore case differences when comparing"),
    OPTION("-a", "--alternative", "use the alternative dictionary"),
    OPTION("-t", "--terminate", "define the string-termination character",
           STRING_TYPE)};

REGISTER_COMMAND(
    look, "look", "look [options] <string> [<file>...]",
    "Display lines beginning with a specified string.\n"
    "\n"
    "Perform a binary search on a sorted dictionary FILE and print every line "
    "that begins with STRING. With no FILE, WORDLIST (or the compiled-in "
    "dictionary path) is searched with -d and -f enabled by default.",
    "  look apple words.txt\n"
    "  look -f apple words.txt\n"
    "  look -t : ab words.txt",
    "grep(1), sort(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", LOOK_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/look.rs, look_cmd).
  return winux::rust2::run_command("look", ctx.raw_args);
}
