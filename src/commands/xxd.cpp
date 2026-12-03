/*
 *  Copyright © 2026 WinuxCmd
 */
#include "core/command_macros.h"
#include "pch/pch.h"
import std;
import core;
import utils;
import rust2_bridge;

// Help/completion metadata only: xxd's argv grammar is owned by the wired
// rust2 body (all tokens reach it as operands, command_context.cppm #1950).
auto constexpr XXD_OPTIONS = std::array{
    // [EXT] option
    OPTION("-r", "--reverse", "reverse: convert hex to binary"),
    // [EXT] option
    OPTION("-p", "--plain", "plain hexdump"),
    // [EXT] option
    OPTION("-c", "--cols", "set bytes per line", INT_TYPE),
    // [EXT] option
    OPTION("-l", "--len", "limit input to LEN bytes", INT_TYPE),
    // [EXT] option
    OPTION("-s", "--seek", "start at SEEK bytes into input", INT_TYPE),
    // [EXT] option
    OPTION("-o", "--offset", "add OFFSET to displayed file position", INT_TYPE),
    // [EXT] option
    OPTION("-u", "--upper-case", "use upper-case hex digits"),
    OPTION("-g", "--group", "set bytes per hex group", INT_TYPE),
    // [EXT] option
    OPTION("-i", "--include", "output in C include file style"),
    // [EXT] option
    OPTION("-n", "--name", "set the variable name used in C include output",
           STRING_TYPE),
    // [vim xxd] #1950: the options below were missing from the 1.x body.
    OPTION("-a", "--autoskip",
           "toggle autoskip: a single '*' replaces runs of nul-lines"),
    OPTION("-b", "--bits", "binary digit dump instead of hex"),
    OPTION("-C", "--capitalize",
           "capitalize variable names in C include file style (-i)"),
    OPTION("-d", "", "show the offset in decimal instead of hex"),
    OPTION("-E", "--EBCDIC", "show characters in EBCDIC instead of ASCII"),
    OPTION("-e", "", "little-endian dump"),
    OPTION("-t", "", "append a terminating zero to C include output (-i)"),
    OPTION("-R", "", "colorize the output; WHEN is always, auto or never",
           STRING_TYPE),
    OPTION("-v", "", "show the xxd version line")};

REGISTER_COMMAND(xxd,
                 /* cmd_name */ "xxd",
                 /* cmd_synopsis */ "xxd [OPTION]... [FILE]...",
                 /* cmd_desc */ "Make a hexdump or do the reverse.",
                 /* examples */ "xxd file.txt\nxxd -r hex.txt > file.txt",
                 /* see_also */ "od",
                 /* author */ "WinuxCmd",
                 /* copyright */ "Copyright © 2026 WinuxCmd",
                 /* options */ XXD_OPTIONS) {
  // #1488 mechanical replacement: semantics live in rust2
  // (rust2/crates/winux-cmds/src/xxd.rs, xxd_cmd). #1950: every token is an
  // operand to the generic parser now, so the bridge can no longer tell an
  // input operand from an option. The streaming entry hands fd 0 over only
  // when the library reads it (no input operand, or "-"), so `xxd FILE` at
  // an interactive console never blocks on a stdin slurp.
  return winux::rust2::run_command_with_stdin_streaming("xxd", ctx.raw_args);
}
