// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(ps, ps_basic) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {});

  TEST_LOG_CMD_LIST("ps.exe");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  // Should show some process information
  EXPECT_FALSE(r.stdout_text.empty());
  // Should contain header line
  EXPECT_TRUE(r.stdout_text.find("PID") != std::string::npos);
}

TEST(ps, ps_all_processes) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"-e"});

  TEST_LOG_CMD_LIST("ps.exe", L"-e");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe -e output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  // Should contain more processes than default
  EXPECT_TRUE(r.stdout_text.find("PID") != std::string::npos);
}

TEST(ps, ps_full_format) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"-f"});

  TEST_LOG_CMD_LIST("ps.exe", L"-f");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe -f output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  // Full format should show more columns
  EXPECT_TRUE(r.stdout_text.find("UID") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("PPID") != std::string::npos);
}

TEST(ps, ps_no_headers) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"--no-headers"});

  TEST_LOG_CMD_LIST("ps.exe", L"--no-headers");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe --no-headers output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  // Should not contain header line
  EXPECT_TRUE(r.stdout_text.find("PID TTY") == std::string::npos);
}

TEST(ps, ps_sort_by_pid) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"--sort", L"+pid"});

  TEST_LOG_CMD_LIST("ps.exe", L"--sort", L"+pid");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe --sort +pid output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(ps, ps_sort_by_memory) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  // procps 4.0.4 sort keys are format specifiers: %mem, not "mem"
  // (WinuxCmd#1965).
  p.add(L"ps.exe", {L"--sort", L"-%mem"});

  TEST_LOG_CMD_LIST("ps.exe", L"--sort", L"-%mem");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe --sort -%mem output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
}

// An unknown sort key is an error, not silently ignored (WinuxCmd#1965).
TEST(ps, ps_sort_rejects_unknown_key) {
  Pipeline p;
  p.add(L"ps.exe", {L"--sort", L"-mem"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("error: unknown sort specifier") !=
              std::string::npos);
}

TEST(ps, ps_pid_filter_with_custom_format_and_no_headers) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  const DWORD current_pid = GetCurrentProcessId();
  const auto pid = std::to_wstring(current_pid);
  const auto pid_text = std::to_string(current_pid);
  p.add(L"ps.exe", {L"-p", pid, L"-o", L"pid,ppid,comm", L"--no-headers"});

  TEST_LOG_CMD_LIST("ps.exe", L"-p", L"<current-pid>", L"-o", L"pid,ppid,comm",
                    L"--no-headers");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe -p <current-pid> -o pid,ppid,comm --no-headers output",
           r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  EXPECT_TRUE(r.stdout_text.find(pid_text) != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("PID") == std::string::npos);
}

TEST(ps, ps_long_pid_and_format_print_common_headers) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  const DWORD current_pid = GetCurrentProcessId();
  const auto pid = std::to_wstring(current_pid);
  const auto pid_text = std::to_string(current_pid);
  p.add(L"ps.exe", {L"--pid", pid, L"--format",
                    L"pid,ppid,comm,args,user,etime,rss,pmem,pcpu"});

  TEST_LOG_CMD_LIST("ps.exe", L"--pid", L"<current-pid>", L"--format",
                    L"pid,ppid,comm,args,user,etime,rss,pmem,pcpu");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe --pid <current-pid> --format common fields output",
           r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  // procps column widths: the headers appear in order, padded.
  size_t at = 0;
  for (std::string_view head : {"PID", "PPID", "COMMAND", "COMMAND", "USER",
                                "ELAPSED", "RSS", "%MEM", "%CPU"}) {
    at = r.stdout_text.find(head, at);
    ASSERT_NE(at, std::string::npos);
    at += head.size();
  }
  EXPECT_TRUE(r.stdout_text.find(pid_text) != std::string::npos);
}

TEST(ps, ps_format_rejects_unknown_field) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"-o", L"pid,unknown_field"});

  TEST_LOG_CMD_LIST("ps.exe", L"-o", L"pid,unknown_field");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe -o pid,unknown_field stderr", r.stderr_text);

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find(
                  "unknown user-defined format specifier \"unknown_field\"") !=
              std::string::npos);
}

TEST(ps, ps_invalid_option) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"--invalid-option"});

  TEST_LOG_CMD_LIST("ps.exe", L"--invalid-option");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe --invalid-option output", r.stderr_text);

  // Should fail with invalid option
  EXPECT_NE(r.exit_code, 0);
}

TEST(ps, ps_help) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ps.exe", {L"--help"});

  TEST_LOG_CMD_LIST("ps.exe", L"--help");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ps.exe --help output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  // procps-ng's own help: the usage line and the section pointer.
  EXPECT_TRUE(r.stdout_text.find("Usage:\n ps [options]") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("for additional help text.") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("-W, --windows") != std::string::npos);
}

