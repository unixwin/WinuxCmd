// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for split.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr SPLIT_OPTIONS = std::array{
    // [GNU] -b, --bytes
    OPTION("-b", "--bytes", "put SIZE bytes per output file", STRING_TYPE),
    // [GNU] -C, --line-bytes
    OPTION("-C", "--line-bytes",
           "put at most SIZE bytes of complete lines per output file",
           STRING_TYPE),
    // [GNU] -l, --lines
    OPTION("-l", "--lines", "put NUMBER lines per output file", STRING_TYPE),
    // [GNU] -n, --number
    OPTION("-n", "--number",
           "generate CHUNKS output files; see explanation below", STRING_TYPE),
    // [GNU] -d, --numeric-suffixes
    OPTION("-d", "--numeric-suffixes",
           "use numeric suffixes instead of alphabetic", OPTIONAL_STRING_TYPE),
    // [GNU] -x, --hex-suffixes
    OPTION("-x", "--hex-suffixes", "use hexadecimal suffixes",
           OPTIONAL_STRING_TYPE),
    // [GNU] -a, --suffix-length
    OPTION("-a", "--suffix-length", "use suffixes of length N (default 2)",
           STRING_TYPE),
    // [GNU] --additional-suffix
    OPTION("", "--additional-suffix", "append SUFFIX to output file names",
           STRING_TYPE),
    // [GNU] --filter
    OPTION("", "--filter", "write to shell COMMAND; file name is $FILE",
           STRING_TYPE),
    // [GNU] -e, --elide-empty-files
    OPTION("-e", "--elide-empty-files", "do not generate empty output files"),
    // [GNU] --verbose
    OPTION("", "--verbose",
           "print a diagnostic just before each output file is opened"),
    // [GNU] -t, --separator
    OPTION("-t", "--separator",
           "use SEP instead of newline as the record separator; '\\0' (zero) "
           "specifies the NUL character",
           STRING_TYPE),
    // [GNU] -u, --unbuffered
    OPTION("-u", "--unbuffered",
           "immediately copy input to output with '-n r/...'"),
    // [GNU] -NUMBER: obsolete shorthand for -l NUMBER; hidden like GNU.
    // #1519: the line count is a parse_n_units quantity, so -NUM uses
    // the parser's unsigned type (the int64 read saturates the band).
    OPTION("-NUM", "", "", UINT_TYPE),
    // [GNU] ---io-blksize=SIZE: hidden debugging option (triple dash)
    OPTION("", "---io-blksize", "", STRING_TYPE)};

REGISTER_COMMAND(
    split, "split", "split [OPTION]... [INPUT [PREFIX]]",
    "Output fixed-size pieces of INPUT to PREFIXaa, PREFIXab, ...\n"
    "\n"
    "By default, split puts 1000 lines of INPUT (or stdin) into each output "
    "file.\n"
    "\n"
    "Mandatory arguments to long options are mandatory for short options too.\n"
    "\n"
    "SIZE may have a multiplier suffix: b for 512, K for 1K, M for 1M, G for "
    "1G, etc.\n"
    "\n"
    "Note: This implementation supports common GNU line, byte, line-byte, "
    "number, filter, separator, and suffix options.",
    "  split -l 1000 largefile.txt\n"
    "  split -b 100M largefile.txt\n"
    "  split -C 64K log.txt chunk-\n"
    "  split -n 5 largefile.txt\n"
    "  split -d -a 3 largefile.txt part\n"
    "  split --filter='gzip > $FILE.gz' -b 1M input.dat\n"
    "  split -t '\\0' null-delimited.txt\n"
    "  split -b 1M -x --additional-suffix=.bin input.dat output",
    "csplit(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", SPLIT_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("split", ctx.raw_args);
}
