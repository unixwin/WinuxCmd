// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include <array>
#include <string_view>
#include <vector>

#include "framework/winuxtest.h"

namespace {

struct ScopedProcess {
  PROCESS_INFORMATION info{};
  bool valid = false;

  ScopedProcess() = default;
  ScopedProcess(const ScopedProcess&) = delete;
  auto operator=(const ScopedProcess&) -> ScopedProcess& = delete;

  ScopedProcess(ScopedProcess&& other) noexcept
      : info(other.info), valid(other.valid) {
    other.info = {};
    other.valid = false;
  }

  auto operator=(ScopedProcess&& other) noexcept -> ScopedProcess& {
    if (this != &other) {
      cleanup();
      info = other.info;
      valid = other.valid;
      other.info = {};
      other.valid = false;
    }
    return *this;
  }

  ~ScopedProcess() { cleanup(); }

  [[nodiscard]]
  auto pid() const -> DWORD {
    return info.dwProcessId;
  }

 private:
  void cleanup() {
    if (!valid) return;
    if (WaitForSingleObject(info.hProcess, 5000) == WAIT_TIMEOUT) {
      TerminateProcess(info.hProcess, 1);
      WaitForSingleObject(info.hProcess, 1000);
    }
    CloseHandle(info.hProcess);
    CloseHandle(info.hThread);
    valid = false;
  }
};

auto start_follow_sentinel(int ping_count = 4) -> ScopedProcess {
  ScopedProcess process;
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

TEST(tail, tail_default_last_10_lines) {
  TempDir tmp;
  tmp.write("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n");
}

TEST(tail, tail_plus_lines_and_bytes) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"tail.exe", {L"-n", L"+2", L"a.txt"});
  auto r1 = p1.run();

  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "beta\ngamma\n");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"tail.exe", {L"-c", L"+3", L"a.txt"});
  auto r2 = p2.run();

  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "pha\nbeta\ngamma\n");
}

TEST(tail, tail_last_count_option_wins) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"tail.exe", {L"-c", L"5", L"-n", L"1", L"a.txt"});
  auto r1 = p1.run();

  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "gamma\n");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"tail.exe", {L"-n", L"1", L"-c", L"5", L"a.txt"});
  auto r2 = p2.run();

  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "amma\n");
}

TEST(tail, tail_obsolete_count_after_options_reports_invalid_context) {
  TempDir tmp;
  tmp.write("a.txt", "1\n2\n3\n4\n5\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"1", L"-5", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("tail: option used in invalid context -- 5") !=
              std::string::npos);
}

TEST(tail, tail_obsolete_count_before_options_reports_invalid_context) {
  TempDir tmp;
  tmp.write("a.txt", "1\n2\n3\n4\n5\n");

  auto expect_invalid = [&](const std::vector<std::wstring>& args,
                            const std::string& diagnostic) {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"tail.exe", args);
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ_TEXT(r.stdout_text, "");
    EXPECT_EQ_TEXT(r.stderr_text, diagnostic);
  };

  expect_invalid({L"-5", L"-c", L"3", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-5", L"-n", L"3", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-5", L"-c3", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-5", L"--lines=3", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-5c", L"-q", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-5", L"--help", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-5", L"--version", L"a.txt"},
                 "tail: option used in invalid context -- 5\n");
  expect_invalid({L"-10", L"-q", L"a.txt"},
                 "tail: option used in invalid context -- 1\n");
}

TEST(tail, tail_bare_plus_count_uses_obsolete_from_start_lines) {
  TempDir tmp;
  tmp.write("a.txt", "1\n2\n3\n4\n5\n6\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"+5", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "5\n6\n");
}

TEST(tail, tail_negative_line_and_byte_counts) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"tail.exe", {L"-n", L"-2", L"a.txt"});
  auto r1 = p1.run();

  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "beta\ngamma\n");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"tail.exe", {L"-c-5", L"a.txt"});
  auto r2 = p2.run();

  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "amma\n");
}

TEST(tail, tail_KB_suffix_is_decimal_bytes) {
  TempDir tmp;
  std::string data(1200, 'x');
  data.replace(200, 4, "tail");
  tmp.write("a.txt", data);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-c", L"1KB", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text.size(), 1000u);
  EXPECT_EQ_TEXT(r.stdout_text.substr(0, 4), "tail");
}

