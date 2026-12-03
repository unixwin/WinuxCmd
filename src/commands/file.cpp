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
#include "core/command_macros.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;
using namespace std::string_view_literals;

/**
 * @brief FILE command options definition
 *
 * The option table of file 5.45 (src/file_opts.h). The wired rust2 body
 * (rust2/crates/winux-cmds/src/file.rs, #1984) parses argv itself with
 * file's getopt_long loop; this table drives the branded help only.
 */
auto constexpr FILE_OPTIONS = std::array{
    // [GNU]
    OPTION("-v", "--version", "output version information and exit"),
    // [DIFFERS] the magic database is built in; -m only checks that the
    // named files exist
    OPTION("-m", "--magic-file",
           "use LIST as a colon-separated list of magic number files",
           STRING_TYPE),
    // [GNU] gzip and zip members are inflated; other compressors are
    // described, not unpacked
    OPTION("-z", "--uncompress", "try to look inside compressed files"),
    // [GNU]
    OPTION("-Z", "--uncompress-noreport",
           "only print the contents of compressed files"),
    // [GNU]
    OPTION("-b", "--brief", "do not prepend filenames to output lines"),
    // [DIFFERS] reports on the built-in database
    OPTION("-c", "--checking-printout",
           "print the parsed form of the magic file, use in conjunction with "
           "-m to debug a new magic file before installing it"),
    // [GNU]
    OPTION("-e", "--exclude",
           "exclude TEST from the list of test to be performed for file",
           STRING_TYPE),
    // [GNU]
    OPTION("", "--exclude-quiet", "like exclude, but ignore unknown tests",
           STRING_TYPE),
    // [GNU]
    OPTION("-f", "--files-from", "read the filenames to be examined from FILE",
           STRING_TYPE),
    // [GNU]
    OPTION("-F", "--separator", "use string as separator instead of `:'",
           STRING_TYPE),
    // [GNU]
    OPTION("-i", "--mime",
           "output MIME type strings (--mime-type and --mime-encoding)"),
    // [GNU]
    OPTION("", "--apple", "output the Apple CREATOR/TYPE"),
    // [GNU]
    OPTION("", "--extension", "output a slash-separated list of extensions"),
    // [GNU]
    OPTION("", "--mime-type", "output the MIME type"),
    // [GNU]
    OPTION("", "--mime-encoding", "output the MIME encoding"),
    // [GNU]
    OPTION("-k", "--keep-going", "don't stop at the first match"),
    // [DIFFERS] lists the built-in database
    OPTION("-l", "--list", "list magic strength"),
    // [GNU]
    OPTION("-L", "--dereference",
           "follow symlinks (default if POSIXLY_CORRECT is set)"),
    // [GNU]
    OPTION("-h", "--no-dereference",
           "don't follow symlinks (default if POSIXLY_CORRECT is not set)"),
    // [GNU]
    OPTION("-n", "--no-buffer", "do not buffer output"),
    // [GNU]
    OPTION("-N", "--no-pad", "do not pad output"),
    // [GNU]
    OPTION("-0", "--print0", "terminate filenames with ASCII NUL"),
    // [GNU]
    OPTION("-p", "--preserve-date", "preserve access times on files"),
    // [GNU]
    OPTION("-P", "--parameter", "set file engine parameter limits",
           STRING_TYPE),
    // [GNU]
    OPTION("-r", "--raw", "don't translate unprintable chars to \\ooo"),
    // [GNU]
    OPTION("-s", "--special-files",
           "treat special (block/char devices) files as ordinary ones"),
    // [GNU] accepted; there is no system call sandbox to disable
    OPTION("-S", "--no-sandbox", "disable system call sandboxing"),
    // [DIFFERS] writes the empty compiled database for sources without
    // rules
    OPTION("-C", "--compile", "compile file specified by -m"),
    // [DIFFERS] traces the builtin tests only
    OPTION("-d", "--debug", "print debugging messages")};

// ======================================================
// Pipeline components
// ======================================================
REGISTER_COMMAND(
    file,
    /* name */
    "file",

    /* synopsis */
    "determine file type",

    /* description */
    "The file command tests each argument in an attempt to classify it.\n"
    "There are three sets of tests, performed in this order:\n"
    "filesystem tests, magic tests, and language tests.\n\n"
    "The first test that succeeds causes the file type to be printed.\n"
    "Classification follows file 5.45 and uses the file's contents and\n"
    "attributes (directory, symlink, device, regular file); the file name\n"
    "extension is never used to guess the type.\n\n"
    "The magic tests use a built-in subset of the file 5.45 magic\n"
    "database, so -m only checks that the named magic files exist.",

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
  return winux::rust2::run_command_with_stdin_streaming("file", ctx.raw_args);
}
