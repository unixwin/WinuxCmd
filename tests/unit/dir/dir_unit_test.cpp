/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

TEST(dir, dir_no_args_lists_current) {
  Pipeline p;
  p.add(L"dir.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should list files in column format
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(dir, dir_lists_files) {
  TempDir tmp;
  std::ofstream(tmp.path / "a.txt") << "hello";
  std::ofstream(tmp.path / "b.txt") << "world";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dir.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("a.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("b.txt") != std::string::npos);
}

TEST(dir, dir_long_format) {
  TempDir tmp;
  std::ofstream(tmp.path / "plain.txt") << "hello";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dir.exe", {L"-l"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("plain.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("total ") != std::string::npos);
}

TEST(dir, dir_show_hidden) {
  TempDir tmp;
  std::ofstream(tmp.path / ".hidden.txt") << "secret";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dir.exe", {L"-a"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(".hidden.txt") != std::string::npos);
}

TEST(dir, dir_recursive) {
  Pipeline p;
  p.add(L"dir.exe", {L"-R"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(dir, dir_preserves_single_argument_with_spaces) {
  TempDir tmp;
  auto spaced_dir = tmp.path / "test data";
  std::filesystem::create_directory(spaced_dir);
  std::ofstream(spaced_dir / "alpha.txt") << "x";

  Pipeline p;
  p.add(L"dir.exe", {spaced_dir.wstring()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_TRUE(r.stdout_text.find("alpha.txt") != std::string::npos);
}

TEST(dir, dir_forwards_directory_option_to_ls) {
  TempDir tmp;
  auto spaced_dir = tmp.path / "test data";
  std::filesystem::create_directory(spaced_dir);
  std::ofstream(spaced_dir / "alpha.txt") << "x";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dir.exe", {L"-d", L"test data"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  // #1761 re-pin: dir forwards to `ls -C -b`, whose -b escapes the space as
  // `test\ data`.  WSL probe (coreutils ls 9.4, 2026-11-15):
  // `ls -C -b -d "test data"` -> `test\ data`, rc 0 -- the escaped bytes are
  // the GNU contract, so the pin now expects the backslash form, not the
  // literal unescaped spelling the retired C++ path printed.
  EXPECT_TRUE(r.stdout_text.find("test\\ data") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("alpha.txt") == std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1922: GNU dir is ls.c under program_name "dir", so diagnostics name
// the invoked program (coreutils 9.4: `dir /nonexistent_xyz` -> "dir: cannot
// access '/nonexistent_xyz': No such file or directory", rc 2).
// ---------------------------------------------------------------------------
TEST(dir, issue1922_missing_operand_names_dir) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dir.exe", {L"missing_xyz"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text,
                  "dir: cannot access 'missing_xyz': No such file or "
                  "directory");
  EXPECT_TRUE(r.stderr_text.find("ls:") == std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1368 + #1922: close_stdout reports a failed stdout write with the
// invoked name and exits LS_FAILURE = 2, which dir shares with ls (same
// ls.c). The rust2 drain applies the per-command write-error status.
// ---------------------------------------------------------------------------
TEST(dir, issue1368_closed_stdout_reports_write_error_and_exits_2) {
  TempDir tmp;
  tmp.write("entry.txt", "x");
  auto r =
      run_command_closed_stdout(ProjectPaths::exe(L"dir.exe"), {tmp.wpath()});

  EXPECT_EXIT_CODE(r, 2);
  EXPECT_CONTAINS(r.stderr_text, "dir: write error: ");
  EXPECT_CONTAINS(r.stderr_text, "Bad file descriptor");
}
