// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Spawn-resolution matrix for the shared childproc helper.
///
/// Every WinuxCmd command that spawns a child (env, timeout, xargs, find
/// -exec, nice, nohup, stdbuf, ...) must resolve the child with GNU execvp
/// semantics: PATH-only search over normalized PATH entries, no implicit
/// application-directory/current-directory/System32 fallback. These tests
/// pin that behavior with a fake child that shadows a Windows image name
/// (`where` also exists in System32), a mixed POSIX/Windows PATH, and batch
/// scripts discovered through PATHEXT.

#include <windows.h>

#include <cwctype>
#include <string>

#include "framework/winuxtest.h"

namespace {

constexpr const char *kMarker = "WINUXCMD-SPAWN-RESOLVED";

// A child name that also exists as C:\Windows\System32\where.exe. The fake
// bin directory must therefore win for the spawn to be correct.
constexpr const wchar_t *kCollidingChild = L"where";

auto system_directory() -> std::wstring {
  wchar_t buffer[MAX_PATH]{};
  const UINT len = GetSystemDirectoryW(buffer, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) return L"C:\\Windows\\System32";
  return std::wstring(buffer, len);
}

// Builds the '/c/...' POSIX spelling of a Windows drive-letter path.
auto to_posix_spelling(const std::wstring &windows_path) -> std::wstring {
  if (windows_path.size() < 2 || windows_path[1] != L':') {
    return windows_path;
  }
  std::wstring posix = L"/";
  posix += static_cast<wchar_t>(std::towlower(windows_path[0]));
  for (size_t i = 2; i < windows_path.size(); ++i) {
    posix += windows_path[i] == L'\\' ? L'/' : windows_path[i];
  }
  return posix;
}

// Fake bin directory whose children print kMarker. `where` shadows the
// System32 image of the same name; markscript exercises PATHEXT batch
// discovery for an extensionless operand.
struct FakeBin {
  TempDir dir;

  FakeBin() {
    dir.write("where.cmd",
              std::string("@echo off\r\necho ") + kMarker + "\r\n");
    dir.write("markscript.cmd",
              std::string("@echo off\r\necho ") + kMarker + "\r\n");
    dir.write("strangetool.cmd",
              std::string("@echo off\r\necho ") + kMarker + "\r\n");
  }

  std::wstring windows_form() const { return dir.wpath(); }

  // POSIX-mixed PATH: a '/c/...' entry (unparseable for Win32 SearchPath)
  // followed by Windows directories.
  std::wstring mixed_form() const {
    return to_posix_spelling(dir.wpath()) + L";" + system_directory();
  }

  std::wstring posix_only_form() const {
    return to_posix_spelling(dir.wpath());
  }
};

}  // namespace

// --- env ---------------------------------------------------------------

TEST(childproc, env_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"env.exe", {kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_posix_mixed_path_entries_are_resolved) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.mixed_form());
  p.add(L"env.exe", {kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_posix_only_path_still_resolves_bare_name) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.posix_only_form());
  p.add(L"env.exe", {kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_batch_script_from_path_routes_through_interpreter) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"env.exe", {L"markscript"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_explicit_relative_path_still_works) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L".\\strangetool.cmd"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_missing_command_reports_gnu_style_127) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"env.exe", {L"definitely-not-a-command-xyz"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stderr_text.find("definitely-not-a-command-xyz") !=
              std::string::npos);
}

// --- timeout -----------------------------------------------------------

TEST(childproc, timeout_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"timeout.exe", {L"5", kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, timeout_posix_mixed_path_entries_are_resolved) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.mixed_form());
  p.add(L"timeout.exe", {L"5", kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, timeout_batch_script_from_path_routes_through_interpreter) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"timeout.exe", {L"5", L"markscript"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, timeout_missing_command_reports_gnu_style_127) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"timeout.exe", {L"5", L"definitely-not-a-command-xyz"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stderr_text.find("timeout: failed to run command") !=
              std::string::npos);
}

// --- xargs / find ------------------------------------------------------