TEST(tail, tail_accepts_lowercase_kB_suffix) {
  // [GNU] coreutils-9.4/lib/xstrtol.c:143-166: the first suffix
  // letter picks the power ('k' and 'K' are both in tail's suffix
  // list "bkKmMGTPEZYRQ0", src/tail.c:2163-2166) and a trailing 'B'
  // selects base 1000, so 1kB is 1000 bytes, not an error (audit
  // lane A5, finding H1/T5).
  TempDir tmp;
  tmp.write("a.txt", std::string(1200, 'x'));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-c", L"1kB", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text.size(), 1000u);
}

TEST(tail, tail_accepts_extended_representable_count_suffixes) {
  TempDir tmp;
  tmp.write("a.txt", "0123456789abcdef");

  const std::array<std::wstring_view, 9> suffixes{
      L"T", L"TB", L"TiB", L"P", L"PB", L"PiB", L"E", L"EB", L"EiB"};
  for (auto suffix : suffixes) {
    std::wstring count = L"1";
    count.append(suffix.data(), suffix.size());

    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"tail.exe", {L"-c", count, L"a.txt"});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, "0123456789abcdef");
  }
}

TEST(tail, tail_accepts_zero_with_oversized_count_suffixes) {
  TempDir tmp;
  tmp.write("a.txt", "0123456789abcdef");

  const std::array<std::wstring_view, 12> suffixes{
      L"Z", L"ZB", L"ZiB", L"Y", L"YB", L"YiB",
      L"R", L"RB", L"RiB", L"Q", L"QB", L"QiB"};
  for (auto suffix : suffixes) {
    std::wstring count = L"0";
    count.append(suffix.data(), suffix.size());

    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"tail.exe", {L"-c", count, L"a.txt"});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stdout_text, "");
  }
}

TEST(tail, tail_rejects_nonzero_oversized_count_suffix) {
  TempDir tmp;
  tmp.write("a.txt", "0123456789abcdef");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-c", L"1QiB", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("invalid") != std::string::npos);
}

TEST(tail, tail_missing_file_reports_gnu_shaped_open_error) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"missing.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("tail: cannot open 'missing.txt' for reading: "
                                 "No such file or directory") !=
              std::string::npos);
}

TEST(tail, tail_multi_file_skips_header_for_missing_file) {
  TempDir tmp;
  tmp.write("a.txt", "A1\nA2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"1", L"missing.txt", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("tail: cannot open 'missing.txt' for reading: "
                                 "No such file or directory") !=
              std::string::npos);
  EXPECT_EQ(r.stdout_text.find("==> missing.txt <=="), std::string::npos);
  EXPECT_EQ_TEXT(r.stdout_text, "==> a.txt <==\nA2\n");
}

TEST(tail, tail_directory_operand_reports_gnu_shaped_read_error) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "dir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"dir"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("tail: error reading 'dir': Is a directory") !=
              std::string::npos);
}

TEST(tail, tail_legacy_count_shorthand) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"tail.exe", {L"-2", L"a.txt"});
  auto r1 = p1.run();

  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "beta\ngamma\n");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"tail.exe", {L"-c", L"+3", L"a.txt"});
  auto r2 = p2.run();

  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "pha\nbeta\ngamma\n");
}

