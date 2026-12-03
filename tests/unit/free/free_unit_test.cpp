// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(free, free_default) {
  Pipeline p;
  p.add(L"free.exe", {});

  TEST_LOG_CMD_LIST("free.exe");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("free output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(free, free_bytes) {
  Pipeline p;
  p.add(L"free.exe", {L"-b"});

  TEST_LOG_CMD_LIST("free.exe", L"-b");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("free bytes output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(free, free_human_readable) {
  Pipeline p;
  p.add(L"free.exe", {L"-h"});

  TEST_LOG_CMD_LIST("free.exe", L"-h");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("free human readable output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(free, free_megabytes) {
  Pipeline p;
  p.add(L"free.exe", {L"-m"});

  TEST_LOG_CMD_LIST("free.exe", L"-m");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("free megabytes output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
}

TEST(free, free_new_display_options) {
  for (const auto& args :
       {std::vector<std::wstring>{L"--mega"},
        std::vector<std::wstring>{L"--lohi"},
        std::vector<std::wstring>{L"--seconds", L"1", L"--count", L"1"}}) {
    Pipeline p;
    p.add(L"free.exe", args);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

namespace {

auto run_free(const std::vector<std::wstring>& args) -> CommandResult {
  Pipeline p;
  p.add(L"free.exe", args);
  return p.run();
}

auto count_of(const std::string& text, std::string_view needle) -> size_t {
  size_t count = 0;
  for (size_t at = text.find(needle); at != std::string::npos;
       at = text.find(needle, at + needle.size()))
    ++count;
  return count;
}

}  // namespace

// #1917: procps-ng 4.0.4 free.c refuses an interval below one microsecond
// (`free -s 0` printed one display here) with its own backquoted wording.
TEST(free, free_seconds_must_be_positive_like_procps) {
  for (const auto& [value, shown] :
       {std::pair{L"0", "0"}, std::pair{L"-1", "-1"},
        std::pair{L"0.0000001", "0.0000001"}, std::pair{L".", "."}}) {
    auto r = run_free({L"-s", value});
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_EQ(r.stderr_text, std::string("free: seconds argument `") + shown +
                                 "' is not positive number\n");
  }
}

// #1917: -s takes procps' locale-free decimal (`.` or `,` radix), so a
// fractional interval repeats instead of failing the integer parser; the
// displays are separated by one blank line, as free.c prints them.
TEST(free, free_fractional_seconds_repeat_with_blank_separator) {
  for (const auto* interval : {L"0.2", L"0,2"}) {
    auto r = run_free({L"-s", interval, L"-c", L"2"});
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stderr_text.empty());
    EXPECT_EQ(count_of(r.stdout_text, "Mem:"), 2u);
    EXPECT_EQ(count_of(r.stdout_text, "\n\n"), 1u);
    EXPECT_TRUE(r.stdout_text.find("\n\n               total") !=
                std::string::npos);
    EXPECT_FALSE(r.stdout_text.ends_with("\n\n"));
  }
}

// -L leaves its line open in free.c, so the repeat separator only closes
// it: one line per display, no blank lines.
TEST(free, free_line_mode_repeat_has_no_blank_lines) {
  auto r = run_free({L"-L", L"-s", L"0.1", L"-c", L"2"});
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(count_of(r.stdout_text, "SwapUse"), 2u);
  EXPECT_EQ(count_of(r.stdout_text, "\n"), 2u);
  EXPECT_EQ(count_of(r.stdout_text, "\n\n"), 0u);
}

// #1917: -c goes through strtol_or_err and the `< 1` check.
TEST(free, free_count_validation_matches_procps) {
  const std::pair<const wchar_t*, std::string> cases[] = {
      {L"0",
       "free: failed to parse count argument: '0': Numerical result "
       "out of range\n"},
      {L"-1",
       "free: failed to parse count argument: '-1': Numerical result "
       "out of range\n"},
      {L"3000000000",
       "free: failed to parse count argument: '3000000000': "
       "Numerical result out of range\n"},
      {L"99999999999999999999",
       "free: failed to parse count argument: '99999999999999999999': "
       "Numerical result out of range\n"},
      {L"abc", "free: failed to parse count argument: 'abc'\n"},
      {L"1.5", "free: failed to parse count argument: '1.5'\n"},
      {L"2 ", "free: failed to parse count argument: '2 '\n"},
      {L"", "free: failed to parse count argument: ''\n"},
  };
  for (const auto& [value, expected] : cases) {
    auto r = run_free({L"-c", value});
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_EQ(r.stderr_text, expected);
  }
  // strtol skips leading white space; a value that narrows to a positive
  // int (free.c stores it in an int) still counts, once here.
  auto padded = run_free({L"-c", L" 1"});
  EXPECT_EQ(padded.exit_code, 0);
  EXPECT_EQ(count_of(padded.stdout_text, "Mem:"), 1u);
  auto narrowed = run_free({L"-c", L"4294967297"});
  EXPECT_EQ(narrowed.exit_code, 0);
  EXPECT_EQ(count_of(narrowed.stdout_text, "Mem:"), 1u);
}

TEST(free, free_seconds_parse_errors_match_procps) {
  const std::pair<const wchar_t*, std::string> cases[] = {
      {L"abc", "free: seconds argument failed: 'abc': Invalid argument\n"},
      {L"1e3", "free: seconds argument failed: '1e3': Invalid argument\n"},
      {L"1.5x", "free: seconds argument failed: '1.5x'\n"},
      {L"", "free: seconds argument failed: ''\n"},
  };
  for (const auto& [value, expected] : cases) {
    auto r = run_free({L"-s", value});
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_EQ(r.stderr_text, expected);
  }
}

// free.c validates options as getopt_long returns them: the first
// offender in argv order decides the diagnostic.
TEST(free, free_option_errors_follow_argv_order) {
  auto interval_first = run_free({L"-s", L"0", L"-b", L"-b"});
  EXPECT_EQ(interval_first.exit_code, 1);
  EXPECT_EQ(interval_first.stderr_text,
            "free: seconds argument `0' is not positive number\n");

  auto units_first = run_free({L"-b", L"-b", L"-s", L"0"});
  EXPECT_EQ(units_first.exit_code, 1);
  EXPECT_EQ(units_first.stderr_text,
            "free: Multiple unit options don't make sense.\n");
}
