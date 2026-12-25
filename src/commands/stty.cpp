// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for stty.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include "core/command_macros.h"

import std;
import core;
import utils;
import container;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr STTY_OPTIONS = std::array{
    // [DIFFERS] -a, --all
    OPTION("-a", "--all", "print all current settings in human-readable form"),
    // [DIFFERS] -g, --save
    OPTION("-g", "--save",
           "print all current settings in a stty-readable form"),
    // [DIFFERS] -F, --file
    OPTION("-F", "--file", "open and use the specified device instead of stdin",
           STRING_TYPE),
    // [GNU] hidden developer option, spelled "---debug" on the command
    // line (stty.c {"-debug"}). Accepted and ignored: its only effect in
    // GNU is dumping termios bytes when tcsetattr cannot apply a mode,
    // which has no Windows console equivalent.
    OPTION("", "---debug", "", BOOL_TYPE),
    // [GNU] stty owns --help/--version (stty.c's getopt_long table), and
    // the rust2 body answers both from its probed 9.4 blocks (#1985 item
    // 9): the dispatcher's own-help policy (same group as find/less/diff3)
    // hands the tokens to the verb. The declared entries keep the core
    // argv parser from rejecting them before the verb runs and drive the
    // abbreviation classification (--hel/--ver, st58-st63 gate rows).
    OPTION("", "--help", "display this help and exit"),
    OPTION("", "--version", "output version information and exit")};

