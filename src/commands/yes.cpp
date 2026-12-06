// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - caomengxuan666 <2507560089@qq.com>
/// @Description: Implementation for yes.
/// @Version: 0.3.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
#include "core/command_macros.h"
#include <fcntl.h>
#include <io.h>

#include <cerrno>

import std;
import core;
import utils;
import rust2_bridge;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr YES_OPTIONS =
    std::array{OPTION("", "", "output a string repeatedly", STRING_TYPE)};

namespace yes_streaming {

constexpr int kSigpipeDeathStatus = 128 + 13;

std::string repeated_block(const std::string& line) {
  const std::string unit = line + "\n";
  std::string block = unit;
  constexpr size_t target_size = 8192;
  while (block.size() + block.size() <= target_size) {
    block.append(block.data(), block.size());
  }
  while (block.size() + unit.size() <= target_size) {
    block += unit;
  }
  return block;
}

bool should_delegate_to_rust2(std::span<const std::string_view> args) {
  if (const char* raw_limit = std::getenv("WINUXCMD_YES_REPEAT_LIMIT");
      raw_limit != nullptr && *raw_limit != '\0') {
    return true;
  }
  for (size_t i = 1; i < args.size(); ++i) {
    auto arg = args[i];
    if (arg == "--") return false;
    if (arg.size() > 1 && arg[0] == '-') return true;
  }
  return false;
}

int write_failure_status() {
  if (errno == EPIPE || _doserrno == ERROR_BROKEN_PIPE ||
      _doserrno == ERROR_NO_DATA) {
    return kSigpipeDeathStatus;
  }
  return ferror(stdout) ? 1 : 0;
}

int report_write_failure() {
  int status = write_failure_status();
  if (status == 1) {
    safeErrorPrintLn("yes: standard output: " +
                     std::string(std::strerror(errno)));
  }
  return status;
}

}  // namespace yes_streaming

REGISTER_COMMAND(yes, "yes", "yes [STRING]...",
                 "Repeatedly output a line with all specified STRING(s), or y.",
                 "  yes\n"
                 "  yes please",
                 "", "WinuxCmd", "Copyright © 2026 WinuxCmd", YES_OPTIONS) {
  if (yes_streaming::should_delegate_to_rust2(ctx.raw_args)) {
    return winux::rust2::run_command("yes", ctx.raw_args);
  }

  std::string output = "y";
  if (!ctx.positionals.empty()) {
    output.clear();
    for (size_t i = 0; i < ctx.positionals.size(); ++i) {
      if (i != 0) output.push_back(' ');
      output.append(ctx.positionals[i]);
    }
  }

#ifdef _WIN32
  _setmode(_fileno(stdout), _O_BINARY);
#endif
  const std::string block = yes_streaming::repeated_block(output);
  for (;;) {
    size_t written = fwrite(block.data(), 1, block.size(), stdout);
    if (written != block.size()) {
      return yes_streaming::report_write_failure();
    }
  }
}
