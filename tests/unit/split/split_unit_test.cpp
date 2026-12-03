// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(split, split_by_lines) {
  TempDir tmp;
  tmp.write("input.txt", "line1\nline2\nline3\nline4\nline5\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-l", L"2", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Check that split files were created
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "partaa") ||
              std::filesystem::exists(tmp.path / "partaa.txt"));
}

TEST(split, split_by_bytes) {
  TempDir tmp;
  tmp.write("input.txt", "hello world\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-b", L"5", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "partaa") ||
              std::filesystem::exists(tmp.path / "partaa.txt"));
}

TEST(split, split_numeric_suffix_start_and_additional_suffix) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefghij");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-b", L"5", L"--numeric-suffixes=8",
                       L"--additional-suffix=.part", L"input.txt", L"seg-"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("seg-08.part"), "abcde");
  EXPECT_EQ_TEXT(tmp.read("seg-09.part"), "fghij");
}

TEST(split, split_hex_suffixes) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefghijkl");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-b", L"4", L"-x", L"-a", L"3", L"input.txt", L"hex-"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("hex-000"), "abcd");
  EXPECT_EQ_TEXT(tmp.read("hex-001"), "efgh");
  EXPECT_EQ_TEXT(tmp.read("hex-002"), "ijkl");
}

TEST(split, split_line_bytes_preserves_complete_lines) {
  TempDir tmp;
  tmp.write("input.txt", "aa\nbbbb\ncc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-C", L"6", L"input.txt", L"chunk"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("chunkaa"), "aa\n");
  EXPECT_EQ_TEXT(tmp.read("chunkab"), "bbbb\n");
  EXPECT_EQ_TEXT(tmp.read("chunkac"), "cc\n");
}

TEST(split, split_number_line_mode_preserves_crlf_records) {
  TempDir tmp;
  {
    std::ofstream out(tmp.path / "input.txt", std::ios::binary);
    out << "a\r\nb\r\nc\r\n";
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"l/2", L"input.txt", L"part"});

  auto r = p.run();

  // [GNU] lines_chunk_split partitions the input BYTES into N
  // near-equal ranges and a record belongs to the file in whose
  // range it starts (split.c): 9 bytes over 2 files gives ranges
  // [0,5) and [5,9), so partaa holds the records starting at 0
  // and 3. Records keep their CRLF bytes verbatim (audit #1462).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("partaa"), "a\r\nb\r\n");
  EXPECT_EQ(tmp.read("partab"), "c\r\n");
}

TEST(split, split_number_mode_reassembles_without_overlap) {
  TempDir tmp;
  const std::string input = "line01\nline02\nline03\nline04\nline05\n";
  tmp.write("input.txt", input);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"4", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  std::string rebuilt;
  for (const char* suffix : {"aa", "ab", "ac", "ad"}) {
    rebuilt += tmp.read(std::string("part") + suffix);
  }
  EXPECT_EQ(rebuilt, input);
}

TEST(split, split_number_k_of_n_mode_writes_selected_chunk_to_stdout) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefghi");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"2/3", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "def");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partaa"));
}

TEST(split, split_number_line_k_of_n_mode_preserves_records_to_stdout) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\nc\nd\ne\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"l/2/3", L"input.txt", L"part"});

  auto r = p.run();

  // [GNU] the l/K/N selection follows the same byte-range
  // partition as l/N (split.c): 10 bytes over 3 ranges puts the
  // records starting at bytes 4 and 6 -- 'c' and 'd' -- in
  // chunk 2 (audit #1462).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "c\nd\n");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partaa"));
}

TEST(split, split_number_round_robin_mode_writes_each_output_file) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\nc\nd\ne\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"r/2", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("partaa"), "a\nc\ne\n");
  EXPECT_EQ_TEXT(tmp.read("partab"), "b\nd\n");
}

TEST(split, split_number_round_robin_k_of_n_mode_writes_selected_records) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\nc\nd\ne\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"r/2/3", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "b\ne\n");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partaa"));
}

