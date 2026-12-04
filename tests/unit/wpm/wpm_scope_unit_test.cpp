// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
//
// Direct unit tests for the internal scope resolver (unixwin/WinuxCmd#2018
// preparatory slice). No subprocess, filesystem fixture, or installation is
// involved; the resolver is pure.
#include "../../../src/commands/wpm_scope.h"
#include "framework/winuxtest.h"

namespace {

namespace fs = std::filesystem;
namespace scope = wpm::scope;

auto machine_inputs() -> scope::Inputs {
  scope::Inputs inputs;
  inputs.installation_root = fs::path(L"D:\\Program Files\\Niubash\\winuxcmd");
  inputs.machine_registration = true;
  inputs.local_app_data = fs::path(L"D:\\Users\\someone\\AppData\\Local");
  return inputs;
}

TEST(wpm_scope_resolver, per_user_install_has_only_the_installation_root) {
  scope::Inputs inputs;
  inputs.installation_root = fs::path(L"D:\\apps\\winuxcmd");

  const auto user = scope::resolve(inputs);
  EXPECT_EQ(static_cast<int>(user.status), static_cast<int>(scope::Status::ok));
  EXPECT_FALSE(user.layered);
  EXPECT_EQ(user.root, inputs.installation_root);

  inputs.scope_given = true;
  inputs.scope_arg = "user";
  const auto explicit_user = scope::resolve(inputs);
  EXPECT_EQ(static_cast<int>(explicit_user.status),
            static_cast<int>(scope::Status::ok));
  EXPECT_EQ(explicit_user.root, inputs.installation_root);

  inputs.scope_arg = "machine";
  const auto machine = scope::resolve(inputs);
  EXPECT_EQ(static_cast<int>(machine.status),
            static_cast<int>(scope::Status::no_machine_scope));
}

TEST(wpm_scope_resolver, malformed_and_conflicting_scopes_are_rejected) {
  scope::Inputs inputs;
  inputs.installation_root = fs::path(L"D:\\apps\\winuxcmd");
  inputs.scope_given = true;

  inputs.scope_arg = "machines";
  EXPECT_EQ(static_cast<int>(scope::resolve(inputs).status),
            static_cast<int>(scope::Status::invalid_scope));

  inputs.scope_arg = "";
  EXPECT_EQ(static_cast<int>(scope::resolve(inputs).status),
            static_cast<int>(scope::Status::invalid_scope));

  inputs.scope_arg = "user";
  inputs.root_given = true;
  EXPECT_EQ(static_cast<int>(scope::resolve(inputs).status),
            static_cast<int>(scope::Status::scope_with_root));
}

TEST(wpm_scope_resolver, scope_value_is_case_insensitive) {
  scope::Inputs inputs;
  inputs.installation_root = fs::path(L"D:\\apps\\winuxcmd");
  inputs.scope_given = true;
  inputs.scope_arg = "MACHINE";
  EXPECT_EQ(static_cast<int>(scope::resolve(inputs).status),
            static_cast<int>(scope::Status::no_machine_scope));
}

TEST(wpm_scope_resolver, machine_registration_defaults_to_the_user_root) {
  auto inputs = machine_inputs();
  const auto resolved = scope::resolve(inputs);
  EXPECT_EQ(static_cast<int>(resolved.status),
            static_cast<int>(scope::Status::ok));
  EXPECT_TRUE(resolved.layered);
  EXPECT_EQ(resolved.machine_root, inputs.installation_root);
  EXPECT_EQ(resolved.user_root, *inputs.local_app_data / L"Niubash" / L"root");
  EXPECT_EQ(resolved.root, resolved.user_root);
}

TEST(wpm_scope_resolver, machine_target_needs_no_localappdata) {
  auto inputs = machine_inputs();
  inputs.local_app_data.reset();
  inputs.scope_given = true;
  inputs.scope_arg = "machine";

  const auto resolved = scope::resolve(inputs);
  EXPECT_EQ(static_cast<int>(resolved.status),
            static_cast<int>(scope::Status::ok));
  EXPECT_TRUE(resolved.layered);
  EXPECT_EQ(resolved.root, inputs.installation_root);
  EXPECT_TRUE(resolved.user_root.empty());

  // An explicit --root keeps one-root semantics regardless of registration.
  inputs.scope_given = false;
  inputs.root_given = true;
  const auto rooted = scope::resolve(inputs);
  EXPECT_EQ(static_cast<int>(rooted.status),
            static_cast<int>(scope::Status::ok));
  EXPECT_FALSE(rooted.layered);
  EXPECT_EQ(rooted.root, inputs.installation_root);
}

TEST(wpm_scope_resolver, user_target_requires_localappdata) {
  auto inputs = machine_inputs();
  inputs.local_app_data.reset();
  inputs.scope_given = true;
  inputs.scope_arg = "user";
  EXPECT_EQ(static_cast<int>(scope::resolve(inputs).status),
            static_cast<int>(scope::Status::missing_local_app_data));

  inputs.scope_given = false;
  EXPECT_EQ(static_cast<int>(scope::resolve(inputs).status),
            static_cast<int>(scope::Status::missing_local_app_data));
}

}  // namespace
