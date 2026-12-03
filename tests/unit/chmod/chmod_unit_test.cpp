// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

namespace {
auto is_readonly(const std::filesystem::path& path) -> bool {
  DWORD attrs = GetFileAttributesW(path.wstring().c_str());
  return attrs != INVALID_FILE_ATTRIBUTES &&
         (attrs & FILE_ATTRIBUTE_READONLY) != 0;
}

auto set_readonly(const std::filesystem::path& path, bool readonly) -> bool {
  DWORD attrs = GetFileAttributesW(path.wstring().c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) {
    return false;
  }

  if (readonly) {
    attrs |= FILE_ATTRIBUTE_READONLY;
  } else {
    attrs &= ~FILE_ATTRIBUTE_READONLY;
  }

  return SetFileAttributesW(path.wstring().c_str(), attrs) != 0;
}

// A junction needs no privilege; commands treat it like a symlink.
auto make_junction(const std::filesystem::path& link,
                   const std::filesystem::path& target) -> bool {
  const std::wstring command = L"mklink /J \"" + link.wstring() + L"\" \"" +
                               target.wstring() + L"\" >nul";
  return _wsystem(command.c_str()) == 0;
}
}  // namespace

// WinuxCmd#2007: GNU 9.4 refuses to operate on a dangling link operand.
TEST(chmod, chmod_dangling_symlink_operand) {
  TempDir tmp;
  tmp.write("f", "x");
  EXPECT_TRUE(make_junction(tmp.path / "dang", tmp.path / "gone"));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-v", L"444", L"dang", L"f"});
  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod stdout", r.stdout_text);
  TEST_LOG("chmod stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(
      r.stderr_text.find("chmod: cannot operate on dangling symlink 'dang'"),
      std::string::npos);
  EXPECT_NE(r.stdout_text.find("'dang' could not be accessed"),
            std::string::npos);
  EXPECT_TRUE(is_readonly(tmp.path / "f"));
}

// WinuxCmd#2007: GNU 9.4 chmod has no -h.
TEST(chmod, chmod_short_h_is_invalid) {
  TempDir tmp;
  tmp.write("f", "x");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-h", L"444", L"f"});
  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("invalid option -- 'h'"), std::string::npos);
  EXPECT_FALSE(is_readonly(tmp.path / "f"));
}

TEST(chmod, chmod_numeric_644) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"644", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"644", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_numeric_444_sets_readonly_like_msys) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"444", L"test.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_numeric_755) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"755", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"755", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(chmod, chmod_symbolic_add) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"u+w", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"u+w", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(chmod, chmod_symbolic_remove) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"go-w", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"go-w", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_symbolic_owner_remove_sets_readonly_like_msys) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"u-w", L"test.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_symbolic_assign_without_owner_write_sets_readonly) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"a=rx", L"test.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_verbose) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-v", L"644", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-v", L"644", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(chmod, chmod_recursive) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");
  std::filesystem::create_directory(tmp.path / "subdir");
  tmp.write("subdir/file.txt", "world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-R", L"755", L"subdir"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-R", L"755", L"subdir");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(chmod, chmod_multiple_files) {
  TempDir tmp;
  tmp.write("file1.txt", "hello\n");
  tmp.write("file2.txt", "world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"644", L"file1.txt", L"file2.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"644", L"file1.txt", L"file2.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(chmod, chmod_changes) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-c", L"755", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-c", L"755", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(chmod, chmod_wildcard_multiple_files) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\n");
  tmp.write("b.txt", "beta\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"644", L"*.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"644", L"*.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod wildcard output", r.stdout_text);

  // [GNU] chmod receives shell-expanded operands; the program itself treats
  // them literally (the §3 cp precedent). Probe WSL 9.4:
  //   chmod 644 '*.txt' -> chmod: cannot access '*.txt': No such file or
  //   directory                                             (rc 1)
  // The 1.x applet glob-expanded inside the command; retired in 2.0.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("chmod: cannot access '*.txt': No such file or "
                               "directory"),
            std::string::npos);
  EXPECT_FALSE(is_readonly(tmp.path / "a.txt"));
  EXPECT_FALSE(is_readonly(tmp.path / "b.txt"));
}

TEST(chmod, chmod_preserve_root_recursive_root_failsafe) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-R", L"--preserve-root", L"755", L"/"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-R", L"--preserve-root", L"755", L"/");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod preserve-root stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stderr_text,
            "chmod: it is dangerous to operate recursively on '/'\n"
            "chmod: use --no-preserve-root to override this failsafe\n");
}

