// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include <algorithm>
#include <cstdio>
#include <ctime>
#include <iterator>
#include <numeric>
#include <regex>

#include "framework/winuxtest.h"

TEST(winuxcmd, winuxcmd_help_alias_shows_toplevel_help) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"help"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(
      r.stdout_text.find("WinuxCmd - Windows Compatible Linux Command Set") !=
      std::string::npos);
}

TEST(winuxcmd, winuxcmd_dash_h_is_not_help_alias) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"-h"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("winuxcmd: command not found: -h") !=
              std::string::npos);
}

TEST(winuxcmd, winuxcmd_help_command_topic_shows_command_help) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"help", L"sort"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("Usage: sort [OPTION]... [FILE]...") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("--compress-program") != std::string::npos);
}

// GNU-style footer: every help variant (top-level --help, the help <topic>
// alias, and each applet's --help through the shared formatter) ends with
// the unixwin portal link.
TEST(winuxcmd, help_outputs_end_with_unixwin_home_link) {
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"en");  // suppress the machine-dependent hint
    p.add(L"winuxcmd.exe", {L"--help"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.ends_with("Home: <https://unixwin.dev>\n"));
  }
  {
    Pipeline p;
    p.add(L"ls.exe", {L"--help"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_CONTAINS(r.stdout_text, "Home: <https://unixwin.dev>");
  }
  {
    Pipeline p;
    p.add(L"winuxcmd.exe", {L"help", L"sort"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_CONTAINS(r.stdout_text, "Home: <https://unixwin.dev>");
  }
}

TEST(winuxcmd, winuxcmd_help_works_for_positional_sentinel_options) {
  // Commands whose only OptionMeta is a positional sentinel (empty short and
  // long names, non-empty description) used to make print_help throw
  // std::out_of_range on opt.short_name.substr(1) and print nothing (#1065).
  for (const wchar_t* cmd : {L"printf", L"yes", L"tsort", L"sleep"}) {
    Pipeline p;
    p.add(cmd, {L"--help"});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_FALSE(r.stdout_text.empty());
    EXPECT_TRUE(r.stdout_text.find("Usage:") != std::string::npos);
  }
}

TEST(winuxcmd, winuxcmd_trailing_separator_on_file_fails_safely) {
  // #1052: a trailing separator requires a directory target. On a regular
  // file it must fail without opening/truncating the file (data loss).
  TempDir tmp;
  tmp.write("reg.txt", "CONTENT\n");
  tmp.write("src.txt", "SRC\n");

  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cat.exe", {L"reg.txt/"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_TRUE(r.stderr_text.find("Not a directory") != std::string::npos);
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.set_stdin("x\n");
    p.add(L"tee.exe", {L"reg.txt/"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_FALSE(r.stderr_text.empty());
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {L"src.txt", L"reg.txt/"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_FALSE(r.stderr_text.empty());
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"rm.exe", {L"reg.txt/"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
  }

  EXPECT_EQ(tmp.read("reg.txt"), "CONTENT\n");
}

TEST(winuxcmd, winuxcmd_trailing_separator_on_directory_still_works) {
  // #1052 must not break valid directory operands: cp into "dir/" copies
  // inside it, and "mkdir newdir/" still creates the directory.
  TempDir tmp;
  tmp.write("src.txt", "SRC\n");
  std::filesystem::create_directory(tmp.path / "realdir");

  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {L"src.txt", L"realdir/"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(tmp.read("realdir/src.txt"), "SRC\n");
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"mkdir.exe", {L"newdir/"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "newdir"));
  }
}

TEST(winuxcmd, winuxcmd_unknown_command_does_not_fallback_to_shell) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"definitely-not-a-winuxcmd-command"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(
      r.stderr_text.find(
          "winuxcmd: command not found: definitely-not-a-winuxcmd-command") !=
      std::string::npos);
}

// #1020: %z/%Z report the status-change time (NTFS ChangeTime), not the
// last-access time.
TEST(winuxcmd, stat_z_directive_reports_change_time) {
  TempDir tmp;
  tmp.write("f.txt", "x\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"stat.exe", {L"-c", L"%z|%Z", L"f.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  const std::string out = r.stdout_text;
  const auto sep = out.find('|');
  ASSERT_NE(sep, std::string::npos);
  // %z is a human-readable timestamp with nanoseconds and a numeric zone.
  EXPECT_TRUE(std::regex_match(
      out.substr(0, sep),
      std::regex("\\d{4}-\\d{2}-\\d{2} \\d{2}:\\d{2}:\\d{2}\\.\\d{9} "
                 "[+-]\\d{4}")));
  // %Z is the same instant as epoch seconds.
  EXPECT_TRUE(std::regex_match(out.substr(sep + 1), std::regex("-?\\d+\n?")));
}

// #1021: previously-unimplemented format directives must not echo
// literally; GNU meanings and fallbacks apply.
TEST(winuxcmd, stat_format_directives_implemented) {
  TempDir tmp;
  tmp.write("f.txt", "x\n");

  // %f: raw mode in hex — regular writable file is 0100644 = 0x81a4.
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", L"%f", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "81a4\n");
  }
  // %c: SELinux context string is '?' on Windows.
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", L"%c", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "?\n");
  }
  // %r/%t/%T: device type fields are 0 for regular files.
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", L"%r|%t|%T", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "0|0|0\n");
  }
  // Unknown directives print '?' like GNU.
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", L"%Q", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "?\n");
  }
  // %C: prints '?' but reports a failure like GNU on a non-SELinux system.
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", L"%C", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ(r.stdout_text, "?\n");
    EXPECT_TRUE(r.stderr_text.find("failed to get security context") !=
                std::string::npos);
  }
}

// #1022: human-readable timestamps carry nanosecond precision and a
// numeric timezone offset ("YYYY-MM-DD HH:MM:SS.NNNNNNNNN +ZZZZ").
TEST(winuxcmd, stat_timestamps_have_nanoseconds_and_zone) {
  TempDir tmp;
  tmp.write("f.txt", "x\n");

  for (const wchar_t* directive : {L"%x", L"%y", L"%z", L"%w"}) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", directive, L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(std::regex_match(
        r.stdout_text,
        std::regex("\\d{4}-\\d{2}-\\d{2} \\d{2}:\\d{2}:\\d{2}\\.\\d{9} "
                   "[+-]\\d{4}\n?")));
  }
}

