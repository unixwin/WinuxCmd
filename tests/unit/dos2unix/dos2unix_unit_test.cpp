/*
 *  Copyright © 2026 [caomengxuan666]
 */
#include "framework/winuxtest.h"

TEST(dos2unix, dos2unix_from_stdin) {
  Pipeline p;
  p.set_stdin("line1\r\nline2\r\n");
  p.add(L"dos2unix.exe", {});

  TEST_LOG_CMD_LIST("dos2unix.exe");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("dos2unix output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "line1\nline2\n");
}

TEST(dos2unix, dos2unix_stdin_preserves_missing_final_newline) {
  Pipeline p;
  p.set_stdin("x");
  p.add(L"dos2unix.exe", {});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "x");
}

// [#1211] piped stdin is a byte stream: fd 0 must not drop data at 0x1A.
// #1972: 0x1A is a binary symbol for upstream dos2unix 7.5.4, so the byte
// stream is exercised with -f (force), as upstream requires.
TEST(dos2unix, dos2unix_stdin_bytes_issue1211) {
  const std::string payload(
      "a\r\nb\r\n\x1a"
      "c\r\n",
      10);
  const std::string expected(
      "a\nb\n\x1a"
      "c\n",
      7);
  Pipeline p;
  p.set_stdin(payload);
  p.add(L"dos2unix.exe", {L"-f"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, expected);
}

namespace dos2unix_issue1385 {
auto read_file(const std::filesystem::path& p) -> std::string {
  std::ifstream in(p, std::ios::binary);
  return std::string((std::istreambuf_iterator<char>(in)),
                     std::istreambuf_iterator<char>());
}
}  // namespace dos2unix_issue1385

// #1385 (write-side residual): the read side already folded its operand, but
// the write side used to reopen the raw spelling — so with a shell root
// configured, `dos2unix /ra.txt` read inside the payload (shell) root while
// rewriting the converted copy on the current drive root. Both sides must
// open the folded operand; the drive spelling keeps resolving through the
// drive fold.
TEST(dos2unix, dos2unix_write_side_uses_shell_root_issue1385) {
  TempDir payload;
  payload.write("ra.txt", "a\r\nb\r\n");
  TempDir elsewhere;

  Pipeline root_spelling;
  root_spelling.set_cwd(elsewhere.wpath());
  root_spelling.set_env(L"WINUXSH_ROOT", payload.wpath());
  root_spelling.add(L"dos2unix.exe", {L"/ra.txt"});
  auto root_result = root_spelling.run();

  EXPECT_EQ(root_result.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(payload.path / L"ra.txt"),
                 "a\nb\n");
  // The raw spelling must not have landed a converted copy on the cwd.
  EXPECT_FALSE(std::filesystem::exists(elsewhere.path / L"ra.txt"));

  // The drive spelling of the same file keeps resolving through the fold.
  const std::wstring generic = (payload.path / L"drive.txt").generic_wstring();
  std::wstring drive_spelled_arg = L"/";
  drive_spelled_arg.push_back(
      static_cast<wchar_t>(std::tolower(generic.front())));
  drive_spelled_arg += generic.substr(2);
  payload.write("drive.txt", "x\r\n");

  Pipeline drive_spelled;
  drive_spelled.set_cwd(elsewhere.wpath());
  drive_spelled.set_env(L"WINUXSH_ROOT", payload.wpath());
  drive_spelled.add(L"dos2unix.exe", {drive_spelled_arg});
  auto drive_result = drive_spelled.run();

  EXPECT_EQ(drive_result.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(payload.path / L"drive.txt"),
                 "x\n");
}

TEST(dos2unix, dos2unix_relative_operand_unchanged_issue1385) {
  TempDir tmp;
  tmp.write("nearby.txt", "a\r\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"dos2unix.exe", {L"nearby.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"nearby.txt"),
                 "a\n");
}

