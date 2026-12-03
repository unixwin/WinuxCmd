/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

// [GNU] With no syntax option the shell comes from $SHELL; a Bourne-family
// SHELL selects Bourne shell code.
TEST(dircolors, dircolors_default_bourne) {
  Pipeline p;
  p.set_env(L"SHELL", L"/bin/sh");
  p.set_env(L"TERM", L"xterm");
  p.add(L"dircolors.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should output Bourne shell code with LS_COLORS
  EXPECT_TRUE(r.stdout_text.rfind("LS_COLORS='", 0) == 0);
  EXPECT_TRUE(r.stdout_text.find("export LS_COLORS") != std::string::npos);
}

// [GNU] #1971: coreutils never falls back to Bourne shell; an unset or empty
// SHELL without -b/-c is a hard error.
TEST(dircolors, dircolors_without_shell_or_syntax_option_fails) {
  Pipeline p;
  p.set_env(L"SHELL", L"");
  p.set_env(L"TERM", L"xterm");
  p.add(L"dircolors.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "dircolors: no SHELL environment variable, and no shell type "
                 "option given\n");
}

TEST(dircolors, dircolors_csh) {
  Pipeline p;
  p.add(L"dircolors.exe", {L"-c"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should output C shell code with setenv
  EXPECT_TRUE(r.stdout_text.find("setenv LS_COLORS") != std::string::npos);
}

TEST(dircolors, dircolors_print_database) {
  Pipeline p;
  p.add(L"dircolors.exe", {L"-p"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should output the default color database
  EXPECT_TRUE(r.stdout_text.find("Configuration file for dircolors") !=
              std::string::npos);
  // [GNU] -p prints the built-in database with long-form keywords.
  EXPECT_TRUE(r.stdout_text.find("DIR 01;34") != std::string::npos);
  // [GNU] #1971: the coreutils 9.4 database (no 9.11-only TERM vt220).
  EXPECT_TRUE(r.stdout_text.find("TERM vt100\nTERM xterm*\n") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("TERM vt220") == std::string::npos);
}

// [GNU] #1971: --help and --version are the coreutils 9.4 texts on the
// product path too, not the branded metadata block.
TEST(dircolors, dircolors_help_and_version_are_gnu) {
  Pipeline help;
  help.add(L"dircolors.exe", {L"--help"});
  auto h = help.run();
  EXPECT_EQ(h.exit_code, 0);
  EXPECT_TRUE(h.stdout_text.find("  -b, --sh, --bourne-shell    output Bourne "
                                 "shell code to set LS_COLORS\n") !=
              std::string::npos);
  EXPECT_TRUE(h.stdout_text.find("For details on the format of these files, "
                                 "run 'dircolors --print-database'.\n") !=
              std::string::npos);
  EXPECT_TRUE(h.stdout_text.find("info '(coreutils) dircolors invocation'") !=
              std::string::npos);

  Pipeline version;
  version.add(L"dircolors.exe", {L"--version"});
  auto v = version.run();
  EXPECT_EQ(v.exit_code, 0);
  EXPECT_TRUE(v.stdout_text.rfind("dircolors (GNU coreutils) 9.4\n", 0) == 0);
  EXPECT_TRUE(v.stdout_text.find("Written by H. Peter Anvin.\n") !=
              std::string::npos);
}

TEST(dircolors, dircolors_print_ls_colors) {
  Pipeline p;
  p.set_env(L"TERM", L"xterm");
  p.add(L"dircolors.exe", {L"--print-ls-colors"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("\x1b[01;34mdi\t01;34\x1b[0m\n") !=
              std::string::npos);
}

TEST(dircolors, print_ls_colors_uses_display_format_for_custom_database) {
  Pipeline p;
  p.set_env(L"TERM", L"xterm");
  p.set_stdin("TERM xterm\nDIR 01;34\n");
  p.add(L"dircolors.exe", {L"--print-ls-colors", L"-"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "\x1b[01;34mdi\t01;34\x1b[0m\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

// ---------------------------------------------------------------------------
// Issue #1522: a database FILE whose name is not ASCII (U+00FF) must
// open through the wide path operand; the narrow std::ifstream ctor
// decoded the UTF-8 spelling through the ANSI code page and the open
// failed. The stream stays in text mode (CRLF semantics preserved --
// parse_db_line treats '\r' as whitespace either way), so a CRLF
// database parses exactly like the LF spelling.
// ---------------------------------------------------------------------------
TEST(dircolors, dircolors_opens_non_ascii_filename_issue1522) {
  TempDir tmp;
  const std::wstring name = L"\xFF.txt";
  {
    std::ofstream out(tmp.path / name, std::ios::binary);
    out << "DIR 01;34\r\nFILE 00\r\n";
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"TERM", L"xterm");
  p.add(L"dircolors.exe", {L"-b", name});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("LS_COLORS='di=01;34:fi=00:") !=
              std::string::npos);
}

// [GNU] #1971: a directory operand opens on Linux and fails at the first
// read, which GNU reports instead of staying silent.
TEST(dircolors, dircolors_directory_operand_is_a_read_error) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "adir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dircolors.exe", {L"-b", L"adir"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "dircolors: adir: read error: Is a directory\n");
}
