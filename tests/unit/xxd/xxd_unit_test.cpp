/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

TEST(xxd, default_file_format) {
  TempDir tmp;
  tmp.write("input.txt", "hello");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"input.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "00000000: 6865 6c6c 6f                             hello\n");
}

TEST(xxd, custom_columns) {
  TempDir tmp;
  tmp.write("input.txt", "hell");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-c", L"4", L"input.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "00000000: 6865 6c6c  hell\n");
}

TEST(xxd, offset_adds_to_default_addresses) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefgh");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-o", L"16", L"-c", L"4", L"input.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "00000010: 6162 6364  abcd\n"
                 "00000014: 6566 6768  efgh\n");
}

TEST(xxd, plain_columns) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefgh");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-p", L"-c", L"4", L"input.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "61626364\n65666768\n");
}

TEST(xxd, len_limits_input_for_short_and_long_options) {
  TempDir tmp;
  tmp.write("input.txt", "abcdef");

  Pipeline short_option;
  short_option.set_cwd(tmp.wpath());
  short_option.add(L"xxd.exe", {L"-p", L"-l", L"2", L"input.txt"});

  Pipeline long_option;
  long_option.set_cwd(tmp.wpath());
  long_option.add(L"xxd.exe", {L"-p", L"--len", L"3", L"input.txt"});

  auto short_result = short_option.run();
  auto long_result = long_option.run();

  EXPECT_EQ(short_result.exit_code, 0);
  EXPECT_EQ_TEXT(short_result.stdout_text, "6162\n");
  EXPECT_EQ(long_result.exit_code, 0);
  EXPECT_EQ_TEXT(long_result.stdout_text, "616263\n");
}

TEST(xxd, seek_starts_input_for_short_and_long_options) {
  TempDir tmp;
  tmp.write("input.txt", "abcdef");

  Pipeline short_option;
  short_option.set_cwd(tmp.wpath());
  short_option.add(L"xxd.exe", {L"-p", L"-s", L"2", L"input.txt"});

  Pipeline long_option;
  long_option.set_cwd(tmp.wpath());
  long_option.add(L"xxd.exe", {L"-p", L"--seek", L"3", L"input.txt"});

  auto short_result = short_option.run();
  auto long_result = long_option.run();

  EXPECT_EQ(short_result.exit_code, 0);
  EXPECT_EQ_TEXT(short_result.stdout_text, "63646566\n");
  EXPECT_EQ(long_result.exit_code, 0);
  EXPECT_EQ_TEXT(long_result.stdout_text, "646566\n");
}

TEST(xxd, plain_uppercase) {
  TempDir tmp;
  tmp.write_bytes("input.bin", {'\xAB', '\xCD', '\xEF'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-p", L"-u", L"input.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "ABCDEF\n");
}

TEST(xxd, reverse_plain) {
  TempDir tmp;
  tmp.write("hex.txt", "68656c6c6f");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-r", L"-p", L"hex.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "hello");
}

TEST(xxd, include_file_uses_normalized_filename_and_length_symbol) {
  TempDir tmp;
  tmp.write("hello-world.bin", "hello");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-i", L"hello-world.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "unsigned char hello_world_bin[] = {\n"
                 "  0x68, 0x65, 0x6c, 0x6c, 0x6f\n"
                 "};\n"
                 "unsigned int hello_world_bin_len = 5;\n");
}

TEST(xxd, include_explicit_name_normalizes_identifier) {
  TempDir tmp;
  tmp.write("input.bin", "AB");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"--include", L"--name", L"my-data.v1", L"input.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "unsigned char my_data_v1[] = {\n"
                 "  0x41, 0x42\n"
                 "};\n"
                 "unsigned int my_data_v1_len = 2;\n");
}

TEST(xxd, include_leading_digit_gets_reserved_prefix) {
  TempDir tmp;
  tmp.write("9patch.bin", "Z");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-i", L"9patch.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "unsigned char __9patch_bin[] = {\n"
                 "  0x5a\n"
                 "};\n"
                 "unsigned int __9patch_bin_len = 1;\n");
}

