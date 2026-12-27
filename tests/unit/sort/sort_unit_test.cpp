// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

// #2145: the reported eleven lines, compared with GNU sort 9.4. Exercise
// the product dispatcher, including LC_ALL overriding LC_COLLATE.
TEST(sort, whole_line_locale_at_product_entry) {
  const auto check = [](const wchar_t* locale, bool fold, const char* expected) {
    Pipeline p;
    p.set_env(L"LC_ALL", locale);
    p.set_env(L"LC_COLLATE", L"en_US.UTF-8");
    p.set_stdin("apple\nBanana\nbanana\nÄpfel\nárvore\n中文行\n日本語\nzebra\n"
                "10\n2\n_under\n");
    if (fold) {
      p.add(L"winuxcmd.exe", {L"sort", L"-f"});
    } else {
      p.add(L"winuxcmd.exe", {L"sort"});
    }
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, expected);
    EXPECT_TRUE(r.stderr_text.empty());
  };
  constexpr auto english = "10\n2\nÄpfel\napple\nárvore\nbanana\nBanana\n_under\n"
                           "zebra\n中文行\n日本語\n";
  check(L"en_US.UTF-8", false, english);
  check(L"en_US.UTF-8", true, english);
  check(L"C", false, "10\n2\nBanana\n_under\napple\nbanana\nzebra\nÄpfel\n"
                     "árvore\n中文行\n日本語\n");
  check(L"C", true, "10\n2\napple\nBanana\nbanana\nzebra\n_under\nÄpfel\n"
                    "árvore\n中文行\n日本語\n");
}