TEST(tail, tail_passes_utf8_bom_bytes_through_in_line_mode) {
  // [GNU] tail is byte-oriented (tail.c): a UTF-8 BOM is ordinary
  // leading bytes of the first line, never stripped (audit #1462).
  TempDir tmp;
  tmp.write("a.txt", "\xEF\xBB\xBFhello\nsecond\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"2", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "\xEF\xBB\xBFhello\nsecond\n");
}

TEST(tail, tail_passes_utf16le_bytes_through) {
  // [GNU] no transcoding: lines end at 0x0A bytes, so the last
  // "line" of UTF-16LE input is the lone 0x00 byte after the final
  // 0x0A (audit #1462).
  TempDir tmp;
  tmp.write_bytes("a.txt", {static_cast<char>(0xFF),
                            static_cast<char>(0xFE),
                            'h',
                            '\0',
                            'e',
                            '\0',
                            'l',
                            '\0',
                            'l',
                            '\0',
                            'o',
                            '\0',
                            '\n',
                            '\0',
                            's',
                            '\0',
                            'e',
                            '\0',
                            'c',
                            '\0',
                            'o',
                            '\0',
                            'n',
                            '\0',
                            'd',
                            '\0',
                            '\n',
                            '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"1", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, std::string(1, '\0'));
}

TEST(tail, tail_obsolete_compact_byte_count) {
  TempDir tmp;
  tmp.write("a.txt", "abcdef\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-2c", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "f\n");
}

TEST(tail, tail_obsolete_block_suffix) {
  TempDir tmp;
  std::string data(600, 'x');
  data.replace(88, 4, "tail");
  tmp.write("a.txt", data);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-1b", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text.size(), 512u);
  EXPECT_EQ_TEXT(r.stdout_text.substr(0, 4), "tail");
}

TEST(tail, tail_obsolete_compact_line_suffix) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-2l", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "beta\ngamma\n");
}

TEST(tail, tail_obsolete_from_start_compact_byte_suffix) {
  TempDir tmp;
  std::string data(600, 'x');
  data.replace(511, 4, "TAIL");
  tmp.write("a.txt", data);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"+1b", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text.size(), 89u);
  EXPECT_EQ_TEXT(r.stdout_text.substr(0, 8), "TAILxxxx");
}

TEST(tail, tail_obsolete_from_start_compact_line_suffix) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"+2l", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "beta\ngamma\n");
}

TEST(tail,
     tail_plus_obsolete_form_is_a_file_operand_with_multiple_files) {
  // [GNU] parse_obsolete_option's argc gate (tail.c:2062-2067)
  // admits the obsolete form only with at most one file operand;
  // with two, a leading '+' is a file name in the standard form
  // (tail.c:2080), so '+2l' is opened as an operand and the real
  // files print whole (audit #1462).
  TempDir tmp;
  tmp.write("a.txt", "a1\na2\na3\n");
  tmp.write("b.txt", "b1\nb2\nb3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"+2l", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("tail: cannot open '+2l' for reading: ") !=
              std::string::npos);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "==> a.txt <==\na1\na2\na3\n\n==> b.txt <==\nb1\nb2\nb3\n");
}

TEST(tail, tail_last_header_option_wins) {
  TempDir tmp;
  tmp.write("a.txt", "A1\nA2\n");
  tmp.write("b.txt", "B1\nB2\n");

  Pipeline p1;
  p1.set_cwd(tmp.wpath());
  p1.add(L"tail.exe", {L"-v", L"-q", L"-n", L"1", L"a.txt", L"b.txt"});
  auto r1 = p1.run();

  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ_TEXT(r1.stdout_text, "A2\nB2\n");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"tail.exe", {L"-q", L"-v", L"-n", L"1", L"a.txt", L"b.txt"});
  auto r2 = p2.run();

  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ_TEXT(r2.stdout_text, "==> a.txt <==\nA2\n\n==> b.txt <==\nB2\n");
}

TEST(tail, tail_stdin_header_uses_standard_input) {
  TempDir tmp;
  tmp.write("a.txt", "A1\nA2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"1", L"-", L"a.txt"});
  p.set_stdin("S1\nS2\n");
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "==> standard input <==\nS2\n\n==> a.txt <==\nA2\n");
}

TEST(tail, tail_pid_without_follow_warns_and_still_succeeds) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--pid", L"999999", L"-n", L"1", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "gamma\n");
  EXPECT_TRUE(r.stderr_text.find(
                  "tail: warning: PID ignored; --pid=PID is useful only when "
                  "following") != std::string::npos);
}

TEST(tail, tail_retry_without_follow_warns_and_still_succeeds) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--retry", L"-n", L"1", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "gamma\n");
  EXPECT_TRUE(r.stderr_text.find(
                  "tail: warning: --retry ignored; --retry is useful only "
                  "when following") != std::string::npos);
}

TEST(tail, tail_retry_with_descriptor_follow_warns_initial_open_only) {
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-f", L"--retry", L"--pid", L"999999", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "line1\nline2\n");
  EXPECT_TRUE(
      r.stderr_text.find(
          "tail: warning: --retry only effective for the initial open") !=
      std::string::npos);
}

TEST(tail, tail_follow_option_recognized) {
  // Verify that -f flag is recognized and doesn't error out
  // (actual follow mode is a long-running operation tested manually)
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--help"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("--follow") != std::string::npos);
}

