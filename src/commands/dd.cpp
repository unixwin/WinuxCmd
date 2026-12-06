// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"
import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

// dd takes NO getopt options: every argument is a NAME=VALUE operand, so the
// option table carries only the positional sentinel. The body is the same
// rust2_bridge call the other ports use (rust2/crates/winux-cmds/src/dd.rs,
// dd_cmd), and the stdin shape is the one decision the C++ side keeps.
auto constexpr DD_OPTIONS =
    std::array{OPTION("", "", "copy a file, converting per the operands",
                      STRING_TYPE)};

REGISTER_COMMAND(
    dd,
    /* name */
    "dd",
    /* synopsis */
    "dd [OPERAND]...",
    /* description */
    "Copy a file, converting and formatting according to the operands.\n"
    "\n"
    "  bs=BYTES        read and write up to BYTES bytes at a time (default: 512);\n"
    "                  overrides ibs and obs\n"
    "  cbs=BYTES       convert BYTES bytes at a time\n"
    "  conv=CONVS      convert the file as per the comma separated symbol list\n"
    "  count=N         copy only N input blocks\n"
    "  ibs=BYTES       read up to BYTES bytes at a time (default: 512)\n"
    "  if=FILE         read from FILE instead of stdin\n"
    "  iflag=FLAGS     read as per the comma separated symbol list\n"
    "  obs=BYTES       write BYTES bytes at a time (default: 512)\n"
    "  of=FILE         write to FILE instead of stdout\n"
    "  oflag=FLAGS     write as per the comma separated symbol list\n"
    "  seek=N          (or oseek=N) skip N obs-sized output blocks\n"
    "  skip=N          (or iseek=N) skip N ibs-sized input blocks\n"
    "  status=LEVEL    The LEVEL of information to print to stderr;\n"
    "                  'none' suppresses everything but error messages,\n"
    "                  'noxfer' suppresses the final transfer statistics,\n"
    "                  'progress' shows periodic transfer statistics\n"
    "\n"
    "N and BYTES may be followed by the following multiplicative suffixes:\n"
    "c=1, w=2, b=512, kB=1000, K=1024, MB=1000*1000, M=1024*1024, xM=M,\n"
    "GB=1000*1000*1000, G=1024*1024*1024, and so on for T, P, E, Z, Y, R, Q.",
    /* examples */
    "  dd if=input.txt of=output.txt\n"
    "  dd if=/dev/zero of=disk.img bs=1M count=100\n"
    "  dd if=data.bin of=out.bin conv=swab",
    /* see_also */
    "cp(1), cat(1)",
    /* author */
    "WinuxCmd",
    /* copyright */
    "Copyright © 2026 WinuxCmd",
    /* options */
    DD_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/dd.rs, dd_cmd).
  //
  // The one decision the C++ side keeps: dd reads fd 0 when no `if=` operand
  // names a file. In that shape the stdin bytes must reach the library, so the
  // slurping entry is used; with `if=FILE` fd 0 stays untouched and the
  // pass-nothing entry keeps it live for any later pipeline stage.
  bool reads_stdin = true;
  for (std::string_view a : ctx.positionals) {
    if (a.starts_with("if=")) {
      reads_stdin = false;
      break;
    }
  }
  if (reads_stdin) {
    return winux::rust2::run_command_with_stdin("dd", ctx.raw_args);
  }
  return winux::rust2::run_command("dd", ctx.raw_args);
}