// #1023: default listing and -t/--terse match the GNU field layout.
TEST(winuxcmd, stat_default_and_terse_layouts) {
  TempDir tmp;
  tmp.write("f.txt", "x\n");

  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    for (const char* field :
         {"  File: ", "  Size: ", "Blocks: ", " IO Block: ", "Device: ",
          "Inode: ", " Links: ", "Access: (0", "Uid: (", "Gid: (",
          "Access: ", "Modify: ", "Change: ", " Birth: ", "regular file"}) {
      EXPECT_TRUE(r.stdout_text.find(field) != std::string::npos);
    }
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-t", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    // GNU terse: %n %s %b %f %u %g %D %i %h %t %T %X %Y %Z %W %o
    std::istringstream iss(r.stdout_text);
    std::vector<std::string> fields{std::istream_iterator<std::string>(iss),
                                    std::istream_iterator<std::string>()};
    EXPECT_EQ(fields.size(), 16u);
    ASSERT_GE(fields.size(), 4u);
    EXPECT_EQ(fields[0], "f.txt");
    EXPECT_EQ(fields[3], "81a4");  // %f raw mode hex
    EXPECT_EQ(fields[9], "0");     // %t
    EXPECT_EQ(fields[10], "0");    // %T
  }
}

// #1069: --cached=WHEN accepts never/always/default as a caching-hint
// no-op; other values are a GNU-style usage error.
TEST(winuxcmd, stat_cached_when_is_accepted_noop) {
  TempDir tmp;
  tmp.write("f.txt", "x\n");

  for (const wchar_t* when : {L"never", L"always", L"default"}) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe",
          {std::wstring(L"--cached=") + when, L"-c", L"%s", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "2\n");
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"--cached=bogus", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stderr_text.find("invalid argument 'bogus' for '--cached'") !=
                std::string::npos);
    EXPECT_TRUE(r.stderr_text.find("- 'always'") != std::string::npos);
  }
}

// #1024: the Windows well-known "None" group is unresolvable for GNU
// purposes — never printed as a literal name.
TEST(winuxcmd, stat_and_id_do_not_print_none_group) {
  TempDir tmp;
  tmp.write("f.txt", "x\n");

  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"stat.exe", {L"-c", L"%G", L"f.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_NE(r.stdout_text, "None\n");
  }
  {
    Pipeline p;
    p.add(L"id.exe", {});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("(None)") == std::string::npos);
  }
}

TEST(winuxcmd, pr_header_uses_file_modification_time) {
  // #1046: GNU pr uses the file's last-modified time in the page header, not
  // the current time (current time is only for standard input).
  TempDir tmp;
  tmp.write("two.txt", "alpha\nbeta\n");
  const auto old_mtime = std::filesystem::file_time_type::clock::now() -
                         std::chrono::hours(24 * 365 * 5);
  std::filesystem::last_write_time(tmp.path / "two.txt", old_mtime);

  // Expected local-time prefix of the header timestamp (%Y-%m).
  const std::time_t t =
      std::time(nullptr) - static_cast<std::time_t>(24 * 365 * 5) * 3600;
  std::tm tmv{};
  localtime_s(&tmv, &t);
  char expected_prefix[8];
  snprintf(expected_prefix, sizeof(expected_prefix), "%04d-%02d",
           tmv.tm_year + 1900, tmv.tm_mon + 1);
  char today_prefix[8];
  std::tm now_tm{};
  const std::time_t now_t = std::time(nullptr);
  localtime_s(&now_tm, &now_t);
  snprintf(today_prefix, sizeof(today_prefix), "%04d-%02d-%02d",
           now_tm.tm_year + 1900, now_tm.tm_mon + 1, now_tm.tm_mday);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"pr.exe", {L"two.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find(expected_prefix) != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find(today_prefix) == std::string::npos);
}

TEST(winuxcmd, pr_number_lines_uses_gnu_field_format) {
  // #1047: -n right-justifies the line number in a DIGITS-wide field
  // (default 5) followed by the SEP character (default TAB).
  TempDir tmp;
  tmp.write("two.txt", "alpha\nbeta\n");
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"pr.exe", {L"-n", L"two.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("    1\talpha\n") != std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("    2\tbeta\n") != std::string::npos);
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"pr.exe", {L"-n,3", L"two.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("  1,alpha\n") != std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("  2,beta\n") != std::string::npos);
  }
}

TEST(winuxcmd, pr_short_page_length_disables_pagination) {
  // #1048: when -l leaves no room for a body (page length <= 10) GNU drops
  // the header block, footer margin and inter-page padding; +PAGE still
  // counts pages of page_length lines.
  TempDir tmp;
  tmp.write("two.txt", "alpha\nbeta\n");
  tmp.write("f15.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n");
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"pr.exe", {L"-l", L"10", L"two.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "alpha\nbeta\n");
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"pr.exe", {L"-l", L"10", L"f15.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text,
              "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n");
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"pr.exe", {L"+2", L"-l", L"10", L"f15.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text, "11\n12\n13\n14\n15\n");
  }
  {
    // -l 12 still paginates: 5-line header + 2-line body + 5-line trailer.
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"pr.exe", {L"-l", L"12", L"two.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("Page 1") != std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("alpha\nbeta\n") != std::string::npos);
    EXPECT_EQ(std::count(r.stdout_text.begin(), r.stdout_text.end(), '\n'), 12);
  }
}

TEST(winuxcmd, fmt_goal_width_steers_line_breaking) {
  // #1049: -g sets the goal width; lines aim at the goal rather than
  // greedily filling to -w.
  TempDir tmp;
  tmp.write("para.txt",
            "The quick brown fox jumps over the lazy dog and keeps running "
            "far beyond the hills.\n");
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"fmt.exe", {L"-w", L"20", L"-g", L"10", L"para.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text,
              "The quick\nbrown fox jumps\nover the lazy\ndog and keeps\n"
              "running far\nbeyond the hills.\n");
  }
  {
    // A goal wider than the maximum width is rejected like GNU.
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"fmt.exe", {L"-g", L"100", L"para.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stderr_text.find("invalid width") != std::string::npos);
  }
}

TEST(winuxcmd, fmt_obsolete_width_form_first_argument_only) {
  // #1080: GNU accepts the obsolete "-WIDTH" form as "-w WIDTH" only when it
  // is the first argument; elsewhere it is an error.
  TempDir tmp;
  tmp.write("words.txt",
            "aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp qq rr ss tt uu "
            "vv ww xx yy zz\n");
  CommandResult via_obsolete;
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"fmt.exe", {L"-60", L"words.txt"});
    via_obsolete = p.run();
    EXPECT_EQ(via_obsolete.exit_code, 0);
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"fmt.exe", {L"-w", L"60", L"words.txt"});
    auto via_w = p.run();
    EXPECT_EQ(via_obsolete.stdout_text, via_w.stdout_text);
  }
  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"fmt.exe", {L"-s", L"-60", L"words.txt"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.empty());
  }
}

