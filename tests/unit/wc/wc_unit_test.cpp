// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(wc, wc_direct_input) {
  Pipeline p;
  p.set_stdin("hello\nworld\n");
  p.add(L"wc.exe", {L"-l"});

  TEST_LOG_CMD_LIST("wc.exe", L"-l");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  std::cout << "wc.exe -l direct test:" << std::endl;
  TEST_LOG("Output", r.stdout_text);

  Pipeline p2;
  p2.set_stdin("hello\nworld\n");
  p2.add(L"wc.exe", {});

  TEST_LOG_CMD_LIST("wc.exe");

  auto r2 = p2.run();

  TEST_LOG_EXIT_CODE(r2);
  TEST_LOG("wc.exe (no args) output", r2.stdout_text);

  EXPECT_EQ_TEXT(r.stdout_text, "2\n");
  EXPECT_EQ_TEXT(r2.stdout_text, "      2       2      12\n");
}

TEST(wc, wc_with_options) {
  Pipeline p;
  p.set_stdin("hello\nworld\n");
  p.add(L"wc.exe", {L"-c"});

  TEST_LOG_CMD_LIST("wc.exe", L"-c");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("wc.exe -c output", r.stdout_text);

  Pipeline p2;
  p2.set_stdin("hello\nworld\n");
  p2.add(L"wc.exe", {L"-w"});

  TEST_LOG_CMD_LIST("wc.exe", L"-w");

  auto r2 = p2.run();

  TEST_LOG_EXIT_CODE(r2);
  TEST_LOG("wc.exe -w output", r2.stdout_text);

  Pipeline p3;
  p3.set_stdin("hello\nworld\n");
  p3.add(L"wc.exe", {L"-m"});

  TEST_LOG_CMD_LIST("wc.exe", L"-m");

  auto r3 = p3.run();

  TEST_LOG_EXIT_CODE(r3);
  TEST_LOG("wc.exe -m output", r3.stdout_text);

  Pipeline p4;
  p4.set_stdin("hello\nworld\n");
  p4.add(L"wc.exe", {L"-L"});

  TEST_LOG_CMD_LIST("wc.exe", L"-L");

  auto r4 = p4.run();

  TEST_LOG_EXIT_CODE(r4);
  TEST_LOG("wc.exe -L output", r4.stdout_text);

  EXPECT_EQ_TEXT(r.stdout_text, "12\n");
  EXPECT_EQ_TEXT(r2.stdout_text, "2\n");
  EXPECT_EQ_TEXT(r3.stdout_text, "12\n");
  EXPECT_EQ_TEXT(r4.stdout_text, "5\n");
}

TEST(wc, wc_chars_count_utf8_codepoints_not_bytes) {
  Pipeline chars;
  chars.set_stdin(std::string("\xC3\xA9\n", 3));
  chars.add(L"wc.exe", {L"-m"});
  auto chars_result = chars.run();

  Pipeline bytes;
  bytes.set_stdin(std::string("\xC3\xA9\n", 3));
  bytes.add(L"wc.exe", {L"-c"});
  auto bytes_result = bytes.run();

  EXPECT_EQ(chars_result.exit_code, 0);
  EXPECT_EQ(bytes_result.exit_code, 0);
  EXPECT_EQ_TEXT(chars_result.stdout_text, "2\n");
  EXPECT_EQ_TEXT(bytes_result.stdout_text, "3\n");
}

TEST(wc, wc_chars_count_utf8_codepoint_split_across_read_block) {
  std::string input((64 * 1024) - 1, 'a');
  input.append("\xC3\xA9\n", 3);

  Pipeline chars;
  chars.set_stdin(input);
  chars.add(L"wc.exe", {L"-m"});
  auto chars_result = chars.run();

  Pipeline bytes;
  bytes.set_stdin(input);
  bytes.add(L"wc.exe", {L"-c"});
  auto bytes_result = bytes.run();

  EXPECT_EQ(chars_result.exit_code, 0);
  EXPECT_EQ(bytes_result.exit_code, 0);
  EXPECT_EQ_TEXT(chars_result.stdout_text, "65537\n");
  EXPECT_EQ_TEXT(bytes_result.stdout_text, "65538\n");
}

