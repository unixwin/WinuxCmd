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
    OPTION("-f", "--force", "change permissions to allow writing if necessary"),
    // [GNU] -n, --iterations (STRING: the value is a uintmax parsed
    // by the handler, not the framework's 32-bit int — #1462 S7)
    OPTION("-n", "--iterations", "overwrite N times instead of the default (3)",
           STRING_TYPE),
    // [GNU] -u (equivalent to --remove)
    OPTION("-u", "", "deallocate and remove file after overwriting"),
    // [GNU] -z, --zero
    OPTION("-z", "--zero",
           "add a final overwrite with zeros to hide shredding"),
    // [GNU] -v, --verbose
    OPTION("-v", "--verbose", "show progress"),
    // [GNU] --random-source: the file supplies the random bytes
    // (implemented in the handler; the CSPRNG is the default source)
    OPTION("", "--random-source", "get random bytes from FILE", STRING_TYPE),
    // [GNU] -s, --size
    OPTION("-s", "--size",
           "shred this many bytes (suffixes like K, M, G accepted)",
           STRING_TYPE),
    // [GNU] -x, --exact
    OPTION("-x", "--exact",
           "do not round file sizes up to the next full block; this is the "
           "default for non-regular files"),
    // [GNU] --remove[=HOW]: HOW can be 'unlink', 'wipe', or 'wipesync'
    OPTION("", "--remove",
           "like -u but give control on HOW to delete: 'unlink' uses a "
           "standard unlink call, 'wipe' also obfuscates the name first, "
           "'wipesync' (the default) also syncs each obfuscated byte",
           OPTIONAL_STRING_TYPE),
};

REGISTER_COMMAND(
    shred,
    /* cmd_name */ "shred",
    /* cmd_synopsis */ "shred [OPTION]... FILE...",
    /* cmd_desc */
    "Overwrite the specified FILE(s) repeatedly, in order to make it harder\n"
    "for even very expensive hardware probing to recover the data.\n"
    "\n"
    "If FILE is -, shred standard output.\n"
    "\n"
    "Delete FILE(s) if --remove (-u) is specified.  The default is not to\n"
    "remove the files because it is common to operate on device files, and\n"
    "those files usually should not be removed.\n"
    "\n"
    "CAUTION: shred assumes the file system and hardware overwrite data in\n"
    "place.  Although this is common, many platforms operate otherwise.  "
    "Also,\n"
    "backups and mirrors may contain unremovable copies that will let a\n"
    "shredded file be recovered later.",
    /* examples */ "shred -v -n 5 secret.txt\nshred -f -u -z keyfile.bin",
    /* see_also */ "rm(1)",
    /* author */ "WinuxCmd",
    /* copyright */ "Copyright © 2026 WinuxCmd",
    /* options */ SHRED_OPTIONS) {
  return winux::rust2::run_command("shred", ctx.raw_args);
}