// #1150: WPM installs i18n catalogs at the WinuxCmd root
// (<root>/.wpm/i18n) while the exe lives in <root>/usr/bin; the runtime
// must still find the catalog by walking up one level from the exe dir.
TEST(winuxcmd, i18n_catalog_found_at_wpm_install_root) {
  TempDir root;
  const auto exe_src = ProjectPaths::exe(L"winuxcmd.exe");
  ASSERT_TRUE(std::filesystem::exists(exe_src));

  // Install layout: <root>/usr/bin/winuxcmd.exe.
  root.mkdir("usr/bin");
  std::filesystem::copy_file(exe_src,
                             root.path / "usr" / "bin" / "winuxcmd.exe",
                             std::filesystem::copy_options::overwrite_existing);

  // WPM install location: <root>/.wpm/i18n/zh-CN/catalog.json.
  root.write(".wpm/i18n/zh-CN/catalog.json",
             R"({"messages": {"common.usage": "USAGE-I18N-PROBE:"}})");

  Pipeline p;
  p.set_env(L"WINUX_LANG", L"zh-CN");
  p.add((root.path / "usr" / "bin" / "winuxcmd.exe").wstring(),
        {L"ls", L"--help"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("USAGE-I18N-PROBE:") != std::string::npos);
}

// FNV-1a digest of a translated literal, i.e. exactly the key derivation
// scripts/i18n_batch.py and utils/i18n.cppm's legacy_key share.
namespace {
std::string legacy_probe_key(const std::string& text) {
  unsigned long long hash = 14695981039346656037ull;
  for (const char ch : text) {
    hash ^= static_cast<unsigned char>(ch);
    hash *= 1099511628211ull;
  }
  char buf[32];
  std::snprintf(buf, sizeof(buf), "%016llx", hash);
  return std::string("legacy.") + buf;
}
}  // namespace

// The legacy-translation length gate (perf): catalog keys are digests of
// short source literals, so bulk output (a cat chunk) can never be a key
// and must pass through verbatim even when the catalog carries the digest
// of that very text as a key, while short output under the gate still
// translates.
TEST(winuxcmd, i18n_legacy_length_gate_bulk_output_stays_verbatim) {
  TempDir root;
  const auto exe_src = ProjectPaths::exe(L"winuxcmd.exe");
  ASSERT_TRUE(std::filesystem::exists(exe_src));

  root.mkdir("usr/bin");
  std::filesystem::copy_file(exe_src,
                             root.path / "usr" / "bin" / "winuxcmd.exe",
                             std::filesystem::copy_options::overwrite_existing);

  // 300 bytes: over the 256-byte key gate, far under cat's 64 KiB chunk
  // size, so cat reaches safePrint as a single oversized call.
  const std::string bulk(300, 'A');
  // The probe text comes from the binary itself rather than a literal: the
  // legacy catalog is only consulted on the C++ path, and `clear` moved to
  // rust2 (whose bridge drains raw bytes), so this drives a command that is
  // still C++ and derives the digest key from whatever it actually prints.
  // A hardcoded literal here would turn a version bump into a red gate.
  Pipeline probe;
  probe.add((root.path / "usr" / "bin" / "winuxcmd.exe").wstring(),
            {L"wpm", L"--version"});
  auto probe_run = probe.run();
  ASSERT_EQ(probe_run.exit_code, 0);
  std::string short_output = probe_run.stdout_text;
  while (!short_output.empty() &&
         (short_output.back() == '\n' || short_output.back() == '\r')) {
    short_output.pop_back();
  }
  ASSERT_FALSE(short_output.empty());
  ASSERT_TRUE(short_output.size() < 256u);
  const std::string catalog =
      "{\"messages\": {\"" + legacy_probe_key(short_output) +
      "\": \"ONE-TRANSLATED\", \"" + legacy_probe_key(bulk) +
      "\": \"BULK-TRANSLATED\"}}";
  root.write(".wpm/i18n/zh-CN/catalog.json", catalog);
  root.write("bulk.txt", bulk);

  // Short output under the gate still translates: `wpm --version` is still on
  // the C++ path, so its fixed banner line goes through safePrintLn ->
  // translate_legacy and the digest key from the probe run matches. `clear`
  // cannot serve here any more: it moved to rust2 (the split-engine wire),
  // and the rust bridge drains raw bytes without consulting the legacy
  // catalog, so its `-V` line is emitted verbatim no matter what the catalog
  // carries.
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"zh-CN");
    p.set_cwd(root.wpath());
    p.add((root.path / "usr" / "bin" / "winuxcmd.exe").wstring(),
          {L"wpm", L"--version"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, "ONE-TRANSLATED\n");
  }

  // Bulk output over the gate never translates, catalog key present or not.
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"zh-CN");
    p.set_cwd(root.wpath());
    p.add((root.path / "usr" / "bin" / "winuxcmd.exe").wstring(),
          {L"cat", L"bulk.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, bulk);
    EXPECT_TRUE(r.stdout_text.find("BULK-TRANSLATED") == std::string::npos);
  }
}

// ---- bare `winuxcmd` output redesign (#1155) ----