TEST(wc, wc_max_line_length_expands_tabs) {
  Pipeline p;
  p.set_stdin("a\tb\n");
  p.add(L"wc.exe", {L"-L"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "9\n");
}

TEST(wc, wc_debug_reports_counting_path_without_changing_stdout) {
  Pipeline p;
  p.set_stdin("alpha\nbeta\n");
  p.add(L"wc.exe", {L"--debug", L"-l"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "2\n");
  // GNU 9.4 prints the line-count implementation ONLY in the -l branch,
  // as "wc: using <impl> hardware support" (probed on the x86_64 oracle:
  // "wc: using avx2 hardware support"). It was once the invented
  // "wc: debug: line count implementation: <name>" line in every mode.
  EXPECT_TRUE(r.stderr_text.find("wc: using ") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("hardware support") != std::string::npos);
}

TEST(wc, wc_combined_options) {
  Pipeline p;
  p.set_stdin("hello\nworld\n");
  p.add(L"wc.exe", {L"-l", L"-w", L"-c"});

  TEST_LOG_CMD_LIST("wc.exe", L"-l", L"-w", L"-c");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("wc.exe -l -w -c output", r.stdout_text);

  EXPECT_EQ_TEXT(r.stdout_text, "      2       2      12\n");
}

TEST(wc, wc_file_output_uses_gnu_number_alignment) {
  TempDir tmp;
  tmp.write("a.txt", "hello\nworld\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"a.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " 2  2 12 a.txt\n");
}

TEST(wc, wc_multiple_files_align_single_count_and_total) {
  TempDir tmp;
  tmp.write("a.txt", "hello\nworld\n");
  tmp.write("b.txt", "one\ntwo\nthree\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"a.txt", L"b.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " 2 a.txt\n 3 b.txt\n 5 total\n");
}

TEST(wc, wc_wildcard) {
  TempDir tmp;
  tmp.write("file1.txt", "hello\nworld\n");
  tmp.write("file2.txt", "foo\nbar\nbaz\n");
  tmp.write("other.log", "line1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"*.txt"});

  TEST_LOG_CMD_LIST("wc.exe", L"-l", L"*.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("wc output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  // file1.txt has 2 lines, file2.txt has 3 lines
  EXPECT_TRUE(r.stdout_text.find("file1.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("file2.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("other.log") == std::string::npos);
}

TEST(wc, wc_counts_newlines_only_for_lines) {
  TempDir tmp;
  tmp.write("a.txt", "one\ntwo");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"a.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1 a.txt\n");
}

TEST(wc, wc_total_only_omits_label) {
  TempDir tmp;
  tmp.write("a.txt", "one\n");
  tmp.write("b.txt", "one\ntwo\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"--total=only", L"*.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "3\n");
}

TEST(wc, wc_files0_from_reads_nul_terminated_names) {
  TempDir tmp;
  tmp.write("a.txt", "hello\nworld\n");
  tmp.write("b.txt", "foo\nbar\nbaz\n");
  tmp.write_bytes("list.bin", {'a', '.', 't', 'x', 't', '\0', 'b', '.', 't',
                               'x', 't', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"--files0-from", L"list.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("2 a.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("3 b.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("5 total") != std::string::npos);
}

TEST(wc, wc_files0_from_stdin_reads_nul_terminated_names) {
  TempDir tmp;
  tmp.write("a.txt", "one\n");
  tmp.write("b.txt", "two\nthree\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin(std::string("a.txt\0b.txt\0", 12));
  p.add(L"wc.exe", {L"-l", L"--files0-from", L"-"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("1 a.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("2 b.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("3 total") != std::string::npos);
}

TEST(wc, wc_files0_from_empty_file_succeeds) {
  TempDir tmp;
  tmp.write_bytes("list.bin", {});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"--files0-from", L"list.bin"});

  auto r = p.run();

  // [GNU] wc.c: an empty --files0-from stream means "read
  // nothing" -- no stdin fallback, no diagnostic, exit 0
  // (verified against coreutils 9.4: rc=0, silent).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(wc, wc_files0_from_empty_stdin_succeeds) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("");
  p.add(L"wc.exe", {L"--files0-from", L"-"});

  auto r = p.run();

  // [GNU] wc.c: same empty-stream contract as the file form.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(wc, wc_files0_from_rejects_zero_length_names) {
  TempDir tmp;
  tmp.write("a.txt", "one\n");
  tmp.write_bytes("list.bin", {'a', '.', 't', 'x', 't', '\0', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"--files0-from", L"list.bin"});

  auto r = p.run();

  // [GNU] wc.c: the empty record is diagnosed with the
  // '<list>:<record#>:' prefix and SKIPPED -- the valid name is
  // still counted, the total line still prints (the --total=auto
  // basis counts every iterated name), and the exit status is 1.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("1 a.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("1 total") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("wc: list.bin:2: invalid zero-length "
                                 "file name") != std::string::npos);
}

TEST(wc, wc_files0_from_stdin_rejects_dash_name) {
  TempDir tmp;
  tmp.write("a.txt", "one\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin(std::string("a.txt\0-\0", 8));
  p.add(L"wc.exe", {L"-l", L"--files0-from", L"-"});

  auto r = p.run();

  // [GNU] wc.c: a '-' name read from stdin is diagnosed and
  // SKIPPED -- the valid name is still counted, the total line
  // still prints, and the exit status is 1.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("1 a.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("1 total") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("wc: when reading file names from stdin, no "
                                 "file name of '-' allowed") !=
              std::string::npos);
}

TEST(wc, wc_files0_from_rejects_named_operands) {
  TempDir tmp;
  tmp.write("a.txt", "one\n");
  tmp.write_bytes("list.bin", {'a', '.', 't', 'x', 't', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"--files0-from", L"list.bin", L"a.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  // [GNU] wc.c: the exact two-line diagnostic -- "extra operand
  // '<name>'" then the cannot-be-combined line (the old pin's
  // "--files0-from disallows" text is a pre-9.x shape).
  EXPECT_TRUE(r.stderr_text.find("extra operand") != std::string::npos);
  EXPECT_TRUE(
      r.stderr_text.find("file operands cannot be combined with "
                         "--files0-from") != std::string::npos);
}

TEST(wc, wc_files0_from_reports_gnu_shaped_missing_list_diagnostic) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"--files0-from", L"missing.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  // [GNU] wc.c: an unopenable LIST file takes the "cannot open
  // '<F>' for reading" shape (wc.c fopen branch), not the operand
  // shape "wc: <F>: <reason>" the old pin asserted.
  EXPECT_TRUE(r.stderr_text.find("wc: cannot open 'missing.bin' for "
                                 "reading") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("No such file or directory") !=
              std::string::npos);
}

TEST(wc, wc_files0_from_reports_directory_list_input) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"--files0-from", L"indir"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  // [GNU] wc.c: on POSIX the directory list fails at read time
  // ("<F>: read error: Is a directory"); a directory cannot be
  // opened for reading on Windows at all, so the reachable GNU
  // branch here is the cannot-open one -- with the true reason.
  // The old pin's "wc: indir: Is a directory" matches neither.
  EXPECT_TRUE(r.stderr_text.find("wc: cannot open 'indir' for reading") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("Is a directory") != std::string::npos);
}

// #1127-P4: the general scanner accounts printable-ASCII runs in bulk.
// Counts must equal the per-codepoint result on shapes built to cross
// the 64 KiB read buffer: one huge word, runs split by single spaces
// and tabs, a multibyte word, and a final unterminated line.
TEST(wc, wc_counts_ascii_runs_across_buffers_issue1127) {
  TempDir tmp;
  std::string content;
  content += std::string(70000, 'x');  // one word
  content += ' ';
  content += std::string(10, 'y');  // second word
  content += '\n';                  // line 1
  content += "a\tb c\n";            // line 2: words a, b, c
  content += "\xc3\xa9\xc3\xa9\n";   // line 3: one word, 2 chars, 4 bytes
  content += "tail";                // unterminated: one word
  tmp.write("runs.txt", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"runs.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // lines=3, words=2+3+1+1=7, bytes=70012+6+5+4=70027; columns are
  // padded to the digit width of the file size (5), as GNU does.
  EXPECT_TRUE(r.stdout_text.find("    3     7 70027 runs.txt") !=
              std::string::npos);
}

// #1127-P4 round 2: GNU wc admits a character as a word constituent only
// when it is printable (wc.c's iswprint gate); a character that is
// neither a separator nor printable is word-transparent - it neither
// starts nor ends a word. Control characters are non-printable in every
// locale, so a run of NUL bytes is not a word even though it is not
// whitespace either. This is the byte shape the differential case
// regressions/76-perf-wc-runs actually builds: its setup names the NUL
// byte to tr(1) through an argument a NUL cannot survive, so the "x
// run" arrives as NUL bytes. GNU counts 3/6/70018 here, and so must we.
TEST(wc, wc_counts_nul_run_as_transparent_issue1127) {
  TempDir tmp;
  std::string content;
  content += std::string(70000, '\0');  // transparent: not a word
  content += " y\na\tb c\n";            // words y, a, b, c; lines 1-2
  content += "a\xc3\xa9" "b\n";         // one word (a + U+00E9 + b); line 3
  content += "tail";                    // one word, unterminated
  tmp.write("runs.txt", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"runs.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("    3     6 70018 runs.txt") !=
              std::string::npos);
}

// #1127-P4 round 2: the same transparency for C0 controls inside a word,
// DEL, a standalone NUL pair before a real word, and a C1 control
// (U+0085) trailing a word character. GNU (C and C.UTF-8 alike): the
// control characters change no word boundary, so the words below are
// exactly ab, x, cd and tail.
TEST(wc, wc_counts_control_characters_as_transparent_issue1127) {
  TempDir tmp;
  std::string content;
  content += "a\x01\x02" "b\n";   // one word: a, C0 transparent, b
  content += std::string(2, '\0');
  content += " x\n";              // NULs transparent; x is one word
  content += "c\x7f" "d";         // one word: c, DEL transparent, d
  content += "\xc2\x85";          // U+0085 (C1) transparent inside the word
  content += " tail";            // one word
  tmp.write("ctrl.txt", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"ctrl.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // lines=2, words=4, bytes=5+2+3+3+2+5=20; width is 2 digits.
  EXPECT_TRUE(r.stdout_text.find(" 2  4 20 ctrl.txt") != std::string::npos);
}

// #1127-P4: -m counts and -L widths over bulk-accounted runs, including
// a tab stop expansion on a short line.
TEST(wc, wc_chars_and_max_line_length_with_runs_issue1127) {
  TempDir tmp;
  std::string content;
  content += std::string(70000, 'x');
  content += " y\n";     // display width 70002, chars 70003 incl \n
  content += "ab\tc\n";  // tab advances column 2 -> 8, width 9, chars 5
  tmp.write("widths.txt", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-m", L"-L", L"widths.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("70008 70002") != std::string::npos);
}

// #1127-P4: -c-only requests take the O(1) file-size probe; the printed
// size must still be exact for a large binary file.
TEST(wc, wc_bytes_only_large_file_issue1127) {
  TempDir tmp;
  std::string content(1048576, '\0');
  for (size_t i = 0; i < content.size(); i += 4096) content[i] = 'z';
  tmp.write("big.bin", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-c", L"big.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("1048576") != std::string::npos);
}

TEST(wc, wc_reports_gnu_shaped_missing_input_diagnostic) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"missing.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("wc: missing.txt: No such file or directory") !=
      std::string::npos);
}

TEST(wc, wc_mixed_success_and_failure_still_prints_total_for_multiple_inputs) {
  TempDir tmp;
  tmp.write("a.txt", "one\ntwo\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"-l", L"a.txt", L"missing.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("2 a.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("2 total") != std::string::npos);
  EXPECT_TRUE(
      r.stderr_text.find("wc: missing.txt: No such file or directory") !=
      std::string::npos);
}

TEST(wc, wc_reports_is_a_directory_for_directory_input) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"wc.exe", {L"indir"});

  auto r = p.run();

  // [GNU] wc.c wc(): the read fails EISDIR and is diagnosed, but
  // the (zero) count line is still written -- only the exit
  // status fails (verified against coreutils 9.4, whose own line
  // is width-padded; compare with whitespace removed).
  EXPECT_EQ(r.exit_code, 1);
  std::string squashed;
  for (char c : r.stdout_text) {
    if (c != ' ' && c != '\r' && c != '\n') squashed += c;
  }
  EXPECT_TRUE(squashed.find("000indir") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("wc: indir: Is a directory") !=
              std::string::npos);
}

// [perf] 7-bit ASCII fast loop: the tight scanner must reproduce the
// ASCII arms of the per-codepoint path exactly. Every C0 control keeps
// its consume_codepoint effect: \n counts a line and closes a display
// line, \r and \f close a display line, \t expands to the next tab
// stop for -L, space adds one column, \v only breaks words, DEL and
// the remaining C0 controls count one character (-m) but are
// word-transparent with width 0 ("e\x7Ff" stays ONE word).
TEST(wc, wc_ascii_fast_path_controls_word_and_width_exact) {
  Pipeline p;
  // "e\x7F" "f\n": the split keeps \x7F from lexing as hex escape \x7Ff.
  p.set_stdin("ab\vc\fd\r\ne\x7F" "f\n");
  p.add(L"wc.exe", {L"-l", L"-w", L"-m", L"-c", L"-L"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "      2       4      12      12       3\n");
}

// [perf] The fast loop hands a byte >= 0x80 to the multibyte decoder and
// resumes afterwards, so a multibyte character continues the word it
// lands in, and one carried across the 64 KiB read boundary (the \xC3
// at chunk end) still counts once for -m.
TEST(wc, wc_ascii_fast_path_multibyte_inside_and_across_chunks) {
  // 65535 'a' fill chunk 1; the \xC3 of the split U+00E9 is byte 65536.
  std::string input(65535, 'a');
  input += "\xC3\xA9\nbbb\n";

  Pipeline long_input;
  long_input.set_stdin(input);
  long_input.add(L"wc.exe", {L"-w", L"-m", L"-c"});
  auto long_result = long_input.run();

  Pipeline inline_multibyte;
  inline_multibyte.set_stdin("word\xe4\xb8\xadword\n");
  inline_multibyte.add(L"wc.exe", {L"-w", L"-m", L"-c"});
  auto inline_result = inline_multibyte.run();

  EXPECT_EQ(long_result.exit_code, 0);
  EXPECT_EQ_TEXT(long_result.stdout_text, "      2   65541   65542\n");
  EXPECT_EQ(inline_result.exit_code, 0);
  EXPECT_EQ_TEXT(inline_result.stdout_text, "      1      10      12\n");
}

// [perf] -L over the fast path: tab-stop expansion and wide-character
// widths must match the per-codepoint path (a=1 col, \t to col 8,
// U+4E2D is wide = 2 cols).
TEST(wc, wc_ascii_fast_path_max_line_width_tabs_and_wide_chars) {
  Pipeline width;
  width.set_stdin("a\t\xe4\xb8\xad\n");
  width.add(L"wc.exe", {L"-L", L"-m", L"-c"});
  auto width_result = width.run();

  EXPECT_EQ(width_result.exit_code, 0);
  // Field order is fixed (chars, bytes, max line length) regardless of the
  // option order on the command line.
  EXPECT_EQ_TEXT(width_result.stdout_text, "      4       6      10\n");
}