// #2145: GNU 9.4 orders space before hyphen in an en_US whole-line tie.
TEST(sort, whole_line_locale_symbol_ties) {
  for (const bool fold : {false, true}) {
    Pipeline p;
    p.set_env(L"LC_ALL", L"en_US.UTF-8");
    p.set_stdin("a-b\na b\na_b\nab\n");
    if (fold) {
      p.add(L"winuxcmd.exe", {L"sort", L"-fu"});
    } else {
      p.add(L"winuxcmd.exe", {L"sort"});
    }
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "a b\na-b\na_b\nab\n");
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

// The second file must not change the order of the first file's ASCII ties.
TEST(sort, whole_line_locale_merge_unique) {
  TempDir tmp;
  tmp.write("first", "a b\na-b\n");
  tmp.write("second", "a-b\né\n");
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"LC_ALL", L"en_US.UTF-8");
  p.add(L"winuxcmd.exe", {L"sort", L"-mu", L"first", L"second"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "a b\na-b\né\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(sort, sort_basic_lexicographic) {
  TempDir tmp;
  tmp.write("a.txt", "pear\napple\nbanana\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "apple\nbanana\npear\n");
}

TEST(sort, sort_missing_file_reports_gnu_shaped_read_error) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"missing.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_TRUE(
      r.stderr_text.find(
          "sort: cannot read: missing.txt: No such file or directory") !=
      std::string::npos);
}

TEST(sort, sort_preserves_crlf_input_records) {
  TempDir tmp;
  tmp.write_bytes("a.txt",
                  {'p',  'e',  'a', 'r', '\r', '\n', 'a', 'p', 'p',  'l', 'e',
                   '\r', '\n', 'b', 'a', 'n',  'a',  'n', 'a', '\r', '\n'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, std::string("apple\r\nbanana\r\npear\r\n", 21));
}

TEST(sort, sort_numeric_reverse_unique) {
  TempDir tmp;
  tmp.write("n.txt", "2\n10\n2\n1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-n", L"-r", L"-u", L"n.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "10\n2\n1\n");
}

TEST(sort, sort_numeric_unique_uses_numeric_key_equality) {
  TempDir tmp;
  tmp.write("n.txt", "1 b\n1 a\n2 z\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-n", L"-u", L"n.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1 b\n2 z\n");
}

TEST(sort, sort_stable_numeric_unique_keeps_first_equal_key) {
  TempDir tmp;
  tmp.write("n.txt", "1 b\n1 a\n2 z\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-n", L"-u", L"n.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1 b\n2 z\n");
}

TEST(sort, sort_ignore_case_and_key) {
  TempDir tmp;
  tmp.write("k.txt", "b 2\nA 3\na 1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-f", L"-k", L"1,1", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "A 3\na 1\nb 2\n");
}

TEST(sort, sort_key_unique_uses_key_equality) {
  TempDir tmp;
  tmp.write("k.txt", "b 2\nb 1\na 9\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-k", L"1,1", L"-u", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a 9\nb 2\n");
}

TEST(sort, sort_repeated_key_options_compare_in_order) {
  TempDir tmp;
  tmp.write("k.txt", "b 2\nb 1\na 9\na 8\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-k", L"1,1", L"-k", L"2,2n", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a 8\na 9\nb 1\nb 2\n");
}

TEST(sort, sort_repeated_long_key_options_compare_in_order) {
  TempDir tmp;
  tmp.write("k.txt", "beta 10\nalpha 2\nalpha 1\nbeta 2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--key=1,1", L"--key=2,2n", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "alpha 1\nalpha 2\nbeta 2\nbeta 10\n");
}

TEST(sort, sort_debug_annotates_keys_on_stdout) {
  TempDir tmp;
  tmp.write("k.txt", "beta 10\nalpha 2\nalpha 1\nbeta 2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--debug", L"--key=2,2n", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // GNU 9.4 annotates stdout: the sorted line, then one underline per key
  // plus the last-resort whole-line underline (sort-probes/p4d-debug-unit.out).
  EXPECT_EQ_TEXT(r.stdout_text,
                 "alpha 1\n      _\n_______\n"
                 "alpha 2\n      _\n_______\n"
                 "beta 2\n     _\n______\n"
                 "beta 10\n     __\n_______\n");
  EXPECT_TRUE(r.stderr_text.find(
                  "sort: text ordering performed using simple byte comparison") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find(
                  "sort: note numbers use '.' as a decimal point in this locale") !=
              std::string::npos);
  // the 1.x applet printed this invented tag instead of GNU's annotation
  EXPECT_TRUE(r.stderr_text.find("sort: debug") == std::string::npos);
}

TEST(sort, sort_key_range_limits_end_field) {
  TempDir tmp;
  tmp.write("k.txt", "x,a,2\ny,a,1\nz,b,0\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-t,", L"-k", L"2,2", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "x,a,2\ny,a,1\nz,b,0\n");
}

TEST(sort, sort_field_separator_accepts_nul_escape) {
  TempDir tmp;
  tmp.write_bytes("nul-fields.txt",
                  {'b', '\0', 'y', '\n', 'a', '\0', 'x', '\n'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-t", L"\\0", L"-k", L"2,2", L"nul-fields.txt"});
  auto r = p.run();

  std::string expected;
  expected.push_back('a');
  expected.push_back('\0');
  expected.push_back('x');
  expected.push_back('\n');
  expected.push_back('b');
  expected.push_back('\0');
  expected.push_back('y');
  expected.push_back('\n');

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, expected);
}

TEST(sort, sort_open_ended_key_extends_to_line_end) {
  TempDir tmp;
  tmp.write("k.txt", "x,a,2\ny,a,1\nz,b,0\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-t,", L"-k", L"2", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "y,a,1\nx,a,2\nz,b,0\n");
}

TEST(sort, sort_key_character_positions) {
  TempDir tmp;
  tmp.write("k.txt", "aa2\naa1\nab0\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-k", L"1.3,1.3", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "ab0\naa1\naa2\n");
}

TEST(sort, sort_ignore_leading_blanks_affects_key_character_positions) {
  TempDir tmp;
  tmp.write("k.txt", "  a2\n  b1\n a0\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-b", L"-s", L"-k", L"1.2,1.2", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " a0\n  b1\n  a2\n");
}

TEST(sort, sort_key_end_character_zero_means_field_end) {
  TempDir tmp;
  tmp.write("k.txt", "a 10\nb 02\na 02\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-k", L"2.1,2.0n", L"k.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "b 02\na 02\na 10\n");
}

TEST(sort, sort_output_file_option) {
  TempDir tmp;
  tmp.write("in.txt", "z\nx\ny\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-o", L"out.txt", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(tmp.read("out.txt"), "x\ny\nz\n");
}

TEST(sort, sort_accepts_buffer_size_hint) {
  TempDir tmp;
  tmp.write("in.txt", "z\nx\ny\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-S10K", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "x\ny\nz\n");
}

TEST(sort, sort_accepts_long_buffer_size_percent_hint) {
  TempDir tmp;
  tmp.write("in.txt", "3\n1\n2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--buffer-size=50%", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n3\n");
}

TEST(sort, sort_accepts_parallel_hint) {
  TempDir tmp;
  tmp.write("in.txt", "3\n1\n2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--parallel=2", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n3\n");
}

TEST(sort, sort_rejects_invalid_parallel_hint) {
  Pipeline p;
  p.add(L"sort.exe", {L"--parallel=0"});
  auto r = p.run();

  // GNU 9.4 (sort-probes/p7-option-hints.out): "number in parallel must be
  // nonzero" — the 1.x applet used the generic invalid-argument wording.
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("number in parallel must be nonzero") !=
              std::string::npos);
}

TEST(sort, sort_accepts_batch_size_hint) {
  TempDir tmp;
  tmp.write("in.txt", "3\n1\n2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--batch-size=16", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n3\n");
}

TEST(sort, sort_rejects_invalid_batch_size_hint) {
  Pipeline p;
  p.add(L"sort.exe", {L"--batch-size=1"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("invalid --batch-size argument '1'") !=
              std::string::npos);
  // [GNU] below-minimum values get a second diagnostic line.
  EXPECT_TRUE(r.stderr_text.find("minimum --batch-size argument is '2'") !=
              std::string::npos);
}

TEST(sort, sort_rejects_batch_size_above_rlimit) {
  // [GNU] --batch-size may not exceed the open-file budget (RLIMIT_NOFILE-3,
  // 3197 on the MSYS2/Cygwin GNU build) (uutils #10632).
  Pipeline p;
  p.add(L"sort.exe", {L"--batch-size=99999"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("--batch-size argument '99999' too large") !=
              std::string::npos);
  EXPECT_TRUE(
      r.stderr_text.find(
          "maximum --batch-size argument with current rlimit is 3197") !=
      std::string::npos);
}

TEST(sort, sort_accepts_compress_program_hint) {
  TempDir tmp;
  tmp.write("in.txt", "3\n1\n2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--compress-program=gzip", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n3\n");
}

TEST(sort, sort_accepts_empty_compress_program_hint) {
  Pipeline p;
  p.add(L"sort.exe", {L"--compress-program="});
  auto r = p.run();

  // GNU 9.4 accepts an empty PROG when no temporary is compressed
  // (sort-probes/p7-option-hints.out); the 1.x applet invented a rejection.
  EXPECT_EQ(r.exit_code, 0);
}

TEST(sort, sort_accepts_temporary_directory_hint) {
  TempDir tmp;
  tmp.write("in.txt", "3\n1\n2\n");
  tmp.mkdir("tmpdir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-T", L"tmpdir", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n3\n");
}

TEST(sort, sort_accepts_unused_temporary_directory_hint) {
  TempDir tmp;
  tmp.write("notadir.txt", "x\n");

  // GNU 9.4 only stats -T when it actually spills to temporaries; inputs
  // that fit in memory never touch it (sort-probes/p7-option-hints.out).
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--temporary-directory=missing", L"notadir.txt"});
  auto missing = p.run();

  EXPECT_EQ(missing.exit_code, 0);

  Pipeline file_operand;
  file_operand.set_cwd(tmp.wpath());
  file_operand.add(L"sort.exe", {L"-T", L"notadir.txt"});
  auto not_directory = file_operand.run();

  EXPECT_EQ(not_directory.exit_code, 0);
}

TEST(sort, sort_rejects_invalid_buffer_size_hint) {
  Pipeline p;
  p.add(L"sort.exe", {L"--buffer-size=bad"});
  auto r = p.run();

  // GNU 9.4 xstrtol wording (sort-probes/p3-buffer-size.out).
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("invalid --buffer-size argument 'bad'") !=
              std::string::npos);
}

TEST(sort, sort_rejects_empty_buffer_size_hint) {
  Pipeline p;
  p.add(L"sort.exe", {L"-S", L""});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("invalid -S argument ''") !=
              std::string::npos);
}

TEST(sort, sort_version_sort) {
  TempDir tmp;
  tmp.write("v.txt", "1.2.10\n1.2.2\n1.10.0\n1.2.0\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-V", L"v.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1.2.0\n1.2.2\n1.2.10\n1.10.0\n");
}

TEST(sort, sort_version_flag_does_not_steal_version_sort_short_option) {
  TempDir tmp;
  tmp.write("v.txt", "1.10\n1.2\n");

  Pipeline version_sort;
  version_sort.set_cwd(tmp.wpath());
  version_sort.add(L"sort.exe", {L"-V", L"v.txt"});
  auto sort_result = version_sort.run();

  EXPECT_EQ(sort_result.exit_code, 0);
  EXPECT_EQ_TEXT(sort_result.stdout_text, "1.2\n1.10\n");

  Pipeline version_flag;
  version_flag.add(L"sort.exe", {L"--version"});
  auto version_result = version_flag.run();

  EXPECT_EQ(version_result.exit_code, 0);
  EXPECT_NE(version_result.stdout_text.find("sort (WinuxCmd)"),
            std::string::npos);
  EXPECT_TRUE(version_result.stderr_text.empty());
}

TEST(sort, sort_long_sort_numeric_word) {
  TempDir tmp;
  tmp.write("n.txt", "10\n2\n1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--sort=numeric", L"n.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n10\n");
}

TEST(sort, sort_numeric_does_not_accept_plus_or_exponent) {
  TempDir tmp;
  tmp.write("n.txt", "+1\n1e2\n2\n1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-n", L"n.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "+1\n1\n1e2\n2\n");
}

TEST(sort, sort_long_sort_general_numeric_word) {
  TempDir tmp;
  tmp.write("g.txt", "1e2\n20\n3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--sort=general-numeric", L"g.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "3\n20\n1e2\n");
}

TEST(sort, sort_long_sort_human_numeric_word) {
  TempDir tmp;
  tmp.write("h.txt", "1M\n100\n2K\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--sort=human-numeric", L"h.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "100\n2K\n1M\n");
}

TEST(sort, sort_human_numeric_uses_suffix_order_before_value) {
  TempDir tmp;
  tmp.write("h.txt", "2000M\n1G\n999K\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-h", L"h.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "999K\n2000M\n1G\n");
}

TEST(sort, sort_human_numeric_compares_sign_before_suffix) {
  TempDir tmp;
  tmp.write("h.txt", "1K\n0Q\n-1G\n1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-h", L"h.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "-1G\n0Q\n1\n1K\n");
}

TEST(sort, sort_long_sort_month_word) {
  // [GNU] --sort takes the full argmatch word (sort.c XARGMATCH);
  // the one-letter form is the -M option, not a --sort spelling
  // (audit #1462).
  TempDir tmp;
  tmp.write("m.txt", "Dec\nJan\nApr\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--sort=month", L"m.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "Jan\nApr\nDec\n");
}

TEST(sort, sort_ordering_mode_conflict_is_incompatible) {
  // [GNU] coreutils-9.4/src/sort.c:4466-4487: --sort=WORD maps to a
  // letter and falls through to set_ordering on the global key,
  // which only ever SETS flags; a later mode never clears an earlier
  // one.  With two modes accumulated, check_ordering_compatibility
  // (sort.c:4134-4150) errors "options '-nV' are incompatible" and
  // exits SORT_FAILURE (2) — there is no last-option-wins rule
  // (audit lane A5, finding S2).
  TempDir tmp;
  tmp.write("v.txt", "1.10\n1.2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--sort=numeric", L"--sort=version", L"v.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_TRUE(r.stderr_text.find("options '-nV' are incompatible") !=
              std::string::npos);
}

TEST(sort, sort_short_ordering_mode_conflict_is_incompatible) {
  // [GNU] same as above via the short spellings: -V and -n both set
  // flags on the global key (sort.c:4470-4487), and the accumulated
  // pair is rejected by check_ordering_compatibility
  // (sort.c:4134-4150) with exit SORT_FAILURE (2); key_to_opts
  // renders the pair in canonical order as '-nV'.
  TempDir tmp;
  tmp.write("v.txt", "1.10\n1.2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-V", L"-n", L"v.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_TRUE(r.stderr_text.find("options '-nV' are incompatible") !=
              std::string::npos);
}

TEST(sort, sort_rejects_invalid_long_sort_word) {
  // [GNU] an unmatched --sort word is an argmatch error, exit 1:
  // "sort: invalid argument 'bad' for '--sort'" plus the valid
  // list (audit #1462).
  Pipeline p;
  p.add(L"sort.exe", {L"--sort=bad"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("invalid argument 'bad' for '--sort'") !=
              std::string::npos);
}

TEST(sort, sort_month_sort) {
  TempDir tmp;
  tmp.write("m.txt", "Dec\n feb\nJan\nunknown\nApr\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-M", L"m.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "unknown\nJan\n feb\nApr\nDec\n");
}

TEST(sort, sort_month_sort_reverse) {
  TempDir tmp;
  tmp.write("m.txt", "Dec\nFeb\njan\nunknown\nApr\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--month-sort", L"-r", L"m.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "Dec\nApr\nFeb\njan\nunknown\n");
}

TEST(sort, sort_dictionary_order_ignores_punctuation) {
  TempDir tmp;
  tmp.write("d.txt", "a#z\naa\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-d", L"d.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "aa\na#z\n");
}

TEST(sort, sort_ignore_nonprinting_filters_control_chars) {
  TempDir tmp;
  std::string input = "a";
  input.push_back('\x01');
  input += "z\naa\n";
  tmp.write("i.txt", input);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-i", L"i.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  std::string expected = "aa\na";
  expected.push_back('\x01');
  expected += "z\n";
  EXPECT_EQ_TEXT(r.stdout_text, expected);
}

TEST(sort, sort_stable_preserves_equal_key_order) {
  TempDir tmp;
  tmp.write("s.txt", "b 2\nb 1\na 1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-k", L"1,1", L"s.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a 1\nb 2\nb 1\n");
}

TEST(sort, sort_random_sort_uses_source_and_groups_equal_keys) {
  TempDir tmp;
  tmp.write("seed.bin", "fixed random source\n");
  tmp.write("r.txt", "alpha 1\nbravo 1\nalpha 2\ncharlie 1\nbravo 2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe",
        {L"-R", L"--random-source=seed.bin", L"-k", L"1,1", L"r.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // GNU 9.4 order for this seed (sort-probes/p2-random-source.out):
  // MD5(seed16 || key) byte order, identical keys stay grouped.
  EXPECT_EQ_TEXT(r.stdout_text,
                 "bravo 1\nbravo 2\nalpha 1\nalpha 2\ncharlie 1\n");
}

TEST(sort, sort_random_sort_reverse_writes_output_file) {
  TempDir tmp;
  tmp.write("seed.bin", "fixed random source\n");
  tmp.write("r.txt", "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--random-sort", L"--random-source", L"seed.bin", L"-r",
                      L"-o", L"out.txt", L"r.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  // GNU 9.4 order, reversed (sort-probes/p2-random-source.out).
  EXPECT_EQ_TEXT(tmp.read("out.txt"),
                 "delta\ncharlie\necho\nalpha\nfoxtrot\nbravo\n");
}

TEST(sort, sort_random_source_requires_sixteen_bytes) {
  TempDir tmp;
  tmp.write("s15.bin", "0123456789abcde");  // 15 bytes
  tmp.write("s16.bin", "0123456789abcdef");  // exactly 16
  tmp.write("r.txt", "a\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-R", L"--random-source", L"s15.bin", L"r.txt"});
  auto short_source = p.run();

  // GNU 9.4: sort: 's15.bin': end of file (probed p2b)
  EXPECT_EQ(short_source.exit_code, 2);
  EXPECT_TRUE(short_source.stderr_text.find("sort: 's15.bin': end of file") !=
              std::string::npos);

  Pipeline exact;
  exact.set_cwd(tmp.wpath());
  exact.add(L"sort.exe", {L"-R", L"--random-source", L"s16.bin", L"r.txt"});
  auto exact_source = exact.run();
  EXPECT_EQ(exact_source.exit_code, 0);
}

TEST(sort, sort_merge_sorted_inputs) {
  TempDir tmp;
  tmp.write("a.txt", "a\nc\n");
  tmp.write("b.txt", "b\nd\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-m", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\nb\nc\nd\n");
}

TEST(sort, sort_merge_keeps_single_input_stream_order) {
  TempDir tmp;
  tmp.write("one.txt", "2\na\n1\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-m", L"one.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "2\na\n1\nb\n");
}

TEST(sort, sort_merge_does_not_resort_within_input_streams) {
  TempDir tmp;
  tmp.write("a.txt", "1\n3\n2\n");
  tmp.write("b.txt", "0\n4\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-m", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "0\n1\n3\n2\n4\n");
}

TEST(sort, sort_check_detects_unsorted_input) {
  TempDir tmp;
  tmp.write("bad.txt", "b\na\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-c", L"bad.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_TRUE(r.stderr_text.find("sort: bad.txt:2: disorder: a") !=
              std::string::npos);
}

TEST(sort, sort_zero_terminated_records_are_sorted_and_written_binary) {
  TempDir tmp;
  tmp.write_bytes("z.bin", {'b', '\0', 'a', '\0', 'c', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-z", L"z.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, std::string("a\0b\0c\0", 6));
}

TEST(sort, sort_check_quiet_detects_unsorted_input) {
  TempDir tmp;
  tmp.write("bad.txt", "b\na\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-C", L"bad.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

// #1355: GNU has no --check-silent long option (the quiet check mode is
// spelled -C or --check=quiet/--check=silent). The invented long option
// must be rejected with GNU's exit code and diagnostic.
TEST(sort, sort_check_silent_long_option_rejected_issue1355) {
  TempDir tmp;
  tmp.write("bad.txt", "b\na\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--check-silent", L"bad.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("unrecognized option '--check-silent'") !=
              std::string::npos);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

TEST(sort, sort_check_equals_silent_legal_issue1355) {
  TempDir tmp;
  tmp.write("bad.txt", "b\na\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--check=silent", L"bad.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

TEST(sort, sort_check_unique_rejects_adjacent_equal_keys) {
  TempDir tmp;
  tmp.write("bad.txt", "1 b\n1 a\n2 z\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-c", L"-n", L"-u", L"bad.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
}

TEST(sort, sort_files0_from_reads_nul_terminated_names) {
  TempDir tmp;
  tmp.write("a.txt", "c\na\n");
  tmp.write("b.txt", "b\nd\n");
  tmp.write_bytes("list.bin", {'a', '.', 't', 'x', 't', '\0', 'b', '.', 't',
                               'x', 't', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--files0-from", L"list.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\nb\nc\nd\n");
}

TEST(sort, sort_uniq_pipeline_utf16le_stdin_sorted_as_raw_bytes) {
  // GNU 9.4 does not transcode: UTF-16LE stdin is sorted as raw bytes
  // (sort-probes/p6-utf16.out, p10-utf16-pipe.sh). The 1.x applet decoded
  // via read_text_stream; that decode retires with the rust2 wire (same
  // byte-faithful contract as the wired grep). The expected bytes below
  // are the GNU `sort | uniq -c` capture verbatim (p10b-utf16-pipe2.sh).
  std::u16string u16 = u"\ufeffdog\r\n\ufeffdog\r\n\ufeffcat\r\n";
  std::string bytes;
  bytes.reserve(u16.size() * 2);
  for (char16_t ch : u16) {
    bytes.push_back(static_cast<char>(ch & 0xFF));
    bytes.push_back(static_cast<char>((ch >> 8) & 0xFF));
  }

  Pipeline p;
  p.set_stdin(bytes);
  p.add(L"sort.exe", {});
  p.add(L"uniq.exe", {L"-c"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  const std::string gnu_pipe(
      "      1 \0\n"
      "      1 \0\377\376c\0a\0t\0\r\0\n"
      "      1 \0\377\376d\0o\0g\0\r\0\n"
      "      1 \377\376d\0o\0g\0\r\0\n",
      69);
  EXPECT_EQ(r.stdout_text, gnu_pipe);
}

TEST(sort, sort_preserves_nul_dense_input_without_encoding_bom) {
  TempDir tmp;
  tmp.write_bytes("binary.dat", {'b', '\0', 'x', '\n', 'a', '\0', 'y', '\n'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"binary.dat"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, std::string("a\0y\nb\0x\n", 8));
}

TEST(sort, sort_wildcard) {
  TempDir tmp;
  tmp.write("file1.txt", "cherry\napple\n");
  tmp.write("file2.txt", "banana\ndate\n");
  tmp.write("other.log", "zzz\naaa\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"*.txt"});

  TEST_LOG_CMD_LIST("sort.exe", L"*.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("sort output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  // Should contain content from .txt files but not .log
  EXPECT_TRUE(r.stdout_text.find("apple") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("banana") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("cherry") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("date") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("aaa") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("zzz") == std::string::npos);
}

TEST(sort, sort_files0_from_rejects_empty_file_list) {
  TempDir tmp;
  tmp.write("list.bin", "");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--files0-from", L"list.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  // GNU quotes the list name with quoteaf (probed WSL coreutils 9.4:
  // "sort: no input from 'list.bin'"); the 1.x applet printed it bare.
  EXPECT_TRUE(r.stderr_text.find("no input from 'list.bin'") !=
              std::string::npos);
}

TEST(sort, sort_files0_from_rejects_file_operand_combination) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");
  tmp.write_bytes("list.bin", {'a', '.', 't', 'x', 't', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--files0-from", L"list.bin", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("extra operand 'a.txt'") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find(
                  "file operands cannot be combined with --files0-from") !=
              std::string::npos);
}

TEST(sort, sort_files0_from_rejects_zero_length_file_name) {
  TempDir tmp;
  tmp.write_bytes("list.bin", {'\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--files0-from", L"list.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("list.bin:1: invalid zero-length file name") !=
              std::string::npos);
}

TEST(sort, sort_files0_from_rejects_stdin_file_name) {
  TempDir tmp;
  tmp.write_bytes("list.bin", {'-', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"--files0-from", L"list.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("no file name of '-' allowed") !=
              std::string::npos);
}

TEST(sort, sort_check_rejects_extra_operands) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");
  tmp.write("b.txt", "b\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-c", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("extra operand 'b.txt' not allowed with -c") !=
              std::string::npos);
}

TEST(sort, sort_check_rejects_output_file) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-c", L"-o", L"out.txt", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("options '-co' are incompatible") !=
              std::string::npos);
}

TEST(sort, sort_debug_rejects_check_and_output_file) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");

  Pipeline check_mode;
  check_mode.set_cwd(tmp.wpath());
  check_mode.add(L"sort.exe", {L"--debug", L"-c", L"a.txt"});
  auto check_result = check_mode.run();

  EXPECT_EQ(check_result.exit_code, 2);
  EXPECT_TRUE(
      check_result.stderr_text.find("options '-c --debug' are incompatible") !=
      std::string::npos);

  Pipeline output_mode;
  output_mode.set_cwd(tmp.wpath());
  output_mode.add(L"sort.exe", {L"--debug", L"-o", L"out.txt", L"a.txt"});
  auto output_result = output_mode.run();

  EXPECT_EQ(output_result.exit_code, 2);
  EXPECT_TRUE(
      output_result.stderr_text.find("options '-o --debug' are incompatible") !=
      std::string::npos);
}

// [GNU] --check=quiet and --check=silent behave like -C: disorder is
// detected with exit status 1 but no diagnostic reaches stderr (#1034).
TEST(sort, sort_check_quiet_silent_arguments_suppress_disorder) {
  TempDir tmp;
  tmp.write("bad.txt", "b\na\n");
  tmp.write("good.txt", "a\nb\n");

  for (const wchar_t* opt : {L"--check=quiet", L"--check=silent"}) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"sort.exe", {opt, L"bad.txt"});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ_TEXT(r.stdout_text, "");
    EXPECT_EQ_TEXT(r.stderr_text, "");
  }

  Pipeline sorted;
  sorted.set_cwd(tmp.wpath());
  sorted.add(L"sort.exe", {L"--check=quiet", L"good.txt"});
  auto sorted_result = sorted.run();

  EXPECT_EQ(sorted_result.exit_code, 0);
  EXPECT_EQ_TEXT(sorted_result.stdout_text, "");
  EXPECT_EQ_TEXT(sorted_result.stderr_text, "");
}

// [GNU] sort.c argmatch: --check accepts unique prefixes of
// {quiet, silent, diagnose-first}; an invalid or ambiguous value reports
// the valid-arguments list and exits 1 (#1035).
TEST(sort, sort_check_argument_matching_follows_argmatch_rules) {
  TempDir tmp;
  tmp.write("bad.txt", "b\na\n");

  Pipeline prefix;
  prefix.set_cwd(tmp.wpath());
  prefix.add(L"sort.exe", {L"--check=q", L"bad.txt"});
  auto prefix_result = prefix.run();
  EXPECT_EQ(prefix_result.exit_code, 1);
  EXPECT_EQ_TEXT(prefix_result.stderr_text, "");

  Pipeline invalid;
  invalid.set_cwd(tmp.wpath());
  invalid.add(L"sort.exe", {L"--check=foo", L"bad.txt"});
  auto invalid_result = invalid.run();
  EXPECT_EQ(invalid_result.exit_code, 1);
  EXPECT_TRUE(invalid_result.stderr_text.find(
                  "invalid argument 'foo' for '--check'") != std::string::npos);
  EXPECT_TRUE(invalid_result.stderr_text.find("Valid arguments are:") !=
              std::string::npos);
  EXPECT_TRUE(invalid_result.stderr_text.find("- 'quiet', 'silent'") !=
              std::string::npos);

  Pipeline ambiguous;
  ambiguous.set_cwd(tmp.wpath());
  ambiguous.add(L"sort.exe", {L"--check=", L"bad.txt"});
  auto ambiguous_result = ambiguous.run();
  EXPECT_EQ(ambiguous_result.exit_code, 1);
  EXPECT_TRUE(ambiguous_result.stderr_text.find(
                  "ambiguous argument '' for '--check'") != std::string::npos);
}

// [GNU] usage errors exit 2; the diagnose-first and quiet check modes are
// incompatible even when spelled through --check=quiet (#1035).
TEST(sort, sort_check_usage_error_statuses) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");

  Pipeline bad_option;
  bad_option.add(L"sort.exe", {L"--bogus"});
  auto bad_option_result = bad_option.run();
  EXPECT_EQ(bad_option_result.exit_code, 2);
  EXPECT_TRUE(bad_option_result.stderr_text.find("unrecognized option") !=
              std::string::npos);

  Pipeline mixed;
  mixed.set_cwd(tmp.wpath());
  mixed.add(L"sort.exe", {L"-c", L"--check=quiet", L"a.txt"});
  auto mixed_result = mixed.run();
  EXPECT_EQ(mixed_result.exit_code, 2);
  EXPECT_TRUE(mixed_result.stderr_text.find("options '-cC' are incompatible") !=
              std::string::npos);

  Pipeline quiet_output;
  quiet_output.set_cwd(tmp.wpath());
  quiet_output.add(L"sort.exe", {L"-C", L"-o", L"out.txt", L"a.txt"});
  auto quiet_output_result = quiet_output.run();
  EXPECT_EQ(quiet_output_result.exit_code, 2);
  EXPECT_TRUE(quiet_output_result.stderr_text.find(
                  "options '-Co' are incompatible") != std::string::npos);
}

// [#1212] fd 0 is text mode by default, so a pipe stopped at the first 0x1A
// and disagreed with the file operand. Both forms must be byte-identical.
TEST(sort, sort_stdin_ctrlz_matches_file_operand_issue1212) {
  const std::string payload(
      "AAAA\x1a"
      "BBBB\n",
      10);
  TempDir tmp;
  tmp.write_bytes("p.bin",
                  {'A', 'A', 'A', 'A', 0x1a, 'B', 'B', 'B', 'B', '\n'});

  Pipeline by_file;
  by_file.set_cwd(tmp.wpath());
  by_file.add(L"sort.exe", {L"p.bin"});
  auto rf = by_file.run();

  Pipeline by_stdin;
  by_stdin.set_stdin(payload);
  by_stdin.add(L"sort.exe", {});
  auto rs = by_stdin.run();

  EXPECT_EQ(rs.exit_code, 0);
  EXPECT_FALSE(rf.stdout_text.empty());
  EXPECT_EQ(rs.stdout_text, rf.stdout_text);
}

namespace {

// #1230: the MSYS single-letter drive spelling of a native directory
// ("D:\tmp\x" -> "/d/tmp/x"). The dialect operand must resolve to the
// named directory regardless of the cwd's drive.
auto drive_dialect_dir_spelling(const std::filesystem::path& native)
    -> std::wstring {
  const std::wstring text = native.wstring();
  wchar_t drive = text[0];
  if (drive >= L'A' && drive <= L'Z') {
    drive = static_cast<wchar_t>(drive - L'A' + L'a');
  }
  std::wstring dialect;
  dialect.push_back(L'/');
  dialect.push_back(drive);
  for (size_t i = 2; i < text.size(); ++i) {
    dialect.push_back(text[i] == L'\\' ? L'/' : text[i]);
  }
  return dialect;
}

}  // namespace

// #1230: a "-T /d/..." dialect hint must drive chunk creation and cleanup
// through the same resolved spelling. Before the fix the validation probe
// and file_io folded "/d/..." onto the named drive while the final
// std::filesystem::remove resolved the raw "\d\..." spelling against the
// cwd drive — a silent no-op that leaked every spill chunk.
TEST(sort, sort_temporary_directory_dialect_hint_cleans_spill_chunks) {
  TempDir tmp;
  TempDir cwd;
  cwd.write("in.txt", "3\n1\n2\n");

  Pipeline p;
  p.set_cwd(cwd.wpath());
  // -s keeps the single-file fast path off (it rejects stable sorts), so
  // even this small input writes one spill chunk under the hint.
  p.add(L"sort.exe",
        {L"-s", L"-T", drive_dialect_dir_spelling(tmp.path), L"in.txt"});
  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "1\n2\n3\n");

  size_t leftovers = 0;
  for (const auto& entry : std::filesystem::directory_iterator(tmp.path)) {
    if (entry.path().filename().wstring().find(L"winuxcmd-sort-") == 0) {
      ++leftovers;
    }
  }
  EXPECT_EQ(leftovers, 0u);
}

// #1371: sort -h dropped the sign when comparing suffix ranks, so
// negative human sizes came out as -500M, -2G, -1G. GNU compares the
// full signed scaled quantity: -2G < -1G < -500M.
TEST(sort, sort_human_numeric_negative_sizes_issue1371) {
  TempDir tmp;
  tmp.write("sizes.txt", "-500M\n-1G\n-2G\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-h", L"sizes.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "-2G\n-1G\n-500M\n");
}

TEST(sort, sort_human_numeric_mixed_signs_issue1371) {
  TempDir tmp;
  tmp.write("mixed.txt", "-1K\n0\n2K\n-3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-h", L"mixed.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "-1K\n-3\n0\n2K\n");
}

TEST(sort, sort_human_numeric_rank_dominates_magnitude_issue1371) {
  // GNU -h is lexicographic on (rank, mantissa), not scaled-value
  // order: -1M precedes -1500K even though 1500K scales past 1M
  // (companion to the positive case pinned by
  // sort_human_numeric_uses_suffix_order_before_value: 2000M < 1G).
  TempDir tmp;
  tmp.write("neg.txt", "-1500K\n-1M\n-2G\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-h", L"neg.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "-2G\n-1M\n-1500K\n");
}

#include <algorithm>
#include <cstdio>

// #1127-P4: an explicit tiny -S is honored literally now (it was
// validated and dropped before), forcing many external runs; the
// merged output must be identical to the default budget's, and the
// same holds for --stable order across run boundaries and for the
// percent and long-option spellings of the hint.
TEST(sort, sort_buffer_size_forms_all_agree_issue1127) {
  TempDir tmp;
  std::string content;
  std::vector<std::string> lines;
  for (int i = 0; i < 200; ++i) {
    std::string line = "k" + std::to_string((i * 37) % 10) + " v" +
                       std::to_string(i);
    lines.push_back(line);
    content += line + "\n";
  }
  tmp.write("in.txt", content);

  auto sorted_copy = lines;
  std::sort(sorted_copy.begin(), sorted_copy.end());
  std::string expected;
  for (const auto& line : sorted_copy) expected += line + "\n";

  const std::vector<std::vector<std::wstring>> arg_sets = {
      {L"in.txt"},
      {L"-S64", L"in.txt"},
      {L"-S1K", L"in.txt"},
      {L"-S1%", L"in.txt"},
  };
  for (const auto& args : arg_sets) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"sort.exe", args);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, expected);
  }

  // GNU 9.4 has no IEC suffixes: --buffer-size=2MiB is an invalid suffix
  // (sort-probes/p3b-buffer-long.out); the 1.x applet accepted it.
  Pipeline mib;
  mib.set_cwd(tmp.wpath());
  mib.add(L"sort.exe", {L"--buffer-size=2MiB", L"in.txt"});
  auto mib_result = mib.run();
  EXPECT_EQ(mib_result.exit_code, 2);
  EXPECT_TRUE(mib_result.stderr_text.find(
                  "invalid suffix in --buffer-size argument '2MiB'") !=
              std::string::npos);
}

TEST(sort, sort_stable_order_survives_tiny_buffer_issue1127) {
  TempDir tmp;
  std::string content;
  std::vector<std::string> lines;
  for (int i = 0; i < 120; ++i) {
    std::string line = "k" + std::to_string((i * 53) % 7) + " v" +
                       std::to_string(i);
    lines.push_back(line);
    content += line + "\n";
  }
  tmp.write("in.txt", content);

  auto stable_copy = lines;
  std::stable_sort(stable_copy.begin(), stable_copy.end(),
                   [](const std::string& a, const std::string& b) {
                     return a.substr(0, a.find(' ')) <
                            b.substr(0, b.find(' '));
                   });
  std::string expected;
  for (const auto& line : stable_copy) expected += line + "\n";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"-s", L"-k", L"1,1", L"-S64", L"in.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, expected);
}

// #1127-P4: the adaptive default budget (previously a hardcoded 8 MiB
// chunk) must keep multi-run output exact on an input larger than the
// old chunk size.
TEST(sort, sort_adaptive_budget_large_input_issue1127) {
  TempDir tmp;
  // 500k fixed-width records in a deterministic scrambled order.
  std::string content;
  content.reserve(500000 * 9);
  for (int i = 0; i < 500000; ++i) {
    const int v = static_cast<int>((static_cast<long long>(i) * 48271) %
                                   500000);
    char buf[16];
    std::snprintf(buf, sizeof(buf), "n%07d\n", v);
    content += buf;
  }
  tmp.write("big.txt", content);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"sort.exe", {L"big.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // (i * 48271) mod 500000 is a permutation (48271 is coprime to
  // 500000), so the sorted output is the ascending sequence itself.
  std::string expected;
  expected.reserve(500000 * 9);
  for (int i = 0; i < 500000; ++i) {
    char buf[16];
    std::snprintf(buf, sizeof(buf), "n%07d\n", i);
    expected += buf;
  }
  EXPECT_EQ_TEXT(r.stdout_text, expected);
}
