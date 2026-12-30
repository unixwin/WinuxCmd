// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Implementation for cat.
/// @Version: 0.2.0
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

// clang-format off
auto constexpr CAT_OPTIONS =
    // [GNU]
    std::array{OPTION("-A", "--show-all", "equivalent to -vET"),
    // [GNU]
               OPTION("-b", "--number-nonblank", "number nonempty output lines, overrides -n"),
    // [GNU]
               OPTION("-e", "", "equivalent to -vE"),
    // [GNU]
               OPTION("-E", "--show-ends", "display $ at end of each line"),
    // [GNU]
               OPTION("-n", "--number", "number all output lines"),
    // [GNU]
               OPTION("-s", "--squeeze-blank", "suppress repeated empty output lines"),
    // [GNU]
               OPTION("-t", "", "equivalent to -vT"),
    // [GNU]
               OPTION("-T", "--show-tabs", "display TAB characters as ^I"),
    // [GNU]
               OPTION("-u", "", "(ignored, for POSIX compatibility)"),
    // [GNU]
               OPTION("-v", "--show-nonprinting", "use ^ and M- notation, except for LFD and TAB")};
// clang-format on

REGISTER_COMMAND(cat, "cat",
                 "concatenate files and print on the standard output",
                 "Concatenate FILE(s) to standard output.\n"
                 "With no FILE, or when FILE is -, read standard input.\n"
                 "\nExamples:\n"
                 "  cat f g  Output f's contents, then g's contents.\n"
                 "  cat      Copy standard input to standard output.",
                 "  cat file.txt              Display contents of file.txt\n"
                 "  cat -n file.txt           Number all output lines\n"
                 "  cat file1.txt file2.txt   Concatenate multiple files\n"
                 "  cat                       Read from standard input",
                 "tac(1), head(1), tail(1), more(1), less(1)", "caomengxuan666",
                 "Copyright © 2026 WinuxCmd", CAT_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/cat.rs, cat_cmd).
  const bool reads_stdin =
      ctx.positionals.empty() ||
      std::ranges::any_of(ctx.positionals, [](std::string_view a) {
        return a == "-" || a == "/dev/stdin" || a == "/dev/fd/0" ||
               a == "/proc/self/fd/0";
      });
  if (reads_stdin) {
    if (file_io::stdin_is_directory()) {
      std::string_view label = "-";
      for (std::string_view a : ctx.positionals) {
        if (a == "-" || a == "/dev/stdin" || a == "/dev/fd/0" ||
            a == "/proc/self/fd/0") {
          label = a;
          break;
        }
      }
      safeErrorPrintLn("cat: " + std::string(label) + ": Is a directory");
      return 1;
    }
    // #2376: the streaming entry (run_command_streaming), not the
    // stdin-streaming-only one: cat copies stdin to stdout, so its output
    // must go live to the real handle as produced (the tr/split opt-in,
    // #2194). With captured stdout the run's bytes are drained only after
    // the run ends, so an unbounded producer (`cat < /dev/zero | head`)
    // never delivers a byte downstream and the capture buffer grows
    // without limit. File operands keep the plain entry below.
    return winux::rust2::run_command_streaming("cat", ctx.raw_args);
  }
  return winux::rust2::run_command("cat", ctx.raw_args);
}
