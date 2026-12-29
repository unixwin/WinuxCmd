// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - @contributor1 caomengxuan666 2507560089@qq.com
/// @Description: Implementation for file - determine file type
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include <zlib.h>

#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;
using namespace std::string_view_literals;

/**
 * @brief FILE command options definition
 *
 * This array defines all the options supported by the file command.
 * Each option is described with its short form, long form, and description.
 * The implementation status is also indicated for each option.
 *
 * @par Options:
 * - @a -b, @a --brief: do not append filename [IMPLEMENTED]
 * - @a -h, @a --no-dereference: don't follow symlinks [IMPLEMENTED]
 * - @a -i, @a --mime: output MIME type strings [IMPLEMENTED]
 * - @a -L, @a --dereference: follow symlinks [IMPLEMENTED]
 */
auto constexpr FILE_OPTIONS = std::array{
    // [GNU]
    OPTION("-F", "--separator", "use STRING as the filename separator",
           STRING_TYPE),
    OPTION("-0", "--print0", "terminate filenames with a NUL byte"),
    OPTION("", "--mime-type", "output only the MIME type"),
    OPTION("-b", "--brief", "do not prepend filenames to output lines"),
    // [DIFFERS] checking format not meaningful on Windows; prints stub
    OPTION("-c", "--checking-printout", "print the checking format"),
    // [GNU]
    OPTION("-f", "--files-from", "read the filenames from FILE", STRING_TYPE),
    // [GNU]
    OPTION("-k", "--keep-going", "don't stop at first match"),
    // [DIFFERS] magic file not supported on Windows; prints stub
    OPTION("-m", "--magic-file", "use FILE as magic file", STRING_TYPE),
    // [GNU]
    OPTION("-h", "--no-dereference", "don't follow symlinks"),
    // [GNU]
    OPTION("-i", "--mime", "output MIME type strings"),
    // [GNU]
    OPTION("-L", "--dereference", "follow symlinks"),
    // [GNU]
    OPTION("-n", "--no-buffer", "do not buffer output"),
    // [GNU]
    OPTION("-N", "--no-pad", "do not pad output"),
    // [GNU]
    OPTION("-Z", "--uncompress-noreport",
           "report only the contents of compressed files"),
    OPTION("-z", "--uncompress", "try to decompress compressed files"),
    // [GNU] -e, --exclude TEST: exclude a test stage (may be repeated)
    OPTION("-e", "--exclude", "exclude the named test from classification",
           STRING_TYPE),
    // [GNU] --exclude-quiet TEST: like --exclude, ignoring unknown tests
    OPTION("", "--exclude-quiet", "exclude a test, ignoring unknown tests",
           STRING_TYPE),
    // [GNU] --mime-encoding: output only the character encoding
    OPTION("", "--mime-encoding", "output the MIME encoding"),
    // [DIFFERS] --extension: extensions come from the built-in signature
    // table, not from a full magic database
    OPTION("", "--extension", "output a slash-separated list of extensions"),
    // [DIFFERS] --apple: CREATOR/TYPE pairs follow the built-in table
    OPTION("", "--apple", "output the Apple CREATOR/TYPE"),
    // [GNU] -l, --list: list the built-in magic table
    OPTION("-l", "--list", "list the built-in magic table"),
    // [DIFFERS] -C, --compile: the magic database is built in
    OPTION("-C", "--compile",
           "compile a magic file [DIFFERS: not available on Windows]"),
    // [GNU] -d, --debug: print debugging messages
    OPTION("-d", "--debug", "print debugging messages")};

// The product already links zlib. Keep the bounded gzip probe in the host
// so the Rust command library needs no additional crates.
extern "C" int winux_file_inflate(const unsigned char* input, unsigned size,
                                  unsigned char* output, unsigned capacity) {
  z_stream stream{};
  stream.next_in = const_cast<Bytef*>(input);
  stream.avail_in = size;
  stream.next_out = output;
  stream.avail_out = capacity;
  if (inflateInit2(&stream, MAX_WBITS + 16) != Z_OK) return -1;
  const int status = inflate(&stream, Z_FINISH);
  const auto count = stream.total_out;
  inflateEnd(&stream);
  if (status == Z_STREAM_END || (status == Z_BUF_ERROR && count == capacity)) {
    return static_cast<int>(count);
  }
  return -1;
}

REGISTER_COMMAND(
    file,
    /* name */
    "file",

    /* synopsis */
    "determine file type",

    /* description */
    "The file command tests each argument in an attempt to classify it.\n"
    "There are three sets of tests, performed in this order:\n"
    "filesystem tests, magic number tests, and language tests.\n\n"
    "The first test that succeeds causes the file type to be printed.\n"
    "On Windows, file type detection is likewise based on the file's\n"
    "contents and attributes (directory, symlink, regular file) — the\n"
    "file name extension is never used to guess the type.\n\n"
    "--mime-encoding prints only the character encoding, --extension\n"
    "and --apple print values derived from the built-in signature\n"
    "table, and -e/--exclude TEST removes a test stage (soft, ascmagic,\n"
    "encoding or text) from the pipeline.  -l/--list prints the\n"
    "built-in magic table; -C/--compile is not available because the\n"
    "magic database is built in.",

    /* examples */
    "  file document.txt\n"
    "  file image.jpg\n"
    "  file -b script.py",

    /* see_also */
    "stat(1), ls(1)",

    /* author */
    "caomengxuan666",

    /* copyright */
    "Copyright © 2026 WinuxCmd",

    /* options */
    FILE_OPTIONS) {
  return winux::rust2::run_command("file", ctx.raw_args);
}