namespace {

// Extract the "  name          description" summary lines used by both the
// grouped bare output and --list-all. A summary line reserves columns 2..13
// for the padded command name and column 14 for the separator space; guide
// lines ("  winuxcmd <command> --help ...") embed spaces inside the first
// 12 columns and are therefore rejected.
std::vector<std::pair<std::string, std::string>> parse_command_summaries(
    const std::string& text) {
  std::vector<std::pair<std::string, std::string>> entries;
  std::istringstream iss(text);
  std::string line;
  while (std::getline(iss, line)) {
    if (line.size() < 15 || line.substr(0, 2) != "  " || line[14] != ' ' ||
        line.substr(15).starts_with(' ')) {
      continue;
    }
    std::string name = line.substr(2, 12);
    const auto last = name.find_last_not_of(' ');
    if (last == std::string::npos) continue;  // wrapped description line
    name.resize(last + 1);
    if (name.find_first_of(' ') != std::string::npos) continue;  // guide line
    entries.emplace_back(name, line.substr(15));
  }
  return entries;
}

std::vector<std::string> command_names(
    const std::vector<std::pair<std::string, std::string>>& entries) {
  std::vector<std::string> names;
  names.reserve(entries.size());
  for (const auto& [name, desc] : entries) names.push_back(name);
  return names;
}

}  // namespace

TEST(winuxcmd, bare_help_groups_commands_into_coreutils_style_sections) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"en");  // suppress the machine-dependent hint
  p.add(L"winuxcmd.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  for (const char* section :
       {"File operations:", "Text processing:", "Compare & patch:",
        "Numeric operations:", "Search tools:", "Checksums & encoding:",
        "Shell utilities:", "System & process:", "Terminal & documentation:"}) {
    EXPECT_TRUE(r.stdout_text.find(section) != std::string::npos);
  }
  // No command may fall through to the catch-all section; if this fails a
  // newly added command needs a category in src/Main/main.cpp.
  EXPECT_TRUE(r.stdout_text.find("Other utilities:") == std::string::npos);
  // Discovery guide lines from the issue.
  EXPECT_TRUE(r.stdout_text.find("winuxcmd <command> --help") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("winuxcmd help <command>") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("winuxcmd --list-all") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("wpm search <capability>") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("winuxcmd update") != std::string::npos);
}

TEST(winuxcmd, bare_help_sections_are_alphabetically_sorted) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"en");
  p.add(L"winuxcmd.exe", {});
  auto r = p.run();

  ASSERT_EQ(r.exit_code, 1);
  // Walk the output line by line: every section header starts a new group;
  // summary lines inside a group must be in ascending name order.
  std::istringstream iss(r.stdout_text);
  std::string line;
  std::string previous;
  std::string current_section;
  while (std::getline(iss, line)) {
    if (!line.empty() && line.back() == ':' && line.substr(0, 2) != "  ") {
      current_section = line;
      previous.clear();
      continue;
    }
    if (line.size() < 15 || line.substr(0, 2) != "  " || line[14] != ' ' ||
        line.substr(15).starts_with(' ')) {
      continue;
    }
    std::string name = line.substr(2, 12);
    const auto last = name.find_last_not_of(' ');
    if (last == std::string::npos) continue;
    name.resize(last + 1);
    if (name.find_first_of(' ') != std::string::npos) continue;
    EXPECT_TRUE(previous.empty() || previous < name);
    previous = name;
  }
  EXPECT_FALSE(current_section.empty());
}

TEST(winuxcmd, bare_help_lists_exactly_the_commands_of_list_all) {
  std::vector<std::string> bare_names;
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"en");
    p.add(L"winuxcmd.exe", {});
    auto r = p.run();
    ASSERT_EQ(r.exit_code, 1);
    bare_names = command_names(parse_command_summaries(r.stdout_text));
  }
  std::vector<std::string> flat_names;
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"en");
    p.add(L"winuxcmd.exe", {L"--list-all"});
    auto r = p.run();
    ASSERT_EQ(r.exit_code, 0);
    flat_names = command_names(parse_command_summaries(r.stdout_text));
  }

  ASSERT_GE(flat_names.size(), 150u);
  // Same command set, no duplicates in either rendering.
  std::sort(bare_names.begin(), bare_names.end());
  std::sort(flat_names.begin(), flat_names.end());
  EXPECT_EQ(bare_names.size(), flat_names.size());
  const std::string bare_joined =
      std::accumulate(bare_names.begin(), bare_names.end(), std::string{},
                      [](const std::string& acc, const std::string& name) {
                        return acc.empty() ? name : acc + "\n" + name;
                      });
  const std::string flat_joined =
      std::accumulate(flat_names.begin(), flat_names.end(), std::string{},
                      [](const std::string& acc, const std::string& name) {
                        return acc.empty() ? name : acc + "\n" + name;
                      });
  EXPECT_EQ(bare_joined, flat_joined);
}

TEST(winuxcmd, list_all_prints_flat_alphabetical_listing) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"en");
  p.add(L"winuxcmd.exe", {L"--list-all"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Flat mode carries no section headers and no guide prose.
  EXPECT_TRUE(r.stdout_text.find("File operations:") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Help and discovery:") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Tip:") == std::string::npos);

  const auto names = command_names(parse_command_summaries(r.stdout_text));
  ASSERT_GE(names.size(), 150u);
  EXPECT_TRUE(std::is_sorted(names.begin(), names.end()));
  EXPECT_TRUE(std::adjacent_find(names.begin(), names.end()) == names.end());
}

// #1155: a non-English locale whose WPM i18n catalog is not installed gets
// one hint line pointing at the WPM package and WINUX_LANG.
TEST(winuxcmd, locale_hint_suggests_install_when_catalog_missing) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"zh-CN");
  p.add(L"winuxcmd.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("wpm install winuxcmd-i18n-zh-cn") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("WINUX_LANG=zh-CN") != std::string::npos);
}

// The same detection works through the POSIX locale environment, including
// MSYS-style underscore and codeset spellings (zh_CN.UTF-8).
TEST(winuxcmd, locale_hint_resolves_through_lang_environment) {
  Pipeline p;
  // Neutralize the higher-precedence variables so LANG drives detection.
  p.set_env(L"WINUX_LANG", L"");
  p.set_env(L"LC_ALL", L"");
  p.set_env(L"LC_MESSAGES", L"");
  p.set_env(L"LANG", L"zh_CN.UTF-8");
  p.add(L"winuxcmd.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("wpm install winuxcmd-i18n-zh-cn") !=
              std::string::npos);
}

TEST(winuxcmd, locale_hint_absent_for_english_locale) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"en");
  p.add(L"winuxcmd.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.find("wpm install winuxcmd-i18n-zh-cn") ==
              std::string::npos);
}

