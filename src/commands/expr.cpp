// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for expr command.
/// @Version: 0.3.0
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

auto constexpr EXPR_OPTIONS =
    std::array{OPTION("", "", "evaluate expressions", STRING_TYPE)};

REGISTER_COMMAND(
    expr_cmd, "expr", "expr EXPRESSION",
    "Evaluate expressions.\n"
    "\n"
    "Print the value of EXPRESSION to standard output.\n"
    "\n"
    "Supported GNU-style operators and keywords:\n"
    "  ARG1 | ARG2, ARG1 & ARG2\n"
    "  ARG1 < ARG2, <=, =, ==, !=, >=, >\n"
    "  ARG1 + ARG2, ARG1 - ARG2, ARG1 * ARG2, ARG1 / ARG2, ARG1 % ARG2\n"
    "  STRING : REGEXP, match STRING REGEXP\n"
    "  substr STRING POS LENGTH, index STRING CHARS, length STRING\n"
    "  + TOKEN, ( EXPRESSION )\n"
    "\n"
    "Regex matching uses WinuxCmd's POSIX basic regex module and is anchored "
    "at "
    "the start of STRING. Numeric arithmetic uses arbitrary-precision "
    "integers like GNU expr.",
    "  expr 2 + 3 \\* 4\n"
    "  expr \\( 2 + 3 \\) \\* 4\n"
    "  expr abc123 : '[a-z]*\\\\([0-9]*\\\\)'\n"
    "  expr length hello",
    "test(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", EXPR_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/expr.rs, expr_cmd).
  return winux::rust2::run_command("expr", ctx.raw_args);
}
