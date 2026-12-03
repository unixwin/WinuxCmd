#include "framework/winuxtest.h"

// [util-linux] Enhanced mode is selected by -o/--options (or any first
// argument starting with '-'); normalized output is a leading-space-joined
// token list: bare option tokens, shell-quoted option arguments and
// operands, and a bare "--" separator before the permuted operands.
// An optstring-first invocation ("getopt ab:c ...") selects the old-style
// compatibility mode with unquoted output.

TEST(getopt, getopt_parses_short_options_after_double_dash) {
  Pipeline p;
  p.add(L"getopt.exe",
        {L"-o", L"ab:c", L"--", L"-a", L"-b", L"value", L"file"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " -a -b 'value' -- 'file'\n");
}

TEST(getopt, getopt_supports_attached_required_argument) {
  Pipeline p;
  p.add(L"getopt.exe", {L"-o", L"ab:c", L"--", L"-abvalue", L"file"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " -a -b 'value' -- 'file'\n");
}

TEST(getopt, getopt_reports_unknown_option) {
  Pipeline p;
  p.add(L"getopt.exe", {L"-o", L"ab:", L"--", L"-z"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "invalid option");
}

TEST(getopt, getopt_unquoted_mode_outputs_plain_tokens) {
  Pipeline p;
  p.add(L"getopt.exe", {L"-u", L"-o", L"ab:", L"--", L"-b", L"value"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " -b value --\n");
}

TEST(getopt, getopt_compatibility_mode_outputs_unquoted) {
  Pipeline p;
  // [util-linux] a first parameter not starting with '-' is the optstring
  // and selects unquoted compatible-mode output.
  p.add(L"getopt.exe", {L"ab:c", L"-a", L"-b", L"value", L"file"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, " -a -b value -- file\n");
}

TEST(getopt, getopt_test_option_exits_four) {
  Pipeline p;
  p.add(L"getopt.exe", {L"-T"});

  auto r = p.run();

  // [util-linux] -T tests whether this is the enhanced getopt: exit 4.
  EXPECT_EQ(r.exit_code, 4);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

// [util-linux] getopt.c acts on its own options as getopt_long returns
// them, so -T or an unknown -s value before --help/--version is the first
// terminating event and the dispatcher's interception stands down (#1956;
// probed util-linux 2.39.3: rc 4 / 4 / 2).
TEST(getopt, getopt_test_before_help_exits_four) {
  Pipeline p;
  p.add(L"getopt.exe", {L"-T", L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 4);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text, "");
}

TEST(getopt, getopt_test_before_version_exits_four) {
  Pipeline p;
  p.add(L"getopt.exe", {L"--test", L"-V"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 4);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

TEST(getopt, getopt_unknown_shell_before_help_exits_two) {
  Pipeline p;
  p.add(L"getopt.exe", {L"-s", L"bogus", L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "getopt: unknown shell after -s or --shell argument\n"
                 "Try 'getopt --help' for more information.\n");
}

TEST(getopt, getopt_help_before_test_still_prints_help) {
  Pipeline p;
  // A value is not an option: -o T keeps --help the first event.
  p.add(L"getopt.exe", {L"-o", L"T", L"--help", L"-T"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "getopt <optstring> <parameters>");
}

// [glibc] process_long_option: "=value" on a long option without an
// argument is "doesn't allow an argument"; the option is not printed and
// getopt exits 1 (#1956).
TEST(getopt, getopt_rejects_value_on_no_argument_long_option) {
  Pipeline p;
  p.add(L"getopt.exe",
        {L"-o", L"a", L"-l", L"alpha", L"--", L"--alpha=x", L"y"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, " -- 'y'\n");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "getopt: option '--alpha' doesn't allow an argument\n");
}