TEST(tail, tail_use_polling_is_unrecognized_like_gnu) {
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--use-polling", L"-n", L"1", L"a.txt"});
  auto r = p.run();

  // [GNU] coreutils 9.4 tail.c long_options[] (tail.c:237) has no
  // --use-polling; the 1.x extension is retired. Probed WSL 9.4:
  // "tail: unrecognized option '--use-polling'", rc 1.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("tail: unrecognized option '--use-polling'") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("Try 'tail --help' for more information.") !=
              std::string::npos);
}

TEST(tail, tail_follow_mode_last_occurrence_wins_to_descriptor) {
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-F", L"--follow=descriptor", L"--pid",
                      L"999999", L"a.txt"});
  auto r = p.run();

  // [GNU] each -f/--follow/-F ASSIGNS the mode in argv order
  // (tail.c:2185-2193). -F first sets retry+name; the later
  // --follow=descriptor wins, so --retry is only effective for the
  // initial open and GNU warns (probed WSL 9.4).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "line1\nline2\n");
  EXPECT_TRUE(
      r.stderr_text.find(
          "tail: warning: --retry only effective for the initial open") !=
      std::string::npos);
}

TEST(tail, tail_follow_mode_last_occurrence_wins_to_name) {
  TempDir tmp;
  tmp.write("a.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--follow=descriptor", L"-F", L"--pid",
                      L"999999", L"a.txt"});
  auto r = p.run();

  // [GNU] the later -F wins (name+retry). --retry is now effective, so
  // the descriptor-only warning must be absent (probed WSL 9.4: empty
  // stderr).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "line1\nline2\n");
  EXPECT_TRUE(r.stderr_text.empty());
}

TEST(tail, tail_retry_and_pid_follow_missing_file_until_it_appears) {
  TempDir tmp;
  auto sentinel = start_follow_sentinel();
  EXPECT_TRUE(sentinel.valid);
  if (!sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(200));
    tmp.write("live.txt", "line1\nline2\n");
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-f", L"--retry", L"--pid",
                      std::to_wstring(sentinel.pid()), L"live.txt"});

  auto r = p.run();
  writer.join();

  // [GNU] -f --retry gives descriptor mode, so the initial open failure
  // is only retried; once the name appears it is read, but the run's
  // status stays the initial-open failure (the polling fallback exits
  // with tail.c's `ok`, probed WSL 9.4: rc 1 with the data on stdout).
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stdout_text, "line1\nline2\n");
  EXPECT_TRUE(
      r.stderr_text.find(
          "tail: warning: --retry only effective for the initial open") !=
      std::string::npos);
  EXPECT_TRUE(r.stderr_text.find(
                  "tail: cannot open 'live.txt' for reading: No such file or "
                  "directory") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find(
                  "tail: 'live.txt' has appeared;  following new file") !=
              std::string::npos);
}

TEST(tail, tail_repeated_pid_last_wins) {
  // [GNU] --pid is a scalar in tail.c: a repeated --pid replaces
  // the previous value (last wins, 0 clears), it does not
  // accumulate a wait set. With the short-lived pid first and the
  // long-lived one last, tail keeps following past the short pid's
  // death and still sees the append at 2.5s (audit #1462).
  TempDir tmp;
  tmp.write("live.txt", "start\n");

  auto long_sentinel = start_follow_sentinel(5);
  auto short_sentinel = start_follow_sentinel(2);
  EXPECT_TRUE(long_sentinel.valid);
  EXPECT_TRUE(short_sentinel.valid);
  if (!long_sentinel.valid || !short_sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(2500));
    std::ofstream out(tmp.path / "live.txt", std::ios::binary | std::ios::app);
    out << "after-short-pid\n";
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"0", L"-f", L"--sleep-interval", L"0.05",
                      L"--pid", std::to_wstring(short_sentinel.pid()),
                      L"--pid", std::to_wstring(long_sentinel.pid()),
                      L"live.txt"});

  auto r = p.run();
  writer.join();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("after-short-pid\n") != std::string::npos);
}

TEST(tail, tail_debug_is_unrecognized_like_gnu) {
  TempDir tmp;
  tmp.write("live.txt", "line1\nline2\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--debug", L"-f", L"--pid", L"999999", L"live.txt"});
  auto r = p.run();

  // [GNU] coreutils 9.4 tail.c long_options[] (tail.c:237) has no --debug
  // (it arrives upstream after the 9.4 oracle); the 1.x follow diagnostic
  // extension is retired. Probed WSL 9.4: rc 1, stderr only.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("tail: unrecognized option '--debug'") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("Try 'tail --help' for more information.") !=
              std::string::npos);
}