// Installed catalog (at the WPM root, WINUX_LANG unset so only the
// install-state probe can silence the hint) means no nudge.
TEST(winuxcmd, locale_hint_absent_when_catalog_installed) {
  TempDir root;
  const auto exe_src = ProjectPaths::exe(L"winuxcmd.exe");
  ASSERT_TRUE(std::filesystem::exists(exe_src));
  root.mkdir("usr/bin");
  std::filesystem::copy_file(exe_src,
                             root.path / "usr" / "bin" / "winuxcmd.exe",
                             std::filesystem::copy_options::overwrite_existing);
  root.write(".wpm/i18n/zh-CN/catalog.json",
             R"({"messages": {"main.subtitle": "SUBTITLE-PROBE"}})");

  // Scenario 1: WINUX_LANG unset (LANG selects zh-CN) — the hint is
  // suppressed by the installed-catalog probe alone, and help stays English.
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"");
    p.set_env(L"LC_ALL", L"");
    p.set_env(L"LC_MESSAGES", L"");
    p.set_env(L"LANG", L"zh-CN");
    p.add((root.path / "usr" / "bin" / "winuxcmd.exe").wstring(), {});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.find("wpm install winuxcmd-i18n-zh-cn") ==
                std::string::npos);
    EXPECT_TRUE(
        r.stdout_text.find("WinuxCmd - Windows Compatible Linux Command Set") !=
        std::string::npos);
  }
  // Scenario 2: WINUX_LANG=zh-CN with the catalog installed — help is
  // localized and no hint is printed.
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"zh-CN");
    p.add((root.path / "usr" / "bin" / "winuxcmd.exe").wstring(), {});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.find("SUBTITLE-PROBE") != std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("wpm install winuxcmd-i18n-zh-cn") ==
                std::string::npos);
  }
}

namespace {

// Bounded helper process so --pid=PID gives follow-mode tests a natural end.
struct FollowSentinel {
  PROCESS_INFORMATION info{};
  bool valid = false;

  FollowSentinel() = default;
  FollowSentinel(const FollowSentinel&) = delete;
  auto operator=(const FollowSentinel&) -> FollowSentinel& = delete;

  FollowSentinel(FollowSentinel&& other) noexcept
      : info(other.info), valid(other.valid) {
    other.info = {};
    other.valid = false;
  }

  ~FollowSentinel() {
    if (!valid) return;
    if (WaitForSingleObject(info.hProcess, 5000) == WAIT_TIMEOUT) {
      TerminateProcess(info.hProcess, 1);
      WaitForSingleObject(info.hProcess, 1000);
    }
    CloseHandle(info.hProcess);
    CloseHandle(info.hThread);
  }

  [[nodiscard]] auto pid() const -> DWORD { return info.dwProcessId; }
};

auto start_follow_sentinel(int ping_count = 4) -> FollowSentinel {
  FollowSentinel process;
  STARTUPINFOW startup{};
  startup.cb = sizeof(startup);
  std::wstring command = L"cmd.exe /d /c ping -n ";
  command += std::to_wstring(ping_count);
  command += L" 127.0.0.1 > nul";

  if (CreateProcessW(nullptr, command.data(), nullptr, nullptr, FALSE,
                     CREATE_NO_WINDOW, nullptr, nullptr, &startup,
                     &process.info)) {
    process.valid = true;
  }
  return process;
}

}  // namespace

// #237: --suppress-matched drops the line at the split boundary (the first
// line of the next output file), not the regexp-matched line itself when an
// offset is given.
TEST(winuxcmd, csplit_suppress_matched_regex_positive_offset) {
  TempDir tmp;
  tmp.write("in.txt", "1\n2\n3\n4\n5\n6\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"csplit.exe", {L"--suppress-matched", L"in.txt", L"/3/+1"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "6\n4\n");
  EXPECT_EQ_TEXT(tmp.read("xx00"), "1\n2\n3\n");
  EXPECT_EQ_TEXT(tmp.read("xx01"), "5\n6\n");
}

TEST(winuxcmd, csplit_suppress_matched_regex_negative_offset) {
  TempDir tmp;
  tmp.write("in.txt", "1\n2\n3\n4\n5\n6\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"csplit.exe", {L"--suppress-matched", L"in.txt", L"/4/-1"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "4\n6\n");
  EXPECT_EQ_TEXT(tmp.read("xx00"), "1\n2\n");
  EXPECT_EQ_TEXT(tmp.read("xx01"), "4\n5\n6\n");
}

// #237: an exhausted {*} repeat flushes the rest of the input into the
// in-progress file and must not create an extra empty split.
TEST(winuxcmd, csplit_suppress_matched_star_repeat_no_extra_empty_file) {
  TempDir tmp;
  tmp.write("in.txt", "1\n2\n3\n4\n5\n6\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"csplit.exe", {L"--suppress-matched", L"in.txt", L"/3/", L"{*}"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "4\n6\n");
  EXPECT_EQ_TEXT(tmp.read("xx00"), "1\n2\n");
  EXPECT_EQ_TEXT(tmp.read("xx01"), "4\n5\n6\n");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "xx02"));
}

// #966: -v/--verbose always prints the ==> name <== header, even for a
// single operand.
TEST(winuxcmd, tail_verbose_single_file_prints_header) {
  TempDir tmp;
  tmp.write("one.txt", "l1\nl2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-v", L"one.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "==> one.txt <==\nl1\nl2\n");
}

TEST(winuxcmd, tail_verbose_multiple_files_print_headers) {
  TempDir tmp;
  tmp.write("a.txt", "A\n");
  tmp.write("b.txt", "B\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-v", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "==> a.txt <==\nA\n\n==> b.txt <==\nB\n");
}

// #287: --follow=name with --retry reopens the path after it is replaced.
TEST(winuxcmd, tail_follow_name_retry_reopens_replaced_path) {
  TempDir tmp;
  tmp.write("live.txt", "old0\n");

  auto sentinel = start_follow_sentinel();
  EXPECT_TRUE(sentinel.valid);
  if (!sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(250));
    std::error_code ec;
    for (int attempt = 0; attempt < 20; ++attempt) {
      std::filesystem::rename(tmp.path / "live.txt", tmp.path / "gone.txt", ec);
      if (!ec) break;
      std::this_thread::sleep_for(std::chrono::milliseconds(50));
    }
    tmp.write("live.txt", "new0\n");
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe",
        {L"--follow=name", L"--retry", L"--sleep-interval", L"0.05", L"--pid",
         std::to_wstring(sentinel.pid()), L"live.txt"});
  auto r = p.run();
  writer.join();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("old0\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("new0\n") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("following new file") != std::string::npos);
}

// #287: without --retry, --follow=name gives up when the name disappears.
TEST(winuxcmd, tail_follow_name_without_retry_exits_when_file_vanishes) {
  TempDir tmp;
  tmp.write("del.txt", "d1\n");

  auto sentinel = start_follow_sentinel(6);
  EXPECT_TRUE(sentinel.valid);
  if (!sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(200));
    std::error_code ec;
    std::filesystem::remove(tmp.path / "del.txt", ec);
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--follow=name", L"--sleep-interval", L"0.05", L"--pid",
                      std::to_wstring(sentinel.pid()), L"del.txt"});
  auto r = p.run();
  writer.join();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("no files remaining") != std::string::npos);
}

