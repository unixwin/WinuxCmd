// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(uniq, uniq_basic_adjacent_behavior) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\na\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\nb\na\n");
}

TEST(uniq, uniq_reads_utf8_filename) {
  TempDir tmp;
  const std::wstring name = L"\x6D4B\x8BD5.txt";
  {
    std::ofstream out(tmp.path / name, std::ios::binary);
    out << "x\nx\ny\n";
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {name});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "x\ny\n");
}

TEST(uniq, uniq_preserves_crlf_input_records) {
  // GNU uniq preserves carriage returns as input bytes.
  TempDir tmp;
  tmp.write_bytes("a.txt", {'a', '\r', '\n', 'a', '\r', '\n', 'b', '\r', '\n',
                            'a', '\r', '\n'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "a\r\nb\r\na\r\n");
}

TEST(uniq, uniq_count) {
  TempDir tmp;
  tmp.write("a.txt", "x\nx\ny\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-c", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("2 x") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("1 y") != std::string::npos);
}

TEST(uniq, uniq_repeated_and_unique_filters) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\nc\nc\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"uniq.exe", {L"-d", L"a.txt"});
  auto r1 = p1.run();
  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "a\nc\n");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"uniq.exe", {L"-u", L"a.txt"});
  auto r2 = p2.run();
  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "b\n");
}

TEST(uniq, uniq_ignore_case_skip_fields_chars) {
  TempDir tmp;
  tmp.write("a.txt", "id1 Same\nid2 same\nid3 diff\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-i", L"-f", L"1", L"-s", L"1", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "id1 Same\nid3 diff\n");
}

TEST(uniq, uniq_all_repeated) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\nc\nc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-D", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\na\nc\nc\n");
}

TEST(uniq, uniq_combines_duplicate_unique_output_flags_like_gnu) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\nc\nc\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"uniq.exe", {L"-d", L"-u", L"a.txt"});
  auto r1 = p1.run();
  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_TRUE(r1.stdout_text.empty());

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"uniq.exe", {L"-D", L"-u", L"a.txt"});
  auto r2 = p2.run();
  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "a\nc\n");
}

TEST(uniq, uniq_rejects_count_with_all_repeated_like_gnu) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-c", L"-D", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("printing all duplicated lines and repeat counts") !=
      std::string::npos);
}
TEST(uniq, uniq_group_default_keeps_input_operand) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\nc\nc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--group", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\na\n\nb\n\nc\nc\n");
}

TEST(uniq, uniq_group_prepend_method) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--group=prepend", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "\na\na\n\nb\n");
}

TEST(uniq, uniq_all_repeated_rejects_group_only_methods) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\nc\nc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--all-repeated=append", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("invalid argument 'append' for '--all-repeated'") !=
      std::string::npos);
}

TEST(uniq, uniq_group_is_mutually_exclusive_with_output_options) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--group", L"-c", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("--group is mutually exclusive with -c/-d/-D/-u") !=
      std::string::npos);
}

TEST(uniq, uniq_group_rejects_invalid_method) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--group=bad", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  // [GNU] uniq.c XARGMATCH ("--group", ...) over the table at
  // uniq.c (prepend/append/separate/both): the argmatch shape is
  // "invalid argument '<v>' for '--group'" plus the valid list;
  // no "invalid grouping method" text exists in GNU uniq.
  EXPECT_TRUE(r.stderr_text.find("invalid argument 'bad' for '--group'") !=
              std::string::npos);
}

TEST(uniq, uniq_reports_gnu_shaped_missing_input_diagnostic) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"missing.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("uniq: missing.txt: No such file or directory") !=
      std::string::npos);
}

TEST(uniq, uniq_reports_is_a_directory_for_directory_input) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"indir"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("uniq: indir: Is a directory") !=
              std::string::npos);
}

