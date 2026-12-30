// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(who, who_basic) {
  Pipeline p;
  p.add(L"who.exe", {});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(who, who_short) {
  Pipeline p;
  p.add(L"who.exe", {L"-s"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
}

TEST(who, who_count) {
  Pipeline p;
  p.add(L"who.exe", {L"-q"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("# users") != std::string::npos ||
              r.stdout_text.find("1") != std::string::npos);
}

TEST(who, who_heading) {
  Pipeline p;
  p.add(L"who.exe", {L"-H"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should show column headers
}

TEST(who, who_idle) {
  Pipeline p;
  p.add(L"who.exe", {L"-u"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should show idle time
}

TEST(who, who_all) {
  Pipeline p;
  p.add(L"who.exe", {L"-a"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

TEST(who, who_boot) {
  Pipeline p;
  p.add(L"who.exe", {L"-b"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

TEST(who, who_dead) {
  Pipeline p;
  p.add(L"who.exe", {L"-d"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

TEST(who, who_login) {
  Pipeline p;
  p.add(L"who.exe", {L"-l"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

TEST(who, who_process) {
  Pipeline p;
  p.add(L"who.exe", {L"-p"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

TEST(who, who_runlevel) {
  Pipeline p;
  p.add(L"who.exe", {L"-r"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

TEST(who, who_message) {
  Pipeline p;
  p.add(L"who.exe", {L"-T"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should show message status
}

TEST(who, who_writable) {
  Pipeline p;
  p.add(L"who.exe", {L"-w"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should show writable status
}

TEST(who, who_message_long) {
  Pipeline p;
  p.add(L"who.exe", {L"--message"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  EXPECT_TRUE(r.stdout_text.find(" + ") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.empty());
}

// [#1462] coreutils who.c takes zero, one (FILE), or two ("am i")
// operands: a third operand is an "extra operand" error, exit 1.
TEST(who, who_extra_operand) {
  Pipeline p;
  p.add(L"who.exe", {L"a", L"b", L"c"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "extra operand");
}

// [#1462] coreutils who.c has no FILE existence validation: an
// unopenable FILE operand yields zero records and a silent exit 0
// (observed on coreutils 9.4: `who /no/such/utmp` prints nothing).
TEST(who, who_missing_file) {
  Pipeline p;
  p.add(L"who.exe", {L"no_such_utmp_file_xyz"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
}

// [GNU] scan_entries() prints the heading before the (empty) record
// loop, so `-H FILE` still shows the header with no rows.
TEST(who, who_missing_file_heading_only) {
  Pipeline p;
  p.add(L"who.exe", {L"-H", L"no_such_utmp_file_xyz"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_EQ_TEXT(r.stdout_text, "NAME     LINE         TIME         COMMENT\n");
}

// [#1462] The two-operand "am i" form lists only the caller's line.
// The harness hands the child a non-tty stdin, where there is no
// caller line to list: GNU coreutils 9.4 `who am i` prints nothing
// and exits 0 in that state, and the port matches it byte for byte
// (verified against the GNU oracle). The non-empty expectation this
// test used to carry only holds with a real tty/utmp entry.
TEST(who, who_am_i) {
  Pipeline p;
  p.add(L"who.exe", {L"am", L"i"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(who, who_lookup) {
  Pipeline p;
  p.add(L"who.exe", {L"--lookup"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "not supported on Windows");
}

// [#1462] The refusal is reported through report_error(), which already
// prepends "who: "; the diagnostic itself must not repeat the prefix.
TEST(who, who_unsupported_option_single_prefix) {
  Pipeline p;
  p.add(L"who.exe", {L"-b"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "who: option is not supported on Windows: --boot\n");
}

// [GNU] coreutils who.c:803-811: in the C/POSIX branch the TIME field is
// 12 columns and the -u header gains " %-6s" IDLE and " %10s" PID.
TEST(who, who_heading_users_field_widths) {
  Pipeline p;
  p.add(L"who.exe", {L"-H", L"-u"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  const std::string expected =
      "NAME     LINE         TIME         IDLE          PID COMMENT\n";
  EXPECT_TRUE(r.stdout_text.rfind(expected, 0) == 0);
  EXPECT_TRUE(r.stdout_text.find("TIME             IDLE") == std::string::npos);
}
