// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - @contributor1 caomengxuan666 2507560089@qq.com
/// @Description: Implementation for diff.
/// @Version: 0.2.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr DIFF_OPTIONS = std::array{
    OPTION("", "--normal", "output a normal diff (the default)"),
    OPTION("-q", "--brief", "report only when files differ"),
    OPTION("-s", "--report-identical-files",
           "report when two files are the same"),
    OPTION("-c", "--context", "output NUM (default 3) lines of copied context",
           OPTIONAL_UINT_CLAMP_TYPE),
    OPTION("-C", "", "output NUM lines of copied context", UINT_CLAMP_TYPE),
    OPTION("-u", "--unified", "output NUM (default 3) lines of unified context",
           OPTIONAL_UINT_CLAMP_TYPE),
    OPTION("-U", "", "output NUM lines of unified context", UINT_CLAMP_TYPE),
    OPTION("-NUM", "", "", UINT_CLAMP_TYPE),
    OPTION("-e", "--ed", "output an ed script"),
    OPTION("-f", "--forward-ed", "output an ed script for the second file"),
    OPTION("-n", "--rcs", "output an RCS format diff"),
    OPTION("-y", "--side-by-side", "output in two columns"),
    OPTION("-W", "--width", "output at most NUM (default 130) print columns",
           INT_TYPE),
    OPTION("", "--left-column", "output only the left column of common lines"),
    OPTION("", "--suppress-common-lines", "do not output common lines"),
    OPTION("-p", "--show-c-function",
           "show which C function each change is in"),
    OPTION("-F", "--show-function-line",
           "show the most recent line matching RE", STRING_TYPE),
    OPTION("", "--label", "use LABEL instead of file name and timestamp",
           STRING_TYPE),
    OPTION("-t", "--expand-tabs", "expand tabs to spaces in output"),
    OPTION("-T", "--initial-tab", "make tabs line up by prepending a tab"),
    OPTION("", "--tabsize", "tab stops every NUM (default 8) print columns",
           INT_TYPE),
    OPTION("", "--suppress-blank-empty",
           "suppress space or tab before empty output lines"),
    OPTION("-l", "--paginate", "pass output through 'pr' to paginate it"),
    OPTION("-r", "--recursive", "recursively compare any subdirectories found"),
    OPTION("", "--no-dereference", "don't follow symbolic links"),
    OPTION("-N", "--new-file", "treat absent files as empty"),
    OPTION("", "--unidirectional-new-file",
           "treat absent first files as empty"),
    OPTION("", "--ignore-file-name-case",
           "ignore case when comparing file names"),
    OPTION("", "--no-ignore-file-name-case",
           "consider case when comparing file names"),
    OPTION("-x", "", "exclude files that match PAT", STRING_TYPE),
    OPTION("-X", "", "exclude files that match any pattern in FILE",
           STRING_TYPE),
    OPTION("-S", "", "start with FILE when comparing directories", STRING_TYPE),
    OPTION("", "--from-file",
           "compare FILE1 to all operands; FILE1 can be a directory",
           STRING_TYPE),
    OPTION("", "--to-file",
           "compare all operands to FILE2; FILE2 can be a directory",
           STRING_TYPE),
    OPTION("-i", "--ignore-case", "ignore case differences in file contents"),
    OPTION("-E", "--ignore-tab-expansion",
           "ignore changes due to tab expansion"),
    OPTION("-Z", "--ignore-trailing-space", "ignore white space at line end"),
    OPTION("-b", "--ignore-space-change",
           "ignore changes in the amount of white space"),
    OPTION("-w", "--ignore-all-space", "ignore all white space"),
    OPTION("-B", "--ignore-blank-lines",
           "ignore changes where lines are all blank"),
    OPTION("-I", "--ignore-matching-lines",
           "ignore changes where all lines match RE", STRING_TYPE),
    OPTION("-a", "--text", "treat all files as text"),
    OPTION("", "--strip-trailing-cr",
           "strip trailing carriage return on input"),
    OPTION("-D", "--ifdef", "output merged file with '#ifdef NAME' diffs",
           STRING_TYPE),
    OPTION("", "--old-group-format",
           "format changed groups of lines from FILE1 with GFMT", STRING_TYPE),
    OPTION("", "--new-group-format",
           "format changed groups of lines from FILE2 with GFMT", STRING_TYPE),
    OPTION("", "--changed-group-format",
           "format a group of differing lines with GFMT", STRING_TYPE),
    OPTION("", "--unchanged-group-format",
           "format a group of unchanged lines with GFMT", STRING_TYPE),
    OPTION("", "--line-format", "format all input lines with LFMT",
           STRING_TYPE),
    OPTION("", "--old-line-format", "format lines from FILE1 with LFMT",
           STRING_TYPE),
    OPTION("", "--new-line-format", "format lines from FILE2 with LFMT",
           STRING_TYPE),
    OPTION("", "--unchanged-line-format", "format common lines with LFMT",
           STRING_TYPE),
    OPTION("-d", "--minimal",
           "try hard to find a smaller set of changes"),
    OPTION("", "--horizon-lines",
           "keep NUM lines of the common prefix and suffix", INT_TYPE),
    OPTION("", "--speed-large-files",
           "assume large files and many scattered small changes"),
    OPTION("", "--color",
           "color output; WHEN is 'never', 'always', or 'auto'",
           OPTIONAL_STRING_TYPE),
    OPTION("", "--palette",
           "the colors to use when --color is active"),
    OPTION("", "--binary", "read and write data as binary"),
    // #2004 items 1-2: --diff-program is diff3's option and --exclude-dir
    // belongs to grep/rg — pristine GNU diffutils registers neither, and the
    // wired rust2 body rejects both spellings like the oracle (rc 2). The
    // directory-recursion exclusion is GNU's own --exclude=PATTERN / -X
    // FILE, which stay registered here.
    OPTION("", "--exclude", "alias for -x, exclude files that match PATTERN",
           STRING_TYPE),
    OPTION("", "--exclude-from",
           "alias for -X, exclude files matching pattern in FILE", STRING_TYPE)};

REGISTER_COMMAND(
    diff, "diff", "diff [OPTION]... FILES", "Compare files line by line.\n",
    "  diff -u old.txt new.txt    Unified diff with 3 context lines\n"
    "  diff -y f1 f2              Two-column side-by-side comparison\n"
    "  diff -r dir1 dir2          Recursively compare directories",
    "cmp(1), diff3(1), sdiff(1), patch(1)", "caomengxuan666",
    "Copyright © 2026 WinuxCmd", DIFF_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("diff", ctx.raw_args);
}