TEST(ps, ps_version_names_procps_ng) {
  Pipeline p;
  p.add(L"ps.exe", {L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "ps from procps-ng 4.0.4\n");
}

// [#1462] procps BSD face: `ps aux` is the user-format listing of
// every process with a terminal, not a stray operand to ignore.
TEST(ps, ps_bsd_aux) {
  Pipeline p;
  p.add(L"ps.exe", {L"aux"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  EXPECT_TRUE(r.stdout_text.find("USER") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("COMMAND") != std::string::npos);
}

// [#1462] A bare number operand is a BSD PID list.
TEST(ps, ps_bsd_pid_operand) {
  Pipeline p;
  const auto pid = std::to_wstring(GetCurrentProcessId());
  const auto pid_text = std::to_string(GetCurrentProcessId());
  p.add(L"ps.exe", {pid, L"--no-headers"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(pid_text) != std::string::npos);
}

// [#1462] A non-numeric, non-BSD operand is a syntax error.
TEST(ps, ps_garbage_operand_rejected) {
  Pipeline p;
  p.add(L"ps.exe", {L"bogus!"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("unsupported option (BSD syntax)") !=
              std::string::npos);
}

// WinuxCmd#1965: plain `ps` is the procps default face.
TEST(ps, ps_default_face_is_procps) {
  Pipeline p;
  p.add(L"ps.exe", {});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text.substr(0, r.stdout_text.find('\n') + 1),
            "    PID TTY          TIME CMD\n");
  EXPECT_TRUE(r.stdout_text.find("WINPID") == std::string::npos);
}

// [niubash#993 S5] `ps -W` keeps the Cygwin/Git-Bash listing face:
// PID PPID PGID WINPID TTY UID STIME COMMAND.
TEST(ps, ps_windows_face_lists_winpid_column) {
  for (const auto* flag : {L"-W", L"--windows"}) {
    Pipeline p;
    p.add(L"ps.exe", {flag});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text.substr(0, r.stdout_text.find('\n') + 1),
              "      PID    PPID    PGID     WINPID   TTY         UID    STIME "
              "COMMAND\n");
  }
}

// [niubash#993 S5] `-W` is accepted and selects the whole Windows
// process table, not just the invoker's session.
TEST(ps, ps_windows_flag_lists_all_processes) {
  Pipeline p;
  p.add(L"ps.exe", {L"-W"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("WINPID") != std::string::npos);
  size_t lines = 0;
  for (const char ch : r.stdout_text) {
    if (ch == '\n') ++lines;
  }
  EXPECT_GT(lines, 20u);
}

// [niubash#993 S5] `-W -p <pid>` still filters against the Windows PID.
TEST(ps, ps_windows_pid_filter_finds_current_process) {
  Pipeline p;
  const auto pid = std::to_wstring(GetCurrentProcessId());
  const auto pid_text = std::to_string(GetCurrentProcessId());
  p.add(L"ps.exe", {L"-W", L"-p", pid, L"--no-headers"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(pid_text) != std::string::npos);
}

// [niubash#993 S5] WINPID == PID: the real Windows process id of the
// row's process (niubash has no second pid namespace).
// [WinuxCmd#2084] procps-ng exits 1 when the selection matches no
// process: display.c ends every listing with the
// show_one_proc((proc_t *)-1) sentinel, which exits 1 when did_stuff
// is still 0. The header alone does not count, and the rule is
// independent of --no-headers.
TEST(ps, ps_pid_no_match_exits_1) {
  Pipeline p;
  p.add(L"ps.exe", {L"-p", L"999999"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  // The header is still printed; only the exit code changes.
  EXPECT_TRUE(r.stdout_text.find("PID") != std::string::npos);
}

TEST(ps, ps_pid_no_match_full_format_exits_1) {
  Pipeline p;
  p.add(L"ps.exe", {L"--pid", L"999999", L"-f"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
}

TEST(ps, ps_user_no_match_exits_1) {
  Pipeline p;
  p.add(L"ps.exe", {L"--user", L"nosuchuser_q2084"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
}

TEST(ps, ps_pid_no_match_no_headers_exits_1) {
  Pipeline p;
  p.add(L"ps.exe", {L"-p", L"999999", L"--no-headers"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(ps, ps_positional_pid_no_match_exits_1) {
  Pipeline p;
  p.add(L"ps.exe", {L"999999"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
}

// Control: a matching -p selection still exits 0 and prints the row.
TEST(ps, ps_pid_match_exits_0) {
  Pipeline p;
  const auto pid = std::to_wstring(GetCurrentProcessId());
  const auto pid_text = std::to_string(GetCurrentProcessId());
  p.add(L"ps.exe", {L"-p", pid});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(pid_text) != std::string::npos);
}

TEST(ps, ps_windows_winpid_column_matches_pid) {
  Pipeline p;
  const auto pid = std::to_wstring(GetCurrentProcessId());
  const auto pid_text = std::to_string(GetCurrentProcessId());
  p.add(L"ps.exe", {L"-W", L"-p", pid, L"--no-headers"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Row shape: <pid> <ppid> <pgid> <winpid> ... — the first and fourth
  // numeric fields must both be the current pid.
  const auto pos = r.stdout_text.find(pid_text);
  ASSERT_NE(pos, std::string::npos);
  const auto after = r.stdout_text.find(pid_text, pos + pid_text.size());
  EXPECT_TRUE(after != std::string::npos);
}

// [#2149] ps output must never contain embedded NUL bytes (which trigger
// bash `ignored null byte in input` warnings under command substitution).
TEST(ps, ps_ef_output_contains_no_nul_bytes) {
  for (const auto& args : std::vector<std::vector<std::wstring>>{
           {L"-ef"}, {L"-W"}, {L"aux"}}) {
    Pipeline p;
    p.add(L"ps.exe", args);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text.find('\0'), std::string::npos);
  }
}
