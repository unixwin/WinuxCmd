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

TEST(xxd, include_preserves_uppercase_and_custom_columns) {
  TempDir tmp;
  tmp.write_bytes("input.bin", {'\xAB', '\xCD', '\xEF'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-i", L"-u", L"-c", L"2", L"input.bin"});

  auto r = p.run();

  // #1950 item 8, vim xxd face: -u upper-cases the include hex face
  // including the 0X prefix (oracle: "%s0X%02X"); the address column of
  // a dump stays lower case, the include prefix does not.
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


// ---- #1950 faces: the wired rust2 body owns the whole argv now (vim xxd
// oracle), so the product faces below match vim-common xxd 2023-10-25. ----

// -b bits dump; default is six bytes per line.
TEST(xxd, bits_mode_dumps_binary_digits) {
  TempDir tmp;
  tmp.write("input.txt", "hello");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-b", L"-c", L"4", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "00000000: 01101000 01100101 01101100 01101100  hell\n"
                 "00000004: 01101111                             o\n");
}

TEST(xxd, bits_mode_defaults_to_six_columns) {
  TempDir tmp;
  tmp.write("input.txt", "abcdefghij");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-b", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "00000000: 01100001 01100010 01100011 01100100 01100101 01100110  abcdef\n"
                 "00000006: 01100111 01101000 01101001 01101010                    ghij\n");
}

// -e little-endian dump: four-byte groups, byte-reversed.
TEST(xxd, little_endian_reverses_group_byte_order) {
  TempDir tmp;
  tmp.write("input.txt", "0123456789abcdef");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-e", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "00000000: 33323130 37363534 62613938 66656463   0123456789abcdef\n");
}

// -a autoskip: three or more consecutive zero lines collapse to '*'.
TEST(xxd, autoskip_collapses_zero_lines_with_star) {
  TempDir tmp;
  std::vector<char> data(48, '\0');
  data.push_back('A');
  data.push_back('B');
  tmp.write_bytes("zeros.bin", data);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-a", L"zeros.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "00000000: 0000 0000 0000 0000 0000 0000 0000 0000  ................\n"
                 "*\n"
                 "00000030: 4142                                     AB\n");
}

// -v answers the version line on stderr with rc 0.
TEST(xxd, version_flag_answers_on_stderr) {
  Pipeline p;
  p.add(L"xxd.exe", {L"-v"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text, "xxd 2023-10-25 by Juergen Weigert et al.\n");
}

// -s advances the displayed address (item 5), and -s -N reads the tail
// starting at len-N (FILE face).
TEST(xxd, seek_advances_the_displayed_address) {
  TempDir tmp;
  tmp.write("input.txt", "hello world");

  Pipeline abs_seek;
  abs_seek.set_cwd(tmp.wpath());
  abs_seek.add(L"xxd.exe", {L"-s", L"5", L"input.txt"});
  auto ra = abs_seek.run();
  EXPECT_EQ(ra.exit_code, 0);
  EXPECT_EQ_TEXT(ra.stdout_text,
                 "00000005: 2077 6f72 6c64                            world\n");

  Pipeline neg_seek;
  neg_seek.set_cwd(tmp.wpath());
  neg_seek.add(L"xxd.exe", {L"-s", L"-5", L"input.txt"});
  auto rn = neg_seek.run();
  EXPECT_EQ(rn.exit_code, 0);
  EXPECT_EQ_TEXT(rn.stdout_text,
                 "00000006: 776f 726c 64                             world\n");
}

// -u upper-cases the data face only; the address column stays lower case
// even when the offset makes it contain hex letters (item 8).
TEST(xxd, upper_case_keeps_the_address_lower) {
  TempDir tmp;
  tmp.write("input.txt", "hi");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-u", L"-o", L"170", L"input.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "000000aa: 6869                                     hi\n");
}