// #1025: an unreadable operand is diagnosed but later operands are still
// processed; the exit status is nonzero.
TEST(winuxcmd, tac_missing_operand_continues_to_next_file) {
  TempDir tmp;
  tmp.write("good.txt", "g1\ng2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tac.exe", {L"missing.txt", L"good.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "g2\ng1\n");
  EXPECT_TRUE(r.stderr_text.find("missing.txt") != std::string::npos);
}

TEST(winuxcmd, tac_error_between_operands_still_processes_rest) {
  TempDir tmp;
  tmp.write("a.txt", "a1\n");
  tmp.write("b.txt", "b1\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tac.exe", {L"a.txt", L"missing.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "a1\nb1\n");
}

// [#1215] The  dispatcher form scanned argv for
// --version before dispatch, so WinuxCmd 1.1.13 printed the
// top-level version and exited 0.  expr must be treated as a literal-argument
// command here too: the operand makes it a syntax error (exit 2), exactly
// like the expr.exe shim and GNU expr.
TEST(winuxcmd, winuxcmd_expr_version_after_operand_is_syntax_error_issue1215) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"expr", L"1", L"--version"});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("syntax error") != std::string::npos);
}

// [#1215] The sole-argument form still prints expr's own version block in the
// dispatcher form.
TEST(winuxcmd, winuxcmd_expr_version_alone_prints_expr_version_issue1215) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"expr", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("expr (WinuxCmd)") != std::string::npos);
}

// [#1438] The default edition reaches env (and kill/test/[/true/false/time)
// only through the verb form, so the verb scan must not steal a wrapped
// command's --version: `winuxcmd env echo.exe --version` runs echo's
// --version (#1303 roles), not the top-level banner.
TEST(winuxcmd, winuxcmd_env_wrapped_version_belongs_to_child_issue1438) {
  Pipeline p;
  // env resolves the wrapped command through PATH alone, so PATH must lead
  // with the staged bin dir (see the env suite's identity test).
  std::wstring path = ProjectPaths::detect_bin_dir().wstring();
  wchar_t inherited[32768];
  if (DWORD n = GetEnvironmentVariableW(L"PATH", inherited, 32768);
      n > 0 && n < 32768) {
    path += L";";
    path.append(inherited, n);
  }
  p.set_env(L"PATH", path);
  p.add(L"winuxcmd.exe", {L"env", L"echo.exe", L"--version"});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("echo (WinuxCmd)") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.rfind("WinuxCmd ", 0) != 0);
}

// [#1438] --version as the command's own option prints the version in the
// verb form. fix/version-banner-232: the verb form no longer pre-scans to a
// one-liner, so the output is the same GNU banner the direct invocation
// prints.
TEST(winuxcmd, winuxcmd_ls_version_option_prints_toplevel_banner_issue1438) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"ls", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.rfind("ls (WinuxCmd) ", 0) == 0);
  EXPECT_TRUE(r.stdout_text.find("Written by WinuxCmd contributors.") !=
              std::string::npos);
}

// #1581: the verb-form --version pre-scan obeys the same argv-order
// termination contract as the dispatcher's interception scan: the first
// terminating event wins. --help before --version prints the command's
// help, not the top-level banner; an option error (or an ambiguous
// abbreviation) before --version is the handler's diagnostic, not the
// banner; --version before --help still prints the banner.
TEST(winuxcmd, winuxcmd_mkdir_help_before_version_prints_help_issue1581) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"mkdir", L"--help", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("Usage: mkdir") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.rfind("WinuxCmd ", 0) != 0);
}

TEST(winuxcmd, winuxcmd_mkdir_bogus_before_version_is_error_issue1581) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"mkdir", L"--bogus", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("unrecognized option '--bogus'") !=
              std::string::npos);
}

TEST(winuxcmd, winuxcmd_mkdir_version_before_help_prints_banner_issue1581) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"mkdir", L"--version", L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // fix/version-banner-232: the banner, not the old one-liner.
  EXPECT_TRUE(r.stdout_text.rfind("mkdir (WinuxCmd) ", 0) == 0);
}

TEST(winuxcmd, winuxcmd_mkdir_abbreviated_help_before_version_issue1581) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"mkdir", L"--hel", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("Usage: mkdir") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.rfind("WinuxCmd ", 0) != 0);
}

TEST(winuxcmd, winuxcmd_mkdir_ambiguous_abbrev_before_version_issue1581) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"mkdir", L"--v", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("is ambiguous") != std::string::npos);
}


// #1956 (gate rows go40-go42): GNU getopt's own getopt_long scan
// terminates at the first terminal event in argv order, so a
// --help/--version token after -T or a bad -s shell is never
// reached. WSL util-linux 2.39.3 probes: `getopt -T --help` exits
// 4 with no output, `getopt -T --version` exits 4 with no output,
// `getopt -s nonsense --help` exits 2 with the unknown-shell
// diagnostic. The dispatcher's interception used to win over all
// three (branded help/version, rc 0) because -T and a bad -s value
// are not parse errors in the registry model; the wired rust2 body
// replays GNU's scan and answers once the interception stands down.
TEST(winuxcmd, winuxcmd_getopt_test_before_help_exits_4_issue1956) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"getopt", L"-T", L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 4);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(winuxcmd, winuxcmd_getopt_test_before_version_exits_4_issue1956) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"getopt", L"-T", L"--version"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 4);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(winuxcmd, winuxcmd_getopt_bad_shell_before_help_is_error_issue1956) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"getopt", L"-s", L"nonsense", L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("unknown shell after -s or "
                                 "--shell argument") != std::string::npos);
}

