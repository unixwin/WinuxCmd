// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for locale command.
/// @Version: 0.4.0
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

auto constexpr LOCALE_OPTIONS = std::array{
    OPTION("-a", "--all-locales", "print all available locales"),
    OPTION("", "--all", "same as --all-locales"),
    OPTION("-c", "--category-name",
           "print the names of defined locale categories"),
    OPTION("-k", "--keyword-name",
           "print the names and values of keyword definitions"),
    OPTION("-m", "--charmaps", "print available character maps"),
    OPTION("-v", "--verbose", "print more information"),
    OPTION("", "--usage", "print a short usage message and exit"),
    OPTION("", "", "print locale information", STRING_TYPE),
    OPTION("-V", "--version", "output version information and exit")};

REGISTER_COMMAND(locale,
                 "locale",
                 "locale [OPTION]",
                 "Get locale-specific information.\n"
                 "Write locale-specific information to standard output.",
                 "  locale\n"
                 "  locale -a\n"
                 "  locale -m\n"
                 "  locale -c\n"
                 "  locale -k charmap",
                 "localedef, setlocale",
                 "WinuxCmd",
                 "Copyright © 2026 WinuxCmd",
                 LOCALE_OPTIONS) {
  return winux::rust2::run_command("locale", ctx.raw_args);
}
