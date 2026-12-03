/*
 *  Copyright © 2026 WinuxCmd
 */
#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

auto constexpr SHRED_OPTIONS = std::array{
    // [GNU] -f, --force
    OPTION("-f", "--force", "ignore write-protection"),
    // [GNU] -n, --iterations (STRING: the value is a uintmax parsed
    // by the handler, not the framework's 32-bit int — #1462 S7)
    OPTION("-n", "--iterations", "overwrite N times (default 3)",
           STRING_TYPE),
    // [GNU] -u (equivalent to --remove)
    OPTION("-u", "", "truncate and remove file after overwriting"),
    // [GNU] -z, --zero
    OPTION("-z", "--zero",
           "add a final overwrite with zeros to hide shredding"),
    // [GNU] -v, --verbose
    OPTION("-v", "--verbose", "show progress"),
    // [GNU] --random-source: the file supplies the random bytes
    // (implemented in the handler; the CSPRNG is the default source)
    OPTION("", "--random-source", "use FILE as the source of random data",
           STRING_TYPE),
    // [GNU] -s, --size
    OPTION("-s", "--size", "shred only BYTES bytes instead of the whole file",
           STRING_TYPE),
    // [GNU] -x, --exact
    OPTION("-x", "--exact", "do not round file size up to the next full block"),
    // [GNU] --remove[=HOW]: HOW can be 'unlink', 'wipe', or 'wipesync'
    OPTION("", "--remove",
           "truncate and remove FILE after overwriting; HOW can be 'unlink', "
           "'wipe', or 'wipesync'",
           OPTIONAL_STRING_TYPE),
};

REGISTER_COMMAND(
    shred,
    /* cmd_name */ "shred",
    /* cmd_synopsis */ "shred [OPTION]... FILE...",
    /* cmd_desc */
    "Overwrite the specified FILE(s) repeatedly to help prevent data recovery.",
    /* examples */ "shred -v -n 5 secret.txt\nshred -f -u -z keyfile.bin",
    /* see_also */ "rm(1)",
    /* author */ "WinuxCmd",
    /* copyright */ "Copyright © 2026 WinuxCmd",
    /* options */ SHRED_OPTIONS) {
  return winux::rust2::run_command("shred", ctx.raw_args);
}
