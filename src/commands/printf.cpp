// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for printf command.
/// @Version: 0.2.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr PRINTF_OPTIONS =
    std::array{OPTION("-v", "", "assign the output to shell variable VAR",
                      STRING_TYPE),
               OPTION("", "", "format and print data", STRING_TYPE)};

REGISTER_COMMAND(printf_cmd,
                 "printf",
                 "printf FORMAT [ARGUMENT]...",
                 "Format and print data.",
                 "  printf 'Hello %s!\\n' 'World'\n"
                 "  printf 'Decimal: %d, Hex: %x\\n' 255 255\n"
                 "  printf 'Value: %.2f\\n' 3.14159",
                 "echo(1), sprintf(3)", "WinuxCmd", "Copyright © 2026 WinuxCmd",
                 PRINTF_OPTIONS) {
  return winux::rust2::run_command("printf", ctx.raw_args);
}
