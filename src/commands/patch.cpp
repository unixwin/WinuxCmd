// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for patch command (GNU patch 2.7.6 engine
///               semantics).
/// @Version: 0.2.0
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

// ======================================================
// Options (constexpr)
// ======================================================

auto constexpr PATCH_OPTIONS = std::array{
    // [GNU] -p, --strip=NUM: strip NUM leading components from file names.
    // STRING_TYPE so the value is validated by patch's own
    // numeric_string clone (GNU wording), not the framework parser.
    OPTION("-p", "--strip", "strip NUM leading components from file names",
           STRING_TYPE),
    // [GNU] -i, --input=FILE: read patch from FILE
    OPTION("-i", "--input", "read patch from FILE", STRING_TYPE),
    // [GNU] -z, --suffix=SUF: set backup suffix (default ".orig")
    OPTION("-z", "--suffix", "set backup suffix", STRING_TYPE),
    // [GNU] -R, --reverse: assume patch was created with old and new swapped
    OPTION("-R", "--reverse",
           "assume patch was created with old and new files swapped"),
    // [GNU] -N, --forward: skip patches that seem to be reversed or already
    // applied
    OPTION("-N", "--forward",
           "skip patches that seem reversed or already applied"),
    // [GNU] -b, --backup: make backup files
    OPTION("-b", "--backup", "back up the original file"),
    // [GNU] --dry-run: don't actually change any files
    OPTION("", "--dry-run", "do not actually change any files"),
    // [GNU] -d, --directory=DIR: change to DIR first
    OPTION("-d", "--directory", "change to DIR first", STRING_TYPE),
    // [GNU] -D, --ifdef=WORD: use WORD to patch files
    OPTION("-D", "--ifdef", "use WORD to patch files", STRING_TYPE),
    // [GNU] -E, --remove-empty-files: remove empty output files
    OPTION("", "--remove-empty-files", "remove empty output files"),
    // [GNU] -f, --force: force this patch, even if it seems reversed
    OPTION("-f", "--force", "force this patch, even if it seems reversed"),
    // [GNU] -F, --fuzz=NUM: set maximum fuzz factor (default 2).
    // STRING_TYPE for the same numeric_string reason as -p.
    OPTION("-F", "--fuzz", "set maximum fuzz factor", STRING_TYPE),
    // [GNU] -o, --output=FILE: output to FILE instead of the patched file
    OPTION("-o", "--output", "output to FILE instead of the patched file",
           STRING_TYPE),
    // [GNU] --backup-if-mismatch: backup if patch does not match exactly
    OPTION("", "--backup-if-mismatch",
           "backup if patch does not match exactly"),
    // [GNU] --no-backup-if-mismatch: don't backup if patch matches exactly
    OPTION("", "--no-backup-if-mismatch", "don't backup if patch matches"),
    // [GNU] -r, --reject-file=FILE: output rejects to FILE
    OPTION("-r", "--reject-file", "output rejects to FILE", STRING_TYPE),
    // [GNU] --reject-format=FORMAT: produce output in FORMAT
    OPTION("", "--reject-format", "produce output in FORMAT", STRING_TYPE),
    // [GNU] -s, --silent, --quiet: work silently unless an error occurs
    // (there is no -q)
    OPTION("-s", "--silent", "work silently unless an error occurs"),
    OPTION("", "--quiet", "work silently unless an error occurs"),
    // [GNU] -t, --batch: same as --force, with diagnostics
    OPTION("-t", "--batch", "same as --force, with diagnostics"),
    // [GNU] -T, --set-time: set the patch's modification time
    OPTION("-T", "--set-time", "set the patch's modification time"),
    // [GNU] -Z, --set-utc: set the patch's modification time to UTC
    OPTION("-Z", "--set-utc", "set the patch's modification time to UTC"),
    // [GNU] -u, --unified: interpret the patch as unified diff
    OPTION("-u", "--unified", "interpret the patch as unified diff"),
    // [GNU] -l, --ignore-whitespace: ignore whitespace runs when matching
    // (issue #1381)
    OPTION("-l", "--ignore-whitespace", "ignore whitespace runs when matching"),
    // [GNU] -c/-n/-e, --context/--normal/--ed: force the input format.
    OPTION("-c", "--context", "interpret the patch as a context diff"),
    OPTION("-n", "--normal", "interpret the patch as a normal diff"),
    OPTION("-e", "--ed", "interpret the patch as an ed script"),
    // [GNU] -V, --version-control: backup naming style (issue #1381)
    OPTION("-V", "--version-control", "use STYLE for backup file names",
           STRING_TYPE),
    // [GNU] --prefix / --basename-prefix: rename backups (issue #1381)
    OPTION("-B", "--prefix", "prefix backup file names with PREFIX",
           STRING_TYPE),
    OPTION("-Y", "--basename-prefix",
           "prefix backup file basenames with PREFIX", STRING_TYPE),
    // [GNU] --quoting-style: quote file names in diagnostics (issue #1381)
    OPTION("", "--quoting-style", "quote file names in diagnostics",
           STRING_TYPE),
    // [GNU] -g, --get: fetch from RCS/SCCS when positive, ask when
    // negative
    OPTION("-g", "--get", "get files from RCS or SCCS if NUM is positive",
           STRING_TYPE),
    // [GNU] --read-only: how to treat read-only files (issue #1381)
    OPTION("", "--read-only",
           "how to handle read-only files: ignore, "
           "warn, or fail",
           STRING_TYPE),
    // [GNU] -v is --version; --verbose has no short form
    OPTION("-v", "--version", "output version info"),
    OPTION("", "--verbose", "print verbose output"),
    // [GNU] -m, --merge[=STYLE]: conflict markers instead of rejects
    OPTION("-m", "--merge", "merge using conflict markers", STRING_TYPE),
    // [GNU] -x, --debug=NUM and --follow-symlinks
    OPTION("-x", "--debug", "set debugging options", STRING_TYPE),
    OPTION("", "--follow-symlinks", "patch the targets of symbolic links"),
    // [GNU] --binary: read and write in binary mode
    OPTION("", "--binary", "read and write in binary mode"),
    // [GNU] --posix: conform to POSIX standard
    OPTION("", "--posix", "conform to POSIX standard"),
    // [GNU] --strip-trailing-slashes is accepted for compatibility.
    OPTION("", "--strip-trailing-slashes",
           "strip trailing slashes from file names")};

REGISTER_COMMAND(
    patch,
    /* cmd_name */ "patch",
    /* cmd_synopsis */ "patch [OPTION]... [ORIGFILE [PATCHFILE]]",
    /* cmd_desc */
    "Apply a diff file to an original.\n"
    "Apply a patch (unified diff) to one or more original files, following "
    "GNU patch semantics: multi-file patches, offset and fuzz search, "
    "reject files, and backup-if-mismatch behavior.",
    /* examples */
    "  patch < changes.diff\n"
    "  patch -p1 < changes.diff\n"
    "  patch -i patch.txt original.c\n"
    "  patch -b -z .bak < changes.diff",
    /* see_also */ "diff, diff3",
    /* author */ "WinuxCmd",
    /* copyright */ "Copyright © 2026 WinuxCmd",
    /* options */ PATCH_OPTIONS) {
  // #1488 mechanical replacement: engine lives in
  // rust2/crates/winux-cmds/src/patch.rs. The library owns the getopt_long
  // grammar, --help and --version (#1968), so ctx.raw_args reaches it
  // verbatim (option_policy_for_command "patch": all_args_are_positionals).
  return winux::rust2::run_command_with_stdin_streaming("patch", ctx.raw_args);
}
