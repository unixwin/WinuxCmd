// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for u2d command.
/// @Version: 0.1.0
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

// [dos2unix 7.5.4] The family parser in
// rust2/crates/winux-cmds/src/line_endings.rs owns argv: core:command_context
// keeps the generic parser and the dispatcher's --help/--version pre-passes
// down for all four faces, so this table is registration metadata for
// completion and `winuxcmd help` only - the product's own --help text is
// upstream's and is printed by the rust2 body under this face's name. It
// lists every file-affecting spelling the parser accepts (its parse_options
// matches whole spellings, no abbreviations); -h/--help and -V/--version are
// not declared here because format_help_text synthesizes those two rows.
// Descriptions stay empty on the undeclared rows, which is the parser-sentinel
// convention of format_help_text (cmd_meta.cppm): each described row would
// also mint a command.u2d.option.* catalog key for text upstream already
// ships in its usage block.
auto constexpr U2D_OPTIONS = std::array{
    // [EXT]
    OPTION("-v", "--verbose", "print a message for each file", BOOL_TYPE),
    OPTION("", "--allow-chown", ""),
    OPTION("-ascii", "", ""),
    OPTION("-iso", "", ""),
    OPTION("-1252", "", ""),
    OPTION("-437", "", ""),
    OPTION("-850", "", ""),
    OPTION("-860", "", ""),
    OPTION("-863", "", ""),
    OPTION("-865", "", ""),
    OPTION("-7", "", ""),
    OPTION("-b", "--keep-bom", ""),
    OPTION("-c", "--convmode", "", STRING_TYPE),
    OPTION("-e", "--add-eol", ""),
    OPTION("", "--no-add-eol", ""),
    OPTION("-f", "--force", ""),
    OPTION("-i", "--info", "", OPTIONAL_STRING_TYPE),
    OPTION("-k", "--keepdate", ""),
    OPTION("-L", "--license", ""),
    OPTION("-l", "--newline", ""),
    OPTION("-m", "--add-bom", ""),
    OPTION("-n", "--newfile", ""),
    OPTION("", "--no-allow-chown", ""),
    OPTION("-O", "--to-stdout", ""),
    OPTION("-o", "--oldfile", ""),
    OPTION("-q", "--quiet", ""),
    OPTION("-r", "--remove-bom", ""),
    OPTION("-s", "--safe", ""),
    OPTION("-u", "--keep-utf16", ""),
    OPTION("-ul", "--assume-utf16le", ""),
    OPTION("-ub", "--assume-utf16be", ""),
    OPTION("-F", "--follow-symlink", ""),
    OPTION("-R", "--replace-symlink", ""),
    OPTION("-S", "--skip-symlink", "")};

REGISTER_COMMAND(u2d,
                 /* name */
                 "u2d",

                 /* synopsis */
                 "u2d [OPTION]... [FILE]...",
                 "Convert Unix line endings to DOS line endings.\n"
                 "\n"
                 "Replace LF (\\n) with CRLF (\\r\\n) in each named file, or\n"
                 "convert standard input when no FILE is named. u2d is the\n"
                 "short name of unix2dos, so the full dos2unix 7.5.4 grammar\n"
                 "is accepted: -n/--newfile writes a separate output file,\n"
                 "-o/--oldfile rewrites in place, -O/--to-stdout writes the\n"
                 "conversion to standard output, -k/--keepdate keeps the file\n"
                 "date, -f/--force converts binary files and -s/--safe skips\n"
                 "them, -q/--quiet and -v/--verbose set the message level,\n"
                 "-e/--add-eol adds a final line break and --no-add-eol\n"
                 "leaves it out, -l/--newline adds an extra newline,\n"
                 "-b/--keep-bom keeps the Byte Order Mark (the unix2dos\n"
                 "default), -r/--remove-bom drops it and -m/--add-bom adds\n"
                 "one, -c/--convmode ascii|7bit|iso|mac selects the\n"
                 "conversion mode, the -437/-850/-860/-863/-865/-1252\n"
                 "switches select a code page, -u/-ul/-ub handle UTF-16\n"
                 "input (converted to UTF-8 unless -u is given), -i/--info\n"
                 "reports file information, -F/-R/-S set the symbolic-link\n"
                 "policy, --allow-chown and --no-allow-chown are accepted\n"
                 "for compatibility (ownership is not modelled on Windows),\n"
                 "and -L/--license prints the software license.",
                 "  u2d file.txt\n"
                 "  u2d -v *.txt\n"
                 "  cat unix_file.txt | u2d > dos_file.txt",

                 /* see also */
                 "d2u(1), unix2dos(1), dos2unix(1)", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", U2D_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("u2d", ctx.raw_args);
}