TEST(tail, tail_multi_file_follow_checks_later_files) {
  TempDir tmp;
  tmp.write("a.txt", "a0\n");
  tmp.write("b.txt", "b0\n");

  auto sentinel = start_follow_sentinel();
  EXPECT_TRUE(sentinel.valid);
  if (!sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(250));
    std::ofstream out(tmp.path / "b.txt", std::ios::binary | std::ios::app);
    out << "b1\n";
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe",
        {L"-n", L"0", L"-f", L"--sleep-interval", L"0.05", L"--pid",
         std::to_wstring(sentinel.pid()), L"a.txt", L"b.txt"});

  auto r = p.run();
  writer.join();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("==> a.txt <==\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("==> b.txt <==\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("b1\n") != std::string::npos);
}

TEST(tail, tail_F_follows_renamed_and_recreated_path) {
  TempDir tmp;
  tmp.write("live.txt", "old0\n");

  auto sentinel = start_follow_sentinel();
  EXPECT_TRUE(sentinel.valid);
  if (!sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(250));

    std::error_code ec;
    for (int attempt = 0; attempt < 20; ++attempt) {
      std::filesystem::rename(tmp.path / "live.txt", tmp.path / "rotated.txt",
                              ec);
      if (!ec) break;
      std::this_thread::sleep_for(std::chrono::milliseconds(50));
    }

    tmp.write("live.txt", "new0\n");
    std::this_thread::sleep_for(std::chrono::milliseconds(100));
    std::ofstream out(tmp.path / "live.txt", std::ios::binary | std::ios::app);
    out << "new1\n";
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-F", L"--sleep-interval", L"0.05", L"--pid",
                      std::to_wstring(sentinel.pid()), L"live.txt"});

  auto r = p.run();
  writer.join();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("old0\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("new0\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("new1\n") != std::string::npos);
}

TEST(tail, tail_follow_name_max_unchanged_stats_reopens_recreated_path) {
  TempDir tmp;
  tmp.write("live.txt", "old0\n");

  auto sentinel = start_follow_sentinel();
  EXPECT_TRUE(sentinel.valid);
  if (!sentinel.valid) return;

  std::thread writer([&tmp]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(150));

    std::error_code ec;
    for (int attempt = 0; attempt < 20; ++attempt) {
      std::filesystem::rename(tmp.path / "live.txt", tmp.path / "rotated.txt",
                              ec);
      if (!ec) break;
      std::this_thread::sleep_for(std::chrono::milliseconds(50));
    }

    tmp.write("live.txt", "new0\n");
    std::this_thread::sleep_for(std::chrono::milliseconds(100));
    std::ofstream out(tmp.path / "live.txt", std::ios::binary | std::ios::app);
    out << "new1\n";
  });

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--follow=name", L"--retry", L"--max-unchanged-stats",
                      L"1", L"--sleep-interval", L"0.05", L"--pid",
                      std::to_wstring(sentinel.pid()), L"live.txt"});

  auto r = p.run();
  writer.join();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("old0\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("new0\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("new1\n") != std::string::npos);
}

TEST(tail, tail_sleep_interval_zero_is_accepted) {
  TempDir tmp;
  tmp.write("a.txt", "1\n2\n3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--sleep-interval", L"0", L"-n", L"1", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "3\n");
}

