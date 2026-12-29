// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for cpio command.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr CPIO_OPTIONS =
    // [GNU]
    std::array{
        OPTION("-o", "--create", "create archive"),
        // [GNU]
        OPTION("-i", "--extract", "extract archive"),
        // [GNU]
        OPTION("-t", "--list", "list archive contents"),
        // [GNU]
        OPTION("-p", "--pass-through", "run in copy-pass mode"),
        // [GNU]
        OPTION("-d", "--make-directories",
               "create leading directories where needed"),
        // [GNU]
        OPTION("-m", "--preserve-modification-time",
               "preserve modification time"),
        // [GNU]
        OPTION("-u", "--unconditional",
               "replace files unconditionally (default: an existing file "
               "that is newer or same age is not replaced)"),
        // [GNU]
        OPTION("-v", "--verbose", "verbose output"),
        // [GNU]
        OPTION("", "--quiet", "do not print the number of blocks copied"),
        // [GNU]
        OPTION("-F", "--file", "use given archive FILE instead of stdin/stdout",
               STRING_TYPE),
        // [GNU]
        OPTION("-H", "--format", "use given archive FORMAT", STRING_TYPE),
        // [GNU]
        OPTION("-R", "--owner", "set the ownership of all files", STRING_TYPE),
        OPTION("-A", "--append", "append to an existing archive"),
        OPTION("", "--absolute-filenames",
               "do not strip leading '/' characters from file names"),
        OPTION("-B", "", "set the I/O block size to 5120 bytes"),
        OPTION("", "--block-size",
               "set the I/O block size to BLOCK-SIZE x 512 bytes",
               STRING_TYPE),
        OPTION("-L", "--dereference", "dereference symbolic links"),
        OPTION("", "--device-independent",
               "write device-independent (reproducible) archives"),
        OPTION("", "--reproducible",
               "write device-independent (reproducible) archives"),
        OPTION("-D", "--directory", "change to directory DIR", STRING_TYPE),
        OPTION("-V", "--dot", "print a dot for each file processed"),
        OPTION("-a", "--reset-access-time",
               "reset access times of input files")};

REGISTER_COMMAND(
    cpio,
    /* name */
    "cpio",

    /* synopsis */
    "cpio [OPTION]",

    /* description */
    "Copy files to and from archives.\n"
    "Copy files to and from cpio archives in the new ASCII formats\n"
    "(newc 070701, crc 070702 with checksum verification). Supports\n"
    "creating, extracting, listing archive contents, and copy-pass\n"
    "mode (-p).",

    /* examples */
    "  find . | cpio -o > archive.cpio\n"
    "  find . | cpio -o -H crc > archive.cpio\n"
    "  cpio -i < archive.cpio\n"
    "  cpio -t < archive.cpio\n"
    "  cpio -idmv < archive.cpio",

    /* see_also */
    "tar(1), pax(1)",

    /* author */
    "WinuxCmd",

    /* copyright */
    "Copyright © 2026 WinuxCmd",

    /* options */
    CPIO_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/cpio.rs, cpio_cmd). The library owns
  // cpio's argp grammar (#1959), so ctx.raw_args reaches it verbatim
  // (option_policy_for_command "cpio": all_args_are_positionals). stdin
  // is pulled through the streaming entry: it carries the name list or
  // the archive, and a -F/-I archive run never touches fd 0.
  return winux::rust2::run_command_with_stdin_streaming("cpio",
                                                        ctx.raw_args);
}