// -r zero-fills the gap between line positions (item 9).
TEST(xxd, reverse_fills_address_gaps_with_zeroes) {
  TempDir tmp;
  tmp.write("dump.txt", "00000000: 4142\n00000004: 43\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-r", L"dump.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, std::string("AB\0\0C", 5));
}

// A missing infile exits 2 with the vim xxd diagnostic shape (item 10).
TEST(xxd, missing_input_file_exits_two) {
  Pipeline p;
  p.add(L"xxd.exe", {L"nosuch"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("nosuch") != std::string::npos);
}

// The outfile operand receives the dump for every dump type (item 11).
TEST(xxd, output_operand_receives_the_dump) {
  TempDir tmp;
  tmp.write("f.txt", "hi");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"f.txt", L"o.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(tmp.read("o.txt"),
                 "00000000: 6869                                     hi\n");
}

// -r addresses the OUTPUT (item 9): xxd.c fseeks its output at every
// address gap and only NUL-pads when the seek fails. A backwards address
// therefore rewinds and overwrites in place with rc 0; the harness captures
// stdout through a pipe, which the body models as the redirected file of
// `xxd -r dump > out` (the gate's .out face). Pinned on both oracle builds.
TEST(xxd, reverse_rewinds_and_overwrites_in_place) {
  TempDir tmp;
  tmp.write("dump.txt", "00000004: 41\n00000000: 42\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-r", L"dump.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, std::string("B\0\0\0A", 5));
}

// Garbage that spells hex is an address: "garbage" reads as 0xa and "here"
// leaves 0xba there before the real first line rewinds to 0.
TEST(xxd, reverse_garbage_lines_carry_addresses) {
  TempDir tmp;
  tmp.write("dump.txt",
            "garbage here\n00000000: 4142 43  hello\n   \n00000002: xxxx\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"xxd.exe", {L"-r", L"dump.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, std::string("ABC\0\0\0\0\0\0\0\xba", 11));
}

// An address with no data seeks and never extends the output; one below 0
// cannot be reached: rc 5 with nothing written.
TEST(xxd, reverse_address_without_data_and_negative_address) {
  TempDir tmp;
  tmp.write("nodata.txt", "00000064: zz\n");
  tmp.write("negative.txt", "fffffffffffffff0: 41\n");

  Pipeline nodata;
  nodata.set_cwd(tmp.wpath());
  nodata.add(L"xxd.exe", {L"-r", L"nodata.txt"});
  auto rn = nodata.run();
  EXPECT_EQ(rn.exit_code, 0);
  EXPECT_TRUE(rn.stdout_text.empty());

  Pipeline negative;
  negative.set_cwd(tmp.wpath());
  negative.add(L"xxd.exe", {L"-r", L"negative.txt"});
  auto rg = negative.run();
  EXPECT_EQ(rg.exit_code, 5);
  EXPECT_TRUE(rg.stdout_text.empty());
  EXPECT_NE(rg.stderr_text.find("cannot seek backwards"), std::string::npos);
}

// The outfile operand is a real file, so a revert patches it: a gap seeks
// over the bytes already there, a backwards address rewinds, and nothing
// decoded leaves it exactly as it was. Pinned on both oracle builds.
TEST(xxd, reverse_patches_the_outfile_in_place) {
  TempDir tmp;
  const std::vector<char> eight(8, 'x');
  auto revert = [&tmp](const std::string &hex,
                       std::initializer_list<std::wstring> args) {
    tmp.write("hex.txt", hex);
    Pipeline p;
    p.set_cwd(tmp.wpath());
    std::vector<std::wstring> argv{L"-r"};
    argv.insert(argv.end(), args.begin(), args.end());
    p.add(L"xxd.exe", argv);
    return p.run();
  };

  tmp.write_bytes("f.bin", eight);
  auto gap = revert("00000004: 4142\n", {L"hex.txt", L"f.bin"});
  EXPECT_EQ(gap.exit_code, 0);
  EXPECT_TRUE(gap.stdout_text.empty());
  EXPECT_EQ_TEXT(tmp.read("f.bin"), "xxxxABxx");

  tmp.write_bytes("f.bin", eight);
  auto back = revert("00000004: 41\n00000000: 42\n", {L"hex.txt", L"f.bin"});
  EXPECT_EQ(back.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("f.bin"), "BxxxAxxx");

  auto nodata = revert("00000064: zz\n", {L"hex.txt", L"f.bin"});
  EXPECT_EQ(nodata.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("f.bin"), "BxxxAxxx");

  // -s -4 puts address 0 at target -4: cannot seek backwards, rc 5.
  auto sneg = revert("00000000: 4142\n", {L"-s", L"-4", L"hex.txt", L"f.bin"});
  EXPECT_EQ(sneg.exit_code, 5);
  EXPECT_EQ_TEXT(tmp.read("f.bin"), "BxxxAxxx");

  // A new outfile gets NUL holes.
  auto fresh = revert("00000004: 41\n00000000: 42\n", {L"hex.txt", L"new.bin"});
  EXPECT_EQ(fresh.exit_code, 0);
  EXPECT_EQ_TEXT(tmp.read("new.bin"), std::string("B\0\0\0A", 5));

  // An outfile that cannot be opened exits 3.
  auto fail = revert("00000000: 4142\n", {L"hex.txt", L"nosuchdir/out"});
  EXPECT_EQ(fail.exit_code, 3);
  EXPECT_TRUE(fail.stdout_text.empty());
}

// -s +-N is fseek(-N, SEEK_CUR) on an input still at position 0: never
// reached, "Sorry, cannot seek." with rc 4 (item 5).
TEST(xxd, seek_relative_backwards_cannot_reach) {
  TempDir tmp;
  tmp.write("input.txt", "hello world");

  Pipeline detached;
  detached.set_cwd(tmp.wpath());
  detached.add(L"xxd.exe", {L"-s", L"+-5", L"input.txt"});
  auto rd = detached.run();
  EXPECT_EQ(rd.exit_code, 4);
  EXPECT_TRUE(rd.stdout_text.empty());
  EXPECT_NE(rd.stderr_text.find("cannot seek"), std::string::npos);

  Pipeline attached;
  attached.set_cwd(tmp.wpath());
  attached.add(L"xxd.exe", {L"-s+-5", L"input.txt"});
  auto ra = attached.run();
  EXPECT_EQ(ra.exit_code, 4);
  EXPECT_TRUE(ra.stdout_text.empty());

  // The neighbouring sign spellings are the oracle's own: ++5 is five
  // bytes from the start and -+5 five bytes before the end.
  Pipeline plusplus;
  plusplus.set_cwd(tmp.wpath());
  plusplus.add(L"xxd.exe", {L"-s", L"++5", L"input.txt"});
  auto rp = plusplus.run();
  EXPECT_EQ(rp.exit_code, 0);
  EXPECT_EQ_TEXT(rp.stdout_text,
                 "00000005: 2077 6f72 6c64                            world\n");

  Pipeline minusplus;
  minusplus.set_cwd(tmp.wpath());
  minusplus.add(L"xxd.exe", {L"-s", L"-+5", L"input.txt"});
  auto rm = minusplus.run();
  EXPECT_EQ(rm.exit_code, 0);
  EXPECT_EQ_TEXT(rm.stdout_text,
                 "00000006: 776f 726c 64                             world\n");
}

// -c and -g are int-typed in xxd.c: the strtol value is cut to 32 bits, so
// 2^32 + 16 is sixteen columns and 2^32 + 4 groups four bytes (item 6/7).
TEST(xxd, cols_and_group_values_are_int_typed) {
  TempDir tmp;
  tmp.write("input.txt", "hello world 0123456789abcdef");

  Pipeline cols;
  cols.set_cwd(tmp.wpath());
  cols.add(L"xxd.exe", {L"-c", L"4294967312", L"input.txt"});
  auto rc = cols.run();
  EXPECT_EQ(rc.exit_code, 0);
  EXPECT_EQ_TEXT(rc.stdout_text,
                 "00000000: 6865 6c6c 6f20 776f 726c 6420 3031 3233  hello "
                 "world 0123\n"
                 "00000010: 3435 3637 3839 6162 6364 6566            "
                 "456789abcdef\n");

  Pipeline group;
  group.set_cwd(tmp.wpath());
  group.add(L"xxd.exe", {L"-g", L"4294967300", L"input.txt"});
  auto rg = group.run();
  EXPECT_EQ(rg.exit_code, 0);
  EXPECT_EQ_TEXT(rg.stdout_text,
                 "00000000: 68656c6c 6f20776f 726c6420 30313233  hello world "
                 "0123\n"
                 "00000010: 34353637 38396162 63646566           "
                 "456789abcdef\n");

  // 2^31 arrives as INT_MIN: the column error.
  Pipeline minimum;
  minimum.set_cwd(tmp.wpath());
  minimum.add(L"xxd.exe", {L"-c", L"2147483648", L"input.txt"});
  auto rmin = minimum.run();
  EXPECT_EQ(rmin.exit_code, 1);
  EXPECT_TRUE(rmin.stdout_text.empty());
  EXPECT_NE(rmin.stderr_text.find("invalid number of columns"),
            std::string::npos);
}

// ---- #2204 review follow-up: product-face pins for the three product
// regressions the #1950 port introduced against the base 7a9bcdc6 product.

// The 1.x product table answered a non-sole --help/--version with the
// branded text, never a silent rc 0; the first event in argv order wins.
// The branded text is the product's own (help table now lists -a/-b/-e/-C/-d
// from 97a51dc9), so the product asserts its shape, not the base 880 bytes.
TEST(xxd, non_sole_help_and_version_answer_branded) {
  auto branded_help = [](const std::string &out) {
    return out.find("Usage: xxd [OPTION]... [FILE]...") != std::string::npos &&
           out.find("--help") != std::string::npos &&
           out.find("EXIT STATUS:") != std::string::npos;
  };
  auto branded_version = [](const std::string &out) {
    return out.find("xxd (WinuxCmd) ") == 0 &&
           out.find("Copyright (C) 2026 WinuxCmd") != std::string::npos &&
           out.find("Written by WinuxCmd contributors.") != std::string::npos;
  };
  const std::vector<std::vector<std::wstring>> help_forms{
      {L"--help", L"f"},
      {L"--help", L"--version"},
      {L"--help", L"-l", L"8"},
      {L"-l", L"8", L"--help"},
      {L"f", L"--help"},
      {L"--help", L"--help"},
  };
  for (const auto &argv : help_forms) {
    Pipeline p;
    p.add(L"xxd.exe", argv);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(branded_help(r.stdout_text));
    EXPECT_TRUE(r.stderr_text.empty());
  }
  const std::vector<std::vector<std::wstring>> version_forms{
      {L"--version", L"f"},
      {L"--version", L"--help"},
      {L"-r", L"--version"},
      {L"f", L"--version"},
  };
  for (const auto &argv : version_forms) {
    Pipeline p;
    p.add(L"xxd.exe", argv);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(branded_version(r.stdout_text));
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

// The 1.x long-option abbreviations the product accepted: --rev/--pl/--up/
// --in and the single-letter value forms. The head body now answers the
// same bytes the oracle does.
TEST(xxd, long_abbreviations_reach_the_body) {
  auto run_stdin = [](std::initializer_list<std::wstring> args) {
    Pipeline p;
    p.set_stdin("hello world 0123456789abcdef");
    p.add(L"xxd.exe", args);
    return p.run();
  };
  auto plain = run_stdin({L"--pl"});
  EXPECT_EQ(plain.exit_code, 0);
  EXPECT_EQ_TEXT(plain.stdout_text, "68656c6c6f20776f726c642030313233343536373839616263646566\n");

  auto up = run_stdin({L"--up"});
  EXPECT_EQ(up.exit_code, 0);
  EXPECT_EQ_TEXT(up.stdout_text,
                 "00000000: 6865 6C6C 6F20 776F 726C 6420 3031 3233  hello world 0123\n"
                 "00000010: 3435 3637 3839 6162 6364 6566            456789abcdef\n");

  auto c8 = run_stdin({L"--c", L"8"});
  EXPECT_EQ(c8.exit_code, 0);
  EXPECT_EQ_TEXT(c8.stdout_text,
                 "00000000: 6865 6c6c 6f20 776f  hello wo\n"
                 "00000008: 726c 6420 3031 3233  rld 0123\n"
                 "00000010: 3435 3637 3839 6162  456789ab\n"
                 "00000018: 6364 6566            cdef\n");

  auto rev = run_stdin({L"--rev"});
  EXPECT_EQ(rev.exit_code, 0);
  EXPECT_TRUE(rev.stdout_text.empty());

  // --ver is the 1.x version abbreviation: branded version text, rc 0.
  Pipeline v;
  v.add(L"xxd.exe", {L"--ver"});
  auto rv = v.run();
  EXPECT_EQ(rv.exit_code, 0);
  EXPECT_EQ(rv.stdout_text.find("xxd (WinuxCmd) "), size_t(0));
}

// The 1.x product rejected malformed inline long values with rc 1; the
// port regressed them to rc 0 running with defaults.
TEST(xxd, malformed_inline_long_values_exit_one) {
  const std::vector<std::vector<std::wstring>> argv_list{
      {L"--cols=x"},     {L"--cols=8x"},    {L"--cols=0"},
      {L"--cols="},      {L"--cols=+8"},    {L"--cols=0x8"},
      {L"--group=x"},    {L"--offset=x"},   {L"--seek=x"},
      {L"--len=x"},      {L"--len=4x"},     {L"--len="},
      {L"--help="},      {L"--help=x"},
  };
  for (const auto &argv : argv_list) {
    Pipeline p;
    p.set_stdin("hello world");
    p.add(L"xxd.exe", argv);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_FALSE(r.stderr_text.empty());
  }
  // --cols=0 keeps the base wording; the other values report invalid
  // argument for the option (the 1.x generic parser's message shape).
  Pipeline zero;
  zero.add(L"xxd.exe", {L"--cols=0"});
  auto rz = zero.run();
  EXPECT_EQ(rz.exit_code, 1);
  EXPECT_NE(rz.stderr_text.find("xxd: invalid column count"), std::string::npos);

  Pipeline cols;
  cols.add(L"xxd.exe", {L"--cols=x"});
  auto rc = cols.run();
  EXPECT_NE(rc.stderr_text.find("invalid argument 'x' for '--cols'"),
            std::string::npos);
  EXPECT_NE(rc.stderr_text.find("Try 'xxd --help'"), std::string::npos);
}
