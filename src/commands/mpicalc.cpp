/*
 *  Copyright © 2026 WinuxCmd
 *
 *  - File: mpicalc.cpp
 *  - CopyrightYear: 2026
 */
#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr MPICALC_OPTIONS =
    std::array{// [EXT]
               OPTION("", "--help", "display help and exit"),
               // [EXT]
               OPTION("", "--version", "display version and exit"),
               // [EXT]
               OPTION("", "--print-config", "print local configuration"),
               // [EXT]
               OPTION("", "--disable-hwf",
                      "accepted for libgcrypt compatibility", STRING_TYPE)};

REGISTER_COMMAND(mpicalc, "mpicalc", "mpicalc [options]",
                 "Simple interactive big integer RPN calculator. Values are "
                 "hexadecimal and input is read from standard input.",
                 "  mpicalc < input.txt", "dc, hmac256", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", MPICALC_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/mpicalc.rs, mpicalc_cmd).
  if (ctx.has("--help") || ctx.has("--version") || ctx.has("--print-config") ||
      !ctx.positionals.empty()) {
    return winux::rust2::run_command("mpicalc", ctx.raw_args);
  }
  return winux::rust2::run_command_with_stdin_streaming("mpicalc", ctx.raw_args);
}
