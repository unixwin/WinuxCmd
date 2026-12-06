// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for nl.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr NL_OPTIONS = std::array{
    OPTION("-b", "--body-numbering", "use STYLE for numbering body lines",
           STRING_TYPE),
    OPTION("-d", "--section-delimiter", "use CC for logical page delimiters",
           STRING_TYPE),
    OPTION("-f", "--footer-numbering", "use STYLE for numbering footer lines",
           STRING_TYPE),
    OPTION("-h", "--header-numbering", "use STYLE for numbering header lines",
           STRING_TYPE),
    OPTION("-i", "--line-increment", "line number increment at each line",
           STRING_TYPE),
    OPTION("-l", "--join-blank-lines",
           "group NUMBER empty lines as one numbered line", STRING_TYPE),
    OPTION("-n", "--number-format", "use FORMAT for line numbers", STRING_TYPE),
    OPTION("-p", "--no-renumber", "do not reset line numbers at logical pages",
           BOOL_TYPE),
    OPTION("-s", "--number-separator",
           "add STRING after (possible) line number", STRING_TYPE),
    OPTION("-v", "--starting-line-number",
           "first line number on each logical page", STRING_TYPE),
    OPTION("-w", "--number-width", "width of line numbers", STRING_TYPE)};

REGISTER_COMMAND(
    nl, "nl", "nl [OPTION]... [FILE]...",
    "Number lines of files.\n"
    "\n"
    "Write each FILE to standard output, with line numbers added.\n"
    "With no FILE, or when FILE is -, read standard input.",
    "  nl file.txt\n"
    "  nl -b a file.txt",
    "cat(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", NL_OPTIONS) {
  // #1488 mechanical replacement: the semantics live in the rust2 library
  // (rust2/crates/winux-cmds/src/nl.rs). The bridge forwards fd 0 only for
  // the declared whole-buffer readers, so the handler picks the streaming
  // entry for the shapes where GNU nl.c reads standard input - no FILE
  // operand, or a "-" operand anywhere in the list - and the plain entry
  // otherwise, so `nl file` never blocks on an interactive slurp. This is
  // the tac precedent (src/commands/tac.cpp); the v2 callback reads fd 0 in
  // binary mode, which keeps 0x1A and CRLF bytes identical to the
  // file-operand face (#1204, #1212).
  bool stdin_is_input = ctx.positionals.empty();
  for (auto arg : ctx.positionals) {
    if (arg == "-") stdin_is_input = true;
  }
  if (stdin_is_input) {
    return winux::rust2::run_command_with_stdin_streaming("nl", ctx.raw_args);
  }
  return winux::rust2::run_command("nl", ctx.raw_args);
}