TEST(uniq, uniq_file_with_trailing_separator_reports_not_directory) {
  TempDir tmp;
  tmp.write("file.txt", "a\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"file.txt/"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("uniq: file.txt/: Not a directory") !=
              std::string::npos);
}

TEST(uniq, uniq_group_both_separates_groups_with_single_blank_lines) {
  // [GNU] uniq.c: --group=both emits exactly one separator before and one
  // after each group, never two blank lines between adjacent groups.
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\nb\nc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--group=both", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "\na\na\n\nb\nb\n\nc\n\n");
}

// [#1212] fd 0 is text mode by default, so a pipe stopped at the first 0x1A
// and disagreed with the file operand. Both forms must be byte-identical.
TEST(uniq, uniq_stdin_ctrlz_matches_file_operand_issue1212) {
  const std::string payload(
      "AAAA\x1a"
      "BBBB\n",
      10);
  TempDir tmp;
  tmp.write_bytes("p.bin",
                  {'A', 'A', 'A', 'A', 0x1a, 'B', 'B', 'B', 'B', '\n'});

  Pipeline by_file;
  by_file.set_cwd(tmp.wpath());
  by_file.add(L"uniq.exe", {L"p.bin"});
  auto rf = by_file.run();

  Pipeline by_stdin;
  by_stdin.set_stdin(payload);
  by_stdin.add(L"uniq.exe", {});
  auto rs = by_stdin.run();

  EXPECT_EQ(rs.exit_code, 0);
  EXPECT_FALSE(rf.stdout_text.empty());
  EXPECT_EQ(rs.stdout_text, rf.stdout_text);
}

