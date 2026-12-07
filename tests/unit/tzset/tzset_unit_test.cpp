// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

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

TEST(tzset, tzset_set_timezone) {
  for (const wchar_t* arg : {L"UTC", L"Invalid/Zone"}) {
    Pipeline p;
    p.add(L"tzset.exe", {arg});

    TEST_LOG_CMD_LIST("tzset.exe", arg);

    auto r = p.run();

    TEST_LOG_EXIT_CODE(r);

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_TRUE(r.stderr_text.find("Usage: tzset [OPTION]") !=
                std::string::npos);
    EXPECT_TRUE(r.stderr_text.find("export TZ=$(tzset)") != std::string::npos);
  }
}

TEST(tzset, tzset_help_ends_with_double_newline) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"en");
  p.add(L"tzset.exe", {L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.ends_with("\n\n"));
}
