// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for printf command.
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

auto constexpr PRINTF_OPTIONS = std::array{
    OPTION("-v", "", "assign the output to shell variable VAR", STRING_TYPE),
    OPTION("", "", "format and print data", STRING_TYPE)};

REGISTER_COMMAND(printf_cmd, "printf", "printf FORMAT [ARGUMENT]...",
                 "Format and print data.\n"
                 "\n"
                 "Print ARGUMENT(s) according to FORMAT.\n"
                 "\n"
                 "Supported format specifiers:\n"
                 "  %%      Literal '%'\n"
                 "  %c      Character\n"
                 "  %s      String\n"
                 "  %d, %i  Integer\n"
                 "  %u      Unsigned integer\n"
                 "  %x, %X  Hexadecimal (lowercase/uppercase)\n"
                 "  %o      Octal\n"
                 "  %f      Floating point\n"
                 "  %e, %E  Scientific notation\n"
                 "  %g, %G  %f or %e depending on value\n"
                 "  %b      Interpret backslash escapes (like echo -e)\n",
                 "  printf 'Hello %s!\\n' 'World'\n"
                 "  printf 'Decimal: %d, Hex: %x\\n' 255 255\n"
                 "  printf 'Value: %.2f\\n' 3.14159",
                 "echo(1), sprintf(3)", "David MacKenzie",
                 "Copyright © 2026 WinuxCmd", PRINTF_OPTIONS) {
  return winux::rust2::run_command("printf", ctx.raw_args);
}
