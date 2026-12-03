// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

namespace {

// Cygwin tzset.c usage(): the format string ends in "\n\n" (#2010 (d)).
constexpr const char* kTzsetUsage =
    "Usage: tzset [OPTION]\n"
    "\n"
    "Print POSIX-compatible timezone ID from current Windows timezone "
    "setting\n"
    "\n"
    "Options:\n"
    "  -h, --help               output usage information and exit.\n"
    "  -V, --version            output version information and exit.\n"
    "\n"
    "Use tzset to set your TZ variable. In POSIX-compatible shells like "
    "bash,\n"
    "dash, mksh, or zsh:\n"
    "\n"
    "      export TZ=$(tzset)\n"
    "\n"
    "In csh-compatible shells like tcsh:\n"
    "\n"
    "      setenv TZ `tzset`\n"
    "\n";

}  // namespace

// [Cygwin] #2010 (f): the zone is printed bare - `export TZ=$(tzset)` must
// not produce TZ=TZ=... - as one IANA name (Etc/UTC on a UTC host).
TEST(tzset, tzset_display_current) {
  Pipeline p;
  p.add(L"tzset.exe", {});

  TEST_LOG_CMD_LIST("tzset.exe");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("tzset output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  EXPECT_TRUE(r.stdout_text.find("TZ=") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find(' ') == std::string::npos);
  EXPECT_EQ(r.stdout_text.find('\n'), r.stdout_text.size() - 1);
}

// [Cygwin] #2010 (e)/(g): any operand - a known zone name included - is a
// usage error: the full usage on stderr, rc 1, nothing on stdout.
TEST(tzset, tzset_operand_is_a_usage_error) {
  for (const auto* zone : {L"UTC", L"Invalid/Zone"}) {
    Pipeline p;
    p.add(L"tzset.exe", {zone});

    TEST_LOG_CMD_LIST("tzset.exe", zone);

    auto r = p.run();

    TEST_LOG_EXIT_CODE(r);

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ_TEXT(r.stdout_text, "");
    EXPECT_EQ_TEXT(r.stderr_text, kTzsetUsage);
  }
}

// [Cygwin] -h is tzset's short help option; the usage ends with an empty
// line (#2010 (d)).
TEST(tzset, tzset_help_short_option) {
  Pipeline p;
  p.add(L"tzset.exe", {L"-h"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, kTzsetUsage);
  EXPECT_EQ_TEXT(r.stderr_text, "");
}

// [Cygwin] BSD getopt_long diagnostics, not the GNU spellings.
TEST(tzset, tzset_unknown_option_is_bsd_shaped) {
  Pipeline p;
  p.add(L"tzset.exe", {L"--bogus"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "tzset: unknown option -- bogus\n"
                 "Try `tzset --help' for more information.\n");
}