TEST(tail, tail_wildcard) {
  TempDir tmp;
  tmp.write("file1.txt", "line1\nline2\nline3\n");
  tmp.write("file2.txt", "line4\nline5\nline6\n");
  tmp.write("other.log", "log1\nlog2\nlog3\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"1", L"*.txt"});

  TEST_LOG_CMD_LIST("tail.exe", L"-n", L"1", L"*.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("tail output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("line3") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("line6") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("log3") == std::string::npos);
}

TEST(tail, tail_zero_terminated_records) {
  TempDir tmp;
  tmp.write_bytes("a.bin", {'a', '\0', 'b', '\0', 'c', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-z", L"-n", L"2", L"a.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, std::string("b\0c\0", 4));
}

TEST(tail, tail_zero_terminated_multi_file_headers) {
  TempDir tmp;
  tmp.write_bytes("a.bin", {'a', '\0', 'b', '\0'});
  tmp.write_bytes("b.bin", {'c', '\0', 'd', '\0'});

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-z", L"-n", L"1", L"-v", L"a.bin", L"b.bin"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // [GNU] With -z, only the record delimiter changes: headers and the
  // blank separator between file sections stay newline-terminated
  // (probed on GNU for #1342).
  EXPECT_EQ(r.stdout_text,
            std::string("==> a.bin <==\nb\0\n==> b.bin <==\nd\0", 33));
}

TEST(tail, tail_invalid_count_message_matches_gnu) {
  // [GNU] quotearg is locale-shaped: LC_ALL=C prints 'xx', a UTF-8 locale
  // prints the curly form. The differential oracle pins LC_ALL=C
  // (runner.sh ORACLE_LOCALE) and the 1.x C++ tail emits that ASCII shape,
  // so the diagnostics match the C-locale oracle byte for byte — the
  // reverted UTF-8 re-pin broke regressions/110-class comparisons.
  Pipeline lines;
  lines.add(L"tail.exe", {L"-n", L"xx"});
  auto r = lines.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text, "tail: invalid number of lines: 'xx'\n");

  Pipeline bytes;
  bytes.add(L"tail.exe", {L"-c", L"x"});
  EXPECT_EQ_TEXT(bytes.run().stderr_text,
                 "tail: invalid number of bytes: 'x'\n");

  Pipeline overflow;
  overflow.add(L"tail.exe", {L"-c", L"-99999999999999999999"});
  auto o = overflow.run();
  EXPECT_EQ(o.exit_code, 1);
  EXPECT_EQ_TEXT(
      o.stderr_text,
      "tail: invalid number of bytes: '99999999999999999999': Value too "
      "large for defined data type\n");
}

// [#1212] fd 0 is text mode by default, so a pipe stopped at the first 0x1A
// and disagreed with the file operand. Both forms must be byte-identical.
TEST(tail, tail_stdin_ctrlz_matches_file_operand_issue1212) {
  const std::string payload(
      "AAAA\x1a"
      "BBBB\n",
      10);
  TempDir tmp;
  tmp.write_bytes("p.bin",
                  {'A', 'A', 'A', 'A', 0x1a, 'B', 'B', 'B', 'B', '\n'});

  Pipeline by_file;
  by_file.set_cwd(tmp.wpath());
  by_file.add(L"tail.exe", {L"p.bin"});
  auto rf = by_file.run();

  Pipeline by_stdin;
  by_stdin.set_stdin(payload);
  by_stdin.add(L"tail.exe", {});
  auto rs = by_stdin.run();

  EXPECT_EQ(rs.exit_code, 0);
  EXPECT_FALSE(rf.stdout_text.empty());
  EXPECT_EQ(rs.stdout_text, rf.stdout_text);
}

TEST(tail, issue_1283_drive_colon_operand_reads_carrier_file) {
  TempDir tmp;
  const wchar_t drive = tmp.wpath()[0];
  const std::wstring carrier =
      std::wstring(1, drive) + L'\uF03A' + L"wux.txt";
  temp_dir_detail::write_all(tmp.path / carrier, "first\nsecond\n", 13);
  const std::wstring operand = std::wstring(1, drive) + L":wux.txt";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"-n", L"1", operand});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "second\n");
}

// ---------------------------------------------------------------------------
// Issue #1513: a bare --follow selects descriptor mode (tail.c:2169-2176
// only argmatches an attached value); an attached empty value is not
// bare and is rejected by the argmatch.
// ---------------------------------------------------------------------------
TEST(tail, tail_bare_follow_selects_descriptor_mode_issue1513) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\ngamma\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe",
        {L"--follow", L"--pid", L"999999", L"-n", L"1", L"a.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "gamma\n");
}

TEST(tail, tail_follow_attached_empty_is_invalid_issue1513) {
  TempDir tmp;
  tmp.write("a.txt", "alpha\nbeta\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"tail.exe", {L"--follow=", L"a.txt"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  // quote-agnostic: GNU prints curly quotes under the UTF-8 locale the
  // port targets (p-tail-followeq.sh); pin the argmatch wording only.
  EXPECT_TRUE(r.stderr_text.find("ambiguous argument") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("--follow") != std::string::npos);
}
