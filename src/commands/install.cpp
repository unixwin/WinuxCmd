// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for install.
/// @Version: 0.2.0
/// @License: MIT
/// @Copyright: Copyright ? 2026 WinuxCmd

#include "pch/pch.h"
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionType;

auto constexpr INSTALL_OPTIONS = std::array{
    OPTION("-b", "", "like --backup but does not accept an argument",
           BOOL_TYPE),
    OPTION("", "--backup", "make a backup of each existing destination file",
           OPTIONAL_STRING_TYPE),
    OPTION("-c", "", "(ignored)", BOOL_TYPE),
    OPTION("-C", "--compare",
           "compare source and destination and skip copy if identical",
           BOOL_TYPE),
    OPTION("-d", "--directory", "treat all arguments as directory names",
           BOOL_TYPE),
    OPTION("-D", "", "create all leading components of DEST except the last",
           BOOL_TYPE),
    OPTION("-g", "--group", "set group ownership", STRING_TYPE),
    OPTION("-m", "--mode", "set permission mode", STRING_TYPE),
    OPTION("-o", "--owner", "set ownership", STRING_TYPE),
    OPTION("-p", "--preserve-timestamps",
           "apply access/modification times of SOURCE files", BOOL_TYPE),
    OPTION("-s", "--strip", "strip symbol tables", BOOL_TYPE),
    OPTION("", "--debug", "print debugging information", BOOL_TYPE),
    OPTION("", "--strip-program", "program used to strip binaries",
           STRING_TYPE),
    OPTION("-S", "--suffix", "override the usual backup suffix", STRING_TYPE),
    OPTION("-t", "--target-directory", "specify the destination directory",
           STRING_TYPE),
    OPTION("-T", "--no-target-directory",
           "do not treat the last operand specially when it is a directory",
           BOOL_TYPE),
    OPTION("-v", "--verbose",
           "print the name of each directory as it is created", BOOL_TYPE),
    OPTION("", "--preserve-context", "preserve SELinux security context",
           BOOL_TYPE),
    OPTION("-Z", "",
           "set SELinux security context of destination files to default",
           BOOL_TYPE),
    OPTION("", "--context", "set SELinux security context of destination files",
           OPTIONAL_STRING_TYPE)};

REGISTER_COMMAND(
    install, "install",
    "install [OPTION]... [-T] SOURCE DEST\n"
    "  install [OPTION]... SOURCE... DIRECTORY\n"
    "  install [OPTION]... -t DIRECTORY SOURCE...",
    "Copy files and set attributes.\n"
    "\n"
    "Note: This Windows implementation supports copying, compare-and-skip,\n"
    "timestamp preservation, and selected destination handling. Ownership,\n"
    "group, strip, and SELinux context handling remain limited on Windows.",
    "  install source.txt dest.txt\n"
    "  install -b file.txt backup/\n"
    "  install -v src/*.txt /target/\n"
    "  install -d /tmp/dir",
    "cp(1), mv(1)", "WinuxCmd", "Copyright ? 2026 WinuxCmd", INSTALL_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("install", ctx.raw_args);
}
