// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for dos2unix command.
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
// upstream's and is printed by the rust2 body. It lists every file-affecting
// spelling the parser accepts (its parse_options matches whole spellings, no
// abbreviations); -h/--help and -V/--version are not declared here because
// format_help_text synthesizes those two rows. Descriptions stay empty on
// the undeclared rows, which is the parser-sentinel convention of
// format_help_text (cmd_meta.cppm): each described row would also mint a
// command.dos2unix.option.* catalog key for text upstream already ships in
// its usage block.
auto constexpr DOS2UNIX_OPTIONS = std::array{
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

REGISTER_COMMAND(dos2unix,
                 /* name */
                 "dos2unix",

                 /* synopsis */
                 "dos2unix [OPTION]... [FILE]...",
                 "Convert DOS line endings to Unix line endings.\n"
                 "\n"
                 "Replace CRLF (\\r\\n) with LF (\\n) in each named file, or\n"
                 "convert standard input when no file is named. The full\n"
                 "dos2unix 7.5.4 grammar is accepted: -n/--newfile writes a\n"
                 "separate output file, -o/--oldfile rewrites in place,\n"
                 "-O/--to-stdout writes the conversion to standard output,\n"
                 "-k/--keepdate keeps the file date, -f/--force converts\n"
                 "binary files and -s/--safe skips them, -q/--quiet and\n"
                 "-v/--verbose set the message level, -e/--add-eol adds a\n"
                 "final line break and --no-add-eol leaves it out,\n"
                 "-l/--newline adds an extra newline, -b/--keep-bom,\n"
                 "-r/--remove-bom and -m/--add-bom set the Byte Order Mark,\n"
                 "-c/--convmode ascii|7bit|iso|mac selects the conversion\n"
                 "mode, the -437/-850/-860/-863/-865/-1252 switches select\n"
                 "a code page, -u/-ul/-ub handle UTF-16 input, -i/--info\n"
                 "reports file information, -F/-R/-S set the symbolic-link\n"
                 "policy, --allow-chown and --no-allow-chown are accepted\n"
                 "for compatibility (ownership is not modelled on Windows),\n"
                 "and -L/--license prints the software license.",
                 "  dos2unix file.txt\n"
                 "  dos2unix -v *.txt\n"
                 "  cat dos_file.txt | dos2unix > unix_file.txt",

                 /* see also */
                 "unix2dos(1), d2u(1), u2d(1)", "WinuxCmd",
                 "Copyright © 2026 WinuxCmd", DOS2UNIX_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("dos2unix", ctx.raw_args);
}