TEST(split, split_elide_empty_files_keeps_suffixes_dense) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-e", L"-n", L"l/5", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "partaa"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "partab"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partac"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partad"));
  EXPECT_EQ_TEXT(tmp.read("partaa"), "a\n");
  EXPECT_EQ_TEXT(tmp.read("partab"), "b\n");
}

TEST(split, split_separator_splits_records_without_newlines) {
  TempDir tmp;
  tmp.write("input.txt", "aa|bbbb|cc|");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-t", L"|", L"-l", L"2", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("partaa"), "aa|bbbb|");
  EXPECT_EQ_TEXT(tmp.read("partab"), "cc|");
}

TEST(split, split_rejects_empty_separator) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-t", L"", L"-l", L"1", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("split: empty record separator") !=
              std::string::npos);
}

TEST(split, split_filter_exports_file_environment_variable) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(
      L"split.exe",
      {L"--filter=powershell -NoProfile -Command "
       L"\"$out=[System.IO.File]::Open($env:FILE,[System.IO.FileMode]::Create,"
       L"[System.IO.FileAccess]::Write);[Console]::OpenStandardInput().CopyTo("
       L"$out);$out.Dispose()\"",
       L"-l", L"1", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("partaa"), "a\n");
  EXPECT_EQ_TEXT(tmp.read("partab"), "b\n");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "%FILE%"));
}

