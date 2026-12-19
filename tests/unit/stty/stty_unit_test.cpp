/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

namespace {

void expect_inappropriate_ioctl(const CommandResult& r) {
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_NE(r.stderr_text.find("Inappropriate ioctl for device"),
            std::string::npos);
}

}  // namespace

TEST(stty, stty_no_args_requires_terminal) {
  Pipeline p;
  p.add(L"stty.exe", {});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
  EXPECT_NE(r.stderr_text.find("standard input"), std::string::npos);
}

TEST(stty, stty_dash_a_requires_terminal) {
  Pipeline p;
  p.add(L"stty.exe", {L"-a"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
}

TEST(stty, stty_g_requires_terminal) {
  Pipeline p;
  p.add(L"stty.exe", {L"-g"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
}

TEST(stty, stty_known_settings_validate_then_require_terminal) {
  for (const auto* arg :
       {L"sane", L"raw", L"cooked", L"echo", L"-echo", L"cbreak"}) {
    Pipeline p;
    p.add(L"stty.exe", {arg});
    auto r = p.run();

    expect_inappropriate_ioctl(r);
  }
}

TEST(stty, stty_invalid_setting_reports_try_help) {
  Pipeline p;
  p.add(L"stty.exe", {L"invalidxyz"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("invalid argument"), std::string::npos);
  EXPECT_NE(r.stderr_text.find("invalidxyz"), std::string::npos);
  EXPECT_NE(r.stderr_text.find("stty --help"), std::string::npos);
}

TEST(stty, stty_value_setting_missing_argument) {
  Pipeline p;
  p.add(L"stty.exe", {L"rows"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("missing argument to"), std::string::npos);
  EXPECT_NE(r.stderr_text.find("rows"), std::string::npos);
  EXPECT_NE(r.stderr_text.find("stty --help"), std::string::npos);
}

TEST(stty, stty_missing_file_device) {
  Pipeline p;
  p.add(L"stty.exe", {L"-F", L"missing-device"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("missing-device: No such file or directory"),
            std::string::npos);
}

TEST(stty, stty_output_styles_are_mutually_exclusive) {
  Pipeline p;
  p.add(L"stty.exe", {L"-a", L"-g"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("mutually exclusive"), std::string::npos);
}

TEST(stty, stty_output_style_rejects_settings) {
  Pipeline p;
  p.add(L"stty.exe", {L"-a", L"sane"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("modes may not be set"), std::string::npos);
}

// #1430: `size` is a GNU output-style request, not an apply-mode setting.
// It used to be accepted as a no-op setting, printing nothing and
// returning 0 on a real console.
TEST(stty, stty_size_requires_terminal) {
  Pipeline p;
  p.add(L"stty.exe", {L"size"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
}

TEST(stty, stty_size_is_an_output_style) {
  Pipeline p;
  p.add(L"stty.exe", {L"size", L"sane"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("modes may not be set"), std::string::npos);
}

TEST(stty, stty_size_and_all_are_mutually_exclusive) {
  Pipeline p;
  p.add(L"stty.exe", {L"-a", L"size"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("mutually exclusive"), std::string::npos);
}

// #1430: `speed` is the same query family as `size`.
TEST(stty, stty_speed_is_an_output_style) {
  Pipeline p;
  p.add(L"stty.exe", {L"speed", L"sane"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("modes may not be set"), std::string::npos);
}

// #1430: the rows/cols value forms are valid GNU settings; they must
// pass validation and reach the terminal check, not "invalid argument".
TEST(stty, stty_rows_cols_value_form_accepted) {
  Pipeline p;
  p.add(L"stty.exe", {L"rows", L"40", L"cols", L"120"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
  EXPECT_EQ(r.stderr_text.find("invalid argument"), std::string::npos);
}

TEST(stty, stty_rows_noninteger_value_rejected) {
  Pipeline p;
  p.add(L"stty.exe", {L"rows", L"abc"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("invalid argument"), std::string::npos);
  EXPECT_NE(r.stderr_text.find("abc"), std::string::npos);
}

// #1985 item 9 / #2202 review: GNU's getopt loop answers --help/--version
// wherever they stand in argv (coreutils 9.4, probed: `stty --version
// --bogus` and `stty --bogus --version` both print the version and exit 0).
// The verb owns the two options, so no other token may be judged first; the
// generic parser used to answer `stty --version --bogus` with "unrecognized
// option" and exit 1.
TEST(stty, stty_version_and_help_win_wherever_they_stand) {
  const auto run = [](std::vector<std::wstring> args) {
    Pipeline p;
    p.add(L"stty.exe", args);
    return p.run();
  };
  // rc 0 with the version block, for each of these argv shapes.
  for (auto args : std::vector<std::vector<std::wstring>>{
           {L"--version", L"--bogus"}, {L"--bogus", L"--version"},
           {L"--version", L"--debug"}, {L"--version", L"--file"},
           {L"--ver", L"--bogus"}, {L"-a", L"--version"}}) {
    auto r = run(args);
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_NE(r.stdout_text.find("stty (GNU coreutils) 9.4"),
              std::string::npos);
    EXPECT_TRUE(r.stderr_text.empty());
  }
  // rc 0 with the usage block.
  for (auto args : std::vector<std::vector<std::wstring>>{
           {L"--help", L"--bogus"}, {L"--bogus", L"--help"}}) {
    auto r = run(args);
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_NE(r.stdout_text.find("Usage: stty"), std::string::npos);
  }
  // A value option still takes the token after it, as getopt does: GNU
  // `stty --file --version` names --version as the device.
  auto r = run({L"--file", L"--version"});
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("--version: No such file or directory"),
            std::string::npos);
}
