// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for tree command.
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

auto constexpr TREE_OPTIONS = std::array{
    // [EXT] -a, --all
    OPTION("-a", "--all", "all files are listed"),
    // [EXT] -d
    OPTION("-d", "", "list directories only"),
    // [EXT] -L
    OPTION("-L", "", "max display depth of the directory tree", INT_TYPE),
    // [EXT] -f
    OPTION("-f", "", "print the full path prefix for each file"),
    // [EXT] -I
    OPTION("-I", "", "do not list files that match the given pattern",
           STRING_TYPE),
    // [EXT] -P
    OPTION("-P", "", "list only those files that match the given pattern",
           STRING_TYPE),
    // [EXT] -C
    OPTION("-C", "", "colorize the output"),
    // [EXT] -s
    OPTION("-s", "", "print the size in bytes of each file"),
    // [EXT] -h (short only: tree 2.1.1 has no --human-readable)
    OPTION("-h", "",
           "print the size in a more human readable way (implies -s)"),
    // [EXT] -t
    OPTION("-t", "", "sort files by last modification time"),
    // [EXT] -o
    OPTION("-o", "", "output to file instead of stdout", STRING_TYPE)};

REGISTER_COMMAND(
    tree,
    /* cmd_name */ "tree",
    /* cmd_synopsis */ "list contents of directories in a tree-like format",
    /* cmd_desc */
    "tree is a recursive directory listing program that produces a depth "
    "indented\n"
    "listing of files. Color is supported ala dircolors if the LS_COLORS "
    "environment\n"
    "variable is set, outputting to tty.\n\n"
    "With no arguments, tree lists the files in the current directory. When "
    "directory\n"
    "arguments are given, tree lists all the files and/or directories found in "
    "the\n"
    "given directories each in turn. Upon completion of listing all "
    "files/directories\n"
    "found, tree returns the total number of files and/or directories "
    "listed.\n\n"
    "By default, when a symbolic link is encountered, the path that the "
    "symbolic link\n"
    "refers to is printed after the name of the link in the format:\n"
    "    name -> real-path\n\n"
    "If the -f option is given, then each entry is printed with its full path "
    "prefix.",
    /* examples */
    "  tree              # List files in current directory\n"
    "  tree -L 2         # List with depth limit of 2\n"
    "  tree -d           # List directories only\n"
    "  tree -a           # List all files including hidden\n"
    "  tree -f           # Print full paths\n"
    "  tree -I '*.tmp'   # Exclude tmp files\n"
    "  tree -P '*.cpp'   # Only show cpp files\n"
    "  tree -C           # Colorize output\n"
    "  tree -s           # Show file sizes\n"
    "  tree -t           # Sort by modification time\n"
    "  tree -o out.txt   # Output to file\n"
    "  tree /path/to/dir # List specific directory",
    /* see_also */ "ls, find, du",
    /* author */ "WinuxCmd",
    /* copyright */ "Copyright © 2026 WinuxCmd",
    /* options */
    TREE_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/tree.rs, tree_cmd).
  return winux::rust2::run_command("tree", ctx.raw_args);
}
