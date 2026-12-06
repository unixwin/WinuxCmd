// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Registration for env; the semantics live in the rust2
///   library (#1488 mechanical replacement).
/// @Version: 0.2.0
/// @License: MIT
/// @Copyright: Copyright ? 2026 WinuxCmd
#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr ENV_OPTIONS = std::array{
    // [GNU]
    OPTION("-i", "--ignore-environment", "start with an empty environment"),
    // [GNU]
    OPTION("-u", "--unset", "remove variable from the environment",
           STRING_TYPE),
    // [GNU]
    OPTION("-0", "--null", "end each output line with NUL, not newline"),
    // [EXT] -f/--file: WinuxCmd extension, not in GNU coreutils
    OPTION("-f", "--file",
           "read and set variables from a .env-style configuration file",
           STRING_TYPE),
    // [GNU]
    OPTION("-S", "--split-string",
           "process and split S into separate arguments; useful for shebang",
           STRING_TYPE),
    // [EXT] -a/--argv0: WinuxCmd extension, not in GNU coreutils
    OPTION("-a", "--argv0", "pass STRING as argv[0] to the command",
           STRING_TYPE),
    // [GNU]
    OPTION("-C", "--chdir", "change working directory", STRING_TYPE),
    // [GNU]
    OPTION("", "--default-signal", "reset handling of SIG to its default",
           OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("", "--ignore-signal", "set handling of SIG to do nothing",
           OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("", "--block-signal", "block delivery of SIG to COMMAND",
           OPTIONAL_STRING_TYPE),
    // [GNU]
    OPTION("", "--list-signal-handling", "list non default signal handling"),
    // [GNU]
    OPTION("-v", "--debug", "print extra information about the processing")};
REGISTER_COMMAND(
    env, "env", "env [OPTION]... [NAME=VALUE]... [COMMAND [ARG]...]",
    "Set each NAME to VALUE in the environment and print the\n"
    "resulting environment, or run COMMAND in that environment.\n"
    "\n"
    "  -f, --file           read variables from a .env-style file\n"
    "  -S, --split-string   process and split S into arguments\n"
    "  -a, --argv0          pass STRING as argv[0] to command\n"
    "  -C, --chdir          change working directory\n"
    "\n"
    "Signal options (accepted, limited Windows support):\n"
    "  --default-signal     reset handling of SIG to default\n"
    "  --ignore-signal      set handling of SIG to do nothing\n"
    "  --block-signal       block delivery of SIG to COMMAND\n"
    "  --list-signal-handling  list non default signal handling",
    "  env\n"
    "  env -i FOO=bar\n"
    "  env -f .env command\n"
    "  env -u PATH\n"
    "  env -S '-i FOO=bar command args'\n"
    "  env -a 'myname' command\n"
    "  env -C /tmp command",
    "printenv(1), which(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd",
    ENV_OPTIONS) {
  // #1488 mechanical replacement: the semantics live in the rust2 library
  // (rust2/crates/winux-cmds/src/env.rs, env_cmd); the C++ side keeps only
  // this registration. ctx.raw_args passes the operands verbatim because
  // GNU env.c parses with a leading-'+' getopt (options stop at the first
  // operand) and re-runs the whole scan itself after -S expands; the Rust
  // module owns both boundaries.
  //
  // env reads no stdin. It spawns its child itself, with the explicit
  // environment and cwd, because GNU's putenv order is observable in the
  // child's environ and std::process::Command cannot express it.
  return winux::rust2::run_command("env", ctx.raw_args);
}