TEST(split, split_verbose_reports_created_files) {
  TempDir tmp;
  tmp.write("input.txt", "line1\nline2\nline3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"--verbose", L"-l", L"1", L"input.txt", L"part"});

  auto r = p.run();

  // [GNU] --verbose reports go to STDOUT (split.c create()),
  // not stderr (audit #1462).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text,
            "creating file 'partaa'\n"
            "creating file 'partab'\n"
            "creating file 'partac'\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(split, split_rejects_multiple_split_modes) {
  TempDir tmp;
  tmp.write("input.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-l", L"1", L"-b", L"1", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("cannot split in more than one way") !=
                  std::string::npos ||
              r.stderr_text.find("cannot split in more than one way") !=
                  std::string::npos);
}

TEST(split, split_invalid_size_messages_quote_argument) {
  TempDir tmp;
  tmp.write("input.txt", "line1\nline2\n");

  // GNU strtoint_die quotes the rejected argument for every size option.
  const wchar_t* flag_sets[][2] = {
      {L"-l", L"0"},   {L"-l", L"x"},   {L"-l", L"2fb"}, {L"-b", L"0"},
      {L"-b", L"abc"}, {L"-C", L"0"},   {L"-n", L"0"},   {L"-n", L"x"},
      {L"-n", L"1/0"}, {L"-n", L"0/3"}, {L"-n", L"a/3"}, {L"-n", L"1/2/3"},
  };
  const char* expected[] = {
      "split: invalid number of lines: '0'\n",
      "split: invalid number of lines: 'x'\n",
      "split: invalid number of lines: '2fb'\n",
      "split: invalid number of bytes: '0'\n",
      "split: invalid number of bytes: 'abc'\n",
      "split: invalid number of lines: '0'\n",  // GNU -C says "lines"
      "split: invalid number of chunks: '0'\n",
      "split: invalid number of chunks: 'x'\n",
      "split: invalid number of chunks: '0'\n",
      "split: invalid chunk number: '0'\n",
      "split: invalid number of chunks: 'a/3'\n",
      "split: invalid number of chunks: '2/3'\n",
  };
  for (size_t i = 0; i < sizeof(flag_sets) / sizeof(flag_sets[0]); ++i) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"split.exe",
          {flag_sets[i][0], flag_sets[i][1], L"input.txt", L"part"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ_TEXT(r.stderr_text, expected[i]);
  }

  // k/N with a valid split still works.
  Pipeline good;
  good.set_cwd(tmp.wpath());
  good.add(L"split.exe", {L"-n", L"1/2", L"input.txt", L"part"});
  EXPECT_EQ(good.run().exit_code, 0);
}

TEST(split, split_stdin) {
  Pipeline p;
  p.set_stdin("line1\nline2\nline3\n");
  p.add(L"split.exe", {L"-l", L"1", L"-", L"part"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

TEST(split, split_omitted_input_reads_stdin) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("line1\nline2\n");
  p.add(L"split.exe", {L"-l", L"1"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("xaa"), "line1\n");
  EXPECT_EQ_TEXT(tmp.read("xab"), "line2\n");
}

TEST(split, split_wildcard_input_rejects_ambiguous_match) {
  TempDir tmp;
  tmp.write("a.txt", "line1\n");
  tmp.write("b.txt", "line2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-l", L"1", L"*.txt", L"part"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("exactly one file") != std::string::npos ||
              r.stderr_text.find("exactly one file") != std::string::npos);
}

TEST(split, split_rejects_extra_operand_with_help_hint) {
  TempDir tmp;
  tmp.write("input.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"input.txt", L"part", L"extra"});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("split extra operand stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ(r.stderr_text,
            "split: extra operand 'extra'\n"
            "Try 'split --help' for more information.\n");
}

TEST(split, split_missing_input_reports_no_such_file) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"missing.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find(
                  "split: cannot open 'missing.txt' for reading: No such "
                  "file or directory") != std::string::npos);
}

TEST(split, split_directory_input_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"indir"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find(
                  "split: cannot open 'indir' for reading: Is a directory") !=
              std::string::npos);
}

// [GNU] obsolete "-NUMBER" is accepted as "-l NUMBER" (issue #1081).
TEST(split, split_obsolete_dash_number_lines) {
  TempDir tmp;
  tmp.write("input.txt", "l1\nl2\nl3\nl4\nl5\nl6\nl7\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-3", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("partaa"), "l1\nl2\nl3\n");
  EXPECT_EQ_TEXT(tmp.read("partab"), "l4\nl5\nl6\n");
  EXPECT_EQ_TEXT(tmp.read("partac"), "l7\n");
}

// [GNU] hidden ---io-blksize=SIZE is accepted and its size is validated
// (issue #1081).
TEST(split, split_hidden_io_blksize_accepted_and_validated) {
  TempDir tmp;
  tmp.write("input.txt", "l1\nl2\nl3\nl4\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe",
        {L"---io-blksize=4096", L"-l", L"2", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("partaa"), "l1\nl2\n");

  Pipeline bad;
  bad.set_cwd(tmp.wpath());
  bad.add(L"split.exe", {L"---io-blksize=bad", L"input.txt", L"q"});
  auto rb = bad.run();
  EXPECT_EQ(rb.exit_code, 1);
  EXPECT_TRUE(rb.stderr_text.find("invalid IO block size") !=
              std::string::npos);
}

// [GNU] obsolete -NUMBER conflicts with an explicit split mode like -l.
TEST(split, split_obsolete_dash_number_conflicts_with_lines) {
  TempDir tmp;
  tmp.write("input.txt", "l1\nl2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-3", L"-l", L"5", L"input.txt"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cannot split in more than one way") !=
              std::string::npos);
}

// [#1212] text mode saw only "AAAA"; the full payload is two records.
TEST(split, split_stdin_ctrlz_not_truncated_issue1212) {
  TempDir tmp;
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin(
      std::string("AAAA\x1a"
                  "BBBB\nCCCC\n",
                  15));
  p.add(L"split.exe", {L"-l", L"1", L"-", L"part"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("partaa"), std::string("AAAA\x1a"
                                            "BBBB\n",
                                            10));
  EXPECT_EQ(tmp.read("partab"), std::string("CCCC\n", 5));
}

// [#1214] _popen() returns a CRT stream in text mode, so a filter child saw
// a\r\nb\r\n for input a\nb\n instead of the exact bytes GNU delivers.
TEST(split, split_filter_pipe_delivers_lf_only_bytes_issue1214) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(
      L"split.exe",
      {L"--filter=powershell -NoProfile -Command "
       L"\"$out=[System.IO.File]::Open($env:FILE,[System.IO.FileMode]::Create,"
       L"[System.IO.FileAccess]::Write);[Console]::OpenStandardInput().CopyTo("
       L"$out);$out.Dispose()\"",
       L"-l", L"1", L"input.txt", L"part"});

  auto r = p.run();

  EXPECT_EXIT_CODE(r, 0);
  const std::string first = tmp.read("partaa");
  TEST_LOG("partaa bytes", first);
  EXPECT_BYTES(first, std::string("a\n", 2));
  EXPECT_BYTES(tmp.read("partab"), std::string("b\n", 2));
}

// #1306: -d is a flag inside a cluster, so -d5 means numeric suffixes
// plus the -NUM line count (5-line chunks), not a suffix start of 5.
TEST(split, split_cluster_digits_are_line_count) {
  TempDir tmp;
  tmp.write("input.txt",
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-d5", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("x00"), "1\n2\n3\n4\n5\n");
  EXPECT_EQ(tmp.read("x01"), "6\n7\n8\n9\n10\n");
  EXPECT_EQ(tmp.read("x02"), "11\n12\n");
}

// #1306: -dl keeps parsing the cluster: -d plus -l taking its value
// from the next argv.
TEST(split, split_cluster_flag_then_value_option) {
  TempDir tmp;
  tmp.write("input.txt",
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-dl", L"5", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("x00"), "1\n2\n3\n4\n5\n");
  EXPECT_EQ(tmp.read("x01"), "6\n7\n8\n9\n10\n");
  EXPECT_EQ(tmp.read("x02"), "11\n12\n");
}

// #1306: a non-option letter after -d is diagnosed, not swallowed as
// -d's value (GNU: invalid option -- 'f').
TEST(split, split_cluster_unknown_letter_is_an_error) {
  TempDir tmp;
  tmp.write("input.txt", "1\n2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-dfoo", L"input.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("invalid option -- 'f'") !=
              std::string::npos);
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

TEST(split, issue_1288_number_mode_reads_input_past_max_path) {
  TempDir tmp;
  const std::wstring deep = make_deep_tree_1288(tmp);
  if (deep.empty() || deep.size() <= MAX_PATH) {
    std::cout << "  SKIPPED (deep fixture unavailable)\n";
    return;
  }
  temp_dir_detail::write_all(
      std::filesystem::path(extended_1288(deep)) / L"in.txt", "a\nb\nc\nd\n",
      8);
  const std::wstring input = deep + L"\\in.txt";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"2", input, L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "outaa"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "outab"));
}

// ---------------------------------------------------------------------------
// Issue #289: split's numeric parsers are xstrtoimax with OVERFLOW_OK
// in GNU (split.c:1305-1307, parse_chunk 1328-1345, parse_n_units
// 1317-1325): values above INT64_MAX clamp to INTMAX_MAX instead of
// failing the parse.
// ---------------------------------------------------------------------------
TEST(split, split_number_band_n_reaches_input_open_issue289) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe",
        {L"-n", L"18446744073709551616", L"missing.txt", L"part"});

  auto r = p.run();
  // The parse accepted the clamped count; the run fails at the input
  // open, exactly like GNU.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cannot open 'missing.txt' for reading") !=
              std::string::npos);
}

