// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for basenc command (multiple encodings).
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "core/command_macros.h"
#include "pch/pch.h"

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr BASENC_OPTIONS = std::array{
    OPTION("-d", "--decode", "decode data", BOOL_TYPE),
    OPTION("-i", "--ignore-garbage",
           "when decoding, ignore non-alphabet characters", BOOL_TYPE),
    OPTION("-w", "--wrap",
           "wrap encoded lines after COLS character (default 76). Use 0 to "
           "disable line wrapping",
           STRING_TYPE),
    OPTION("-b", "", "legacy baseN selector", STRING_TYPE),
    OPTION("", "--base64", "same as base64 program", BOOL_TYPE),
    OPTION("", "--base64url", "file- and URL-safe base64", BOOL_TYPE),
    OPTION("", "--base58", "base58 encoding", BOOL_TYPE),
    OPTION("", "--base32", "same as base32 program", BOOL_TYPE),
    OPTION("", "--base32hex", "extended hex alphabet base32", BOOL_TYPE),
    OPTION("", "--base16", "hexadecimal encoding", BOOL_TYPE),
    OPTION("", "--base2lsbf", "bit string, least significant bit first",
           BOOL_TYPE),
    OPTION("", "--base2msbf", "bit string, most significant bit first",
           BOOL_TYPE),
    OPTION("", "--z85", "Z85 encoding", BOOL_TYPE)};

REGISTER_COMMAND(
    basenc, "basenc", "basenc ENCODING [OPTION]... [FILE]",
    "Encode or decode FILE, or standard input, using the selected encoding.\n"
    "With no FILE, or when FILE is -, read standard input. ENCODING is one of\n"
    "--base64, --base64url, --base32, --base32hex, --base16, --base2lsbf,\n"
    "--base2msbf, --base58, or --z85.",
    "  basenc --base64 file.txt\n"
    "  echo 'Hello' | basenc --base64url\n"
    "  basenc --base32 -d encoded.txt\n"
    "  basenc --base16 file.bin",
    "base64(1), base32(1)", "WinuxCmd", "Copyright © 2026 WinuxCmd",
    BASENC_OPTIONS) {
  return winux::rust2::run_command_with_stdin_streaming("basenc", ctx.raw_args);
}