// The boundary stays: with --help first (gate row go31's shape) the
// run is still answered as help, and the sole spellings (go34/go38)
// keep the dispatcher's branded answers -- those rows stay
// baselined product debt, this fix only stands the interception
// down when getopt's own scan terminated earlier.
TEST(winuxcmd, winuxcmd_getopt_help_before_test_still_answers_issue1956) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"getopt", L"--help", L"-T"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("Usage: getopt") != std::string::npos);
}

TEST(winuxcmd, winuxcmd_getopt_sole_spellings_still_intercepted_issue1956) {
  {
    Pipeline p;
    p.add(L"winuxcmd.exe", {L"getopt", L"--help"});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("Usage: getopt") != std::string::npos);
  }
  {
    Pipeline p;
    p.add(L"winuxcmd.exe", {L"getopt", L"-V"});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.rfind("getopt (WinuxCmd) ", 0) == 0);
  }
}
// #1714: the dispatcher used to rewrite -V to --version for every applet.
// GNU coreutils registers only the long --version spelling, so cksum,
// readlink, uniq, comm, join (and the rest of the coreutils surface)
// answer `-V` with "invalid option -- 'V'" and rc 1 (WSL GNU coreutils
// 9.4 probe). Only commands whose own option table pairs -V with
// --version may keep the shorthand.
TEST(winuxcmd, winuxcmd_dash_v_is_not_a_global_version_alias_issue1714) {
  for (const wchar_t* cmd :
       {L"cksum", L"readlink", L"uniq", L"comm", L"join"}) {
    Pipeline p;
    p.add(L"winuxcmd.exe", {cmd, L"-V"});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_TRUE(r.stderr_text.find("invalid option -- 'V'") !=
                std::string::npos);
    EXPECT_TRUE(r.stderr_text.find("WinuxCmd") == std::string::npos);
  }
}

