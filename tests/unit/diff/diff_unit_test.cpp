// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(diff, diff_identical) {
  TempDir tmp;
  tmp.write("file1.txt", "hello\nworld\n");
  tmp.write("file2.txt", "hello\nworld\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"file1.txt", L"file2.txt"});

  TEST_LOG_CMD_LIST("diff.exe", L"file1.txt", L"file2.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(diff, diff_distinguishes_crlf_and_lf_without_ignore_space) {
  TempDir tmp;
  tmp.write_bytes("crlf.txt", {'a', '\r', '\n'});
  tmp.write_bytes("lf.txt", {'a', '\n'});
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"crlf.txt", L"lf.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
}

TEST(diff, diff_different) {
  TempDir tmp;
  tmp.write("file1.txt", "hello\nworld\n");
  tmp.write("file2.txt", "hello\nthere\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"file1.txt", L"file2.txt"});

  TEST_LOG_CMD_LIST("diff.exe", L"file1.txt", L"file2.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(diff, diff_brief) {
  TempDir tmp;
  tmp.write("file1.txt", "hello\n");
  tmp.write("file2.txt", "world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-q", L"file1.txt", L"file2.txt"});

  TEST_LOG_CMD_LIST("diff.exe", L"-q", L"file1.txt", L"file2.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff brief output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("differ") != std::string::npos);
}

TEST(diff, diff_unified) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line1\nlineX\nline3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-u", L"file1.txt", L"file2.txt"});

  TEST_LOG_CMD_LIST("diff.exe", L"-u", L"file1.txt", L"file2.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff unified output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("@@") != std::string::npos);
}

TEST(diff, diff_unified_pure_insertion_has_valid_header) {
  TempDir tmp;
  tmp.write("old.txt", "one\ntwo\n");
  tmp.write("new.txt", "one\ninserted\ntwo\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-u", L"old.txt", L"new.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("184467") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("@@") != std::string::npos);
}

TEST(diff, diff_side_by_side) {
  TempDir tmp;
  tmp.write("file1.txt", "left\nsame\n");
  tmp.write("file2.txt", "right\nsame\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-y", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_FALSE(r.stdout_text.empty());
  EXPECT_TRUE(r.stdout_text.find("left") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("right") != std::string::npos);
}

TEST(diff, diff_ignore_all_space_unified) {
  TempDir tmp;
  tmp.write("file1.txt", "alpha beta\nsame\n");
  tmp.write("file2.txt", "alphabeta\nsame\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-w", L"-u", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(diff, diff_ignore_all_space_side_by_side) {
  TempDir tmp;
  tmp.write("file1.txt", "alpha beta\nsame\n");
  tmp.write("file2.txt", "alphabeta\nsame\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-w", L"-y", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  // [GNU diff.c:817-822, analyze.c:635, side.c:36-47] -w makes the
  // files compare equal (exit 0), but side-by-side is a listing
  // format: no_diff_means_no_output is false for OUTPUT_SDIFF, so
  // every common line still prints in two columns.  (The unified
  // sibling above does print nothing.)
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("alpha beta") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("alphabeta") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("same") != std::string::npos);
}

TEST(diff, diff_ignore_blank_lines_text_and_color_options) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\n\n");
  tmp.write("b.txt", "alpha\n");
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"--ignore-blank-lines", L"a.txt", L"b.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());

  tmp.write("c.txt", "alpha\n");
  tmp.write("d.txt", "beta\n");
  Pipeline colored;
  colored.set_cwd(tmp.wpath());
  colored.add(L"diff.exe", {L"--text", L"--color=always", L"c.txt", L"d.txt"});
  auto cr = colored.run();
  EXPECT_EQ(cr.exit_code, 1);
  EXPECT_FALSE(cr.stdout_text.empty());
}

TEST(diff, diff_wildcard_pair_expands) {
  TempDir tmp;
  tmp.write("a.txt", "same\n");
  tmp.write("b.txt", "same\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"*.txt"});

  TEST_LOG_CMD_LIST("diff.exe", L"*.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff wildcard output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(diff, diff_rejects_extra_operand_with_help_hint) {
  Pipeline p;
  p.add(L"diff.exe", {L"a", L"b", L"c"});

  TEST_LOG_CMD_LIST("diff.exe", L"a", L"b", L"c");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff extra operand stderr", r.stderr_text);

  // [GNU diffutils 3.10] try_help() is die(): the hint carries the
  // "diff: " prefix too (#2004).
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "diff: extra operand 'c'\n"
                 "diff: Try 'diff --help' for more information.\n");
}

TEST(diff, diff_missing_all_operands_reports_help_hint) {
  Pipeline p;
  p.add(L"diff.exe", {});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff missing all operands stderr", r.stderr_text);

  // [GNU diffutils 3.10] diff.c names argv[argc - 1], which is the
  // program itself when no argument was given (#2004).
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "diff: missing operand after 'diff'\n"
                 "diff: Try 'diff --help' for more information.\n");
}

TEST(diff, diff_single_operand_reports_help_hint) {
  Pipeline p;
  p.add(L"diff.exe", {L"a"});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("diff single operand stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "diff: missing operand after 'a'\n"
                 "diff: Try 'diff --help' for more information.\n");
}

TEST(diff, diff_missing_input_reports_no_such_file) {
  TempDir tmp;
  tmp.write("file2.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"missing.txt", L"file2.txt"});

  auto r = p.run();

  // [GNU] An unreadable operand is "trouble": exit 2 with
  // "diff: <path>: No such file or directory" (0=same, 1=differ, 2=trouble).
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("diff: missing.txt: No such file or directory") !=
      std::string::npos);
}

TEST(diff, diff_directory_input_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");
  tmp.write("file2.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"indir", L"file2.txt"});

  auto r = p.run();

  // [GNU] A directory operand is rewritten to "<dir>/<basename of peer>":
  // "diff indir file2.txt" compares indir/file2.txt with file2.txt, so a
  // missing member reports "diff: indir/file2.txt: No such file or
  // directory" and exits 2.
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find("diff: indir/file2.txt: No such file or directory") !=
      std::string::npos);
}

TEST(diff, diff_directory_operand_compares_member_file) {
  TempDir tmp;
  tmp.mkdir("indir");
  tmp.write("indir/file2.txt", "inner\n");
  tmp.write("file2.txt", "hello\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"indir", L"file2.txt"});

  auto r = p.run();

  // [GNU] "diff dir file" compares dir/file with file: a differing member
  // produces a normal diff body and exit 1.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("< inner") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("> hello") != std::string::npos);
}

// [#1213] GNU diff uses 2 for a usage/option error (1 means "inputs
// differ"), so an unrecognized option must not exit 1.
TEST(diff, diff_unknown_option_exits_2_issue1213) {
  Pipeline p;
  p.add(L"diff.exe", {L"--zzz-nope", L"in.txt"});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  EXPECT_EXIT_CODE(r, 2);
  EXPECT_TRUE(r.stderr_text.find("unrecognized option") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.empty());
}

// #1306: -c and -u in one cluster are two different output styles,
// not a value: diff -cu reports conflicting styles.
TEST(diff, diff_cluster_conflicting_styles_are_an_error) {
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\nline3\n");
  tmp.write("b.txt", "line1\nline2\nCHANGED\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-cu", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("conflicting output style options") !=
              std::string::npos);
}

// #1306: digits inside a cluster are the -NUM context length, so
// -c5 is context output with 5 lines of context.
TEST(diff, diff_cluster_digits_are_context_length) {
  TempDir tmp;
  tmp.write("a.txt",
            "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\n"
            "line9\nline10\n");
  tmp.write("b.txt",
            "line1\nline2\nCHANGED\nline4\nline5\nline6\nline7\nline8\n"
            "line9\nline10\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-c5", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("*** 1,8 ****") != std::string::npos);
}

// #1306: digits before the style flag set the same length (-5c).
TEST(diff, diff_leading_digits_are_context_length) {
  TempDir tmp;
  tmp.write("a.txt",
            "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\n"
            "line9\nline10\n");
  tmp.write("b.txt",
            "line1\nline2\nCHANGED\nline4\nline5\nline6\nline7\nline8\n"
            "line9\nline10\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-5c", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("*** 1,8 ****") != std::string::npos);
}

// Repeating the same style is not a conflict.
TEST(diff, diff_repeated_style_is_not_a_conflict) {
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\nline3\n");
  tmp.write("b.txt", "line1\nline2\nCHANGED\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-cc", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("***") != std::string::npos);
}
// [#1344] Recursive directory comparison must pair same-name entries on
// both sides (the merge predicate took an entry from side 2 only when it
// was strictly less than side 1's entry, so equal names never paired and
// were reported as "Only in" on both sides without comparing contents).
TEST(diff, diff_recursive_same_name_identical_files_quiet_issue1344) {
  TempDir tmp;
  tmp.write("A/f.txt", "same\n");
  tmp.write("B/f.txt", "same\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("Only in") == std::string::npos);
}

TEST(diff, diff_recursive_same_name_different_files_diff_issue1344) {
  TempDir tmp;
  tmp.write("A/f.txt", "hello\n");
  tmp.write("B/f.txt", "world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("< hello") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("> world") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Only in") == std::string::npos);
}

TEST(diff, diff_recursive_only_in_one_side_issue1344) {
  TempDir tmp;
  tmp.write("A/f.txt", "same\n");
  tmp.write("B/f.txt", "same\n");
  tmp.write("A/only.txt", "onlyA\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("Only in A: only.txt") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Only in B: only.txt") ==
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Only in A: f.txt") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Only in B: f.txt") == std::string::npos);
}

TEST(diff, diff_recursive_nested_subdirectory_issue1344) {
  TempDir tmp;
  tmp.write("A/sub/s.txt", "subA\n");
  tmp.write("B/sub/s.txt", "subB\n");
  tmp.write("A/sub/deep.txt", "deep\n");
  tmp.write("B/sub/deep.txt", "deep\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("< subA") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("> subB") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Only in") == std::string::npos);
}

TEST(diff, diff_recursive_missing_directory_exits_2_issue1344) {
  TempDir tmp;
  tmp.write("A/f.txt", "same\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"NOPE"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
}

// [#1861] A directory comparison must not echo the raw command line as
// a per-pair header ("diff diff -rq A B A/f B/f" on every pair, identical
// ones included). GNU prints no header for identical pairs and none in
// brief mode; for a differing pair the header is a reconstructed
// invocation naming just the pair ("diff -r A/f B/f").
TEST(diff, diff_recursive_brief_identical_quiet_issue1861) {
  TempDir tmp;
  tmp.write("A/f.txt", "same\n");
  tmp.write("B/f.txt", "same\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-rq", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(diff, diff_recursive_brief_different_reports_pair_only_issue1861) {
  TempDir tmp;
  tmp.write("A/f.txt", "hello\n");
  tmp.write("B/f.txt", "world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-rq", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stdout_text, "Files A/f.txt and B/f.txt differ\n");
}

TEST(diff, diff_recursive_identical_quiet_issue1861) {
  TempDir tmp;
  tmp.write("A/f.txt", "same\n");
  tmp.write("B/f.txt", "same\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(diff, diff_recursive_different_pair_header_issue1861) {
  TempDir tmp;
  tmp.write("A/f.txt", "hello\n");
  tmp.write("B/f.txt", "world\n");
  tmp.write("A/same.txt", "same\n");
  tmp.write("B/same.txt", "same\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-r", L"A", L"B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stdout_text,
            "diff -r A/f.txt B/f.txt\n1c1\n< hello\n---\n> world\n");
}

TEST(diff, diff_nonrecursive_pair_has_no_header_issue1861) {
  TempDir tmp;
  tmp.write("file1.txt", "hello\n");
  tmp.write("file2.txt", "world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stdout_text, "1c1\n< hello\n---\n> world\n");
}

TEST(diff, diff_ignore_matching_lines_regex_issue1449) {
  TempDir tmp;
  tmp.write("f1.txt", "keep\nskip-1\nend\n");
  tmp.write("f2.txt", "keep\nskip-2\nend\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-I", L"^skip-", L"f1.txt", L"f2.txt"});

  auto r = p.run();

  // [GNU #1449] -I takes a regular expression (a BRE): both changed
  // lines match ^skip-, so the only change is ignored.  The old
  // literal substring match never found "^skip-" in the lines.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(diff, diff_ignore_matching_lines_partial_hunk_kept_issue1449) {
  TempDir tmp;
  tmp.write("g1.txt", "top\nmatchA\nplain1\nbot\n");
  tmp.write("g2.txt", "top\nmatchB\nplain2\nbot\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-I", L"^match", L"g1.txt", L"g2.txt"});

  auto r = p.run();

  // [GNU #1449] A hunk is ignored only when ALL its changed lines
  // match: plain1/plain2 do not match ^match, so the hunk stands.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "2,3c2,3\n"
                 "< matchA\n"
                 "< plain1\n"
                 "---\n"
                 "> matchB\n"
                 "> plain2\n");
}

TEST(diff, diff_ignore_matching_lines_mixed_blank_hunk_issue1449) {
  TempDir tmp;
  tmp.write("p1.txt", "a\n\nkeep\n");
  tmp.write("p2.txt", "a\nchg-1\nkeep\n");

  // [GNU #1449] With -B and -I together the rules mix per line: the
  // blank line is covered by -B, the chg-1 line by the RE, so the
  // mixed hunk is ignored.
  Pipeline both;
  both.set_cwd(tmp.wpath());
  both.add(L"diff.exe", {L"-B", L"-I", L"^chg-", L"p1.txt", L"p2.txt"});
  auto both_run = both.run();
  EXPECT_EQ(both_run.exit_code, 0);

  // [GNU #1449] -I alone does not cover the blank line, so the same
  // hunk stands.
  Pipeline matching_only;
  matching_only.set_cwd(tmp.wpath());
  matching_only.add(L"diff.exe", {L"-I", L"^chg-", L"p1.txt", L"p2.txt"});
  auto matching_only_run = matching_only.run();
  EXPECT_EQ(matching_only_run.exit_code, 1);
}

TEST(diff, diff_ignore_matching_lines_invalid_regex_issue1449) {
  TempDir tmp;
  tmp.write("f1.txt", "a\n");
  tmp.write("f2.txt", "b\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-I", L"[", L"f1.txt", L"f2.txt"});

  auto r = p.run();

  // [GNU #1449] An invalid -I RE is trouble (exit 2), diagnosed at
  // startup before the operands are compared, as "PATTERN: regerror"
  // (diff.c add_regexp; #2004).
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(r.stderr_text, "diff: [: Invalid regular expression\n");
}

// [GNU] diff -y with -I renders positionally over sections built
// from the raw script (side.c): an ignored line joins the common
// span and stays visible there.  The dropped 1:1 script used to
// render this path lost the ignored line from the output entirely.
TEST(diff, diff_side_by_side_ignore_matching_keeps_ignored_line) {
  TempDir tmp;
  tmp.write("file1.txt", "one\nskip-me\ntwo\nthree\n");
  tmp.write("file2.txt", "one\ntwo\nTHREE\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-y", L"-I", L"^skip", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);  // the three/THREE hunk survives
  EXPECT_TRUE(r.stdout_text.find("skip-me") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("THREE") != std::string::npos);
}

// Same shape with no surviving hunk: exit 0, and the ignored line is
// still rendered as part of the common span.
TEST(diff, diff_side_by_side_ignore_matching_all_ignored) {
  TempDir tmp;
  tmp.write("file1.txt", "one\nskip-me\ntwo\n");
  tmp.write("file2.txt", "one\ntwo\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-y", L"-I", L"^skip", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("skip-me") != std::string::npos);
}

// Issue #1509: diff context parses with strtoimax in GNU and clamps at
// CONTEXT_MAX ((LIN_MAX-1)/2, diff.c:358-375, system.h:135), so a
// unified context above INT_MAX ceilings to the whole file instead of
// erroring at the old shared-parser 32-bit ceiling.
TEST(diff, diff_unified_context_above_int_max_issue1509) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line1\nlineX\nline3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-U", L"3000000000", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("@@ -1,3 +1,3 @@") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("lineX") != std::string::npos);
}

// Captain adjudication on #1521's residual-of-residual (post-#1525
// verification): GNU diff clamps unboundedly too (strtoimax +
// CONTEXT_MAX, diff.c:358-367), so a value past UINT64_MAX yields
// the whole file as one hunk; the original #1509 pin asserted
// exit 2 and was wrong. -U now rides UINT_CLAMP_TYPE.
TEST(diff, diff_unified_context_above_uint64_clamps_issue1509) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\n");
  tmp.write("file2.txt", "line2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe",
        {L"-U", L"99999999999999999999999", L"file1.txt", L"file2.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("@@ -1 +1 @@") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("line2") != std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1521: diff context lengths parse with strtoimax and clamp
// (diff.c:358-367): the (INT64_MAX, UINT64_MAX] band must be accepted
// for -U/-C/-NUM and the -c/-u attached forms, not die in the shared
// parser.
// ---------------------------------------------------------------------------
TEST(diff, diff_unified_context_unsigned_band_issue1521) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line1\nlineX\nline3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe",
        {L"-U", L"9999999999999999999", L"file1.txt", L"file2.txt"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("@@ -1,3 +1,3 @@") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("lineX") != std::string::npos);
}

TEST(diff, diff_context_forms_unsigned_band_issue1521) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line1\nlineX\nline3\n");

  Pipeline copied;
  copied.set_cwd(tmp.wpath());
  copied.add(L"diff.exe",
             {L"-C", L"18446744073709551615", L"file1.txt", L"file2.txt"});
  auto rc = copied.run();
  EXPECT_EQ(rc.exit_code, 1);
  EXPECT_TRUE(rc.stdout_text.find("lineX") != std::string::npos);

  Pipeline attached;
  attached.set_cwd(tmp.wpath());
  attached.add(L"diff.exe",
               {L"--unified=9999999999999999999", L"file1.txt",
                L"file2.txt"});
  auto ra = attached.run();
  EXPECT_EQ(ra.exit_code, 1);
  EXPECT_TRUE(ra.stdout_text.find("@@ -1,3 +1,3 @@") != std::string::npos);
}

TEST(diff, diff_negative_context_still_errors_issue1521) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\n");
  tmp.write("file2.txt", "line2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"-U", L"-5", L"file1.txt", L"file2.txt"});

  auto r = p.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("invalid context length '-5'") !=
              std::string::npos);
}

// ---------------------------------------------------------------------------
// Issue #1527: the optional -c/-u/--context/--unified forms clamp the
// same way as the valued -C/-U/-NUM rows (GNU parses the optional
// value with the same xstrtoimax + CONTEXT_MAX path), and an attached
// EMPTY value ("--context=") reads as 0 context lines (diffutils 3.10
// probe 2026-11-07: diff runs, rc=1, hunks carry no context). The
// negative-value try-help hint carries the "diff: " prefix like GNU.
// ---------------------------------------------------------------------------
TEST(diff, diff_long_optional_context_overflow_clamps_issue1527) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line1\nlineX\nline3\n");

  Pipeline unified;
  unified.set_cwd(tmp.wpath());
  unified.add(L"diff.exe",
              {L"--unified=99999999999999999999999", L"file1.txt",
               L"file2.txt"});
  auto ru = unified.run();
  EXPECT_EQ(ru.exit_code, 1);
  EXPECT_TRUE(ru.stdout_text.find("@@ -1,3 +1,3 @@") != std::string::npos);
  EXPECT_TRUE(ru.stdout_text.find("-line2") != std::string::npos);
  EXPECT_TRUE(ru.stdout_text.find("+lineX") != std::string::npos);

  Pipeline context;
  context.set_cwd(tmp.wpath());
  context.add(L"diff.exe",
              {L"--context=99999999999999999999999", L"file1.txt",
               L"file2.txt"});
  auto rc = context.run();
  EXPECT_EQ(rc.exit_code, 1);
  EXPECT_TRUE(rc.stdout_text.find("*** 1,3 ****") != std::string::npos);
  EXPECT_TRUE(rc.stdout_text.find("! lineX") != std::string::npos);
}

TEST(diff, diff_attached_optional_context_overflow_clamps_issue1527) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\n");
  tmp.write("file2.txt", "line2\n");

  Pipeline c;
  c.set_cwd(tmp.wpath());
  c.add(L"diff.exe", {L"-c99999999999999999999999", L"file1.txt",
                      L"file2.txt"});
  auto r = c.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("! line2") != std::string::npos);

  Pipeline u;
  u.set_cwd(tmp.wpath());
  u.add(L"diff.exe", {L"-u99999999999999999999999", L"file1.txt",
                      L"file2.txt"});
  auto r2 = u.run();
  EXPECT_EQ(r2.exit_code, 1);
  EXPECT_TRUE(r2.stdout_text.find("-line1") != std::string::npos);
}

TEST(diff, diff_empty_attached_context_reads_as_zero_issue1527) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line1\nlineX\nline3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"--context=", L"file1.txt", L"file2.txt"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  // Zero context: only the changed line group prints, with no
  // neighbouring context lines around it.
  EXPECT_TRUE(r.stdout_text.find("*** 2 ****") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("  line1") == std::string::npos);
}

TEST(diff, diff_negative_context_try_hint_carries_program_prefix) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\n");
  tmp.write("file2.txt", "line2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"diff.exe", {L"--context=-5", L"file1.txt", L"file2.txt"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stderr_text.find("invalid context length '-5'") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find(
                  "diff: Try 'diff --help' for more information.") !=
              std::string::npos);
}
