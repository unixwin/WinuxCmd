// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Internal wpm installation-scope resolution
/// (unixwin/WinuxCmd#2018).
///
/// This is preparatory, pure resolution logic. Nothing in the product calls it
/// with a real machine registration yet, and it is deliberately not exposed as
/// a command-line option: a resolver alone would otherwise accept `--scope`
/// while still writing the machine root on a per-machine installation.
///
/// Scope detection contract (unixwin/niubash#1144, #1170):
/// - unixwin/niubash#1170 classifies an installation from its Inno
///   registration (`Inno Setup: App Path` under HKLM/HKCU) and states that the
///   registration decides the scope, never a path heuristic.
/// - Its installer writes no `.wpm/install-scope` marker. The unmerged WinuxCmd
///   commit 620c5aa3 invented that marker; no installer produces it, so it
///   must never enable a writable layer.
/// - wpm has no reader for the Inno registration yet, and this helper has no
///   production caller. Before wiring it in, establish that registration (or
///   an installer-written contract) and design the corresponding write path.
#pragma once

#include <filesystem>
#include <optional>
#include <string>
#include <string_view>

namespace wpm::scope {

enum class Scope { User, Machine };

struct Inputs {
  /// The root inferred from the running image, or fold_bin_dir(--root).
  std::filesystem::path installation_root;
  bool root_given = false;
  bool scope_given = false;
  std::string scope_arg;
  /// True only when the installation's scope is established by an
  /// authoritative installer contract; never inferred from a path or marker.
  bool machine_registration = false;
  /// LOCALAPPDATA, read by the caller before resolution (no I/O here). Only a
  /// user-scope target needs it; an explicit machine target does not.
  std::optional<std::filesystem::path> local_app_data;
};

enum class Status {
  ok,
  invalid_scope,
  scope_with_root,
  no_machine_scope,
  missing_local_app_data,
};

struct Resolution {
  Status status = Status::ok;
  Scope scope = Scope::User;
  bool layered = false;
  std::filesystem::path root;
  std::filesystem::path user_root;
  std::filesystem::path machine_root;
};

inline auto lower_ascii(std::string_view text) -> std::string {
  std::string out(text);
  for (char& ch : out) {
    if (ch >= 'A' && ch <= 'Z') ch = static_cast<char>(ch - 'A' + 'a');
  }
  return out;
}

/// Resolve the root an invocation would use.
///
/// - `--root` names one explicit root and keeps single-root semantics, even
///   when the tree is also machine-registered.
/// - A per-user installation has only the user scope; asking for the machine
///   scope is an error, never a silent fallback.
/// - A machine-registered installation has two roots: the installation tree
///   (machine) and `%LOCALAPPDATA%\Niubash\root` (user, the default).
/// - LOCALAPPDATA is required only when the selected target is the user root.
inline auto resolve(const Inputs& inputs) -> Resolution {
  Resolution out;
  out.machine_root = inputs.installation_root;
  out.root = inputs.installation_root;

  if (inputs.scope_given) {
    const auto value = lower_ascii(inputs.scope_arg);
    if (value == "user") {
      out.scope = Scope::User;
    } else if (value == "machine") {
      out.scope = Scope::Machine;
    } else {
      out.status = Status::invalid_scope;
      return out;
    }
    if (inputs.root_given) {
      out.status = Status::scope_with_root;
      return out;
    }
  }

  if (inputs.root_given) return out;

  if (!inputs.machine_registration) {
    if (inputs.scope_given && out.scope == Scope::Machine) {
      out.status = Status::no_machine_scope;
    }
    return out;
  }

  out.layered = true;
  if (out.scope == Scope::Machine) {
    out.root = out.machine_root;
    return out;
  }
  if (!inputs.local_app_data || inputs.local_app_data->empty()) {
    out.status = Status::missing_local_app_data;
    return out;
  }
  out.user_root = *inputs.local_app_data / "Niubash" / "root";
  out.root = out.user_root;
  return out;
}

}  // namespace wpm::scope