// #1714: --version stays a product-wide interception target, so the long
// spelling still prints the banner and exits 0 on the same applets.
TEST(winuxcmd, winuxcmd_long_version_still_intercepted_issue1714) {
  for (const wchar_t* cmd :
       {L"cksum", L"readlink", L"uniq", L"comm", L"join"}) {
    Pipeline p;
    p.add(L"winuxcmd.exe", {cmd, L"--version"});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    // fix/version-banner-232: the GNU banner in every invocation mode.
    std::wstring wide_prefix(cmd);
    std::string prefix(wide_prefix.begin(), wide_prefix.end());
    prefix += " (WinuxCmd) ";
    EXPECT_TRUE(r.stdout_text.rfind(prefix, 0) == 0);
    EXPECT_TRUE(r.stdout_text.find("Written by WinuxCmd contributors.") !=
                std::string::npos);
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

// #1714: tools that really document -V keep it. procps w, free and
// e2fsprogs lsattr all print their version block for -V.
TEST(winuxcmd, winuxcmd_declared_dash_v_keeps_version_issue1714) {
  for (const wchar_t* cmd : {L"w", L"free", L"lsattr"}) {
    Pipeline p;
    p.add(L"winuxcmd.exe", {cmd, L"-V"});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("(WinuxCmd)") != std::string::npos);
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

// #1714: the generated help must not advertise a -V shorthand for commands
// that do not declare one; GNU coreutils help prints "      --version".
TEST(winuxcmd, winuxcmd_help_does_not_advertise_dash_v_issue1714) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"cksum", L"--help"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("--version") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("-V, --version") == std::string::npos);
}

// fix/version-banner-232: for every command that declares -V, the short
// flag and --version must produce byte-identical stdout and status, and the
// output must be the GNU banner (GNU prints the banner for --version); the
// verb form and direct execution must agree. whereis is included: its -V
// used to print a stale hardcoded "whereis (WinuxCmd) 1.0".
TEST(winuxcmd, dash_v_and_long_version_are_byte_identical_issue232) {
  for (const wchar_t* cmd : {L"whereis", L"killall", L"namei", L"col"}) {
    Pipeline pv, plong, pdirect;
    pv.add(L"winuxcmd.exe", {cmd, L"-V"});
    plong.add(L"winuxcmd.exe", {cmd, L"--version"});
    const std::wstring exe = std::wstring(cmd) + L".exe";
    pdirect.add(exe, {L"--version"});

    auto rv = pv.run();
    auto rlong = plong.run();
    auto rdirect = pdirect.run();

    std::wstring wide(cmd);
    std::string name(wide.begin(), wide.end());
    if (!(rv.exit_code == rlong.exit_code &&
          rv.stdout_text == rlong.stdout_text &&
          rv.stdout_text == rdirect.stdout_text)) {
      TEST_LOG(name + " -V stdout", rv.stdout_text);
      TEST_LOG(name + " --version stdout", rlong.stdout_text);
    }
    EXPECT_TRUE(rv.exit_code == rlong.exit_code);
    EXPECT_TRUE(rv.stdout_text == rlong.stdout_text);
    EXPECT_TRUE(rv.stdout_text == rdirect.stdout_text);
    EXPECT_EQ(rv.exit_code, 0);
    // The GNU banner shape: "cmd (WinuxCmd) x.y.z" plus the author line.
    EXPECT_TRUE(rv.stdout_text.rfind(name + " (WinuxCmd) ", 0) == 0);
    EXPECT_CONTAINS(rv.stdout_text, "Written by WinuxCmd contributors.");
    EXPECT_TRUE(rv.stderr_text.empty());
  }
}

// fix/version-banner-232: the banner version comes from the product version,
// never a command-private constant.
TEST(winuxcmd, version_banner_uses_product_version_issue232) {
  Pipeline pv;
  pv.add(L"winuxcmd.exe", {L"whereis", L"-V"});
  auto rv = pv.run();
  EXPECT_EQ(rv.exit_code, 0);
  EXPECT_TRUE(rv.stdout_text.rfind("whereis (WinuxCmd) ", 0) == 0);
  // whereis must not print the stale hardcoded 1.0
  EXPECT_TRUE(rv.stdout_text.find("(WinuxCmd) 1.0") == std::string::npos);

  Pipeline pl;
  pl.add(L"winuxcmd.exe", {L"--version"});
  auto rl = pl.run();
  EXPECT_EQ(rl.exit_code, 0);
  // The top-level one-liner is "WinuxCmd x.y.z"; the whereis banner must
  // carry the same x.y.z.
  const std::string product = rl.stdout_text.substr(
      std::string("WinuxCmd ").size(),
      rl.stdout_text.find('\n') - std::string("WinuxCmd ").size());
  EXPECT_CONTAINS(rv.stdout_text, "(WinuxCmd) " + product);
}

// #2027: `winuxcmd update` is a driver-only verb delegating to `wpm update winuxcmd`.
TEST(winuxcmd, update_verb_help_and_not_an_applet) {
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"en");
    p.add(L"winuxcmd.exe", {L"update", L"--help"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("Usage: winuxcmd update") !=
                std::string::npos);
  }
  {
    Pipeline p;
    p.set_env(L"WINUX_LANG", L"en");
    p.add(L"winuxcmd.exe", {L"--list-all"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    const auto names = command_names(parse_command_summaries(r.stdout_text));
    EXPECT_TRUE(std::find(names.begin(), names.end(), "update") == names.end());
  }
}

TEST(winuxcmd, update_verb_rejects_positional_package_argument) {
  Pipeline p;
  p.set_env(L"WINUX_LANG", L"en");
  p.add(L"winuxcmd.exe", {L"update", L"ripgrep"});
  auto r = p.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("unexpected argument 'ripgrep'") !=
              std::string::npos);
}

// A-group cluster 2 (#2220): a help/version token is only the first
// terminal event when nothing before it already terminated the
// command's own argv-order parse. GNU expectations probed on this
// machine's WSL oracles (coreutils 9.4, util-linux 2.39.3, binutils
// 2.42, procps-ng 4.0.4, hostname 3.23).
TEST(winuxcmd, head_invalid_count_before_help_is_not_intercepted) {
  // GNU: `head -n x --help` -> "invalid number of lines: 'x'", rc 1,
  // empty stdout; the --help token is never reached.
  Pipeline p;
  p.add(L"head.exe", {L"-n", L"x", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, head_invalid_lines_long_form_before_help_is_not_intercepted) {
  Pipeline p;
  p.add(L"head.exe", {L"--lines=x", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, head_valid_count_before_help_still_intercepts) {
  // A well-formed count is not a terminal event: help still wins.
  Pipeline p;
  p.add(L"head.exe", {L"-n", L"2b", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(!r.stdout_text.empty());
}

TEST(winuxcmd, tail_invalid_count_before_help_is_not_intercepted) {
  Pipeline p;
  p.add(L"tail.exe", {L"-n", L"x", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, tail_invalid_bytes_before_help_is_not_intercepted) {
  Pipeline p;
  p.add(L"tail.exe", {L"-c", L"x", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, strings_bad_radix_before_help_is_not_intercepted) {
  // GNU: `strings -t q --help` -> rc 1 (usage on stderr).
  Pipeline p;
  p.add(L"strings.exe", {L"-t", L"q", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, strings_bad_bytes_before_help_is_not_intercepted) {
  Pipeline p;
  p.add(L"strings.exe", {L"-n", L"x", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, strings_unvalidated_encoding_before_help_still_intercepts) {
  // GNU does NOT validate -e's value before --help: help, rc 0.
  Pipeline p;
  p.add(L"strings.exe", {L"-e", L"q", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(!r.stdout_text.empty());
}

TEST(winuxcmd, df_inodes_output_mutex_before_help_is_not_intercepted) {
  // GNU: "options -i and --output are mutually exclusive", rc 1.
  Pipeline p;
  p.add(L"df.exe", {L"-i", L"--output=source", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
}

TEST(winuxcmd, df_output_without_inodes_before_help_still_intercepts) {
  Pipeline p;
  p.add(L"df.exe", {L"--output=source", L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(!r.stdout_text.empty());
}

TEST(winuxcmd, col_help_short_before_unrecognized_still_answers_help) {
  // GNU util-linux col: -H IS --help and short-circuits in argv
  // order, so the later unknown -q is never judged: help, rc 0.
  // The stdin EOF is load-bearing for now: the col body answers
  // -H only after stdin reaches EOF (a body-layer residual the
  // captain's report carries; the gate harness feeds EOF too).
  Pipeline p;
  p.set_stdin("");
  p.add(L"col.exe", {L"-H", L"-q"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("Usage:") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("col [options]") != std::string::npos);
}

TEST(winuxcmd, col_unrecognized_before_help_short_still_errors) {
  // The mirror order keeps the first error: -q is judged first.
  Pipeline p;
  p.add(L"col.exe", {L"-q", L"-H"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
}

TEST(winuxcmd, hostname_help_is_owned_by_the_body) {
  // GNU hostname (net-tools lineage): --help prints its own help
  // block and exits 255; the branded interception must not answer.
  Pipeline p;
  p.add(L"hostname.exe", {L"--help"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 255);
  EXPECT_TRUE(!r.stdout_text.empty());
}

TEST(winuxcmd, uptime_dash_h_is_help) {
  // GNU procps uptime: -h is its --help spelling, rc 0.
  Pipeline p;
  p.add(L"uptime.exe", {L"-h"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(!r.stdout_text.empty());
}

TEST(winuxcmd, watch_dash_h_is_help) {
  Pipeline p;
  p.add(L"watch.exe", {L"-h"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(!r.stdout_text.empty());
}

TEST(winuxcmd, watch_dash_v_is_body_version) {
  // GNU procps watch: -v prints "watch from procps-ng ..." from the
  // body itself, rc 0 -- not the branded version block.
  Pipeline p;
  p.add(L"watch.exe", {L"-v"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("watch from procps-ng") !=
              std::string::npos);
}

TEST(winuxcmd, head_obsolete_bl_keeps_multiplier_in_lines_mode) {
  // GNU head.c parse_obsolete_option: 'l' selects lines mode but
  // does not clear the 'b' multiplier, so -2bl == -n 2b == 1024
  // lines: all five stdin lines come through.
  Pipeline p;
  p.set_stdin("1\n2\n3\n4\n5\n");
  p.add(L"head.exe", {L"-2bl"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("5") != std::string::npos);
}
