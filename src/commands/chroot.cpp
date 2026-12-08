/*
 *  Copyright © 2026 WinuxCmd
 */
#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr CHROOT_OPTIONS = std::array{
    // GNU 9.4 declares no short chroot options: -g/-u are long-only, and the
    // rust2 body rejects the short spellings ("invalid option -- 'g'").
    OPTION("", "--groups", "specify supplementary groups", STRING_TYPE),
    OPTION("", "--userspec", "specify user and group", STRING_TYPE),
    OPTION("", "--skip-chdir", "do not change working directory to '/'"),
};

// The rust2 body (rust2/crates/winux-cmds/src/chroot.rs) owns every option
// parse, diagnostic and exit status; the C++ side keeps only this
// registration. ctx.raw_args carries the command line verbatim for the rust2
// getopt layer, and the pass-nothing run_command contract keeps fd 0
// untouched. The 1.x build_config/run helpers are deleted because the rust2
// body supersedes both (GNU 9.4 texts, errno-specific diagnostics, 125).

REGISTER_COMMAND(
    chroot, "chroot", "chroot [OPTION] NEWROOT [COMMAND [ARG]...]",
    "Run COMMAND with root directory set to NEWROOT.\n"
    "\n"
    "WinuxCmd accepts the GNU-compatible command line surface for chroot, but\n"
    "Windows does not provide a safe equivalent to POSIX chroot semantics.\n"
    "This command therefore acts as a compatibility placeholder and reports\n"
    "that changing the root directory is not supported on Windows.",
    "  chroot C:\\jail cmd.exe /c echo hi\n"
    "  chroot --userspec=user:group C:\\jail cmd.exe /c echo hi\n"
    "  chroot --skip-chdir / cmd.exe /c echo hi",
    "runcon(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", CHROOT_OPTIONS) {
  return winux::rust2::run_command("chroot", ctx.raw_args);
}