// #1972: without -f the same stream is a binary file: output stops at the
// symbol (the pending look-behind LF is never written), upstream's two
// diagnostics follow, and stdin mode exits 1.
TEST(dos2unix, dos2unix_stdin_binary_symbol_issue1972) {
  Pipeline p;
  p.set_stdin(std::string("a\r\nb\r\n\x1a", 7));
  p.add(L"dos2unix.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(r.stdout_text, "a\nb");
  EXPECT_EQ_TEXT(r.stderr_text,
                 "dos2unix: Binary symbol 0x1A found at line 3\n"
                 "dos2unix: Skipping binary file stdin\n");
}

// #1972: -i/--info prints upstream's columns and exit codes: the default
// DOS/UNIX/MAC/BOM/TXTBIN row (with the two-space FILE separator), the -h
// header, -0's NUL terminator, a wrong -i flag (rc 1, nothing on stdout), a
// missing operand (rc 2 plus the two upstream diagnostics), and -c printing
// only the files that would be converted.
TEST(dos2unix, dos2unix_info_mode_issue1972) {
  TempDir tmp;
  tmp.write("i", "a\r\nb\r\nc\nd\re");

  Pipeline base;
  base.set_cwd(tmp.wpath());
  base.add(L"dos2unix.exe", {L"-i", L"i"});
  auto r = base.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "       2       1       1  no_bom    text    i\n");
  EXPECT_TRUE(r.stderr_text.empty());

  Pipeline header;
  header.set_cwd(tmp.wpath());
  header.add(L"dos2unix.exe", {L"-ih", L"i"});
  auto hr = header.run();
  EXPECT_EQ(hr.exit_code, 0);
  EXPECT_EQ_TEXT(hr.stdout_text,
                 "     DOS    UNIX     MAC  BOM       TXTBIN  FILE\n"
                 "       2       1       1  no_bom    text    i\n");

  Pipeline nul;
  nul.set_cwd(tmp.wpath());
  nul.add(L"dos2unix.exe", {L"-i0", L"i"});
  auto nr = nul.run();
  EXPECT_EQ(nr.exit_code, 0);
  std::string nul_expected = "       2       1       1  no_bom    text    i";
  nul_expected.push_back('\0');
  EXPECT_EQ(nr.stdout_text, nul_expected);

  Pipeline bad;
  bad.set_cwd(tmp.wpath());
  bad.add(L"dos2unix.exe", {L"-ix", L"i"});
  auto br = bad.run();
  EXPECT_EQ(br.exit_code, 1);
  EXPECT_TRUE(br.stdout_text.empty());
  EXPECT_EQ_TEXT(br.stderr_text,
                 "dos2unix: wrong flag 'x' for option -i or --info\n");

  Pipeline missing;
  missing.set_cwd(tmp.wpath());
  missing.add(L"dos2unix.exe", {L"-i", L"nofile"});
  auto mr = missing.run();
  EXPECT_EQ(mr.exit_code, 2);
  EXPECT_EQ_TEXT(mr.stderr_text,
                 "dos2unix: nofile: No such file or directory\n"
                 "dos2unix: Skipping nofile, not a regular file.\n");

  // -ic lists only convertible files; the already-Unix file is silent.
  tmp.write("j", "\xef\xbb\xbfk\r\n");
  Pipeline convert;
  convert.set_cwd(tmp.wpath());
  convert.add(L"dos2unix.exe", {L"-ic", L"i", L"j"});
  auto cr = convert.run();
  EXPECT_EQ(cr.exit_code, 0);
  EXPECT_EQ_TEXT(cr.stdout_text, "i\nj\n");
}

// #1972: -n writes a new file and leaves the input untouched, -O writes the
// conversion to stdout and leaves the file untouched, and -f converts a
// binary file that the default -s would skip.
TEST(dos2unix, dos2unix_file_targets_issue1972) {
  TempDir tmp;
  tmp.write("f", "a\r\nb\r\n");
  Pipeline newfile;
  newfile.set_cwd(tmp.wpath());
  newfile.add(L"dos2unix.exe", {L"-n", L"f", L"g"});
  auto nr = newfile.run();
  EXPECT_EQ(nr.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"f"), "a\r\nb\r\n");
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"g"), "a\nb\n");

  Pipeline stdout_mode;
  stdout_mode.set_cwd(tmp.wpath());
  stdout_mode.add(L"dos2unix.exe", {L"-O", L"f"});
  auto sr = stdout_mode.run();
  EXPECT_EQ(sr.exit_code, 0);
  EXPECT_EQ_TEXT(sr.stdout_text, "a\nb\n");
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"f"), "a\r\nb\r\n");

  tmp.write("bin", std::string("ab\x01"
                               "cd\r\n",
                               7));
  Pipeline force;
  force.set_cwd(tmp.wpath());
  force.add(L"dos2unix.exe", {L"-f", L"bin"});
  auto fr = force.run();
  EXPECT_EQ(fr.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"bin"),
                 std::string("ab\x01"
                             "cd\n",
                             6));
  EXPECT_TRUE(fr.stderr_text.find("Binary symbol") == std::string::npos);

  // Without -f the same file is skipped: rc 0, unchanged bytes, both
  // diagnostics (the skip is not a failure).
  tmp.write("bin2", std::string("ab\x01"
                                "cd\r\n",
                                7));
  Pipeline safe;
  safe.set_cwd(tmp.wpath());
  safe.add(L"dos2unix.exe", {L"bin2"});
  auto sf = safe.run();
  EXPECT_EQ(sf.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"bin2"),
                 std::string("ab\x01"
                             "cd\r\n",
                             7));
  EXPECT_EQ_TEXT(sf.stderr_text,
                 "dos2unix: Binary symbol 0x01 found at line 1\n"
                 "dos2unix: Skipping binary file bin2\n");
}