REGISTER_COMMAND(
    stty, "stty", "stty [-a|--all] [-g|--save] [SETTING...]",
    "Print or change terminal characteristics.\n"
    "\n"
    "Handle the tty line connected to standard input, or the device named\n"
    "by -F/--file.  With no arguments, prints all terminal settings in\n"
    "human-readable form.\n"
    "\n"
    "Mandatory arguments to long options are mandatory for short options too.\n"
    "\n"
    "  -a, --all     print all current settings in human-readable form\n"
    "  -g, --save    print all current settings in a stty-readable form\n"
    "  -F, --file    open and use the specified device instead of stdin\n"
    "\n"
    "Optional - before SETTING indicates negation.  An * marks non-POSIX\n"
    "settings.  The underlying system defines which settings are available.\n"
    "\n"
    "Settings with effect on the Windows console:\n"
    "\n"
    "  sane          reset all settings to reasonable defaults\n"
    "  raw           disable all input processing\n"
    "  cooked        enable standard input processing\n"
    "  cbreak        like -icanon with min=1\n"
    "  echo          echo input characters\n"
    "  -echo         do not echo input characters\n"
    "  icanon        enable canonical (line) mode\n"
    "  -icanon       disable canonical mode\n"
    "  isig          enable interrupt/quit signals\n"
    "  -isig         disable interrupt/quit signals\n"
    "\n"
    "The settings below are accepted for GNU compatibility so that scripts\n"
    "do not break, but the Windows console keeps its own behavior: they are\n"
    "validated and silently ignored.\n"
    "\n"
    "Special characters:\n"
    " * discard CHAR  CHAR will toggle discarding of output\n"
    "   eof CHAR      CHAR will send an end of file (terminate the input)\n"
    "   eol CHAR      CHAR will end the line\n"
    " * eol2 CHAR     alternate CHAR for ending the line\n"
    "   erase CHAR    CHAR will erase the last character typed\n"
    "   intr CHAR     CHAR will send an interrupt signal\n"
    "   kill CHAR     CHAR will erase the current line\n"
    " * lnext CHAR    CHAR will enter the next character quoted\n"
    "   quit CHAR     CHAR will send a quit signal\n"
    " * rprnt CHAR    CHAR will redraw the current line\n"
    "   start CHAR    CHAR will restart the output after stopping it\n"
    "   stop CHAR     CHAR will stop the output\n"
    "   susp CHAR     CHAR will send a terminal stop signal\n"
    " * swtch CHAR    CHAR will switch to a different shell layer\n"
    " * werase CHAR   CHAR will erase the last word typed\n"
    "\n"
    "Special settings:\n"
    "   N             set the input and output speeds to N bauds\n"
    " * cols N        tell the kernel that the terminal has N columns\n"
    " * columns N     same as cols N\n"
    "   ispeed N      set the input speed to N\n"
    " * line N        use line discipline N\n"
    "   min N         with -icanon, set N characters minimum for a read\n"
    "   ospeed N      set the output speed to N\n"
    " * rows N        tell the kernel that the terminal has N rows\n"
    "   size          print the terminal size (rows and columns)\n"
    "   speed         print the terminal speed\n"
    "   time N        with -icanon, set read timeout in tenths of a second\n"
    "\n"
    "Control settings:\n"
    "   [-]clocal     disable modem control signals\n"
    "   [-]cread      allow input to be received\n"
    " * [-]crtscts    enable RTS/CTS handshaking\n"
    "   csN           set character size to N bits, N in [5..8]\n"
    "   [-]cstopb     use two stop bits per character (one with '-')\n"
    "   [-]hup        send a hangup signal when the last process closes\n"
    "   [-]hupcl      same as [-]hup\n"
    "   [-]parenb     generate parity bit in output and expect it in input\n"
    "   [-]parodd     set odd parity (or even parity with '-')\n"
    "\n"
    "Input settings:\n"
    "   [-]brkint     breaks cause an interrupt signal\n"
    "   [-]icrnl      translate carriage return to newline\n"
    "   [-]ignbrk     ignore break characters\n"
    "   [-]igncr      ignore carriage return\n"
    "   [-]ignpar     ignore characters with parity errors\n"
    " * [-]imaxbel    beep and do not flush a full input buffer\n"
    "   [-]inlcr      translate newline to carriage return\n"
    "   [-]inpck      enable input parity checking\n"
    "   [-]istrip     clear high (8th) bit of input characters\n"
    " * [-]iutf8      assume input characters are UTF-8 encoded\n"
    " * [-]iuclc      translate uppercase characters to lowercase\n"
    " * [-]ixany      let any character restart output\n"
    "   [-]ixoff      enable sending of start/stop characters\n"
    "   [-]ixon       enable XON/XOFF flow control\n"
    "   [-]parmrk     mark parity errors (with a 255-0-character sequence)\n"
    "   [-]tandem     same as [-]ixoff\n"
    "\n"
    "Output settings:\n"
    " * bsN           backspace delay style, N in [0..1]\n"
    " * crN           carriage return delay style, N in [0..3]\n"
    " * ffN           form feed delay style, N in [0..1]\n"
    " * nlN           newline delay style, N in [0..1]\n"
    " * [-]ocrnl      translate carriage return to newline\n"
    " * [-]ofdel      use delete characters for fill instead of NULs\n"
    " * [-]ofill      use fill characters instead of timing for delays\n"
    " * [-]olcuc      translate lowercase characters to uppercase\n"
    " * [-]onlcr      translate newline to carriage return-newline\n"
    " * [-]onlret     newline performs a carriage return\n"
    " * [-]onocr      do not print carriage returns in the first column\n"
    "   [-]opost      postprocess output\n"
    " * tabN          horizontal tab delay style, N in [0..3]\n"
    " * tabs          same as tab0\n"
    " * -tabs         same as tab3\n"
    " * vtN           vertical tab delay style, N in [0..1]\n"
    "\n"
    "Local settings:\n"
    "   [-]crterase   echo erase characters as backspace-space-backspace\n"
    " * [-]ctlecho    echo control characters in hat notation ('^c')\n"
    " * [-]echoctl    same as [-]ctlecho\n"
    "   [-]echoe      same as [-]crterase\n"
    "   [-]echok      echo a newline after a kill character\n"
    " * [-]echoke     same as [-]crtkill\n"
    "   [-]echonl     echo newline even if not echoing other characters\n"
    " * [-]echoprt    echo erased characters backward, between \\ and /\n"
    " * [-]extproc    enable \"LINEMODE\"; useful with high latency links\n"
    " * [-]flusho     discard output\n"
    "   [-]iexten     enable non-POSIX special characters\n"
    "   [-]noflsh     disable flushing after interrupt and quit\n"
    " * [-]prterase   same as [-]echoprt\n"
    " * [-]tostop     stop background jobs that try to write the terminal\n"
    " * [-]xcase      with icanon, escape with \\ for uppercase characters\n"
    "\n"
    "Combination settings (accepted only):\n"
    "\n"
    "   ek            erase and kill characters to their default values\n"
    "   evenp         same as parenb -parodd cs7\n"
    "   -evenp        same as -parenb cs8\n"
    "   [-]parity     same as [-]evenp\n"
    "   oddp          same as parenb parodd cs7\n"
    "   -oddp         same as -parenb cs8\n"
    "   nl            same as -icrnl -onlcr\n"
    "   -nl           same as icrnl -inlcr -igncr onlcr -ocrnl -onlret\n"
    "   pass8         same as -parenb -istrip cs8\n"
    "   -pass8        same as parenb istrip cs7\n"
    "   litout        same as -parenb -istrip -opost cs8\n"
    "   -litout       same as parenb istrip opost cs7\n"
    " * [-]decctlq    same as [-]ixany\n"
    " * tabs          same as tab0\n"
    " * [-]lcase      same as xcase iuclc olcuc\n"
    " * [-]LCASE      same as [-]lcase\n"
    "   crt           same as echoe echoctl echoke\n"
    " * crtkill       kill all line by obeying the echoprt and echoe\n"
    "                 settings\n"
    "   dec           same as echoe echoctl echoke -ixany intr ^c erase\n"
    "                 0177 kill ^u\n"
    "\n"
    "Note: On Windows, only the settings listed as effective above (sane,\n"
    "raw, cooked, cbreak, echo, icanon and isig) change console behavior;\n"
    "size and speed print the terminal size and speed; every other\n"
    "setting is accepted but silently ignored.",
    "  stty           show all settings\n"
    "  stty -a        show all settings\n"
    "  stty -g        show machine-readable settings\n"
    "  stty sane      reset to defaults\n"
    "  stty -echo     disable echo\n"
    "  stty raw       set raw mode",
    "stty(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd", STTY_OPTIONS) {
  return winux::rust2::run_command("stty", ctx.raw_args);
}
