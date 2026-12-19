/*
 *  Copyright © 2026 WinuxCmd
 */
#include "core/command_macros.h"
#include "pch/pch.h"
import std;
import core;
import utils;
import rust2_bridge;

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
    // [EXT] option
    // #1950: the options below reach the rust2 body through the whole-argv
    // pass-through (command_context.cppm); the table lists them for help.
    OPTION("-a", "--autoskip",
           "toggle autoskip: a single '*' replaces nul-lines"),
    // [EXT] option
    OPTION("-b", "--bits", "binary digit dump (incompatible with -ps, -i)"),
    // [EXT] option
    OPTION("-e", "--little-endian",
           "little-endian dump (incompatible with -ps, -i, -r)"),
    // [EXT] option
    OPTION("-C", "--capitalize",
           "capitalize variable names in C include file style (-i)"),
    // [EXT] option
    OPTION("-d", "--decimal", "show offset in decimal instead of hex")};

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
  // (rust2/crates/winux-cmds/src/xxd.rs, xxd_cmd). #1950 wires the whole
  // argv through as operands (command_context.cppm), so option tokens no
  // longer distinguish a stdin read from a file operand here - stream fd 0
  // unconditionally like hexdump.cpp; the body ignores stdin whenever an
  // infile operand is present.
  return winux::rust2::run_command_with_stdin_streaming("xxd", ctx.raw_args);
}
