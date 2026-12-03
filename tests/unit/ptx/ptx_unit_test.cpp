// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(ptx, ptx_basic_input) {
  Pipeline p;
  p.set_stdin("hello world\nfoo bar\n");
  p.add(L"ptx.exe", {});

  TEST_LOG_CMD_LIST("ptx.exe");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ptx.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(ptx, ptx_default_width_matches_gnu_alignment) {
  Pipeline p;
  p.set_stdin("alpha beta\n");
  p.add(L"ptx.exe", {});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, std::string(39, ' ') + "alpha beta\n" +
                                    std::string(31, ' ') + "alpha   beta\n");
}

TEST(ptx, ptx_file_input) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  TEST_LOG_FILE_CONTENT("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"a.txt"});

  TEST_LOG_CMD_LIST("ptx.exe", L"a.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("ptx.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

// #1906 L3: GNU ptx's context is the sentence, not the line - without
// sentence punctuation both lines form one context - while `-S '\n'` makes
// every line its own context (GNU coreutils 9.4 bytes).
TEST(ptx, ptx_context_follows_sentences_like_gnu) {
  TempDir tmp;
  tmp.write("a.txt", "alpha one\nbeta two\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-w", L"80", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 std::string(43, ' ') + "alpha one beta two\n" +
                     std::string(31, ' ') + "alpha one   beta two\n" +
                     std::string(35, ' ') + "alpha   one beta two\n" +
                     std::string(26, ' ') + "alpha one beta   two\n");

  Pipeline lines;
  lines.set_cwd(tmp.wpath());
  lines.add(L"ptx.exe", {L"-w", L"80", L"-S", L"\\n", L"a.txt"});
  auto l = lines.run();

  EXPECT_EQ(l.exit_code, 0);
  EXPECT_EQ_TEXT(l.stdout_text, std::string(43, ' ') + "alpha one\n" +
                                    std::string(43, ' ') + "beta two\n" +
                                    std::string(35, ' ') + "alpha   one\n" +
                                    std::string(36, ' ') + "beta   two\n");
}

TEST(ptx, ptx_auto_reference) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-A", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Auto-reference should include line numbers
}

TEST(ptx, ptx_ignore_file) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");
  tmp.write("ignore.txt", "foo\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-i", L"ignore.txt", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Words from ignore file should be excluded
}

TEST(ptx, ptx_gnu_extensions) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-G", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(ptx, ptx_format_roff) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-R", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // RoFF format output
}

TEST(ptx, ptx_format_tex) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-T", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // TeX format output
}

TEST(ptx, ptx_width) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-w", L"80", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(ptx, ptx_break_file) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");
  tmp.write("break.txt", " \n\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-b", L"break.txt", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(ptx, ptx_flag_truncation) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-F", L"X", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(ptx, ptx_macro_name) {
  TempDir tmp;
  tmp.write("a.txt", "hello world\nfoo bar\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"ptx.exe", {L"-M", L"MYMACRO", L"-R", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

// [#1212] fd 0 is text mode by default, so a pipe stopped at the first 0x1A
// and disagreed with the file operand. Both forms must be byte-identical.
TEST(ptx, ptx_stdin_ctrlz_matches_file_operand_issue1212) {
  const std::string payload(
      "AAAA\x1a"
      "BBBB\n",
      10);
  TempDir tmp;
  tmp.write_bytes("p.bin",
                  {'A', 'A', 'A', 'A', 0x1a, 'B', 'B', 'B', 'B', '\n'});

  Pipeline by_file;
  by_file.set_cwd(tmp.wpath());
  by_file.add(L"ptx.exe", {L"p.bin"});
  auto rf = by_file.run();

  Pipeline by_stdin;
  by_stdin.set_stdin(payload);
  by_stdin.add(L"ptx.exe", {});
  auto rs = by_stdin.run();

  EXPECT_EQ(rs.exit_code, 0);
  EXPECT_FALSE(rf.stdout_text.empty());
  EXPECT_EQ(rs.stdout_text, rf.stdout_text);
}