// #1306: -D is a flag inside a cluster, so -Dc means -D plus -c and
// reports the count/all-repeated conflict instead of treating "c" as
// -D's value.
TEST(uniq, uniq_cluster_flag_does_not_swallow_next_flag) {
  Pipeline p;
  p.set_stdin("dup\ndup\n");
  p.add(L"uniq.exe", {L"-Dc"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("printing all duplicated lines and repeat counts") !=
              std::string::npos);
}

// #1306: digits inside a cluster are the -NUM check-chars count, so
// -D5 compares only the first 5 characters.
TEST(uniq, uniq_cluster_digits_are_check_chars) {
  Pipeline p;
  p.set_stdin("abcdefX\nabcdefY\n");
  p.add(L"uniq.exe", {L"-D5"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "abcdefX\nabcdefY\n");
}

// #1374: in WINUX_SHELL_GLOB=native mode the shell leaves expansion to
// the command; uniq must expand its input operand through the shared
// glob path like cat does, instead of failing on the literal pattern.
TEST(uniq, uniq_native_glob_expands_input_operand_issue1374) {
  TempDir tmp;
  tmp.write("u.dat", "dup\ndup\nuniq\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"WINUX_SHELL_GLOB", L"native");
  p.add(L"uniq.exe", {L"u.*"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "dup\nuniq\n");
}

// #1127-P4: modes that never print later records (default, -c, -d, -u)
// keep only the first record of each group plus a counter. A 300k-line
// duplicate run must still collapse exactly, with exact counts.
TEST(uniq, uniq_huge_duplicate_run_issue1127) {
  std::string input;
  input.reserve(300000 * 5 + 16);
  for (int i = 0; i < 300000; ++i) input += "same\n";
  input += "other\n";

  {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"uniq.exe", {});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, "same\nother\n");
  }
  {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"uniq.exe", {L"-c"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, " 300000 same\n      1 other\n");
  }
  {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"uniq.exe", {L"-d"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, "same\n");
  }
  {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"uniq.exe", {L"-u"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, "other\n");
  }
}

// #1127-P4: --group and -D print every record of a group, so they keep
// the whole group buffered; their output must still contain each line.
TEST(uniq, uniq_group_modes_emit_every_record_issue1127) {
  std::string input;
  input.reserve(5000 * 4 + 8);
  for (int i = 0; i < 5000; ++i) input += "dup\n";
  input += "solo\n";
  const std::string dup_block = input.substr(0, 5000 * 4);

  {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"uniq.exe", {L"-D"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, dup_block);
  }
  {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"uniq.exe", {L"--group"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    // --group=separate: one blank line between groups, none trailing.
    EXPECT_EQ_TEXT(r.stdout_text, dup_block + "\nsolo\n");
  }
}


// ---------------------------------------------------------------------------
// Issue #1513: a bare --group selects the default separate mode
// (uniq.c:579-597); an attached empty value is not bare and is
// rejected by the XARGMATCH, like any other bogus mode.
// ---------------------------------------------------------------------------
TEST(uniq, uniq_bare_group_uses_separate_mode_issue1513) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\n");

  Pipeline bare;
  bare.set_cwd(tmp.wpath());
  bare.add(L"uniq.exe", {L"--group", L"a.txt"});
  auto bare_result = bare.run();

  Pipeline explicit_mode;
  explicit_mode.set_cwd(tmp.wpath());
  explicit_mode.add(L"uniq.exe", {L"--group=separate", L"a.txt"});
  auto explicit_result = explicit_mode.run();

  // The invariant: bare --group behaves exactly like the default
  // mode spelled out -- it is not an empty-mode error.
  EXPECT_EQ(bare_result.exit_code, 0);
  EXPECT_EQ(bare_result.stdout_text, explicit_result.stdout_text);
}

TEST(uniq, uniq_group_attached_empty_is_invalid_issue1513) {
  TempDir tmp;
  tmp.write("a.txt", "a\na\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--group=", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  // GNU 9.4 argmatch reports the empty prefix as ambiguous.
  EXPECT_TRUE(r.stderr_text.find("ambiguous argument '' for '--group'") !=
              std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1519: uniq's counts are size_opt values in GNU (uniq.c:233,
// xstrtoumax into uintmax_t, clamped to SIZE_MAX): the unsigned band
// is accepted for -f/-s/-w and the obsolete -NUM form, while a
// negative count keeps its consumer diagnostic.
// ---------------------------------------------------------------------------
TEST(uniq, uniq_skip_fields_unsigned_band_issue1519) {
  TempDir tmp;
  tmp.write("a.txt", "a b\na c\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-f", L"9999999999999999999", L"a.txt"});
  auto r = p.run();

  // All fields skipped: both lines share the empty key, so only the
  // first survives.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a b\n");
}

TEST(uniq, uniq_obsolete_num_unsigned_band_issue1519) {
  TempDir tmp;
  tmp.write("a.txt", "a b\na c\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-18446744073709551615", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a b\n");
}

TEST(uniq, uniq_skip_fields_negative_message_kept_issue1519) {
  TempDir tmp;
  tmp.write("a.txt", "a b\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-f", L"-1", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("-1: invalid number of fields to skip") !=
              std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1523: size_opt accepts LONGINT_OVERFLOW and clamps to
// SIZE_MAX (uniq.c:237-247), so a count past UINT64_MAX is accepted
// for -f/-s/-w and the obsolete -NUM form instead of dying in the
// shared parser with "invalid argument".
// ---------------------------------------------------------------------------
TEST(uniq, uniq_skip_fields_above_uint64_clamps_issue1523) {
  TempDir tmp;
  tmp.write("a.txt", "a b\na c\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-f", L"18446744073709551616", L"a.txt"});
  auto r = p.run();

  // Clamped: all fields skipped, both lines share the empty key.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a b\n");
}

TEST(uniq, uniq_skip_chars_above_uint64_clamps_issue1523) {
  TempDir tmp;
  tmp.write("a.txt", "xa\nxb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe",
        {L"--skip-chars=99999999999999999999999", L"a.txt"});
  auto r = p.run();

  // Clamped past the whole line: both keys are empty, one survives.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "xa\n");
}

TEST(uniq, uniq_obsolete_num_above_uint64_clamps_issue1523) {
  TempDir tmp;
  tmp.write("a.txt", "a b\na c\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-18446744073709551616", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a b\n");
}

// ---------------------------------------------------------------------------
// Issue #1878: after "--", a leading +NUM operand is a FILE NAME.
// GNU uniq.c recognizes the obsolete +NUM skip-chars form only while getopt
// still returns the token as an operand-option (case 1); "--" ends that, so
//   $ uniq -- +3 file      (GNU coreutils 9.4, LC_ALL=C)
//   uniq: +3: No such file or directory     rc=1
// while +NUM before "--" keeps meaning skip-chars and -NUM is unchanged.
// The library rule landed with #2009 (rust2 uniq.rs); these pins hold it at
// the product boundary, where the wired handler must not pre-judge stdin
// with its own operand scan (it streams fd 0 on demand instead).
// ---------------------------------------------------------------------------
TEST(uniq, issue1878_plus_num_after_double_dash_is_a_filename) {
  TempDir tmp;
  tmp.write("file", "aXX\nbXX\nbXX\ncXX\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"--", L"+3", L"file"});
  auto r = p.run();

  // INPUT is "+3" and OUTPUT is "file": the missing INPUT is reported
  // before OUTPUT is opened, so the existing file keeps its bytes.
  EXPECT_EXIT_CODE(r, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "uniq: +3: No such file or directory");
  EXPECT_EQ_TEXT(tmp.read("file"), "aXX\nbXX\nbXX\ncXX\n");
}

TEST(uniq, issue1878_plus_num_after_double_dash_alone_is_not_stdin) {
  // `uniq -- +0` names the file "+0"; it is never the skip-chars form, so
  // the stdin bytes are not the input.
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("abc\nabc\nxyz\n");
  p.add(L"uniq.exe", {L"--", L"+0"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "uniq: +0: No such file or directory");
}

TEST(uniq, issue1878_plus_num_after_double_dash_reads_the_file) {
  // When a file named +3 exists, the operand is read as input.
  TempDir tmp;
  tmp.write("+3", "A\nA\nB\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("stdin\nstdin\n");
  p.add(L"uniq.exe", {L"--", L"+3"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "A\nB\n");
}

TEST(uniq, issue1878_plus_num_before_double_dash_still_skips_chars) {
  TempDir tmp;
  tmp.write("file", "aXX\nbXX\nbXX\ncXX\n");

  // `uniq +3 file`: skip 3 chars -> four empty keys collapse to one.
  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"uniq.exe", {L"+3", L"file"});
  auto r1 = p1.run();
  EXPECT_EXIT_CODE(r1, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "aXX\n");

  // An option-position +NUM keeps working when "--" follows it.
  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"uniq.exe", {L"+2", L"--", L"file"});
  auto r2 = p2.run();
  EXPECT_EXIT_CODE(r2, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "aXX\n");

  // No input operand at all: +NUM is skip-chars and stdin is the input.
  Pipeline p3;
  p3.set_cwd(tmp.wpath());
  p3.set_stdin("aXX\nbXX\n");
  p3.add(L"uniq.exe", {L"+1"});
  auto r3 = p3.run();
  EXPECT_EXIT_CODE(r3, 0);
  EXPECT_EQ_TEXT(r3.stdout_text, "aXX\n");
}

TEST(uniq, issue1878_minus_num_still_skips_fields) {
  TempDir tmp;
  tmp.write("file", "aXX\nbXX\nbXX\ncXX\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"-3", L"file"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "aXX\n");
}

TEST(uniq, issue1878_double_dash_keeps_output_operand) {
  // `uniq +2 -- in out`: the +NUM option must not shift the operands, so
  // `out` is still the OUTPUT file and stdout stays empty.
  TempDir tmp;
  tmp.write("in", "aZZ\naYY\nbZZ\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"uniq.exe", {L"+2", L"--", L"in", L"out"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(tmp.read("out"), "aZZ\naYY\nbZZ\n");
}
