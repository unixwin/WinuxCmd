/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

TEST(vdir, vdir_no_args_lists_long) {
  Pipeline p;
  p.add(L"vdir.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should list files in long format
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(vdir, vdir_lists_files) {
  TempDir tmp;
  std::ofstream(tmp.path / "test.txt") << "hello";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"vdir.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("test.txt") != std::string::npos);
}

TEST(vdir, vdir_show_hidden) {
  TempDir tmp;
  std::ofstream(tmp.path / ".hidden.txt") << "secret";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"vdir.exe", {L"-a"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(".hidden.txt") != std::string::npos);
}

TEST(vdir, vdir_recursive) {
  Pipeline p;
  p.add(L"vdir.exe", {L"-R"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(vdir, vdir_preserves_single_argument_with_spaces) {
  TempDir tmp;
  auto spaced_dir = tmp.path / "test data";
  std::filesystem::create_directory(spaced_dir);
  std::ofstream(spaced_dir / "beta.txt") << "x";

  Pipeline p;
  p.add(L"vdir.exe", {spaced_dir.wstring()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_TRUE(r.stdout_text.find("beta.txt") != std::string::npos);
}

TEST(vdir, vdir_forwards_directory_option_to_ls) {
  TempDir tmp;
  auto spaced_dir = tmp.path / "test data";
  std::filesystem::create_directory(spaced_dir);
  std::ofstream(spaced_dir / "beta.txt") << "x";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"vdir.exe", {L"-d", L"test data"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_TRUE(r.stdout_text.find("test data") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("beta.txt") == std::string::npos);
}

TEST(vdir, vdir_forwards_format_option_to_ls) {
  TempDir tmp;
  std::ofstream(tmp.path / "alpha.txt") << "a";
  std::ofstream(tmp.path / "beta.txt") << "b";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"vdir.exe", {L"--format=single-column"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_TRUE(r.stdout_text.find("alpha.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("beta.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("total ") == std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1922: GNU vdir is ls.c under program_name "vdir"; its diagnostics
// name the invoked program (coreutils 9.4: `vdir /nonexistent_xyz` ->
// "vdir: cannot access ...", rc 2), and -l is a DEFAULT the user's own
// format option overrides (`vdir -1` prints one name per line).
// ---------------------------------------------------------------------------
TEST(vdir, issue1922_missing_operand_names_vdir) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"vdir.exe", {L"missing_xyz"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text,
                  "vdir: cannot access 'missing_xyz': No such file or "
                  "directory");
  EXPECT_TRUE(r.stderr_text.find("ls:") == std::string::npos);
}

TEST(vdir, issue1922_one_per_line_overrides_the_long_default) {
  TempDir tmp;
  std::ofstream(tmp.path / "alpha.txt") << "a";
  std::ofstream(tmp.path / "beta.txt") << "b";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"vdir.exe", {L"-1"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_EQ_TEXT(r.stdout_text, "alpha.txt\nbeta.txt\n");
}

// ---------------------------------------------------------------------------
// Issue #1368 + #1922: a failed stdout write is "vdir: write error: ..."
// with LS_FAILURE = 2, the status vdir shares with ls (same ls.c).
// ---------------------------------------------------------------------------
TEST(vdir, issue1368_closed_stdout_reports_write_error_and_exits_2) {
  TempDir tmp;
  tmp.write("entry.txt", "x");
  auto r =
      run_command_closed_stdout(ProjectPaths::exe(L"vdir.exe"), {tmp.wpath()});

  EXPECT_EXIT_CODE(r, 2);
  EXPECT_CONTAINS(r.stderr_text, "vdir: write error: ");
  EXPECT_CONTAINS(r.stderr_text, "Bad file descriptor");
}