TEST(xxd, include_stdin_emits_values_without_implicit_identifier) {
  TempDir tmp;
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("hi");
  p.add(L"xxd.exe", {L"-i"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "  0x68, 0x69\n");
}

// #1950: vim xxd prints -i -u values as "%s0X%02X" (upper-case prefix too).
TEST(xxd, include_preserves_uppercase_and_custom_columns) {
  TempDir tmp;
  tmp.write_bytes("input.bin", {'\xAB', '\xCD', '\xEF'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-i", L"-u", L"-c", L"2", L"input.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "unsigned char input_bin[] = {\n"
                 "  0XAB, 0XCD,\n"
                 "  0XEF\n"
                 "};\n"
                 "unsigned int input_bin_len = 3;\n");
}

// [#1212] fd 0 is text mode by default, so a pipe stopped at the first 0x1A
// and disagreed with the file operand. Both forms must be byte-identical.
TEST(xxd, xxd_stdin_ctrlz_matches_file_operand_issue1212) {
  const std::string payload(
      "AAAA\x1a"
      "BBBB\n",
      10);
  TempDir tmp;
  tmp.write_bytes("p.bin",
                  {'A', 'A', 'A', 'A', 0x1a, 'B', 'B', 'B', 'B', '\n'});

  Pipeline by_file;
  by_file.set_cwd(tmp.wpath());
  by_file.add(L"xxd.exe", {L"p.bin"});
  auto rf = by_file.run();

  Pipeline by_stdin;
  by_stdin.set_stdin(payload);
  by_stdin.add(L"xxd.exe", {});
  auto rs = by_stdin.run();

  EXPECT_EQ(rs.exit_code, 0);
  EXPECT_FALSE(rf.stdout_text.empty());
  EXPECT_EQ(rs.stdout_text, rf.stdout_text);
}

// [#1205] xxd -p wraps at 60 hex characters (30 bytes) per line, matching
// GNU; an explicit -c still overrides it.
TEST(xxd, xxd_plain_wraps_at_60_hex_chars_issue1205) {
  TempDir tmp;
  std::vector<char> data(100);
  for (int i = 0; i < 100; ++i) {
    data[static_cast<size_t>(i)] = static_cast<char>(i);
  }
  tmp.write_bytes("in100.bin", data);

  Pipeline def;
  def.set_cwd(tmp.wpath());
  def.add(L"xxd.exe", {L"-p", L"in100.bin"});
  auto rd = def.run();

  EXPECT_EQ(rd.exit_code, 0);
  EXPECT_EQ(rd.stdout_text.find('\n'), size_t(60));
  size_t newlines = 0;
  for (char c : rd.stdout_text) {
    if (c == '\n') ++newlines;
  }
  EXPECT_EQ(newlines, size_t(4));

  Pipeline cols;
  cols.set_cwd(tmp.wpath());
  cols.add(L"xxd.exe", {L"-p", L"-c", L"16", L"in100.bin"});
  auto rc = cols.run();

  EXPECT_EQ(rc.exit_code, 0);
  EXPECT_EQ(rc.stdout_text.find('\n'), size_t(32));
}
// #1374: xxd expands its input operand in WINUX_SHELL_GLOB=native mode.
TEST(xxd, xxd_native_glob_expands_input_operand_issue1374) {
  TempDir tmp;
  tmp.write("in.bin", "only\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"WINUX_SHELL_GLOB", L"native");
  p.add(L"xxd.exe", {L"in.*"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("only") != std::string::npos);
}

// #1950: the wired body owns xxd's argv. Options the 1.x table never
// declared (-b, -e, -a) and xxd's value spellings (-s -5, -c 0x8) must
// reach it instead of dying in the generic parser.
TEST(xxd, xxd_bits_and_little_endian_reach_the_library_issue1950) {
  TempDir tmp;
  tmp.write("input.txt", "abcd");

  Pipeline bits;
  bits.set_cwd(tmp.wpath());
  bits.add(L"xxd.exe", {L"-b", L"-c", L"4", L"input.txt"});
  auto rb = bits.run();
  EXPECT_EQ(rb.exit_code, 0);
  EXPECT_EQ_TEXT(rb.stdout_text,
                 "00000000: 01100001 01100010 01100011 01100100  abcd\n");

  Pipeline little;
  little.set_cwd(tmp.wpath());
  little.add(L"xxd.exe", {L"-e", L"input.txt"});
  auto rl = little.run();
  EXPECT_EQ(rl.exit_code, 0);
  EXPECT_EQ_TEXT(rl.stdout_text,
                 "00000000: 64636261                             abcd\n");
}

TEST(xxd, xxd_seek_forms_set_the_address_issue1950) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefghijklmnopqrstuvwxyz0123456789");

  Pipeline from_end;
  from_end.set_cwd(tmp.wpath());
  from_end.add(L"xxd.exe", {L"-s", L"-5", L"input.txt"});
  auto re = from_end.run();
  EXPECT_EQ(re.exit_code, 0);
  EXPECT_EQ_TEXT(re.stdout_text,
                 "0000001f: 3536 3738 39                             56789\n");

  Pipeline hex;
  hex.set_cwd(tmp.wpath());
  hex.add(L"xxd.exe",
          {L"-s", L"0x10", L"-c", L"0x4", L"-l", L"4", L"input.txt"});
  auto rh = hex.run();
  EXPECT_EQ(rh.exit_code, 0);
  EXPECT_EQ_TEXT(rh.stdout_text, "00000010: 7172 7374  qrst\n");
}

// The bridge streams stdin whenever the library reads it: an argv made of
// options only (no input operand) still dumps the piped bytes.
TEST(xxd, xxd_option_only_argv_reads_stdin_issue1950) {
  Pipeline p;
  p.set_stdin("ab");
  p.add(L"xxd.exe", {L"-p"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "6162\n");
}

TEST(xxd, xxd_open_failure_is_status_2_issue1950) {
  TempDir tmp;
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"nope"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ(r.stdout_text, "");
}

// The second operand is the output file in the dump modes too.
TEST(xxd, xxd_second_operand_is_the_output_file_issue1950) {
  TempDir tmp;
  tmp.write("input.txt", "ab");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-p", L"input.txt", L"out.hex"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "");
  EXPECT_EQ(tmp.read("out.hex"), "6162\n");
}
