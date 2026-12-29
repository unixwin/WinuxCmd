/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

// #1971: exercise the packaged dispatcher and stdin database, not just fnmatch.
// GNU coreutils 9.4 treats the quoted star and question mark as literal bytes.
TEST(dircolors, escaped_terminal_patterns_at_product_entry) {
  const auto check = [](const wchar_t* term, const wchar_t* colorterm,
                        const char* database, const char* expected) {
    Pipeline p;
    p.set_env(L"TERM", term);
    p.set_env(L"COLORTERM", colorterm);
    p.set_stdin(database);
    p.add(L"winuxcmd.exe", {L"dircolors", L"-b", L"-"});
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, expected);
    EXPECT_TRUE(r.stderr_text.empty());
  };

  constexpr auto selected = "LS_COLORS='di=01;33:';\nexport LS_COLORS\n";
  constexpr auto skipped = "LS_COLORS='';\nexport LS_COLORS\n";
  constexpr auto term_db = "TERM xterm\\*\nDIR 01;33\n";
  constexpr auto color_db = "COLORTERM *\\?x\nDIR 01;33\n";
  check(L"xterm*", L"unused", term_db, selected);
  check(L"xterms", L"unused", term_db, skipped);
  check(L"unused", L"ab?x", color_db, selected);
  check(L"unused", L"abax", color_db, skipped);
}

TEST(dircolors, dircolors_default_bourne) {
  Pipeline p;
  p.set_env(L"SHELL", L"/bin/sh");
  p.add(L"dircolors.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Should output Bourne shell code with LS_COLORS
  EXPECT_TRUE(r.stdout_text.find("LS_COLORS") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("export LS_COLORS") != std::string::npos);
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

// ---------------------------------------------------------------------------
// GNU 9.4 reports a database operand that cannot be read, instead of parsing
// nothing and exiting 0. Probed under WSL:
//   `dircolors adir`   -> "dircolors: adir: read error: Is a directory", rc 1
//   `dircolors nosuch` -> "dircolors: nosuch: No such file or directory", rc 1
// A directory opens fine on Linux and dies at the first read; Windows refuses
// the open, so the port has to translate that failure into the read-error
// line, which is the shape the rust2 port dropped on the floor (#1970).
// ---------------------------------------------------------------------------
TEST(dircolors, dircolors_directory_operand_is_a_read_error) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "adir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"SHELL", L"/bin/sh");
  p.add(L"dircolors.exe", {L"-b", L"adir"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "dircolors: adir: read error: Is a directory\n");
}

TEST(dircolors, dircolors_missing_operand_is_an_open_error) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"SHELL", L"/bin/sh");
  p.add(L"dircolors.exe", {L"-b", L"nosuch"});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "dircolors: nosuch: No such file or directory\n");
}