TEST(split, split_number_k_of_n_band_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "abc");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe",
        {L"-n", L"3/18446744073709551616", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "c");
}

TEST(split, split_number_round_robin_k_of_n_band_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "l1\nl2\nl3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe",
        {L"-n", L"r/2/18446744073709551616", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "l2\n");
}

TEST(split, split_number_round_robin_more_chunks_than_records_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "l1\nl2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L"r/5", L"input.txt", L"rr"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  // All five chunk files exist; the tail chunks are empty.
  EXPECT_EQ(tmp.read("rraa"), "l1\n");
  EXPECT_EQ(tmp.read("rrab"), "l2\n");
  EXPECT_EQ(tmp.read("rrac"), "");
  EXPECT_EQ(tmp.read("rrad"), "");
  EXPECT_EQ(tmp.read("rrae"), "");
}

TEST(split, split_number_leading_whitespace_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "abcdef");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-n", L" 2", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("partaa"), "abc");
  EXPECT_EQ(tmp.read("partab"), "def");
}

TEST(split, split_number_invalid_shapes_kept_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "abc");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"split.exe", {L"-n", L"5K", L"input.txt", L"part"});
  auto r1 = p1.run();
  EXPECT_EQ(r1.exit_code, 1);
  EXPECT_TRUE(r1.stderr_text.find("invalid number of chunks: '5K'") !=
              std::string::npos);

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"split.exe", {L"-n", L"1/0", L"input.txt", L"part"});
  auto r2 = p2.run();
  EXPECT_EQ(r2.exit_code, 1);
  EXPECT_TRUE(r2.stderr_text.find("invalid number of chunks: '0'") !=
              std::string::npos);

  // An overflowed k/N head dies with the whole argument quoted.
  Pipeline p3;
  p3.set_cwd(tmp.wpath());
  p3.add(L"split.exe",
         {L"-n", L"9999999999999999999/2", L"input.txt", L"part"});
  auto r3 = p3.run();
  EXPECT_EQ(r3.exit_code, 1);
  EXPECT_TRUE(r3.stderr_text.find("invalid number of chunks: "
                                  "'9999999999999999999/2'") !=
              std::string::npos);
}

