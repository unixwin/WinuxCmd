// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

// #2147: distinguish a file in the path from an absent parent. In both
// cases cat must still read the next operand.
TEST(cat, file_parent_diagnostic_at_product_entry) {
  TempDir tmp;
  tmp.write("plain", "ok\n");
  const auto check = [&](const wchar_t* path, const char* diagnostic) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.set_env(L"LC_ALL", L"C");
    p.add(L"winuxcmd.exe", {L"cat", path, L"plain"});
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ(r.stdout_text, "ok\n");
    EXPECT_EQ(r.stderr_text, diagnostic);
  };
  check(L"plain/sub", "cat: plain/sub: Not a directory\n");
  check(L"plain/sub/deeper", "cat: plain/sub/deeper: Not a directory\n");
  check(L"missing/child", "cat: missing/child: No such file or directory\n");
  check(L"plain/", "cat: plain/: Not a directory\n");
  tmp.write("folder/inside", "ok\n");
  check(L"missing/../plain/child",
        "cat: missing/../plain/child: No such file or directory\n");
  check(L"folder/../plain/child",
        "cat: folder/../plain/child: Not a directory\n");
}

TEST(cat, cat_basic_file) {
  TempDir tmp;
  tmp.write("a.txt", "hello\nworld\n");

  TEST_LOG_FILE_CONTENT("a.txt", "hello\nworld\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"a.txt"});

  TEST_LOG_CMD_LIST("cat.exe", L"a.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cat.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hello\nworld\n");
}

TEST(cat, cat_reads_utf8_filename) {
  TempDir tmp;
  const std::wstring name = L"\x6D4B\x8BD5.txt";
  {
    std::ofstream out(tmp.path / name, std::ios::binary);
    out << "utf8\n";
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {name});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "utf8\n");
}