// #1972: -c mac converts lone CRs (and keeps CRLF), -k restores the input's
// mtime, --no-add-eol leaves a missing final newline missing, and the
// upstream exit codes hold for a directory (0, "not a regular file") and an
// empty operand (2).
TEST(dos2unix, dos2unix_modes_and_exit_codes_issue1972) {
  TempDir tmp;
  tmp.write("m", "a\rb\r\nc\n");
  Pipeline mac;
  mac.set_cwd(tmp.wpath());
  mac.add(L"dos2unix.exe", {L"-c", L"mac", L"-O", L"m"});
  auto mr = mac.run();
  EXPECT_EQ(mr.exit_code, 0);
  EXPECT_EQ_TEXT(mr.stdout_text, "a\nb\r\nc\n");

  tmp.write("keep", "a\r\n");
  const auto stamp = std::filesystem::file_time_type::clock::now() -
                     std::chrono::hours(24 * 400);
  std::filesystem::last_write_time(tmp.path / L"keep", stamp);
  Pipeline keep;
  keep.set_cwd(tmp.wpath());
  keep.add(L"dos2unix.exe", {L"-k", L"keep"});
  auto kr = keep.run();
  EXPECT_EQ(kr.exit_code, 0);
  const auto after = std::filesystem::last_write_time(tmp.path / L"keep");
  EXPECT_TRUE(after - stamp < std::chrono::seconds(2) &&
              stamp - after < std::chrono::seconds(2));

  tmp.write("eol", "a\r\nb");
  Pipeline eol;
  eol.set_cwd(tmp.wpath());
  eol.add(L"dos2unix.exe", {L"--no-add-eol", L"eol"});
  auto er = eol.run();
  EXPECT_EQ(er.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"eol"), "a\nb");

  tmp.write("eol2", "a\r\nb");
  Pipeline add;
  add.set_cwd(tmp.wpath());
  add.add(L"dos2unix.exe", {L"-e", L"eol2"});
  auto ar = add.run();
  EXPECT_EQ(ar.exit_code, 0);
  EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"eol2"), "a\nb\n");

  std::filesystem::create_directory(tmp.path / L"dir");
  Pipeline dir;
  dir.set_cwd(tmp.wpath());
  dir.add(L"dos2unix.exe", {L"dir"});
  auto dr = dir.run();
  EXPECT_EQ(dr.exit_code, 0);
  EXPECT_EQ_TEXT(dr.stderr_text,
                 "dos2unix: Skipping dir, not a regular file.\n");

  Pipeline empty;
  empty.set_cwd(tmp.wpath());
  empty.add(L"dos2unix.exe", {L""});
  auto emr = empty.run();
  EXPECT_EQ(emr.exit_code, 2);
}

// #1972: upstream option spellings reach the rust2 body untouched (no
// dispatcher abbreviation, no REGISTER --help/--version).
TEST(dos2unix, dos2unix_owns_its_options_issue1972) {
  {
    Pipeline p;
    p.add(L"dos2unix.exe", {L"--version"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(r.stdout_text.rfind("dos2unix 7.5.4 (2026-01-30)\n", 0), 0u);
  }
  {
    Pipeline p;
    p.add(L"dos2unix.exe", {L"--verb"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_EQ(
        r.stdout_text.rfind(
            "Usage: dos2unix [options] [file ...] [-n infile outfile ...]\n",
            0),
        0u);
  }
  {
    TempDir tmp;
    tmp.write("in.txt", "a\r\nb\r\n");
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"dos2unix.exe", {L"-n", L"in.txt", L"out.txt"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ_TEXT(r.stderr_text,
                   "dos2unix: converting file in.txt to file out.txt in Unix "
                   "format...\n");
    EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"in.txt"),
                   "a\r\nb\r\n");
    EXPECT_EQ_TEXT(dos2unix_issue1385::read_file(tmp.path / L"out.txt"),
                   "a\nb\n");
  }
}