TEST(split, split_lines_band_clamps_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\nc\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe",
        {L"-l", L"9999999999999999999", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("partaa"), "a\nb\nc\n");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partab"));
}

TEST(split, split_bytes_suffix_overflow_saturates_issue289) {
  TempDir tmp;
  tmp.write("input.txt", "abc");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe",
        {L"-b", L"9000000000000000000K", L"input.txt", L"part"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("partaa"), "abc");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "partab"));
}

// ---------------------------------------------------------------------------
// Issue #1524: GNU strtoint_die (split.c:1301-1305) appends the errno
// text exactly when the failing scan overflowed (ERANGE). Overflow
// deaths gain ": Numerical result out of range"; pure-invalid and
// clean range deaths keep the bare shape (see the exact-match battery
// in split_invalid_size_messages_quote_argument above).
// ---------------------------------------------------------------------------
TEST(split, split_overflow_deaths_carry_erange_suffix_issue1524) {
  TempDir tmp;
  tmp.write("input.txt", "abc");

  // The overflowed k/N head: whole argument quoted, suffix appended.
  Pipeline head;
  head.set_cwd(tmp.wpath());
  head.add(L"split.exe",
           {L"-n", L"9999999999999999999/2", L"input.txt", L"part"});
  auto rh = head.run();
  EXPECT_EQ(rh.exit_code, 1);
  EXPECT_EQ_TEXT(rh.stderr_text,
                 "split: invalid number of chunks: "
                 "'9999999999999999999/2': Numerical result out of "
                 "range\n");

  // An invalid-suffix death whose digit run overflowed (-l).
  Pipeline lines;
  lines.set_cwd(tmp.wpath());
  lines.add(L"split.exe",
            {L"-l", L"9999999999999999999x", L"input.txt", L"part"});
  auto rl = lines.run();
  EXPECT_EQ(rl.exit_code, 1);
  EXPECT_EQ_TEXT(rl.stderr_text,
                 "split: invalid number of lines: "
                 "'9999999999999999999x': Numerical result out of "
                 "range\n");

  // Same shape through parse_size (-b).
  Pipeline bytes;
  bytes.set_cwd(tmp.wpath());
  bytes.add(L"split.exe",
            {L"-b", L"9999999999999999999x", L"input.txt", L"part"});
  auto rb = bytes.run();
  EXPECT_EQ(rb.exit_code, 1);
  EXPECT_EQ_TEXT(rb.stderr_text,
                 "split: invalid number of bytes: "
                 "'9999999999999999999x': Numerical result out of "
                 "range\n");

  // A negative overflow clamps to INTMAX_MIN in GNU and dies on the
  // range check with errno still ERANGE.
  Pipeline negative;
  negative.set_cwd(tmp.wpath());
  negative.add(L"split.exe",
               {L"-l", L"-9999999999999999999", L"input.txt", L"part"});
  auto rn = negative.run();
  EXPECT_EQ(rn.exit_code, 1);
  EXPECT_EQ_TEXT(rn.stderr_text,
                 "split: invalid number of lines: "
                 "'-9999999999999999999': Numerical result out of "
                 "range\n");
}