TEST(chmod, chmod_reference_copies_reference_mode_approximation) {
  TempDir tmp;
  tmp.write("reference.txt", "ref\n");
  tmp.write("target.txt", "target\n");

  EXPECT_TRUE(set_readonly(tmp.path / "reference.txt", true));
  EXPECT_TRUE(set_readonly(tmp.path / "target.txt", false));

  EXPECT_TRUE(is_readonly(tmp.path / "reference.txt"));
  EXPECT_FALSE(is_readonly(tmp.path / "target.txt"));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"--reference=reference.txt", L"target.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"--reference=reference.txt", L"target.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod reference stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "target.txt"));
}

TEST(chmod, chmod_reference_missing_reference_reports_gnu_style_error) {
  TempDir tmp;
  tmp.write("target.txt", "target\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"--reference=missing.txt", L"target.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"--reference=missing.txt", L"target.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod missing reference stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stderr_text,
            "chmod: failed to get attributes of 'missing.txt': No such file or "
            "directory\n");
}

TEST(chmod, chmod_invalid_mode_reports_gnu_style_error_before_file_access) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"u+gr", L"missing.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"u+gr", L"missing.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod invalid mode stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stderr_text,
            "chmod: invalid mode: 'u+gr'\n"
            "Try 'chmod --help' for more information.\n");
}

TEST(chmod, chmod_gnu_negative_mode_first_operand_is_accepted) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");
  EXPECT_TRUE(set_readonly(tmp.path / "test.txt", false));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-w", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-w", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod -w stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_gnu_negative_mode_after_file_is_accepted) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");
  EXPECT_TRUE(set_readonly(tmp.path / "test.txt", false));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"test.txt", L"-w"});

  TEST_LOG_CMD_LIST("chmod.exe", L"test.txt", L"-w");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod file -w stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_gnu_repeated_negative_modes_are_accepted) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");
  EXPECT_TRUE(set_readonly(tmp.path / "test.txt", false));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-w", L"-w", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-w", L"-w", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod -w -w stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_gnu_negative_mode_before_double_dash_is_accepted) {
  TempDir tmp;
  tmp.write("test.txt", "hello\n");
  EXPECT_TRUE(set_readonly(tmp.path / "test.txt", false));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"chmod.exe", {L"-w", L"--", L"test.txt"});

  TEST_LOG_CMD_LIST("chmod.exe", L"-w", L"--", L"test.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("chmod -w -- file stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "test.txt"));
}

TEST(chmod, chmod_symbolic_1331_copy_and_multiop) {
  TempDir tmp;
  tmp.write("f", "hello\n");

  auto run_chmod = [&tmp](const std::vector<std::wstring>& args) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"chmod.exe", args);
    return p.run();
  };

  // Copy clause: g=u on 0644 displays as 0664 (#1331).
  auto r1 = run_chmod({L"-v", L"g=u", L"f"});
  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_NE(r1.stdout_text.find("mode of 'f' changed from 0644 "
                                "(rw-r--r--) to 0664 (rw-rw-r--)"),
            std::string::npos);

  // Multi-op clause in one segment: u+rw-x.
  tmp.write("f2", "hello\n");
  auto r0 = run_chmod({L"640", L"f2"});
  EXPECT_EQ(r0.exit_code, 0);
  auto r2 = run_chmod({L"u+rw-x", L"f2"});
  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_FALSE(is_readonly(tmp.path / "f2"));

  // Empty-perms clauses are valid: a= clears (read-only set), u+ and
  // u- are no-ops.  The old grammar rejected all three.
  tmp.write("f3", "hello\n");
  auto r3 = run_chmod({L"a=", L"f3"});
  EXPECT_EQ(r3.exit_code, 0);
  EXPECT_TRUE(is_readonly(tmp.path / "f3"));
  auto r4 = run_chmod({L"u+", L"f3"});
  EXPECT_EQ(r4.exit_code, 0);
  auto r5 = run_chmod({L"u-", L"f3"});
  EXPECT_EQ(r5.exit_code, 0);

  // A copy letter mixed with rwx letters is invalid.
  auto r6 = run_chmod({L"u+ug", L"f"});
  EXPECT_NE(r6.exit_code, 0);
  auto r7 = run_chmod({L"g+ur", L"f"});
  EXPECT_NE(r7.exit_code, 0);
}