TEST(cat, cat_solo_test) {
  Pipeline p;
  p.set_stdin("hello\nworld\n");
  p.add(L"cat.exe", {});

  TEST_LOG_CMD_LIST("cat.exe");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);

  TEST_LOG_HEX("cat.exe output", r.stdout_text);
  TEST_LOG("cat.exe output visible", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(cat, cat_pipe_wc) {
  Pipeline p;
  p.set_stdin("hello\nworld\n");
  p.add(L"cat.exe", {});
  p.add(L"wc.exe", {L"-l"});

  std::cout << "Pipeline steps:" << std::endl;
  std::cout << "  1. cat.exe (stdin -> stdout)" << std::endl;
  std::cout << "  2. wc.exe -l (stdin -> stdout)" << std::endl;

  TEST_LOG_CMD_LIST("cat.exe");
  TEST_LOG_CMD_LIST("wc.exe", L"-l");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("Pipeline output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "2\n");
}

TEST(cat, cat_wildcard) {
  TempDir tmp;
  tmp.write("file1.txt", "content1\n");
  tmp.write("file2.txt", "content2\n");
  tmp.write("other.log", "log content\n");

  TEST_LOG_FILE_CONTENT("file1.txt", "content1\n");
  TEST_LOG_FILE_CONTENT("file2.txt", "content2\n");
  TEST_LOG_FILE_CONTENT("other.log", "log content\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"*.txt"});

  TEST_LOG_CMD_LIST("cat.exe", L"*.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cat.exe *.txt output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("content1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("content2") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("log content") == std::string::npos);
}

TEST(cat, cat_trusts_shell_owned_glob_arguments) {
  TempDir tmp;
  tmp.write("file.txt", "content\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"WINUX_SHELL_GLOB", L"done");
  p.add(L"cat.exe", {L"*.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("*.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("content") == std::string::npos);
}

TEST(cat, cat_wildcard_question_mark) {
  TempDir tmp;
  tmp.write("file1.txt", "content1\n");
  tmp.write("file2.txt", "content2\n");
  tmp.write("file10.txt", "content10\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"file?.txt"});

  TEST_LOG_CMD_LIST("cat.exe", L"file?.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cat.exe file?.txt output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("content1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("content2") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("content10") == std::string::npos);
}

TEST(cat, cat_wildcard_char_class) {
  TempDir tmp;
  tmp.write("a.txt", "aaa\n");
  tmp.write("b.txt", "bbb\n");
  tmp.write("c.log", "ccc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"[ab]*"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("aaa") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("bbb") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("ccc") == std::string::npos);
}

TEST(cat, cat_wildcard_char_class_in_parent_directory_segment) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "d1");
  std::filesystem::create_directories(tmp.path / "d2");
  std::filesystem::create_directories(tmp.path / "d3");
  tmp.write("d1/a.txt", "aaa\n");
  tmp.write("d2/b.txt", "bbb\n");
  tmp.write("d3/c.txt", "ccc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"d[12]\\*.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("aaa") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("bbb") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("ccc") == std::string::npos);
}

TEST(cat, cat_char_class_prefers_glob_over_same_spelling_literal_path) {
  TempDir tmp;
  tmp.write("[ab].txt", "literal\n");
  tmp.write("a.txt", "aaa\n");
  tmp.write("b.txt", "bbb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"[ab].txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("aaa") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("bbb") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("literal") == std::string::npos);
}

TEST(cat, cat_wildcard_star_excludes_leading_dot_files) {
  TempDir tmp;
  tmp.write("visible.txt", "visible\n");
  tmp.write(".hidden.txt", "hidden\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"*.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "visible\n");
}

TEST(cat, cat_wildcard_star_does_not_match_via_dos_short_names) {
  // Regression: FindFirstFileW also matches 8.3 short names, so "*1" used to
  // hit ".dot"/"plainfile" through generated names like "DOT~1"/"PLAINF~1".
  TempDir tmp;
  tmp.write("x1", "x1-content\n");
  tmp.write(".dot", "dot-content\n");
  tmp.write("plainfile", "plain-content\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"*1"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "x1-content\n");
}

TEST(cat, cat_wildcard_bracket_dot_class_cannot_match_leading_dot) {
  // GNU: "[.]x" does not match ".x" — a leading dot requires a literal '.'
  // in the pattern, and a bracket expression does not bypass the rule.
  TempDir tmp;
  tmp.write(".x", "dotx\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"[.]x"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("[.]x") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("dotx") == std::string::npos);
}

TEST(cat, cat_wildcard_literal_dot_matches_dotfiles) {
  TempDir tmp;
  tmp.write(".x", "dotx\n");
  tmp.write("plain", "plain\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L".*"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "dotx\n");
}

TEST(cat, cat_wildcard_in_subdirectory_excludes_dotfiles) {
  TempDir tmp;
  tmp.write("sub/visible", "visible\n");
  tmp.write("sub/.hidden", "hidden\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"sub/*"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "visible\n");
}

TEST(cat, cat_wildcard_star_is_case_sensitive) {
  TempDir tmp;
  tmp.write("CASE.TXT", "upper\n");
  tmp.write("lower.txt", "lower\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"*.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "lower\n");
}

TEST(cat, cat_wildcard_star_uppercase_pattern_is_case_sensitive) {
  TempDir tmp;
  tmp.write("CASE.TXT", "upper\n");
  tmp.write("lower.txt", "lower\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"*.TXT"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "upper\n");
}

TEST(cat, cat_wildcard_char_class_is_case_sensitive) {
  TempDir tmp;
  tmp.write("UPPER.txt", "upper\n");
  tmp.write("lower.txt", "lower\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"[A-Z]*"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "upper\n");
}

TEST(cat, cat_directory_input_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"indir"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cat: indir: Is a directory") !=
              std::string::npos);
}

TEST(cat, cat_directory_input_accepts_trailing_separator_diagnostic) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"indir/"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cat: indir/: Is a directory") !=
              std::string::npos);
}

TEST(cat, cat_file_with_trailing_separator_reports_not_directory) {
  TempDir tmp;
  tmp.write("file.txt", "payload\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"file.txt/"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("cat: file.txt/: Not a directory") !=
              std::string::npos);
}

TEST(cat, cat_missing_input_reports_gnu_shaped_diagnostic) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"missing.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("cat: missing.txt: No such file or directory") !=
      std::string::npos);
}

TEST(cat, cat_number_uses_gnu_tab_separator) {
  TempDir tmp;
  tmp.write("n.txt", "alpha\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-n", L"n.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "     1\talpha\n");
}

TEST(cat, cat_number_preserves_final_unterminated_line) {
  TempDir tmp;
  tmp.write("tail.txt", "tail");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-n", L"tail.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "     1\ttail");
}

TEST(cat, cat_show_ends_crlf_outputs_caret_m) {
  TempDir tmp;
  tmp.write("crlf.txt", "alpha\r\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-e", L"crlf.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "alpha^M$\n");
}

// #1479: -E sets show_ends WITHOUT show_nonprinting (cat.c:625),
// so the CR of a CRLF pair is held as pending_cr and rendered ^M
// (cat.c:475). The transform ASCII-run fast path must not bulk-
// copy a CR past that state machine.
TEST(cat, cat_show_ends_only_crlf_outputs_caret_m) {
  TempDir tmp;
  tmp.write("crlf.txt", "alpha\r\nbeta\r\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-E", L"crlf.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "alpha^M$\nbeta^M$\n");
}

// #1479: a CR before a non-LF stays raw in place, and a trailing
// CR at end of file is written raw (cat.c:393/793).
TEST(cat, cat_show_ends_cr_matrix) {
  TempDir tmp;
  tmp.write("matrix.txt", "a\rb\r\nc\r");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-E", L"matrix.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\rb^M$\nc\r");
}

// #1479: the pending CR straddling the 64 KiB chunk edge — CR is
// the chunk's last byte, LF the next chunk's first — still
// renders ^M before the $.
TEST(cat, cat_show_ends_cr_at_chunk_edge) {
  TempDir tmp;
  const std::string body = std::string(65535, 'a') + "\r\nend\n";
  tmp.write("edge.txt", body);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-E", L"edge.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 std::string(65535, 'a') + "^M$\nend$\n");
}

TEST(cat, cat_squeeze_blank_keeps_space_only_lines) {
  TempDir tmp;
  tmp.write("blank.txt", "\n\n \n\n\nx\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-s", L"blank.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "\n \n\nx\n");
}

TEST(cat, cat_u_is_ignored_compatibility_option) {
  TempDir tmp;
  tmp.write("u.txt", "alpha\nbeta\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-u", L"u.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "alpha\nbeta\n");
}

TEST(cat, cat_show_all_quotes_nonprinting_like_gnu) {
  TempDir tmp;
  tmp.write_bytes(
      "visible.bin",
      std::vector<char>{static_cast<char>(0x41), static_cast<char>(0x09),
                        static_cast<char>(0x42), static_cast<char>(0x0D),
                        static_cast<char>(0x0A), static_cast<char>(0x7F),
                        static_cast<char>(0x80), static_cast<char>(0xFF),
                        static_cast<char>(0x0A), static_cast<char>(0x0A),
                        static_cast<char>(0x5A)});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-A", L"visible.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "A^IB^M$\n^?M-^@M-^?$\n$\nZ");
}
// #1305: an unknown long option keeps its "=value" in the diagnostic.
TEST(cat, cat_unknown_long_option_keeps_attached_value_in_message) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"--unknown=x"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("unrecognized option '--unknown=x'") !=
              std::string::npos);
}

// #1301: a Bool long option must reject "--flag=value" instead of
// silently ignoring the value.
TEST(cat, cat_bool_long_option_rejects_attached_value) {
  TempDir tmp;
  tmp.write("input.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"--show-ends=foo", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("option '--show-ends' doesn't allow an argument") !=
              std::string::npos);
}

// #1301: --help takes no argument either (dispatcher path).
TEST(cat, cat_help_rejects_attached_value) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"--help=foo"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("option '--help' doesn't allow an argument") !=
              std::string::npos);
}


TEST(cat, issue_1283_drive_colon_operand_reads_carrier_file) {
  TempDir tmp;
  const wchar_t drive = tmp.wpath()[0];
  const std::wstring carrier =
      std::wstring(1, drive) + L'\uF03A' + L"wux.txt";
  temp_dir_detail::write_all(tmp.path / carrier, "hello\n", 6);
  const std::wstring operand = std::wstring(1, drive) + L":wux.txt";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {operand});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hello\n");
}

namespace {
// #1288 fixture: an 8x40 directory chain (composed path past MAX_PATH),
// created through the extended-length API. Empty result: skip the test.
auto make_deep_tree_1288(const TempDir& tmp) -> std::wstring {
  std::wstring cursor = tmp.wpath();
  const std::wstring component(40, L'x');
  for (int i = 0; i < 8; ++i) {
    cursor += L"\\" + component;
    const std::wstring extended =
        cursor.rfind(L"\\\\?\\", 0) == 0 ? cursor : L"\\\\?\\" + cursor;
    if (!CreateDirectoryW(extended.c_str(), nullptr)) {
      const DWORD err = GetLastError();
      if (err != ERROR_ALREADY_EXISTS) return {};
    }
  }
  return cursor;
}
auto extended_1288(const std::wstring& p) -> std::wstring {
  return p.rfind(L"\\\\?\\", 0) == 0 ? p : L"\\\\?\\" + p;
}
}  // namespace

TEST(cat, issue_1288_glob_expands_past_max_path) {
  TempDir tmp;
  const std::wstring deep = make_deep_tree_1288(tmp);
  if (deep.empty() || deep.size() <= MAX_PATH) {
    std::cout << "  SKIPPED (deep fixture unavailable)\n";
    return;
  }
  temp_dir_detail::write_all(
      std::filesystem::path(extended_1288(deep)) / L"globbed.txt", "glob\n",
      5);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"WINUX_SHELL_GLOB", L"native");
  p.add(L"cat.exe", {deep + L"\\*.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "glob\n");
}

// ---------------------------------------------------------------------------
// Issue #1368: GNU cat's first failed stdout write reaches write_error()
// (system.h:960): one "cat: write error: <strerror>" diagnostic, exit 1.
// With stdout closed (`>&-`) the child has no std-output handle, so the
// first flush fails with ERROR_INVALID_HANDLE — the Win32 image of EBADF —
// and cat must no longer exit 0 silently.
// ---------------------------------------------------------------------------
TEST(cat, issue1368_closed_stdout_reports_write_error) {
  TempDir tmp;
  tmp.write("input.txt", "hello\nworld\n");
  const std::wstring operand = (tmp.path / L"input.txt").wstring();

  auto r =
      run_command_closed_stdout(ProjectPaths::exe(L"cat.exe"), {operand});

  EXPECT_EXIT_CODE(r, 1);
  EXPECT_CONTAINS(r.stderr_text, "cat: write error: ");
  EXPECT_CONTAINS(r.stderr_text, "Bad file descriptor");
}

TEST(cat, nul_txt_reads_file_issue1333) {
  TempDir tmp;
  tmp.write("NUL.txt", "real-content\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"NUL.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "real-content\n");
}

TEST(cat, bare_nul_still_device_issue1333) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"NUL"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

// #1432: a ".." that reaches a shell-namespace mount base is clamped at
// the base (the POSIX root rule rubash's map_logical_path applies), never
// a pop of a base component. Before the fix, "/../escape.txt" under a
// configured shell root resolved to the root's SIBLING file of the same
// name — the shell and its coreutils children resolved one spelling to
// two different files.
TEST(cat, issue1432_shell_root_dotdot_clamps_at_root) {
  TempDir base;
  const std::filesystem::path root = base.path / "root";
  std::filesystem::create_directory(root);
  {
    std::ofstream inside(root / "escape.txt", std::ios::binary);
    inside << "inside\n";
    std::ofstream outside(base.path / "escape.txt", std::ios::binary);
    outside << "outside\n";
  }

  auto run_cat = [&](const wchar_t* operand) {
    Pipeline p;
    p.set_env(L"__RUBASH_SHELL_ROOT", root.wstring());
    p.set_env(L"NIU_ROOT", L"");
    p.set_env(L"WINUXSH_ROOT", L"");
    p.set_env(L"RUBASH_ROOT", L"");
    p.add(L"cat.exe", {operand});
    return p.run();
  };

  auto plain = run_cat(L"/escape.txt");
  EXPECT_EQ(plain.exit_code, 0);
  EXPECT_EQ_TEXT(plain.stdout_text, "inside\n");

  auto one_up = run_cat(L"/../escape.txt");
  EXPECT_EQ(one_up.exit_code, 0);
  EXPECT_EQ_TEXT(one_up.stdout_text, "inside\n");

  auto two_up = run_cat(L"/../../escape.txt");
  EXPECT_EQ(two_up.exit_code, 0);
  EXPECT_EQ_TEXT(two_up.stdout_text, "inside\n");

  // A ".." below the base still folds lexically (no on-disk "sub" needed).
  auto folded = run_cat(L"/sub/../escape.txt");
  EXPECT_EQ(folded.exit_code, 0);
  EXPECT_EQ_TEXT(folded.stdout_text, "inside\n");
}

// #1432: the clamp applies at every shell_tree_map_w mount, not only the
// payload root — here the /tmp mount (TMPDIR base).
TEST(cat, issue1432_tmp_mount_dotdot_clamps_at_base) {
  TempDir parent;
  const std::filesystem::path tmpbase = parent.path / "tmpbase";
  std::filesystem::create_directory(tmpbase);
  {
    std::ofstream inside(tmpbase / "escape.txt", std::ios::binary);
    inside << "inside\n";
    std::ofstream outside(parent.path / "escape.txt", std::ios::binary);
    outside << "outside\n";
  }

  Pipeline p;
  p.set_env(L"TMPDIR", tmpbase.wstring());
  p.set_env(L"__RUBASH_SHELL_ROOT", parent.wpath());
  p.set_env(L"NIU_ROOT", L"");
  p.set_env(L"WINUXSH_ROOT", L"");
  p.set_env(L"RUBASH_ROOT", L"");
  p.add(L"cat.exe", {L"/tmp/../escape.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "inside\n");
}

// #1127-P4: the passthrough arm forwards 64 KiB blocks (was 8 KiB).
// Output must stay byte-identical for content larger than one block,
// including NUL bytes and a size that is not a block multiple, across
// two operands.
TEST(cat, cat_passthrough_large_binary_exact_issue1127) {
  TempDir tmp;
  std::string content;
  content.reserve(200000);
  for (int i = 0; i < 200000; ++i) {
    content.push_back(static_cast<char>(i & 0xFF));
  }
  tmp.write("big.bin", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"big.bin", L"big.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, content + content);
}

// #1127-P4: the transform arm bulk-copies verbatim ASCII runs around
// the bytes it renders specially. With -v, a >64 KiB printable run
// passes through untouched and control/high bytes keep their GNU
// ^X / M-x forms at and after the chunk edge.
TEST(cat, cat_show_nonprinting_long_run_issue1127) {
  TempDir tmp;
  const std::string run(70000, 'x');
  tmp.write("mixed.txt", run + "\x01\x7f\x80\xc3\xa9\tend\nshort\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-v", L"mixed.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // 0x01 -> ^A, 0x7f -> ^?, 0x80 -> M-^@, the C3 A9 pair -> M-C M-)
  // (each high byte rendered separately), TAB stays TAB under -v.
  EXPECT_EQ_TEXT(r.stdout_text, run + "^A^?M-^@M-CM-)\tend\nshort\n");
}

// #1127-P4: line-start bookkeeping (numbering, blank squeezing, line
// ends) must be identical when a single line straddles the transform
// chunk boundary.
TEST(cat, cat_number_squeeze_ends_long_lines_issue1127) {
  TempDir tmp;
  const std::string long_line(70000, 'a');
  tmp.write("lines.txt", long_line + "\n\n\n\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-n", L"-s", L"-E", L"lines.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "     1\t" + long_line + "$\n     2\t$\n     3\tb$\n");
}

// #1127-P4: -T rendering at the tail of a long verbatim run.
TEST(cat, cat_show_tabs_after_long_run_issue1127) {
  TempDir tmp;
  const std::string run(70000, 'a');
  tmp.write("tabs.txt", run + "\tx\nnext\tline\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cat.exe", {L"-T", L"tabs.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, run + "^Ix\nnext^Iline\n");
}

// #1803: a directory bound to stdin must report EISDIR (rc 1), not silent
// EOF (rc 0). The Pipeline harness can only feed stdin through a pipe, so
// these nails spawn cat.exe directly with a directory handle (opened with
// FILE_FLAG_BACKUP_SEMANTICS, the shape a shell binds for `cat < dir` /
// `exec 0<dir; cat`) as the child's stdin and capture stdout/stderr
// through pipes.
namespace {
struct DirStdinResult {
  int exit_code = -1;
  std::string stdout_text;
  std::string stderr_text;
};

std::string read_pipe_to_eof(HANDLE h) {
  std::string out;
  char buf[4096];
  DWORD got = 0;
  while (ReadFile(h, buf, sizeof(buf), &got, nullptr) && got > 0) {
    out.append(buf, got);
  }
  return out;
}

DirStdinResult run_cat_with_dir_stdin(const std::filesystem::path& dir,
                                      const std::vector<std::wstring>& args) {
  DirStdinResult result;
  SECURITY_ATTRIBUTES sa{sizeof(sa), nullptr, TRUE};
  HANDLE hDir = CreateFileW(
      dir.wstring().c_str(), GENERIC_READ,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, &sa,
      OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr);
  EXPECT_NE(hDir, INVALID_HANDLE_VALUE);
  if (hDir == INVALID_HANDLE_VALUE) return result;
  HANDLE out_r = nullptr, out_w = nullptr, err_r = nullptr, err_w = nullptr;
  EXPECT_TRUE(CreatePipe(&out_r, &out_w, &sa, 0));
  EXPECT_TRUE(CreatePipe(&err_r, &err_w, &sa, 0));
  SetHandleInformation(out_r, HANDLE_FLAG_INHERIT, 0);
  SetHandleInformation(err_r, HANDLE_FLAG_INHERIT, 0);

  std::filesystem::path exe = ProjectPaths::exe(L"cat.exe");
  std::vector<std::wstring> full_args = args;
  if (!std::filesystem::exists(exe)) {
    // #1438: no cat.exe entry in the default edition — reach it through
    // the multicall verb like Pipeline does.
    exe = ProjectPaths::exe(L"winuxcmd.exe");
    full_args.insert(full_args.begin(), L"cat");
  }
  std::wstring cmdline = L"\"" + exe.wstring() + L"\"";
  for (const auto& a : full_args) {
    cmdline += L" \"";
    cmdline += a;
    cmdline += L"\"";
  }

  STARTUPINFOW si{};
  si.cb = sizeof(si);
  si.dwFlags = STARTF_USESTDHANDLES;
  si.hStdInput = hDir;
  si.hStdOutput = out_w;
  si.hStdError = err_w;
  PROCESS_INFORMATION pi{};
  std::vector<wchar_t> cmd(cmdline.begin(), cmdline.end());
  cmd.push_back(L'\0');
  EXPECT_TRUE(CreateProcessW(nullptr, cmd.data(), nullptr, nullptr, TRUE, 0,
                             nullptr, nullptr, &si, &pi));
  if (pi.hProcess == nullptr) return result;
  CloseHandle(out_w);
  CloseHandle(err_w);
  CloseHandle(hDir);
  // The child writes at most one diagnostic line; draining after spawn
  // cannot deadlock on the pipe buffer.
  result.stdout_text = read_pipe_to_eof(out_r);
  result.stderr_text = read_pipe_to_eof(err_r);
  CloseHandle(out_r);
  CloseHandle(err_r);
  EXPECT_EQ(WaitForSingleObject(pi.hProcess, 30000), WAIT_OBJECT_0);
  DWORD rc = 0;
  EXPECT_TRUE(GetExitCodeProcess(pi.hProcess, &rc));
  result.exit_code = static_cast<int>(rc);
  CloseHandle(pi.hProcess);
  CloseHandle(pi.hThread);
  return result;
}
}  // namespace

TEST(cat, issue1803_dir_on_stdin_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");
  auto r = run_cat_with_dir_stdin(tmp.path / "indir", {});
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("cat: -: Is a directory") !=
              std::string::npos);
}

TEST(cat, issue1803_dir_on_stdin_dash_operand_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");
  auto r = run_cat_with_dir_stdin(tmp.path / "indir", {L"-"});
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("cat: -: Is a directory") !=
              std::string::npos);
}

TEST(cat, issue1803_dir_on_stdin_dev_stdin_operand_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");
  auto r = run_cat_with_dir_stdin(tmp.path / "indir", {L"/dev/stdin"});
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("cat: /dev/stdin: Is a directory") !=
              std::string::npos);
}
