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

// #1430: `size` must reach the device (it used to be a silent no-op).
TEST(stty, stty_size_requires_terminal) {
  Pipeline p;
  p.add(L"stty.exe", {L"size"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
}

// #1985: GNU 9.4 stty.c handles `size` and `speed` inside apply_settings
// like any other setting (they print when reached, in argv order); only
// -a/-g are output styles. The WSL oracle answers `stty size sane` and
// `stty speed sane` off a terminal with the device error, not "modes may
// not be set".
TEST(stty, stty_size_combines_with_settings) {
  Pipeline p;
  p.add(L"stty.exe", {L"size", L"sane"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
}

TEST(stty, stty_size_with_all_is_a_setting_under_an_output_style) {
  Pipeline p;
  p.add(L"stty.exe", {L"-a", L"size"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("modes may not be set"), std::string::npos);
}

TEST(stty, stty_speed_combines_with_settings) {
  Pipeline p;
  p.add(L"stty.exe", {L"speed", L"sane"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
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

// #1985: GNU's checking pass skips the rows/cols operand; it is parsed
// (invalid integer argument) only once the device is open, so off a
// terminal the device error wins (WSL 9.4 oracle).
TEST(stty, stty_rows_operand_is_parsed_after_the_device_opens) {
  Pipeline p;
  p.add(L"stty.exe", {L"rows", L"abc"});
  auto r = p.run();

  expect_inappropriate_ioctl(r);
}

// #1985: the command owns --help/--version (GNU texts, not the
// registration metadata) and the whole argv.
TEST(stty, stty_help_and_version_are_gnu_texts) {
  {
    Pipeline p;
    p.add(L"stty.exe", {L"--help"});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text.rfind(
                  "Usage: stty [-F DEVICE | --file=DEVICE] [SETTING]...", 0),
              0u);
  }
  {
    Pipeline p;
    p.add(L"stty.exe", {L"--version"});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text.rfind("stty (GNU coreutils) 9.4", 0), 0u);
  }
}

TEST(stty, stty_unknown_long_option_is_an_invalid_setting) {
  Pipeline p;
  p.add(L"stty.exe", {L"--bogus"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find("invalid argument '--bogus'"),
            std::string::npos);
}

TEST(stty, stty_file_directory_is_not_a_tty) {
  Pipeline p;
  p.add(L"stty.exe", {L"-F", L"."});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find(".: Inappropriate ioctl for device"),
            std::string::npos);
}
