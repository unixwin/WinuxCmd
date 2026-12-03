// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for column.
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

auto constexpr COLUMN_OPTIONS = std::array{
    // [GNU] util-linux column.c longopts (column.c:796-826) and
    // optstring "C:c:dE:eH:hi:Jl:LN:n:mO:o:p:R:r:s:T:tVW:x"
    // (column.c:843).  The previously invented bindings (-x as
    // --output-fields, -e as --table-empty, -E as --table-noescape,
    // -N as --table-no-trunc, --output-width reading --columns) are
    // gone; every letter now means what column.c says it means.
    OPTION("-c", "--output-width", "width of output in number of characters",
           STRING_TYPE),
    OPTION("", "--columns", "width of output in number of characters",
           STRING_TYPE),  // deprecated alias of --output-width (column.c:798)
    OPTION("-x", "--fillrows", "fill rows before columns", BOOL_TYPE),
    OPTION("-t", "--table", "create a table", BOOL_TYPE),
    OPTION("-J", "--json", "use JSON output format for table", BOOL_TYPE),
    OPTION("-L", "--keep-empty-lines", "don't ignore empty lines", BOOL_TYPE),
    OPTION("", "--table-empty-lines", "don't ignore empty lines",
           BOOL_TYPE),  // deprecated alias (column.c:819)
    OPTION("-s", "--separator", "possible table delimiters", STRING_TYPE),
    OPTION("-o", "--output-separator",
           "columns separator for table output (default is two spaces)",
           STRING_TYPE),
    OPTION("-N", "--table-columns", "comma separated columns names",
           STRING_TYPE),
    OPTION("-C", "--table-column", "define column properties", STRING_TYPE),
    OPTION("-l", "--table-columns-limit", "maximal number of input columns",
           STRING_TYPE),
    OPTION("-n", "--table-name", "table name for JSON output", STRING_TYPE),
    OPTION("-O", "--table-order", "specify order of output columns",
           STRING_TYPE),
    OPTION("-E", "--table-noextreme",
           "don't count long text from the columns to column width",
           STRING_TYPE),
    OPTION("-d", "--table-noheadings", "don't print header", BOOL_TYPE),
    OPTION("-e", "--table-header-repeat", "repeat header for each page",
           BOOL_TYPE),
    OPTION("-m", "--table-maxout", "fill all available space", BOOL_TYPE),
    OPTION("-H", "--table-hide", "don't print the columns", STRING_TYPE),
    OPTION("-R", "--table-right", "right align text in these columns",
           STRING_TYPE),
    OPTION("-T", "--table-truncate",
           "truncate text in the columns when necessary", STRING_TYPE),
    OPTION("-W", "--table-wrap", "wrap text in the columns when necessary",
           STRING_TYPE),
    OPTION("-r", "--tree", "column to use tree-like output for the table",
           STRING_TYPE),
    OPTION("-i", "--tree-id", "line ID to specify child-parent relation",
           STRING_TYPE),
    OPTION("-p", "--tree-parent", "parent to specify child-parent relation",
           STRING_TYPE),
    OPTION("-V", "--version", "output version information and exit",
           BOOL_TYPE),
    OPTION("-h", "--help", "display this help and exit", BOOL_TYPE)};

REGISTER_COMMAND(column, "column", "column [options] [<file>...]",
                 "Columnate lists.\n"
                 "\n"
                 " -t, --table                      create a table\n"
                 " -x, --fillrows                   fill rows before columns\n"
                 " -J, --json                       use JSON output format for table\n"
                 " -N, --table-columns <names>      comma separated columns names\n"
                 " -c, --output-width <width>       width of output in number of characters\n"
                 " -s, --separator <string>         possible table delimiters\n"
                 " -o, --output-separator <string>  columns separator for table output (default is two spaces)",
                 "  column < list.txt\n"
                 "  column -x list.txt\n"
                 "  column -t -s : /etc/passwd",
                 "col(1), colrm(1), ls(1)", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", COLUMN_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("column", ctx.raw_args);
}
