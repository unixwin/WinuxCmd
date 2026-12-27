// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

// #2262: util-linux 2.39.3 keeps the title width when -d hides the
// heading row. A width too small for the names must not collapse the data.
TEST(column, hidden_name_width_at_product_entry) {
  const auto check = [](const wchar_t* names, const wchar_t* width,
                        const char* expected) {
    Pipeline p;
    p.set_stdin("x abcdefgh\n");
    p.add(L"winuxcmd.exe", {L"column", L"-t", L"-d", L"-N", names,
                            L"-W", L"2", L"-c", width});
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, expected);
    EXPECT_TRUE(r.stderr_text.empty());
  };
  check(L"LONGHEADERNAME,B", L"12", "x               abcdefgh\n");
  check(L"LONGHEADERNAME,B", L"20", "x               abcd\n"
                                     "                efgh\n");
  check(L"LONGHEADERNAME,B", L"30", "x               abcdefgh\n");
  check(L"A,B", L"30", "x  abcdefgh\n");
}

TEST(column, one_cell_hidden_names_below_minimum_width_at_product_entry) {
  Pipeline p;
  p.set_stdin("x abcdefghij\n");
  p.add(L"winuxcmd.exe",
        {L"column", L"-t", L"-d", L"-N", L"A,B", L"-W", L"2", L"-c", L"3"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text,
            "x  a\n   b\n   c\n   d\n   e\n   f\n   g\n   h\n   i\n   j\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

// #2262: equal-width wrap reductions, checked against util-linux 2.39.3.
TEST(column, equal_wrap_widths_at_product_entry) {
  const auto check = [](const char* input, const wchar_t* wrap,
                        const wchar_t* width, const char* expected) {
    Pipeline p;
    p.set_stdin(input);
    p.add(L"winuxcmd.exe", {L"column", L"-t", L"-W", wrap, L"-c", width});
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, expected);
    EXPECT_TRUE(r.stderr_text.empty());
  };
  check("aaaaaaaaaa bbbbbbbbbb\n", L"0", L"19",
        "aaaaaaaaaa  bbbbbbb\n            bbb\n");
  check("aaaaaaaaaa bbbbbbbbbb cccccccccc\n", L"1,2,3", L"28",
        "aaaaaaaaa  bbbbbbbbb  cccccc\na          b          cccc\n");
  check("aaaaaaaaaa bbbbbbbbbb\naa bb\n", L"0", L"19",
        "aaaaaaaaaa  bbbbbbb\n            bbb\naa          bb\n");
  check("aaaaaaaaaa bbbbbbbbbb x\n", L"1,2", L"22",
        "aaaaaaaaaa  bbbbbbb  x\n            bbb      \n");
}

TEST(column, equal_wrap_hidden_names_at_product_entry) {
  Pipeline p;
  p.set_stdin("aaaaaaaaaa bbbbbbbbbb\n");
  p.add(L"winuxcmd.exe", {L"column", L"-t", L"-N", L"A,B", L"-d",
                          L"-W", L"0", L"-c", L"19"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "aaaaaaaaaa  bbbbbbb\n            bbb\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(column, column_table_mode) {
  Pipeline p;
  p.set_stdin("name\tage\tcity\nAlice\t30\tNY\nBob\t25\tLA\n");
  p.add(L"column.exe", {L"-t"});

  TEST_LOG_CMD_LIST("column.exe", L"-t");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("column table output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "name   age  city\n"
                 "Alice  30   NY\n"
                 "Bob    25   LA\n");
}

TEST(column, table_maxout_at_product_entry) {
  Pipeline odd;
  odd.set_stdin("a b\n");
  odd.add(L"winuxcmd.exe", {L"column", L"-t", L"-m", L"-c", L"9"});
  const auto r = odd.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "a    b   \n");
  EXPECT_TRUE(r.stderr_text.empty());

  Pipeline tab;
  tab.set_stdin("a b\n");
  tab.add(L"winuxcmd.exe",
          {L"column", L"-t", L"--table-maxout", L"-c", L"10", L"-o", L"\t"});
  const auto t = tab.run();
  EXPECT_EQ(t.exit_code, 0);
  EXPECT_EQ(t.stdout_text, "a    \tb    \n");
  EXPECT_TRUE(t.stderr_text.empty());
}

TEST(column, table_maxout_pads_rows_without_growing_columns) {
  Pipeline p;
  p.set_stdin("1 a\n2 bbb\n");
  p.add(L"winuxcmd.exe", {L"column", L"-t", L"-m", L"-c", L"6"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "1  a  \n2  bbb\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(column, column_custom_separator) {
  Pipeline p;
  p.set_stdin("name,age,city\nAlice,30,NY\nBob,25,LA\n");
  p.add(L"column.exe", {L"-t", L"-s", L","});

  TEST_LOG_CMD_LIST("column.exe", L"-t", L"-s", L",");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("column custom separator output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "name   age  city\n"
                 "Alice  30   NY\n"
                 "Bob    25   LA\n");
}

TEST(column, column_table_separator_preserves_empty_fields) {
  Pipeline p;
  p.set_stdin("a,,c\nlong,b,\n");
  p.add(L"column.exe", {L"-t", L"-s", L","});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "a        c\n"
                 "long  b  \n");
}

TEST(column, column_file_input) {
  TempDir tmp;
  tmp.write("data.txt", "name\tage\ntest\t123\n");

  TEST_LOG_FILE_CONTENT("data.txt", "name\tage\ntest\t123\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"column.exe", {L"-t", L"data.txt"});

  TEST_LOG_CMD_LIST("column.exe", L"-t", L"data.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("column file output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(column, column_json_output) {
  Pipeline p;
  p.set_stdin("name\tage\tcity\nAlice\t30\tNY\nBob\t25\tLA\n");
  p.add(L"column.exe", {L"-t", L"--json", L"-N", L"name,age,city"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // JSON output should contain array
  EXPECT_TRUE(r.stdout_text.find("[") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("]") != std::string::npos);
}

// [GNU] --json without --table-columns/--table-column is a hard
// error: errx("option --table-columns or --table-column required
// for --json") (text-utils/column.c:957-958).
TEST(column, column_json_without_column_names_fails) {
  Pipeline p;
  p.set_stdin("name\tage\tcity\nAlice\t30\tNY\n");
  p.add(L"column.exe", {L"-t", L"--json"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
}

TEST(column, column_output_width) {
  Pipeline p;
  p.set_stdin("name\tage\tcity\nAlice\t30\tNY\nBob\t25\tLA\n");
  p.add(L"column.exe", {L"-t", L"--output-width", L"40"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Output should be truncated to 40 columns
}

TEST(column, column_right_align) {
  Pipeline p;
  p.set_stdin("name\tage\tcity\nAlice\t30\tNY\nBob\t25\tLA\n");
  p.add(L"column.exe", {L"-t", L"--table-right", L"2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Column 2 (age) should be right-aligned
}

TEST(column, column_right_columns) {
  Pipeline p;
  p.set_stdin("name\tage\tscore\nAlice\t30\t95\nBob\t25\t87\n");
  p.add(L"column.exe", {L"-t", L"--table-right", L"2,3"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Columns 2 and 3 should be right-aligned
}

TEST(column, column_empty_input) {
  Pipeline p;
  p.set_stdin("");
  p.add(L"column.exe", {L"-t"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(column, column_single_column) {
  Pipeline p;
  p.set_stdin("hello\nworld\n");
  p.add(L"column.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(column, column_fill_columns) {
  Pipeline p;
  p.set_stdin("a\nb\nc\nd\ne\nf\n");
  p.add(L"column.exe", {L"-c", L"30"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(column, column_table_mode_keeps_trailing_cr_from_crlf_records) {
  TempDir tmp;
  tmp.write_bytes("crlf.txt",
                  {'n', 'a', 'm', 'e', '\t', 'a',  'g', 'e', '\r', '\n',
                   'A', 'l', 'i', 'c', 'e',  '\t', '3', '0', '\r', '\n'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"column.exe", {L"-t", L"crlf.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // [GNU] util-linux column never strips a trailing CR: read_input
  // truncates the line only at '\n' (text-utils/column.c:615-618)
  // and the default input separator is "\t " (column.c:841), so the
  // CR stays part of the last cell and is printed with it.
  EXPECT_TRUE(r.stdout_text.find("age\r") != std::string::npos);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "name   age\n"
                 "Alice  30\n");
}

TEST(column, column_missing_input_reports_no_such_file) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"column.exe", {L"missing.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  // [GNU] an unopenable operand is warn("%s", name) and skipped
  // (text-utils/column.c:966-972): "column: <name>: <strerror>",
  // no "cannot open", no quotes, no "for reading".
  EXPECT_TRUE(r.stderr_text.find(
                  "column: missing.txt: No such file or directory") !=
              std::string::npos);
}

TEST(column, column_directory_input_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"column.exe", {L"indir"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  // [GNU] on the oracle a directory fopen()s fine and the failure
  // surfaces at read time: err("read failed") in read_input
  // (text-utils/column.c:608-611), i.e. "column: read failed: Is a
  // directory".
  EXPECT_TRUE(r.stderr_text.find(
                  "column: read failed: Is a directory") !=
              std::string::npos);
}

TEST(column, column_new_layout_options) {
  Pipeline p;
  p.set_stdin("a\tb\tc\n1\t2\t3\n");
  // [GNU] option shapes per text-utils/column.c's option table:
  // -N (--table-columns) takes the name list (:807), -E
  // (--table-noextreme) requires a column argument (:813). The old
  // argv was unparseable as intended: -x is no_argument (:799), so
  // "1,2" became a file operand, and -E swallowed "-t" as its
  // argument.
  p.add(L"column.exe", {L"-t", L"-N", L"A,B,C", L"-E", L"3"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(column, column_width_option_c_is_accepted) {
  Pipeline p;
  p.set_stdin("a\nb\nc\n");
  p.add(L"column.exe", {L"-c", L"20"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
}

// [#1212] fd 0 is text mode by default, so a pipe stopped at the first 0x1A
// and disagreed with the file operand. Both forms must be byte-identical.
TEST(column, column_stdin_ctrlz_matches_file_operand_issue1212) {
  const std::string payload(
      "AAAA\x1a"
      "BBBB\n",
      10);
  TempDir tmp;
  tmp.write_bytes("p.bin",
                  {'A', 'A', 'A', 'A', 0x1a, 'B', 'B', 'B', 'B', '\n'});

  Pipeline by_file;
  by_file.set_cwd(tmp.wpath());
  by_file.add(L"column.exe", {L"-t", L"p.bin"});
  auto rf = by_file.run();

  Pipeline by_stdin;
  by_stdin.set_stdin(payload);
  by_stdin.add(L"column.exe", {L"-t"});
  auto rs = by_stdin.run();

  EXPECT_EQ(rs.exit_code, 0);
  EXPECT_FALSE(rf.stdout_text.empty());
  EXPECT_EQ(rs.stdout_text, rf.stdout_text);
}

// [refs #1127] Default mode now columnates (it previously echoed the
// input): entries fill down columns on a tab-stop pitch (column.c).
TEST(column, default_columnation_fills_columns) {
  Pipeline p;
  p.set_stdin("a\nb\nc\nd\n");
  p.add(L"column.exe", {L"-c", L"20"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\tc\nb\td\n");
}

// [refs #1127] -x/--fillrows fills across rows first.
TEST(column, fillrows_fills_rows_first) {
  Pipeline p;
  p.set_stdin("a\nb\nc\nd\n");
  p.add(L"column.exe", {L"-c", L"20", L"--fillrows"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "a\tb\nc\td\n");
}

// [refs #1127] Blank lines are dropped by default and kept with -L.
TEST(column, empty_lines_dropped_unless_kept) {
  Pipeline dropped;
  dropped.set_stdin("a\n\nb\n");
  dropped.add(L"column.exe", {});
  auto r_dropped = dropped.run();
  EXPECT_EQ(r_dropped.exit_code, 0);
  EXPECT_EQ_TEXT(r_dropped.stdout_text, "a\tb\n");

  Pipeline kept;
  kept.set_stdin("a\n\nb\n");
  kept.add(L"column.exe", {L"-L"});
  auto r_kept = kept.run();
  EXPECT_EQ(r_kept.exit_code, 0);
  EXPECT_EQ_TEXT(r_kept.stdout_text, "a\t\tb\n");
}

TEST(column, header_repeat_alone_at_product_entry) {
  for (const auto* flag : {L"-e", L"--table-header-repeat"}) {
    Pipeline p;
    p.set_env(L"COLUMNS", L"80");
    p.set_stdin("a b\nc d\ne f\n");
    p.add(L"winuxcmd.exe", {L"column", flag});
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "a b\tc d\te f\n");
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

// #1979: a kept blank row occupies a full line in a fitted table.
TEST(column, header_repeat_counts_padded_blank_rows_at_product_entry) {
  Pipeline p;
  p.set_env(L"LINES", L"2");
  p.set_stdin("1 a\n\n2 b\n3 c\n4 d\n");
  p.add(L"winuxcmd.exe",
        {L"column", L"-t", L"-m", L"-L", L"-e", L"-N", L"A,B", L"-c", L"9"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text,
            "A    B   \n1    a   \n         \n"
            "A    B   \n2    b   \n3    c   \n"
            "A    B   \n4    d   \n");
  EXPECT_TRUE(r.stderr_text.empty());
}

// [refs #1127] -e/--table-header-repeat has no header to repeat
// without named columns: the oracle enables header repeat on the
// table only when -N/-C names exist (column.c:246-248) and prints
// no header at all without them (noheadings), so the first input
// line is data.  Repetition itself is driven by page length in
// lines (libsmartcols print.c: header_next = termlines_used +
// termheight), never by formfeed lines in the input.
TEST(column, table_header_repeat_needs_named_columns) {
  Pipeline p;
  p.set_stdin("h1 h2\na b\n\f\nc d\n");
  p.add(L"column.exe", {L"-t", L"--table-header-repeat"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  size_t first = r.stdout_text.find("h1");
  EXPECT_NE(first, std::string::npos);
  EXPECT_EQ(r.stdout_text.find("h1", first + 1), std::string::npos);
}

// [refs #1127] -E/--table-noextreme: the named column's width gives
// way when the table must fit the display width.
TEST(column, table_noextreme_shrinks_named_column) {
  Pipeline p;
  p.set_stdin("name value\nshort averyverylongvalue\n");
  p.add(L"column.exe", {L"-t", L"-c", L"12", L"-E", L"2"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "avery");
  EXPECT_TRUE(r.stdout_text.find("verylong") == std::string::npos);
}

// [refs #1127] There is no --output-fields in the oracle: the
// longopts table (column.c:796-826) has no such entry and -x is
// --fillrows (column.c:799).  Selecting a subset of columns is
// spelled -H/--table-hide (longopts, column.c:796-826): hiding
// column 1 leaves
// only column 2 in the output.
TEST(column, table_hide_long_option_selects_columns) {
  Pipeline p;
  p.set_stdin("a b\nc d\n");
  p.add(L"column.exe", {L"-t", L"--table-hide", L"1"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "b\nd\n");
}
