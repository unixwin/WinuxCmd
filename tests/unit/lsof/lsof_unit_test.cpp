// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

// lsof 4.99.7 prints usage, help and version text on stderr (WinuxCmd#1966).
TEST(lsof, lsof_help) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("lsof 4.99.7\n") == 0);
  EXPECT_TRUE(r.stderr_text.find(" usage: [-?abEhHKlMnNoOPRtUvVX]") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("Defaults in parentheses;") !=
              std::string::npos);
}

TEST(lsof, lsof_version) {
  Pipeline p;
  p.add(L"lsof.exe", {L"-v"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("lsof version information:\n") == 0);
  EXPECT_TRUE(r.stderr_text.find("    revision: 4.99.7\n") !=
              std::string::npos);
}

TEST(lsof, lsof_basic_runs) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("COMMAND") == 0);
  EXPECT_TRUE(r.stdout_text.find(" USER ") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find(" NODE NAME\n") != std::string::npos);
}

TEST(lsof, lsof_filter_self_pid) {
  TempDir tmp;

  wchar_t pid_buf[32] = {};
  _snwprintf_s(pid_buf, std::size(pid_buf), _TRUNCATE, L"%lu",
               GetCurrentProcessId());

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {L"--pid", pid_buf, L"--no-headers"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("COMMAND") == std::string::npos);
}

// -t is terse output: the PIDs alone.
TEST(lsof, lsof_terse_self_pid) {
  const auto pid = std::to_wstring(GetCurrentProcessId());
  const auto pid_text = std::to_string(GetCurrentProcessId());

  Pipeline p;
  p.add(L"lsof.exe", {L"-t", L"-p", pid});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, pid_text + "\n");
}

TEST(lsof, lsof_invalid_option) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {L"-k"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("lsof: illegal option character: k\n") == 0);
  EXPECT_TRUE(r.stderr_text.find(
                  "Use the ``-h'' option to get more help information.") !=
              std::string::npos);
}

TEST(lsof, lsof_field_mode_runs) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {L"-F"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find('p') == 0);
}

TEST(lsof, lsof_internet_filter_runs) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {L"-i", L"-Q", L"--no-headers"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

// An attached -i value and -Q: a port nobody uses is not a failure.
TEST(lsof, lsof_attached_internet_filter_runs) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"lsof.exe", {L"-iTCP:1", L"-Q", L"-t"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
}

// Without -Q a search target that is not found exits 1.
TEST(lsof, lsof_missing_pid_is_a_search_failure) {
  Pipeline p;
  p.add(L"lsof.exe", {L"-p", L"4294967", L"-V"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stdout_text, "lsof: process ID not located: 4294967\n");
}
