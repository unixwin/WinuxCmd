// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for pr.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright ? 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr PR_OPTIONS = std::array{
    // [GNU]
    OPTION("+PAGE", "", "begin printing with page PAGE [default 1]",
           STRING_TYPE),
    // [GNU]
    OPTION("-COLUMN", "", "produce COLUMN-column output", STRING_TYPE),
    // [GNU]
    OPTION("-a", "", "produce multi-column output", BOOL_TYPE),
    // [GNU]
    OPTION("-d", "", "double-space the output", BOOL_TYPE),
    // [GNU] -e takes an optional *attached* [CHAR[WIDTH]] argument only.
    // [EXT] the long name --expand: GNU's long form is --expand-tabs only.
    OPTION("-e", "--expand", "expand input TABs", OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("-f", "--form-feed", "use form feeds instead of newlines",
           BOOL_TYPE),
    // [GNU]
    OPTION("-h", "--header", "use a centered HEADER", STRING_TYPE),
    // [GNU]
    OPTION("-l", "--length", "set page length", STRING_TYPE),
    // [GNU] -n takes an optional *attached* [SEP[DIGITS]] argument only.
    OPTION("-n", "--number-lines", "number lines", OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("-o", "--indent", "offset each line", STRING_TYPE),
    // [GNU]
    OPTION("-r", "--no-file-warnings",
           "omit warning when a file cannot be opened", BOOL_TYPE),
    // [GNU] -s takes an optional *attached* [CHAR] argument only.
    OPTION("-s", "--separator", "separate columns by characters",
           OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("-t", "--omit-header", "omit page headers and trailers", BOOL_TYPE),
    // [GNU]
    OPTION("-T", "--omit-pagination", "omit page headers and trailers",
           BOOL_TYPE),
    // [GNU]
    OPTION("-w", "--width", "set page width", STRING_TYPE),
    // [GNU]
    OPTION("-W", "--page-width", "set page width (default 72)", STRING_TYPE),
    // [GNU] short -b only; [EXT] GNU has no --balance-columns long form.
    OPTION("-b", "--balance-columns", "balance columns on the last page",
           BOOL_TYPE),
    // [GNU]
    OPTION("-c", "--show-control-chars",
           "use hat notation (^G) and octal backslash notation", BOOL_TYPE),
    // [GNU]
    OPTION("-D", "--date-format", "use FORMAT for the date in the header",
           STRING_TYPE),
    // [GNU]
    OPTION("-F", "-f", "use form feeds instead of newlines (same as -f)",
           BOOL_TYPE),
    // [GNU] -i takes an optional *attached* [CHAR[WIDTH]] argument only.
    OPTION("-i", "--output-tabs", "replace spaces with TABs where possible",
           OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("-J", "--join-lines", "merge full lines (ignore --column warnings)",
           BOOL_TYPE),
    // [GNU]
    OPTION("-m", "--merge", "print all files in parallel, one in each column",
           BOOL_TYPE),
    // [GNU]
    OPTION("-N", "--first-line-number",
           "start counting with NUMBER at line 1 of first page", STRING_TYPE),
    // [GNU] -S takes an optional *attached* [STRING] argument only; a
    // separate word is a file operand (pr -S , f fails to open ',').
    OPTION("-S", "--sep-string",
           "separate columns by STRING (default single space)",
           OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("-v", "--show-nonprinting",
           "use octal backslash notation for non-printing characters",
           BOOL_TYPE),
    // [GNU]
    OPTION("", "--across", "print across pages", BOOL_TYPE),
    // [GNU]
    OPTION("", "--columns", "output COLUMN-column output", STRING_TYPE),
    // [GNU]
    OPTION("", "--double-space", "double-space the output", BOOL_TYPE),
    // [GNU] --expand-tabs takes an optional *attached* [=CHAR[WIDTH]] value.
    OPTION("", "--expand-tabs", "expand input TABs", OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("", "--pages", "begin printing with page PAGE", STRING_TYPE)};

REGISTER_COMMAND(
    pr, "pr", "pr [OPTION]... [FILE]...",
    // The description is the catalog's existing command.pr.description text
    // verbatim: the i18n drift gate keys on this string, and changing it (or
    // introducing a placeholder it does not carry) is a catalog change, not
    // part of this mechanical wire.
    "Convert text files for printing.\n"
    "\n"
    "Note: This is a simplified implementation. Advanced features\n"
    "like multi-column layout and complex pagination are not fully\n"
    "supported.",
    "  pr file.txt\n"
    "  pr -n file.txt\n"
    "  pr -o 4 file.txt\n"
    "  pr -l 60 file.txt",
    "lp(1)", "WinuxCmd", "Copyright ? 2026 WinuxCmd", PR_OPTIONS) {
  // #1488 mechanical replacement: the semantics live in the rust2 library
  // (rust2/crates/winux-cmds/src/pr.rs, pr_cmd); the C++ pagination pipeline
  // is deleted. ctx.raw_args passes the operands verbatim because GNU pr.c
  // runs its own getopt loop — including the digit-accumulated "-COLUMN"
  // grammar (-3, -3 -2, -a3, -30) that the generic parser cannot express,
  // which is why the dispatcher's obsolete-column rewrite hook is gone.
  //
  // GNU pr.c reads stdin only when there is no FILE operand or a "-" operand;
  // the whole-buffer v1 entry is called exactly there, so `pr FILE` never
  // blocks on an interactive slurp.
  const bool reads_stdin =
      ctx.positionals.empty() ||
      std::ranges::any_of(ctx.positionals,
                          [](std::string_view a) { return a == "-"; });
  if (reads_stdin) {
    return winux::rust2::run_command_with_stdin("pr", ctx.raw_args);
  }
  return winux::rust2::run_command("pr", ctx.raw_args);
}