TEST(childproc, xargs_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"xargs.exe", {kCollidingChild});
  p.set_stdin("\n");
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, xargs_posix_mixed_path_entries_are_resolved) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.mixed_form());
  p.add(L"xargs.exe", {kCollidingChild});
  p.set_stdin("\n");
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc,
     find_exec_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"find.exe",
        {L".", L"-maxdepth", L"0", L"-exec", kCollidingChild, L";"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

// --- nice / nohup / stdbuf ---------------------------------------------

TEST(childproc, nice_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"nice.exe", {kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, nohup_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"nohup.exe", {kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, stdbuf_bare_name_colliding_with_system32_resolves_from_path) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"stdbuf.exe", {L"-o0", kCollidingChild});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, nice_batch_script_from_path_routes_through_interpreter) {
  FakeBin fake;
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.add(L"nice.exe", {L"markscript"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

// --- shebang scripts (#1623) ----------------------------------------------
//
// A resolved file with a `#!` line launches through its interpreter (the
// binfmt_script value model). The interpreter is staged as a copy of the
// multicall binary under its own dispatch name (`winuxcmd.exe`): the
// multicall dispatches on the exe stem only -- an unknown stem goes to
// "command not found" (127) with no busybox-style argv[1] verb fallback --
// so the `winuxcmd <verb>` mode is the only staged shape that can run
// `echo` as the optional shebang argument and print the script path plus
// the caller's arguments, proving the whole [interpreter, arg, script,
// argv...] order. Scripts are addressed cwd-relative (`./s1.sh`) so no
// TempDir spelling with a space can truncate the shebang token.

TEST(childproc, env_shebang_script_launches_through_interpreter) {
  FakeBin fake;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"winuxcmd.exe");
  fake.dir.write("s1.sh", "#!./winuxcmd.exe echo\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc,
     env_shebang_script_with_posix_interpreter_resolves_via_shell_root) {
  FakeBin fake;
  // The #1002 hook shape: `#!/usr/bin/env echo` -- the interpreter is a
  // POSIX-rooted spelling that only the shell-namespace mapper can place.
  TempDir root;
  std::filesystem::create_directories(root.path / L"usr" / L"bin");
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             root.path / L"usr" / L"bin" / L"env.exe");
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"echo.exe");
  fake.dir.write("s3.sh", "#!/usr/bin/env echo\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_env(L"NIU_ROOT", root.wpath());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s3.sh", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc,
     env_shebang_script_with_posix_interpreter_resolves_via_path_without_shell_root) {
  FakeBin fake;
  // Native launcher git-hook shape (#1848): `env .git/hooks/pre-commit`
  // invoked outside any shell (no NIU_ROOT / WINUXSH_ROOT), with
  // `#!/usr/bin/env ...` resolved through PATH leaf fallback (Pass C).
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"env.exe");
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"echo.exe");
  std::filesystem::create_directories(fake.dir.path / L".git" / L"hooks");
  fake.dir.write(".git/hooks/pre-commit", "#!/usr/bin/env echo\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_env(L"NIU_ROOT", L"");
  p.set_env(L"WINUXSH_ROOT", L"");
  p.set_env(L"RUBASH_ROOT", L"");
  p.set_env(L"__RUBASH_SHELL_ROOT", L"");
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L".git/hooks/pre-commit", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_shebangless_script_operand_launches_through_sh) {
  FakeBin fake;
  // #1848, the residual face after the #1623/#1628 shebang resolver: the
  // native launcher contract hands env a hook script whose `#!` line is
  // absent (glibc's execvp ENOEXEC retry shape). GNU env executes such a
  // file through /bin/sh with the script as the first argument; the old
  // verdict died at the resolver's BadFormat (CreateProcess's
  // ERROR_BAD_EXE_FORMAT face: 126 "Exec format error" on the Rust port,
  // "Permission denied" on the 1.2.1 C++ one). The staging's sh.exe is
  // the entry binary itself — a real image, so the fallback ACCEPTS it,
  // but not a script runner, so the launch fails with the child's own
  // 127 "command not found: sh" instead of the resolver's 126. That
  // status flip is the discriminator: base dies at 126 before any spawn.
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"sh.exe");
  std::filesystem::create_directories(fake.dir.path / L".git" / L"hooks");
  fake.dir.write(".git/hooks/pre-commit", "echo RAN > hook.out\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L".git/hooks/pre-commit"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stderr_text.find("command not found: sh") != std::string::npos);
}

TEST(childproc, env_shebang_script_missing_interpreter_reports_127) {
  FakeBin fake;
  fake.dir.write("s1.sh", "#!./no-such-interp\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stderr_text.find("s1.sh") != std::string::npos);
}

TEST(childproc, env_shebang_script_crlf_line_misses_interpreter_reports_127) {
  FakeBin fake;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"interp.exe");
  // CRLF: the kernel keeps the CR, so the interpreter is named
  // "./interp.exe\r" and misses -- probed ENOENT (127).
  fake.dir.write("s1.sh", "#!./interp.exe\r\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
}

TEST(childproc, env_shebang_script_chain_appends_outer_tokens_once) {
  FakeBin fake;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"winuxcmd.exe");
  fake.dir.write("inner.sh", "#!./winuxcmd.exe echo\n");
  fake.dir.write("outer.sh", "#!./inner.sh\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./outer.sh", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
  // The inner script appears exactly once in the assembled argv (#1595).
  const size_t first = r.stdout_text.find("inner.sh");
  EXPECT_TRUE(first != std::string::npos);
  EXPECT_EQ(r.stdout_text.find("inner.sh", first + 1), std::string::npos);
}

TEST(childproc,
     env_shebang_script_with_batch_interpreter_routes_through_comspec) {
  FakeBin fake;
  // A .cmd interpreter keeps the COMSPEC route (it is still a batch file
  // to CreateProcess); %* receives the script path plus the caller's args.
  fake.dir.write("interp.cmd", "@echo off\r\necho %*\r\n");
  fake.dir.write("s1.sh", "#!./interp.cmd\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}

TEST(childproc, env_shebang_script_bare_hashbang_reports_126) {
  FakeBin fake;
  // Product BadFormat boundary: GNU `env` reaches 0 on a bare `#!` only via
  // the libc execvp /bin/sh fallback (raw exec gets ENOEXEC), which is out
  // of contract here.
  fake.dir.write("s1.sh", "#!\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 126);
}

TEST(childproc, env_shebang_script_overlong_line_still_launches) {
  FakeBin fake;
  // The kernel truncates an overlong shebang line at its BINPRM_BUF_SIZE - 1
  // window and still launches it (probed WSL GNU 6.18: `#!/bin/echo ` + 300
  // x's runs /bin/echo with a 243-byte argument) -- not a 126. A .cmd
  // interpreter keeps %* observable, so the truncated optional argument,
  // the script path, and the caller's argument all show up in stdout.
  fake.dir.write("interp.cmd", "@echo off\r\necho %*\r\n");
  std::string content("#!./interp.cmd ");
  content.append(300, 'x');
  content.push_back('\n');
  fake.dir.write("s1.sh", content);
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
  // The script path reached the interpreter, and the optional argument kept
  // exactly the bytes inside the 255-byte window: "#!./interp.cmd " is 15
  // bytes, so 240 x's survive -- and a 256-byte window would leak a 241st.
  EXPECT_TRUE(r.stdout_text.find("s1.sh") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find(std::string(240, 'x')) != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find(std::string(241, 'x')) == std::string::npos);
}

TEST(childproc,
     env_shebang_script_overlong_line_missing_interpreter_reports_127) {
  FakeBin fake;
  // Truncating the line does not excuse a missing interpreter: the token is
  // still read and resolved, and a miss is ENOENT (probed GNU 127).
  std::string content("#!./no-such-interp ");
  content.append(300, 'x');
  content.push_back('\n');
  fake.dir.write("s1.sh", content);
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"env.exe", {L"./s1.sh"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stderr_text.find("s1.sh") != std::string::npos);
}

TEST(childproc, timeout_shebang_script_launches_through_interpreter) {
  FakeBin fake;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             fake.dir.path / L"winuxcmd.exe");
  fake.dir.write("s1.sh", "#!./winuxcmd.exe echo\n");
  Pipeline p;
  p.set_env(L"PATH", fake.windows_form());
  p.set_cwd(fake.dir.wpath());
  p.add(L"timeout.exe", {L"5", L"./s1.sh", L"WINUXCMD-SPAWN-RESOLVED"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(kMarker) != std::string::npos);
}