TEST(split, split_non_overflow_deaths_have_no_erange_suffix_issue1524) {
  TempDir tmp;
  tmp.write("input.txt", "abc");

  // Invalid suffix on a clean scan (EINVAL) and a zero range death:
  // GNU appends nothing for either.
  Pipeline junk;
  junk.set_cwd(tmp.wpath());
  junk.add(L"split.exe", {L"-l", L"2fb", L"input.txt", L"part"});
  auto rj = junk.run();
  EXPECT_EQ(rj.exit_code, 1);
  EXPECT_EQ_TEXT(rj.stderr_text, "split: invalid number of lines: '2fb'\n");

  Pipeline npart;
  npart.set_cwd(tmp.wpath());
  npart.add(L"split.exe", {L"-n", L"1/2x", L"input.txt", L"part"});
  auto rz = npart.run();
  // The N part dies through parse_n_units on a clean scan: quoted
  // alone, no suffix.
  EXPECT_EQ(rz.exit_code, 1);
  EXPECT_EQ_TEXT(rz.stderr_text, "split: invalid number of chunks: '2x'\n");
}

TEST(split, split_suffix_length_deaths_quote_arg_with_errno_issue1711) {
  // [GNU] split.c:1385-1387 xdectoimax(optarg, 0, IDX_MAX, "",
  // "invalid suffix length", 0): the argument is quoted whole, a
  // digit-run overflow appends the EOVERFLOW text, a clean scan below
  // the 0 minimum appends ERANGE, and a format failure carries EINVAL
  // with no suffix (#1524 residual #1711).
  TempDir tmp;
  tmp.write("input.txt", "abc");

  Pipeline overflow;
  overflow.set_cwd(tmp.wpath());
  overflow.add(L"split.exe",
               {L"-a", L"18446744073709551616", L"input.txt", L"part"});
  auto ro = overflow.run();
  EXPECT_EQ(ro.exit_code, 1);
  EXPECT_EQ_TEXT(ro.stderr_text,
                 "split: invalid suffix length: '18446744073709551616': "
                 "Value too large for defined data type\n");

  Pipeline negative;
  negative.set_cwd(tmp.wpath());
  negative.add(L"split.exe", {L"-a", L"-1", L"input.txt", L"part"});
  auto rn = negative.run();
  EXPECT_EQ(rn.exit_code, 1);
  EXPECT_EQ_TEXT(rn.stderr_text,
                 "split: invalid suffix length: '-1': Numerical result "
                 "out of range\n");

  Pipeline junk;
  junk.set_cwd(tmp.wpath());
  junk.add(L"split.exe", {L"-a", L"x", L"input.txt", L"part"});
  auto rj = junk.run();
  EXPECT_EQ(rj.exit_code, 1);
  EXPECT_EQ_TEXT(rj.stderr_text, "split: invalid suffix length: 'x'\n");
}

TEST(split, split_auto_suffix_subsumes_last_char_on_widen_issue1711) {
  // [GNU] next_file_name (split.c:455-458): under suffix_auto the
  // increment that would set the FIRST suffix digit to the last
  // alphabet character widens the name instead -- 'z' is subsumed into
  // the prefix and the suffix restarts one char longer. So 700
  // one-line chunks produce xaa..xyz then xzaaa..xzabx: the names
  // xza..xzz never appear.
  TempDir tmp;
  std::string input;
  for (int i = 1; i <= 700; ++i) input += std::to_string(i) + '\n';
  tmp.write("input.txt", input);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-l", L"1", L"input.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);

  EXPECT_TRUE(std::filesystem::exists(tmp.path / "xaa"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "xyz"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "xzaaa"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "xzabx"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "xza"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "xzz"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "xbaa"));
}

TEST(split, split_numeric_auto_suffix_subsumes_nine_on_widen_issue1711) {
  // [GNU] same widen for -d: x00..x89 then x9000, x9001 -- the '9' is
  // subsumed into the prefix (#1711).
  TempDir tmp;
  std::string input;
  for (int i = 1; i <= 100; ++i) input += std::to_string(i) + '\n';
  tmp.write("input.txt", input);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-l", L"1", L"-d", L"input.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);

  EXPECT_TRUE(std::filesystem::exists(tmp.path / "x00"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "x89"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "x9000"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "x9009"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "x90"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "x99"));
}

TEST(split, split_chunks_need_min_suffix_length_issue1711) {
  // [GNU] set_suffix_length (split.c:164-215): the -n modes disable
  // suffix_auto and require the user -a to cover n_units names; a
  // smaller -a dies before any file is created.
  TempDir tmp;
  tmp.write("input.txt", "a\nb\nc\n");

  Pipeline too_small;
  too_small.set_cwd(tmp.wpath());
  too_small.add(L"split.exe", {L"-n", L"700", L"-a", L"2", L"input.txt"});
  auto r = too_small.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text,
                 "split: the suffix length needs to be at least 3\n");

  // Without -a, -n takes MAX(2, digits(n_units - 1)).
  Pipeline auto_len;
  auto_len.set_cwd(tmp.wpath());
  auto_len.add(L"split.exe", {L"-n", L"3", L"input.txt"});
  auto ra = auto_len.run();
  EXPECT_EQ(ra.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "xaa"));
}

// [#1977] The wired product hands split its whole argv: --help and
// --version print the GNU coreutils 9.4 text instead of the branded block.
TEST(split, split_help_and_version_are_gnu_text_issue1977) {
  Pipeline help;
  help.add(L"split.exe", {L"--help"});
  auto rh = help.run();
  EXPECT_EQ(rh.exit_code, 0);
  EXPECT_CONTAINS(rh.stdout_text, "Usage: split [OPTION]... [FILE [PREFIX]]\n");
  EXPECT_CONTAINS(rh.stdout_text,
                  "or available locally via: info '(coreutils) split "
                  "invocation'\n");

  Pipeline version;
  version.add(L"split.exe", {L"--version"});
  auto rv = version.run();
  EXPECT_EQ(rv.exit_code, 0);
  EXPECT_CONTAINS(rv.stdout_text, "split (GNU coreutils) 9.4\n");
}

// [#1977] xstrtoimax SIZE units: kB is 1000 bytes (KiB/K are 1024).
TEST(split, split_si_byte_units_issue1977) {
  TempDir tmp;
  tmp.write("input.txt", std::string(2500, 'x'));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"-b", L"1kB", L"input.txt", L"part"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("partaa").size(), 1000u);
  EXPECT_EQ(tmp.read("partab").size(), 1000u);
  EXPECT_EQ(tmp.read("partac").size(), 500u);
}

// [#1977] A failing filter is reported with GNU's wording, and split exits
// with the filter's own status (split.c closeout).
TEST(split, split_failing_filter_exits_with_its_status_issue1977) {
  TempDir tmp;
  tmp.write("input.txt", "a\nb\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"split.exe", {L"--filter=exit 3", L"-l", L"1", L"input.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 3);
  EXPECT_CONTAINS(r.stderr_text,
                  "split: with FILE=xaa, exit 3 from command: exit 3");
}