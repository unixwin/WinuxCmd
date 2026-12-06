// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstring>
#include <set>
#include <string_view>

#include "framework/winuxtest.h"

TEST(cp, cp_basic_copy) {
  TempDir tmp;
  tmp.write("source.txt", "hello world");

  TEST_LOG_FILE_CONTENT("source.txt", "hello world");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"source.txt", L"dest.txt"});

  TEST_LOG_CMD_LIST("cp.exe", L"source.txt", L"dest.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cp.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);

  // Verify the destination file was created and has the correct content
  std::string dest_content = tmp.read("dest.txt");
  TEST_LOG("dest.txt content", dest_content);
  EXPECT_EQ(dest_content, "hello world");
}

TEST(cp, cp_empty_file_succeeds) {
  TempDir tmp;
  tmp.write("empty.txt", "");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"empty.txt", L"copy.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "copy.txt"));
  EXPECT_EQ(tmp.read("copy.txt"), "");
}

TEST(cp, cp_link_creates_hard_link) {
  TempDir tmp;
  tmp.write("source.txt", "payload");
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-l", L"source.txt", L"dest.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "payload");
  tmp.write("source.txt", "changed");
  EXPECT_EQ(tmp.read("dest.txt"), "changed");
}

TEST(cp, cp_copy_multiple_files) {
  TempDir tmp;
  tmp.write("file1.txt", "content1");
  tmp.write("file2.txt", "content2");
  std::filesystem::create_directory(tmp.path / "dest_dir");

  TEST_LOG_FILE_CONTENT("file1.txt", "content1");
  TEST_LOG_FILE_CONTENT("file2.txt", "content2");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"file1.txt", L"file2.txt", L"dest_dir"});

  TEST_LOG_CMD_LIST("cp.exe", L"file1.txt", L"file2.txt", L"dest_dir");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cp.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);

  // Verify the files were copied to the destination directory
  std::string dest1_content = tmp.read("dest_dir/file1.txt");
  std::string dest2_content = tmp.read("dest_dir/file2.txt");
  TEST_LOG("dest_dir/file1.txt content", dest1_content);
  TEST_LOG("dest_dir/file2.txt content", dest2_content);
  EXPECT_EQ(dest1_content, "content1");
  EXPECT_EQ(dest2_content, "content2");
}

TEST(cp, cp_recursive_copy) {
  TempDir tmp;

  // Create source directory structure
  std::filesystem::create_directory(tmp.path / "src_dir");
  std::filesystem::create_directory(tmp.path / "src_dir/sub_dir");
  tmp.write("src_dir/file1.txt", "content1");
  tmp.write("src_dir/sub_dir/file2.txt", "content2");

  TEST_LOG_FILE_CONTENT("src_dir/file1.txt", "content1");
  TEST_LOG_FILE_CONTENT("src_dir/sub_dir/file2.txt", "content2");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"src_dir", L"dest_dir"});

  TEST_LOG_CMD_LIST("cp.exe", L"-r", L"src_dir", L"dest_dir");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cp.exe -r output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);

  // Verify the directory structure was copied recursively
  bool dest_dir_exists = std::filesystem::exists(tmp.path / "dest_dir") &&
                         std::filesystem::is_directory(tmp.path / "dest_dir");
  bool sub_dir_exists =
      std::filesystem::exists(tmp.path / "dest_dir" / "sub_dir") &&
      std::filesystem::is_directory(tmp.path / "dest_dir" / "sub_dir");
  EXPECT_TRUE(dest_dir_exists);
  EXPECT_TRUE(sub_dir_exists);

  // Verify the files were copied correctly
  std::string dest1_content = tmp.read("dest_dir/file1.txt");
  std::string dest2_content = tmp.read("dest_dir/sub_dir/file2.txt");
  TEST_LOG("dest_dir/file1.txt content", dest1_content);
  TEST_LOG("dest_dir/sub_dir/file2.txt content", dest2_content);
  EXPECT_EQ(dest1_content, "content1");
  EXPECT_EQ(dest2_content, "content2");
}

TEST(cp, cp_archive_copies_directories_recursively) {
  TempDir tmp;

  std::filesystem::create_directory(tmp.path / "src_dir");
  std::filesystem::create_directory(tmp.path / "src_dir/sub_dir");
  tmp.write("src_dir/file1.txt", "content1");
  tmp.write("src_dir/sub_dir/file2.txt", "content2");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-a", L"src_dir", L"dest_dir"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dest_dir"));
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dest_dir/sub_dir"));
  EXPECT_EQ(tmp.read("dest_dir/file1.txt"), "content1");
  EXPECT_EQ(tmp.read("dest_dir/sub_dir/file2.txt"), "content2");
}

TEST(cp, cp_preserve_timestamps_with_p) {
  TempDir tmp;
  tmp.write("source.txt", "content");

  auto old_time =
      std::filesystem::file_time_type::clock::now() - std::chrono::hours(24);
  std::filesystem::last_write_time(tmp.path / "source.txt", old_time);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-p", L"source.txt", L"dest.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  auto source_time = std::filesystem::last_write_time(tmp.path / "source.txt");
  auto dest_time = std::filesystem::last_write_time(tmp.path / "dest.txt");
  auto delta = source_time > dest_time ? source_time - dest_time
                                       : dest_time - source_time;
  EXPECT_TRUE(delta <= std::chrono::seconds(2));
}

TEST(cp, cp_verbose) {
  TempDir tmp;
  tmp.write("source.txt", "content");

  TEST_LOG_FILE_CONTENT("source.txt", "content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-v", L"source.txt", L"dest.txt"});

  TEST_LOG_CMD_LIST("cp.exe", L"-v", L"source.txt", L"dest.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cp.exe -v output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);

  // Verify the output contains verbose information
  EXPECT_TRUE(r.stdout_text.find("'source.txt' -> 'dest.txt'") !=
              std::string::npos);

  // Verify the file was copied correctly
  std::string dest_content = tmp.read("dest.txt");
  TEST_LOG("dest.txt content", dest_content);
  EXPECT_EQ(dest_content, "content");
}

TEST(cp, cp_target_directory) {
  TempDir tmp;
  tmp.write("file1.txt", "content1");
  tmp.write("file2.txt", "content2");
  std::filesystem::create_directory(tmp.path / "dest_dir");

  TEST_LOG_FILE_CONTENT("file1.txt", "content1");
  TEST_LOG_FILE_CONTENT("file2.txt", "content2");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe",
        {L"--target-directory", L"dest_dir", L"file1.txt", L"file2.txt"});

  TEST_LOG_CMD_LIST("cp.exe", L"--target-directory", L"dest_dir", L"file1.txt",
                    L"file2.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cp.exe --target-directory output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);

  // Verify the files were copied to the destination directory
  std::string dest1_content = tmp.read("dest_dir/file1.txt");
  std::string dest2_content = tmp.read("dest_dir/file2.txt");
  TEST_LOG("dest_dir/file1.txt content", dest1_content);
  TEST_LOG("dest_dir/file2.txt content", dest2_content);
  EXPECT_EQ(dest1_content, "content1");
  EXPECT_EQ(dest2_content, "content2");
}

TEST(cp, cp_target_directory_requires_directory) {
  TempDir tmp;
  tmp.write("source.txt", "content");
  tmp.write("not_dir", "plain file");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-t", L"not_dir", L"source.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_EQ(tmp.read("not_dir"), "plain file");
}

TEST(cp, cp_target_directory_and_no_target_directory_conflict) {
  TempDir tmp;
  tmp.write("source.txt", "content");
  std::filesystem::create_directory(tmp.path / "dest_dir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-t", L"dest_dir", L"-T", L"source.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
}

// #1488 rust2 wiring: GNU 9.4 rejects a trailing separator on a regular
// file even with --strip-trailing-slashes (`cp: cannot stat 'source.txt/':
// Not a directory`, rc 1 — probed in WSL); the 1.x body stripped the
// separator before the stat and copied. Re-pinned to the GNU contract.
TEST(cp, cp_strip_trailing_slashes_allows_file_source_with_trailing_separator) {
  TempDir tmp;
  tmp.write("source.txt", "content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--strip-trailing-slashes", L"source.txt/", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cannot stat 'source.txt/'") !=
              std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dest.txt"));
}

TEST(cp,
     cp_file_source_with_trailing_separator_still_fails_without_strip_option) {
  TempDir tmp;
  tmp.write("source.txt", "content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"source.txt/", L"dest.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("cannot stat 'source.txt/'") !=
              std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dest.txt"));
}

TEST(cp, cp_parents_preserves_forward_slash_path) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "src" / "nested");
  std::filesystem::create_directory(tmp.path / "dest");
  tmp.write("src/nested/file.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--parents", L"src/nested/file.txt", L"dest"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest/src/nested/file.txt"), "payload");
}

// [GNU] #1980: cp --parents with a backslash drive-absolute destination
// must not create the bare drive designator ("C:") as a directory in the
// cwd.  The --parents loop used to walk every '\' prefix of the whole
// destination path; since #1874 a bare "C:" folds to the relative name
// "C<U+F03A>" and landed in the cwd.  Cases 1+2 are the bug (backslash
// drive-absolute destination, with and without a trailing backslash),
// cases 3+4 are the reporter's controls, case 5 covers a $TEMP-derived
// destination — the spelling niubash hits ($TEMP is "C:\Users\...\Temp").
TEST(cp, cp_parents_backslash_drive_dest_leaves_no_drive_dir) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "w" / "src" / "a");
  std::filesystem::create_directories(tmp.path / "d");
  tmp.write("w/src/a/f", "x");
  tmp.write("w/g", "y");

  auto cwd_entries = [&]() {
    std::set<std::string> names;
    for (const auto& e : std::filesystem::directory_iterator(tmp.path / "w")) {
      names.insert(e.path().filename().string());
    }
    return names;
  };
  const auto before = cwd_entries();

  // Drive-absolute destination, backslash spelling, trailing backslash.
  std::wstring dBackslash = (tmp.path / "d").wstring() + L"\\";
  // Same destination, forward-slash spelling.
  std::wstring dForward = dBackslash;
  std::ranges::replace(dForward, L'\\', L'/');

  Pipeline p1;
  p1.set_cwd((tmp.path / "w").wstring());
  p1.add(L"cp.exe", {L"--parents", L"g", dBackslash});
  auto r1 = p1.run();
  EXPECT_EQ(r1.exit_code, 0);
  EXPECT_EQ(tmp.read("d/g"), "y");
  EXPECT_TRUE(cwd_entries() == before);

  Pipeline p2;
  p2.set_cwd((tmp.path / "w").wstring());
  p2.add(L"cp.exe", {L"--parents", L"src/a/f", (tmp.path / "d").wstring()});
  auto r2 = p2.run();
  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_EQ(tmp.read("d/src/a/f"), "x");
  EXPECT_TRUE(cwd_entries() == before);

  Pipeline p3;
  p3.set_cwd((tmp.path / "w").wstring());
  p3.add(L"cp.exe", {L"--parents", L"g", dForward});
  auto r3 = p3.run();
  EXPECT_EQ(r3.exit_code, 0);
  EXPECT_EQ(tmp.read("d/g"), "y");
  EXPECT_TRUE(cwd_entries() == before);

  Pipeline p4;
  p4.set_cwd((tmp.path / "w").wstring());
  p4.add(L"cp.exe", {L"g", dBackslash});
  auto r4 = p4.run();
  EXPECT_EQ(r4.exit_code, 0);
  EXPECT_EQ(tmp.read("d/g"), "y");
  EXPECT_TRUE(cwd_entries() == before);

  // $TEMP-derived destination: the spelling niubash hits.  The
  // destination lives directly under the system temp dir and is removed
  // afterwards (a stale directory from an aborted run is cleared first).
  std::filesystem::path tempDest =
      std::filesystem::temp_directory_path() / "cp1980-parents-dest";
  std::error_code ec;
  std::filesystem::remove_all(tempDest, ec);
  std::filesystem::create_directories(tempDest);
  Pipeline p5;
  p5.set_cwd((tmp.path / "w").wstring());
  p5.add(L"cp.exe",
         {L"--parents", L"src/a/f", tempDest.wstring() + L"\\"});
  auto r5 = p5.run();
  EXPECT_EQ(r5.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tempDest / "src" / "a" / "f"));
  EXPECT_TRUE(cwd_entries() == before);
  std::filesystem::remove_all(tempDest, ec);
}

// [GNU] -n is I_ALWAYS_NO in pristine 9.4 (cp.c:1070): an existing
// destination is reported "not replacing '<dst>'" and the file fails
// (copy.c:2437-2442). The Ubuntu 9.4-3ubuntu6.2 .deb patches -n into a
// silent skip with a deprecation warning; WinuxCmd follows the pristine
// tarball, the contract #1879 established and the gate pins
// (cp32/cp34 note rows, cp35 strict). Probed: pristine 9.4 `cp -n s t`
// prints `cp: not replacing 't'`, rc 1, the target keeps its bytes.
TEST(cp, cp_no_clobber) {
  TempDir tmp;
  tmp.write("source.txt", "new content");
  tmp.write("dest.txt", "old content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-n", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text, "cp: not replacing 'dest.txt'\n");
  EXPECT_EQ(tmp.read("dest.txt"), "old content");
}

TEST(cp, cp_backup_creates_tilde_file) {
  TempDir tmp;
  tmp.write("source.txt", "new content");
  tmp.write("dest.txt", "old content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-b", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "new content");
  EXPECT_EQ(tmp.read("dest.txt~"), "old content");
}

TEST(cp, cp_backup_suffix_uses_custom_suffix) {
  TempDir tmp;
  tmp.write("source.txt", "new content");
  tmp.write("dest.txt", "old content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--backup", L"-S", L".bak", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "new content");
  EXPECT_EQ(tmp.read("dest.txt.bak"), "old content");
}

TEST(cp, cp_backup_numbered_control_creates_next_numbered_file) {
  TempDir tmp;
  tmp.write("source.txt", "new content");
  tmp.write("dest.txt", "old content");
  tmp.write("dest.txt.~1~", "first backup");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--backup=numbered", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "new content");
  EXPECT_EQ(tmp.read("dest.txt.~1~"), "first backup");
  EXPECT_EQ(tmp.read("dest.txt.~2~"), "old content");
}

TEST(cp, cp_backup_existing_control_uses_numbered_when_numbered_exists) {
  TempDir tmp;
  tmp.write("source.txt", "new content");
  tmp.write("dest.txt", "old content");
  tmp.write("dest.txt.~1~", "first backup");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--backup=existing", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "new content");
  EXPECT_EQ(tmp.read("dest.txt.~1~"), "first backup");
  EXPECT_EQ(tmp.read("dest.txt.~2~"), "old content");
}

TEST(cp, cp_backup_none_control_overwrites_without_backup) {
  TempDir tmp;
  tmp.write("source.txt", "new content");
  tmp.write("dest.txt", "old content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--backup=none", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "new content");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dest.txt~"));
}

TEST(cp, cp_refuses_copy_onto_self) {
  TempDir tmp;
  tmp.write("file.txt", "content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"file.txt", L"file.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_EQ(tmp.read("file.txt"), "content");
}

TEST(cp, cp_force_backup_allows_self_backup) {
  TempDir tmp;
  tmp.write("file.txt", "content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--force", L"--backup", L"file.txt", L"file.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("file.txt"), "content");
  EXPECT_EQ(tmp.read("file.txt~"), "content");
}

TEST(cp, cp_missing_dest_parent_fails) {
  TempDir tmp;
  tmp.write("source.txt", "content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"source.txt", L"missing\\dest.txt"});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "missing" / "dest.txt"));
}

TEST(cp, cp_update_skips_newer_destination) {
  TempDir tmp;
  tmp.write("source.txt", "source content");
  tmp.write("dest.txt", "newer destination");

  const auto now = std::filesystem::file_time_type::clock::now();
  std::filesystem::last_write_time(tmp.path / "source.txt",
                                   now - std::chrono::hours(2));
  std::filesystem::last_write_time(tmp.path / "dest.txt", now);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-u", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "newer destination");
}

TEST(cp, cp_update_overwrites_older_destination) {
  TempDir tmp;
  tmp.write("source.txt", "newer source");
  tmp.write("dest.txt", "old destination");

  const auto now = std::filesystem::file_time_type::clock::now();
  std::filesystem::last_write_time(tmp.path / "dest.txt",
                                   now - std::chrono::hours(2));
  std::filesystem::last_write_time(tmp.path / "source.txt", now);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--update", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "newer source");
}

// #1488 rust2 wiring: file operands stay LITERAL — the shell globs, the
// program does not (the wc-w6 echo/digest precedent, e7ddc432). GNU cp
// receives shell-expanded operands; `cp '*.txt' dest` is a stat failure.
// The 1.x body expanded wildcards itself, a GNU deviation the rust2 port
// does not carry.
TEST(cp, cp_wildcard_sources_expand) {
  TempDir tmp;
  tmp.write("a.txt", "alpha");
  tmp.write("b.txt", "beta");
  std::filesystem::create_directory(tmp.path / "dest_dir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"*.txt", L"dest_dir"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("cp: cannot stat '*.txt': No such file or "
                                 "directory") != std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dest_dir" / "a.txt"));
}

TEST(cp, cp_attributes_only_creates_missing_destination) {
  TempDir tmp;
  tmp.write("source.txt", "source content");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--attributes-only", L"source.txt", L"dest.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "dest.txt"));
  EXPECT_EQ(tmp.read("dest.txt"), "");
}

// [GNU 9.4] operand diagnostics must be byte-exact (uutils #995 family).
TEST(cp, cp_no_operands_reports_missing_file_operand) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "cp: missing file operand\n"
                 "Try 'cp --help' for more information.\n");
}

TEST(cp, cp_single_operand_reports_missing_destination) {
  TempDir tmp;
  tmp.write("only.txt", "x");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"only.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "cp: missing destination file operand after 'only.txt'\n"
                 "Try 'cp --help' for more information.\n");
}

TEST(cp, cp_multi_source_missing_target_reports_errno) {
  TempDir tmp;
  tmp.write("a.txt", "a");
  tmp.write("b.txt", "b");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"a.txt", L"b.txt", L"notdir"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text,
                 "cp: target 'notdir': No such file or directory\n");
}

TEST(cp, cp_directory_without_recursive_uses_gnu_wording) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "srcdir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"srcdir", L"dest"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text,
                 "cp: -r not specified; omitting directory 'srcdir'\n");
}

// [GNU] pristine 9.4 -n prints nothing on a fresh destination: the
// "non-portable" deprecation warning is the Ubuntu .deb's patch and does
// not occur in the pristine tree (#1879). -n is I_ALWAYS_NO, but a
// dest that does not exist is copied silently with rc 0.
TEST(cp, cp_no_clobber_fresh_destination_is_silent) {
  TempDir tmp;
  tmp.write("src.txt", "data");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-n", L"src.txt", L"out.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stderr_text, "");
  EXPECT_EQ(tmp.read("out.txt"), "data");
}

// [GNU] -Z/--context is a silent no-op on non-SELinux systems (#995).
TEST(cp, cp_context_option_is_silent_noop) {
  TempDir tmp;
  tmp.write("src.txt", "data");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-Z", L"src.txt", L"out.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_EQ(tmp.read("out.txt"), "data");
}

// [GNU copy.c] -s with a relative SOURCE refuses when DEST lands outside
// the current directory (#218/#274).
TEST(cp, cp_symbolic_link_relative_source_outside_cwd_fails) {
  TempDir tmp;
  tmp.write("f.txt", "data");
  std::filesystem::create_directory(tmp.path / "sub");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-s", L"f.txt", L"sub"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_NE(r.stderr_text.find(
                "can make relative symbolic links only in current directory"),
            std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "sub" / "f.txt"));
}

// --- Issue #1066 regression coverage ---

// [GNU] -d (--no-dereference --preserve=links) and -P recreate a symlink
// source as a link at the destination instead of copying the referenced
// file's contents (#1066).
TEST(cp, cp_no_dereference_recreates_symlink) {
  TempDir tmp;
  tmp.write("target.txt", "payload");

  std::error_code ec;
  std::filesystem::create_symlink(tmp.path / "target.txt", tmp.path / "link",
                                  ec);
  if (ec) {
    // Same skip policy as the ln symlink tests.
    std::cout
        << "  SKIPPED (requires administrator privileges for symbolic links)\n";
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-d", L"link", L"dest_d"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dest_d", ec)));

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"cp.exe", {L"-P", L"link", L"dest_p"});
  auto r2 = p2.run();
  EXPECT_EQ(r2.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dest_p", ec)));
}

// [GNU] symlinks inside a recursively copied tree stay symlinks under
// -d/-a (and plain -r) (#1066).
TEST(cp, cp_archive_preserves_symlinks_in_tree) {
  TempDir tmp;
  tmp.write("srcdir/real.txt", "content");

  std::error_code ec;
  std::filesystem::create_symlink(tmp.path / "srcdir" / "real.txt",
                                  tmp.path / "srcdir" / "link", ec);
  if (ec) {
    std::cout
        << "  SKIPPED (requires administrator privileges for symbolic links)\n";
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-a", L"srcdir", L"destdir"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("destdir/real.txt"), "content");
  EXPECT_TRUE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "destdir" / "link", ec)));
}

// [GNU] a dangling symlink source is recreated as a dangling link under -d.
TEST(cp, cp_no_dereference_recreates_dangling_symlink) {
  TempDir tmp;

  std::error_code ec;
  std::filesystem::create_symlink(tmp.path / "missing-target",
                                  tmp.path / "dangling", ec);
  if (ec) {
    std::cout
        << "  SKIPPED (requires administrator privileges for symbolic links)\n";
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-d", L"dangling", L"dest"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dest", ec)));
}

// [GNU] --reflink=auto silently falls back to a normal copy when the
// filesystem cannot clone (NTFS) (#1066). A bare --reflink is NOT
// auto: cp.c's REFLINK_OPTION case maps optarg == nullptr to
// REFLINK_ALWAYS, so the bare shape carries the always contract
// (clone, or fail with the diagnostic) pinned by the second half.
TEST(cp, cp_reflink_auto_falls_back_to_copy) {
  TempDir tmp;
  tmp.write("src.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--reflink=auto", L"src.txt", L"dest.txt"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.txt"), "payload");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"cp.exe", {L"--reflink", L"src.txt", L"dest2.txt"});
  auto r2 = p2.run();
  if (r2.exit_code != 0) {
    EXPECT_TRUE(
        r2.stderr_text.find("failed to clone 'dest2.txt' from 'src.txt'") !=
        std::string::npos);
  } else {
    EXPECT_EQ(tmp.read("dest2.txt"), "payload");
  }
}

// [GNU] --reflink=always must either clone (ReFS) or fail with the
// GNU-style "failed to clone 'd' from 's': Not supported" (#1066).
TEST(cp, cp_reflink_always_clones_or_reports) {
  TempDir tmp;
  tmp.write("src.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--reflink=always", L"src.txt", L"dest.txt"});
  auto r = p.run();

  if (r.exit_code != 0) {
    EXPECT_TRUE(
        r.stderr_text.find("failed to clone 'dest.txt' from 'src.txt'") !=
        std::string::npos);
  } else {
    EXPECT_EQ(tmp.read("dest.txt"), "payload");
  }
}

TEST(cp, cp_reflink_invalid_value_rejected) {
  TempDir tmp;
  tmp.write("src.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--reflink=bogus", L"src.txt", L"dest.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("invalid argument 'bogus' for '--reflink'") !=
              std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dest.txt"));
}

// [GNU] --sparse=auto on a dense source performs a normal copy (#1066).
TEST(cp, cp_sparse_auto_copies_normally) {
  TempDir tmp;
  tmp.write("src.bin", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--sparse=auto", L"src.bin", L"dest.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.bin"), "payload");
}

TEST(cp, cp_sparse_never_copies_normally) {
  TempDir tmp;
  tmp.write("src.bin", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--sparse=never", L"src.bin", L"dest.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.bin"), "payload");
}

// [GNU] --sparse=always marks the destination sparse and skips zero runs;
// on filesystems without sparse support the copy still succeeds (#1066).
TEST(cp, cp_sparse_always_writes_only_nonzero_extents) {
  TempDir tmp;

  std::string expected = "head";
  expected.append(128 * 1024, '\0');
  expected.append("tail");
  tmp.write("src.bin", expected);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--sparse=always", L"src.bin", L"dest.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest.bin"), expected);

  DWORD attrs = tmp.attrs("dest.bin");
  EXPECT_NE(attrs, INVALID_FILE_ATTRIBUTES);
  if (attrs != INVALID_FILE_ATTRIBUTES &&
      (attrs & FILE_ATTRIBUTE_SPARSE_FILE) == 0) {
    // Filesystem cannot mark files sparse (e.g. FAT32): the copy itself is
    // still correct, only the space saving is absent.
    std::cout << "  SKIPPED (filesystem does not support sparse files)\n";
    return;
  }

  // The zero run must not consume allocated clusters.
  ULARGE_INTEGER alloc{};
  alloc.LowPart = GetCompressedFileSizeW(
      (tmp.path / "dest.bin").wstring().c_str(), &alloc.HighPart);
  EXPECT_TRUE(alloc.QuadPart < expected.size());
}

TEST(cp, cp_sparse_invalid_value_rejected) {
  TempDir tmp;
  tmp.write("src.bin", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--sparse=bogus", L"src.bin", L"dest.bin"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("invalid argument 'bogus' for '--sparse'") !=
              std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dest.bin"));
}

// [GNU] --copy-contents reads a special file's contents; for our
// pseudo-devices that yields an empty destination (#1066).
TEST(cp, cp_copy_contents_dev_null_creates_empty_file) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--copy-contents", L"/dev/null", L"dest.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "dest.txt"));
  EXPECT_EQ(tmp.read("dest.txt"), "");
}

// [GNU] --path is a deprecated alias for --parents (#1066).
TEST(cp, cp_path_alias_behaves_like_parents) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "src" / "nested");
  std::filesystem::create_directory(tmp.path / "dest");
  tmp.write("src/nested/file.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--path", L"src/nested/file.txt", L"dest"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dest/src/nested/file.txt"), "payload");
}

// [GNU] with --parents the destination must be an existing directory
// (#1066).
TEST(cp, cp_parents_requires_directory_destination) {
  TempDir tmp;
  tmp.write("src.txt", "payload");
  tmp.write("notdir", "plain file");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--parents", L"src.txt", L"notdir"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find(
                  "with --parents, the destination must be a directory") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("notdir"), "plain file");

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"cp.exe", {L"--parents", L"src.txt", L"missing"});
  auto r2 = p2.run();

  EXPECT_EQ(r2.exit_code, 1);
  EXPECT_TRUE(r2.stderr_text.find(
                  "with --parents, the destination must be a directory") !=
              std::string::npos);
}

// [DIFFERS] #1101: NT resolves reparse-point link text with the Win32 path
// parser, which only accepts backslash separators. A relative -s source
// written with forward slashes (e.g. "./src.txt") used to be stored
// verbatim and failed native resolution with ERROR_INVALID_NAME.
TEST(cp, cp_symbolic_forward_slash_source_resolves_natively) {
  TempDir tmp;
  tmp.write("src.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-s", L"./src.txt", L"dest.txt"});
  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("cp -s stderr", r.stderr_text);

  if (r.exit_code != 0) {
    std::cout
        << "  SKIPPED (requires administrator privileges for symbolic links)\n";
    return;
  }
  EXPECT_EQ(r.exit_code, 0);

  std::error_code ec;
  auto stored =
      std::filesystem::read_symlink(tmp.path / L"dest.txt", ec).wstring();
  EXPECT_FALSE(ec);
  EXPECT_TRUE(stored.find(L'/') == std::wstring::npos);

  // CreateFileW on the plain path exercises native reparse resolution.
  HANDLE file = CreateFileW((tmp.path / L"dest.txt").wstring().c_str(),
                            GENERIC_READ, FILE_SHARE_READ, nullptr,
                            OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  EXPECT_NE(file, INVALID_HANDLE_VALUE);
  if (file != INVALID_HANDLE_VALUE) {
    char buffer[64] = {};
    DWORD read = 0;
    ReadFile(file, buffer, sizeof(buffer) - 1, &read, nullptr);
    CloseHandle(file);
    EXPECT_EQ_TEXT(std::string(buffer, read), "payload");
  }
}

namespace {

// C:/a/b -> /c/a/b and /cygdrive/c/a/b (MSYS drive dialects).
auto cp_slash_drive_form(const std::filesystem::path& path) -> std::wstring {
  std::wstring text = path.generic_wstring();
  std::wstring drive = text.substr(0, 1);
  drive[0] = static_cast<wchar_t>(
      std::tolower(static_cast<unsigned char>(drive[0])));
  return L"/" + drive + text.substr(2);
}

auto cp_cygdrive_form(const std::filesystem::path& path) -> std::wstring {
  std::wstring text = path.generic_wstring();
  std::wstring drive = text.substr(0, 1);
  drive[0] = static_cast<wchar_t>(
      std::tolower(static_cast<unsigned char>(drive[0])));
  return L"/cygdrive/" + drive + text.substr(2);
}

}  // namespace

// [GNU] cp operands are pathnames: the Windows drive form (C:/x), the MSYS
// drive form (/c/x) and the Cygwin prefix form (/cygdrive/c/x) denote the
// same file, so any dialect combination in one invocation must copy (GNU
// coreutils under MSYS accepts either; the runtime layer resolves the
// dialect before cp stats anything).  POSIX-form sources used to fail at
// the stat gate with "cannot stat ... No such file or directory" (#1145).
TEST(cp, cp_mixed_operand_dialects_all_succeed) {
  for (int variant = 0; variant < 9; ++variant) {
    TempDir tmp;
    tmp.write("src.txt", "payload");
    std::filesystem::path win_src = tmp.path / "src.txt";
    std::filesystem::path win_dst = tmp.path / "dst.txt";

    std::wstring src;
    switch (variant % 3) {
      case 0: src = win_src.generic_wstring(); break;
      case 1: src = cp_slash_drive_form(win_src); break;
      default: src = cp_cygdrive_form(win_src); break;
    }
    std::wstring dst;
    switch (variant / 3) {
      case 0: dst = win_dst.generic_wstring(); break;
      case 1: dst = cp_slash_drive_form(win_dst); break;
      default: dst = cp_cygdrive_form(win_dst); break;
    }

    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {src, dst});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(std::filesystem::exists(win_dst));
    EXPECT_EQ(tmp.read("dst.txt"), "payload");
  }
}

// [GNU] -r with POSIX-form source and destination directories copies the
// tree; the recursive enumeration used to miss children when the source
// was spelled in a drive dialect (#1145).
TEST(cp, cp_recursive_posix_dialect_source_and_dest) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "src" / "nested");
  tmp.write("src/f.txt", "root");
  tmp.write("src/nested/g.txt", "leaf");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe",
        {L"-r", cp_slash_drive_form(tmp.path / "src"),
         cp_slash_drive_form(tmp.path / "dst")});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("dst/f.txt"), "root");
  EXPECT_EQ(tmp.read("dst/nested/g.txt"), "leaf");
}

// [GNU] a SOURCE and DEST naming the same file fails with "'X' and 'Y' are
// the same file" instead of truncating it; both operands in mixed dialects
// must be recognized as one file (copy.c same_name) (#1145).
TEST(cp, cp_same_file_mixed_dialects_reports_error) {
  TempDir tmp;
  tmp.write("f.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe",
        {cp_slash_drive_form(tmp.path / "f.txt"),
         cp_cygdrive_form(tmp.path / "f.txt")});

  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("same file") != std::string::npos);
  EXPECT_EQ(tmp.read("f.txt"), "payload");
}

TEST(cp, cp_invented_dash_c_rejected_issue1355) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-c", L"a.txt", L"b.txt"});
  auto r = p.run();
  EXPECT_EXIT_CODE(r, 1);
  EXPECT_TRUE(r.stderr_text.find("invalid option -- 'c'") != std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "b.txt"));
}

TEST(cp, cp_context_forms_still_legal_issue1355) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--context", L"a.txt", L"b.txt"});
  auto r = p.run();
  EXPECT_EXIT_CODE(r, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "b.txt"));
}
TEST(cp, cp_interactive_1324_second_prompt_reads_own_line) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "dest");
  tmp.write("src1", "NEW1");
  tmp.write("src2", "NEW2");
  tmp.write("dest/src1", "OLD1");
  tmp.write("dest/src2", "OLD2");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("y\ny\n");
  p.add(L"cp.exe", {L"-i", L"src1", L"src2", L"dest"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // The first answer's newline must not auto-answer the second prompt
  // as "no" (#1324): both destinations are overwritten.
  EXPECT_EQ(tmp.read("dest/src1"), "NEW1");
  EXPECT_EQ(tmp.read("dest/src2"), "NEW2");
}
// [GNU] #1366: --parents grafts the source's full path under the target
// directory; a drive-letter absolute source is anchored at its drive root,
// not spliced in as a literal "Z:" relative component.
TEST(cp, issue1366_parents_drive_letter_absolute_source) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "sub");
  std::filesystem::create_directory(tmp.path / "dest");
  tmp.write("sub/src.txt", "src");

  std::wstring abs_src = (tmp.path / "sub" / "src.txt").wstring();
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--parents", L"-t", L"dest", abs_src});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Grafted path = dest + (absolute source minus its "X:" drive anchor).
  std::string graft_rel = "dest\\" + tmp.path.relative_path().string() +
                          "\\sub\\src.txt";
  EXPECT_EQ(tmp.read(graft_rel), "src");
  // The broken form would have created a literal drive-named directory.
  std::string drive = tmp.path.root_name().string();
  EXPECT_FALSE(
      std::filesystem::exists(tmp.path / "dest" / drive / "sub" / "src.txt"));
}

// [GNU] #1369: --reflink=always is clone-or-fail: when the volume cannot
// clone, the command fails AND leaves no destination behind.
TEST(cp, issue1369_reflink_always_failure_leaves_no_destination) {
  TempDir tmp;
  tmp.write("src.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--reflink=always", L"src.txt", L"dest.txt"});
  auto r = p.run();

  if (r.exit_code == 0) {
    // The volume cloned successfully; contents must match.
    EXPECT_EQ(tmp.read("dest.txt"), "payload");
  } else {
    EXPECT_TRUE(r.stderr_text.find("failed to clone 'dest.txt'") !=
                std::string::npos);
    std::error_code ec;
    (void)std::filesystem::symlink_status(tmp.path / "dest.txt", ec);
    EXPECT_TRUE(ec);  // no half-written destination remains
  }
}

// #1303: --ver is --suffix's value, not an ambiguous abbreviation:
// the copy succeeds instead of reporting ambiguity.
TEST(cp, cp_suffix_value_that_looks_like_abbreviation_is_not_expanded) {
  TempDir tmp;
  tmp.write("a.txt", "payload");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--suffix", L"--ver", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("b.txt"), "payload");
}


TEST(cp, cp_invented_progress_bar_rejected_issue1411) {
  // [GNU] cp has no -g/--progress-bar (#1411).
  TempDir tmp;
  tmp.write("a.txt", "a\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-g", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 1);
  EXPECT_TRUE(r.stderr_text.find("invalid option -- 'g'") != std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "b.txt"));

  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"cp.exe", {L"--progress-bar", L"a.txt", L"c.txt"});
  auto r2 = p2.run();

  EXPECT_EXIT_CODE(r2, 1);
  EXPECT_TRUE(r2.stderr_text.find("unrecognized option '--progress-bar'") !=
              std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "c.txt"));
}

TEST(cp, cp_debug_still_legal_issue1411) {
  TempDir tmp;
  tmp.write("a.txt", "a\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"--debug", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EXIT_CODE(r, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "b.txt"));
}

// #1434: the stream copy reconciles the copied byte count against the
// source size so a mid-stream read failure cannot exit 0 — the guard
// itself must never misfire on a complete copy. EOF is not an error at
// any size: empty, one byte, and multi-buffer files all copy byte-exact
// with exit 0. (Fault-injection pins for the read/flush arms themselves
// need a full-disk ramdisk; see audit E-4.)
TEST(cp, issue1434_stream_copy_completes_at_eof_sizes) {
  TempDir tmp;
  tmp.write("empty.txt", "");
  tmp.write("one.txt", "x");
  std::string big(3 * 1024 * 1024, '\0');
  for (size_t i = 0; i < big.size(); ++i) {
    big[i] = static_cast<char>('a' + (i % 26));
  }
  tmp.write("big.txt", big);

  const std::pair<std::wstring, std::string> cases[] = {
      {L"empty.txt", "empty.txt"},
      {L"one.txt", "one.txt"},
      {L"big.txt", "big.txt"},
  };
  for (const auto& [wide_name, name] : cases) {
    const std::wstring dest = wide_name + L".copy";
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {wide_name, dest});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_EQ(tmp.read(name + ".copy"), tmp.read(name));
  }
}

// #1435: the into-itself guard compares path identity, not operand
// strings. Equivalent spellings of "inside the source" — "./a", the
// case variant "A", an absolute forward-slash form — used to walk past
// the raw prefix test and self-nest to the depth cap, leaving a garbage
// tree. The discriminating asserts are the diagnostic and the absence
// of any created nesting (the depth cap also exits nonzero eventually).
TEST(cp, issue1435_self_copy_equivalent_spellings_rejected) {
  TempDir tmp;
  tmp.write("a/f.txt", "data");

  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {L"-r", L"a", L"./a"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_CONTAINS(r.stderr_text, "into itself");
    EXPECT_FALSE(std::filesystem::exists(tmp.path / "a" / "a"));
  }

  {
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {L"-r", L"a", L"A"});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_CONTAINS(r.stderr_text, "into itself");
    EXPECT_FALSE(std::filesystem::exists(tmp.path / "a" / "a"));
  }

  {
    std::wstring dest_abs = (tmp.path / "a" / "sub").wstring();
    for (auto& ch : dest_abs) {
      if (ch == L'\\') ch = L'/';
    }
    Pipeline p;
    p.set_cwd(tmp.wpath());
    p.add(L"cp.exe", {L"-r", L"a", dest_abs});
    auto r = p.run();
    EXPECT_NE(r.exit_code, 0);
    EXPECT_CONTAINS(r.stderr_text, "into itself");
    EXPECT_FALSE(std::filesystem::exists(tmp.path / "a" / "sub"));
  }
}

// #1435 control: an ordinary recursive copy to a sibling still works —
// the identity guard must not widen into refusing real copies.
TEST(cp, issue1435_sibling_copy_still_works) {
  TempDir tmp;
  tmp.write("a/f.txt", "data");
  tmp.write("a/sub/g.txt", "deep");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"a", L"b"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("b/f.txt"), "data");
  EXPECT_EQ(tmp.read("b/sub/g.txt"), "deep");
}

// ---------------------------------------------------------------------------
// Issue #1648: a negative answer at the -i prompt (including EOF) makes the
// copy fail with exit status 1 while the destination is left untouched.
// GNU coreutils 9.4 copy.c:2421-2431 (`return_val = interactive ==
// I_ALWAYS_SKIP;` — false for I_ASK_USER) and copy.c:1991-2015 overwrite_ok
// (yesno() is false on EOF); measured against the 9.4 oracle in WSL:
// `printf 'n\n' | cp -i a b` -> prompt on stderr, rc 1, b unchanged.
// ---------------------------------------------------------------------------
TEST(cp, issue1648_interactive_decline_exits_one) {
  TempDir tmp;
  tmp.write("a.txt", "NEW");
  tmp.write("b.txt", "OLD");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("n\n");
  p.add(L"cp.exe", {L"-i", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cp: overwrite 'b.txt'? ") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("b.txt"), "OLD");
}

TEST(cp, issue1648_interactive_eof_exits_one) {
  TempDir tmp;
  tmp.write("a.txt", "NEW");
  tmp.write("b.txt", "OLD");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("");
  p.add(L"cp.exe", {L"-i", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cp: overwrite 'b.txt'? ") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("b.txt"), "OLD");
}

TEST(cp, issue1648_interactive_accept_still_succeeds) {
  TempDir tmp;
  tmp.write("a.txt", "NEW");
  tmp.write("b.txt", "OLD");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("y\n");
  p.add(L"cp.exe", {L"-i", L"a.txt", L"b.txt"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("b.txt"), "NEW");
}

TEST(cp, issue1648_recursive_interactive_decline_exits_one) {
  TempDir tmp;
  tmp.write("src/f.txt", "NEW");
  tmp.write("dst/src/f.txt", "OLD");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("n\n");
  p.add(L"cp.exe", {L"-ri", L"src", L"dst"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ(tmp.read("dst/src/f.txt"), "OLD");
}

// ---------------------------------------------------------------------------
// Issue #1647: symbolic-link SOURCES.  The reported repro needs a genuine
// Windows symlink, which needs SeCreateSymbolicLinkPrivilege (or Developer
// Mode); the cells print SKIPPED when the host cannot create one.  Oracle:
// GNU coreutils 9.4 on the same tree (WSL drvfs exposes the NTFS link):
//   cp link out          -> rc 0, out is a regular file with the target bytes
//   cp -d link out       -> rc 0, out is a link with the same link text
//   cp dangling out      -> rc 1, "cannot stat 'dangling': No such file ..."
// A directory junction is the unprivileged equivalent for the destination
// case below (GNU copy.c:2170-2189 / dir_list ancestor walk).
// ---------------------------------------------------------------------------
namespace {

bool cp_create_file_symlink_or_skip(const std::filesystem::path& link,
                                    const std::filesystem::path& target) {
  DWORD flags = 0;
#ifdef SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
  flags |= SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
#endif
  if (CreateSymbolicLinkW(link.wstring().c_str(), target.wstring().c_str(),
                          flags)) {
    return true;
  }
  std::cout << "  SKIPPED (CreateSymbolicLinkW failed with error "
            << GetLastError() << ")\n";
  return false;
}

bool cp_create_directory_junction_or_skip(const std::filesystem::path& link,
                                          const std::filesystem::path& target) {
  std::wstring command = L"cmd /d /c mklink /j \"" + link.wstring() + L"\" \"" +
                         target.wstring() + L"\" >nul";
  if (_wsystem(command.c_str()) == 0) return true;
  std::cout << "  SKIPPED (mklink /j failed)\n";
  return false;
}

}  // namespace

TEST(cp, issue1647_file_symlink_source_dereferences_by_default) {
  TempDir tmp;
  tmp.write("a.txt", "A");
  if (!cp_create_file_symlink_or_skip(tmp.path / "link", tmp.path / "a.txt")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"link", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_regular_file(tmp.path / "out"));
  EXPECT_FALSE(std::filesystem::is_symlink(tmp.path / "out"));
  EXPECT_EQ(tmp.read("out"), "A");
}

TEST(cp, issue1647_file_symlink_source_no_dereference_recreates_link) {
  TempDir tmp;
  tmp.write("a.txt", "A");
  if (!cp_create_file_symlink_or_skip(tmp.path / "link", tmp.path / "a.txt")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-d", L"link", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_symlink(tmp.path / "out"));
  EXPECT_EQ(tmp.read("out"), "A");
}

TEST(cp, issue1647_dangling_symlink_source_reports_cannot_stat) {
  TempDir tmp;
  if (!cp_create_file_symlink_or_skip(tmp.path / "dangling",
                                     tmp.path / "missing.txt")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"dangling", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  // stat(2) follows the link: the diagnostic is cp's stat failure, not an
  // open failure on the link path.
  EXPECT_TRUE(r.stderr_text.find("cp: cannot stat 'dangling': No such file "
                                 "or directory") != std::string::npos);
  EXPECT_EQ(r.stderr_text.find("cannot open"), std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "out"));
}

TEST(cp, issue1647_recursive_copy_through_directory_junction_into_self_refused) {
  TempDir tmp;
  tmp.write("dir/f.txt", "F");
  if (!cp_create_directory_junction_or_skip(tmp.path / "dirlink",
                                            tmp.path / "dir")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"dir", L"dirlink"});
  auto r = p.run();

  // GNU: "cannot copy a directory, 'dir', into itself, 'dirlink/dir'".
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("into itself") != std::string::npos);
  // The guard must run before the destination is created: nothing may be
  // written through the junction (the old behaviour recursed to the depth
  // cap inside "dir" and still exited 0).
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dir" / "dir"));
  EXPECT_EQ(tmp.read("dir/f.txt"), "F");
}

// ---------------------------------------------------------------------------
// Issue #1647 (WSL DrvFs half) and #1693: link sources Win32 cannot traverse.
//
// WSL stores a POSIX symlink on a Windows volume as reparse tag 0xA000001D
// with a u32 version followed by the UTF-8 target.  Windows has no reader for
// that tag, so `cp link out` must resolve the stored target itself; the
// fixture needs no privilege (FSCTL_SET_REPARSE_POINT, the same shape the
// WSL checkout produces), so these cells run on every host.
//
// GNU oracle (coreutils 9.4, LC_ALL=C, on the same /mnt tree):
//   cp link out        -> rc 0, regular file with the target bytes
//   cp -L link out     -> rc 0, same
//   cp -d link out     -> rc 0, new link with the same target text
//   cp dangling out    -> rc 1, "cannot stat 'dangling': No such file ..."
//   cp -d dangling out -> rc 0, dangling link recreated
//   cp -r -H dirlink d -> rc 0, d is a real directory with the tree
//   cp -r dirlink d    -> rc 0, d is a link with the same target text
// ---------------------------------------------------------------------------
namespace {

constexpr DWORD kCpLxSymlinkTag = 0xA000001D;
constexpr DWORD kCpFctlSetReparsePoint = 0x000900A4;

// Create a genuine LX symlink (tag 0xA000001D) without WSL or privilege.
// link_is_directory pre-creates the placeholder so the link behaves like a
// directory entry to Win32 (FILE_ATTRIBUTE_DIRECTORY | REPARSE_POINT).
bool cp_create_lx_symlink_or_skip(const std::filesystem::path& link,
                                  std::string_view target_utf8,
                                  bool link_is_directory = false) {
  if (link_is_directory) {
    std::error_code ec;
    std::filesystem::create_directory(link, ec);
    if (ec) {
      std::cout << "  SKIPPED (LX placeholder directory failed)\n";
      return false;
    }
  }

  HANDLE handle = CreateFileW(
      link.wstring().c_str(), GENERIC_WRITE,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
      link_is_directory ? OPEN_EXISTING : CREATE_NEW,
      FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS, nullptr);
  if (handle == INVALID_HANDLE_VALUE) {
    std::cout << "  SKIPPED (LX reparse create failed with error "
              << GetLastError() << ")\n";
    return false;
  }

  const size_t data_len = 4 + target_utf8.size();
  std::vector<BYTE> buffer(8 + data_len, 0);
  std::memcpy(buffer.data(), &kCpLxSymlinkTag, sizeof(kCpLxSymlinkTag));
  const uint16_t data_len16 = static_cast<uint16_t>(data_len);
  std::memcpy(buffer.data() + 4, &data_len16, sizeof(data_len16));
  const uint32_t version = 2;
  std::memcpy(buffer.data() + 8, &version, sizeof(version));
  std::memcpy(buffer.data() + 12, target_utf8.data(), target_utf8.size());

  DWORD returned = 0;
  const BOOL ok = DeviceIoControl(handle, kCpFctlSetReparsePoint, buffer.data(),
                                  static_cast<DWORD>(buffer.size()), nullptr, 0,
                                  &returned, nullptr);
  const DWORD error = ok ? ERROR_SUCCESS : GetLastError();
  CloseHandle(handle);
  if (!ok) {
    std::cout << "  SKIPPED (LX reparse ioctl failed with error " << error
              << ")\n";
    return false;
  }
  return true;
}

// CreateSymbolicLinkW is the only recreation path; a host without
// SeCreateSymbolicLinkPrivilege (or Developer Mode) must still get GNU's
// "cannot create symbolic link" diagnostic.  The probe mirrors cp's own
// flags so the branch matches what the run under test can do.
bool cp_symlink_recreation_supported(const std::filesystem::path& dir,
                                     const std::filesystem::path& target) {
  DWORD flags = 0;
#ifdef SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
  flags |= SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
#endif
  const std::filesystem::path probe = dir / "capability-probe";
  if (!CreateSymbolicLinkW(probe.wstring().c_str(), target.wstring().c_str(),
                           flags)) {
    return false;
  }
  std::error_code ec;
  std::filesystem::remove(probe, ec);
  return true;
}

}  // namespace

TEST(cp, issue1647_lx_symlink_source_dereferences_by_default) {
  TempDir tmp;
  tmp.write("a.txt", "A\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "link", "a.txt")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"link", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_regular_file(tmp.path / "out"));
  EXPECT_FALSE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "out")));
  EXPECT_EQ(tmp.read("out"), "A\n");
}

TEST(cp, issue1647_lx_symlink_source_L_dereferences) {
  TempDir tmp;
  tmp.write("a.txt", "A\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "link", "a.txt")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-L", L"link", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_regular_file(tmp.path / "out"));
  EXPECT_EQ(tmp.read("out"), "A\n");
}

// Relative LX targets resolve against the LINK's directory, not cp's cwd.
TEST(cp, issue1647_lx_relative_target_resolves_against_link_directory) {
  TempDir tmp;
  tmp.write("dir/a.txt", "D\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "dir" / "link", "a.txt")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"dir/link", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(tmp.read("out"), "D\n");
}

TEST(cp, issue1647_lx_dangling_source_reports_cannot_stat) {
  TempDir tmp;
  if (!cp_create_lx_symlink_or_skip(tmp.path / "dangling", "missing-target")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"dangling", L"out"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("cp: cannot stat 'dangling': No such file "
                                 "or directory") != std::string::npos);
  EXPECT_EQ(r.stderr_text.find("cannot open"), std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "out"));
}

TEST(cp, issue1647_lx_no_dereference_recreates_link_or_reports_gnu_error) {
  TempDir tmp;
  tmp.write("a.txt", "A\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "link", "a.txt")) {
    return;
  }
  const bool can_link =
      cp_symlink_recreation_supported(tmp.path, tmp.path / "a.txt");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-d", L"link", L"out"});
  auto r = p.run();

  if (can_link) {
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(std::filesystem::is_symlink(
        std::filesystem::symlink_status(tmp.path / "out")));
    std::error_code ec;
    EXPECT_EQ(std::filesystem::read_symlink(tmp.path / "out", ec)
                  .generic_string(),
              "a.txt");
    EXPECT_EQ(tmp.read("out"), "A\n");
  } else {
    // GNU wording: "cannot create symbolic link 'dst' to 'src': <reason>".
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stderr_text.find("cannot create symbolic link 'out' to "
                                   "'link'") != std::string::npos);
    EXPECT_EQ(r.stderr_text.find("cannot open"), std::string::npos);
  }
}

TEST(cp, issue1647_lx_archive_dereference_modes) {
  TempDir tmp;
  tmp.write("a.txt", "A\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "link", "a.txt")) {
    return;
  }
  const bool can_link =
      cp_symlink_recreation_supported(tmp.path, tmp.path / "a.txt");

  // -a implies -d: recreate the link (or report the platform's inability).
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-a", L"link", L"out"});
  auto r = p.run();
  if (can_link) {
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(std::filesystem::is_symlink(
        std::filesystem::symlink_status(tmp.path / "out")));
  } else {
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stderr_text.find("cannot create symbolic link") !=
                std::string::npos);
  }

  // -P is the explicit spelling of the same no-dereference rule.
  Pipeline p2;
  p2.set_cwd(tmp.wpath());
  p2.add(L"cp.exe", {L"-P", L"link", L"out2"});
  auto r2 = p2.run();
  if (can_link) {
    EXPECT_EQ(r2.exit_code, 0);
    EXPECT_TRUE(std::filesystem::is_symlink(
        std::filesystem::symlink_status(tmp.path / "out2")));
  } else {
    EXPECT_EQ(r2.exit_code, 1);
    EXPECT_TRUE(r2.stderr_text.find("cannot create symbolic link") !=
                std::string::npos);
  }
}

// -L dereferences every link while walking a tree: files are copied, a
// directory link becomes a real directory, and a dangling link is the stat
// failure GNU reports (copy.c:2250-2253).
TEST(cp, issue1647_lx_recursive_tree_L_dereferences_links) {
  TempDir tmp;
  tmp.write("tree/a.txt", "A\n");
  tmp.write("tree/sub/f.txt", "F\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "tree" / "lnk_file", "a.txt")) {
    return;
  }
  if (!cp_create_lx_symlink_or_skip(tmp.path / "tree" / "lnk_dir", "sub",
                                    true)) {
    return;
  }
  if (!cp_create_lx_symlink_or_skip(tmp.path / "tree" / "lnk_dang",
                                    "missing")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"-L", L"tree", L"dst"});
  auto r = p.run();

  // GNU copies the live links, then fails the dangling one (rc=1).
  EXPECT_EQ(r.exit_code, 1);
  // The child is spelled by joining the operand with '/', the same GNU
  // shape the rust2 gate records; the 1.x body joined with '\'.
  EXPECT_TRUE(r.stderr_text.find("cannot stat 'tree") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("lnk_dang': No such file or directory") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("dst/lnk_file"), "A\n");
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dst" / "lnk_dir"));
  EXPECT_FALSE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dst" / "lnk_dir")));
  EXPECT_EQ(tmp.read("dst/lnk_dir/f.txt"), "F\n");
  EXPECT_EQ(tmp.read("dst/sub/f.txt"), "F\n");
}

// -r keeps links as links (GNU DEREF_UNDEFINED -> DEREF_NEVER, cp.c:1239).
TEST(cp, issue1647_lx_recursive_default_recreates_links) {
  TempDir tmp;
  tmp.write("tree/a.txt", "A\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "tree" / "lnk_file", "a.txt")) {
    return;
  }
  const bool can_link =
      cp_symlink_recreation_supported(tmp.path, tmp.path / "a.txt");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"tree", L"dst"});
  auto r = p.run();

  EXPECT_EQ(tmp.read("dst/a.txt"), "A\n");
  if (can_link) {
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(std::filesystem::is_symlink(
        std::filesystem::symlink_status(tmp.path / "dst" / "lnk_file")));
  } else {
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stderr_text.find("cannot create symbolic link") !=
                std::string::npos);
    EXPECT_EQ(r.stderr_text.find("cannot open"), std::string::npos);
  }
}

// Issue #1693: `cp -r -H <dir-link> dst` follows the command-line link and
// copies the tree (GNU should_dereference, copy.c:2151-2156; the source stat
// itself uses AT_SYMLINK_NOFOLLOW only for DEREF_NEVER, copy.c:2250).
// std::filesystem::create_symlink produces the file-flagged shape whose
// target is a directory — the exact fixture Windows CI failed on.
TEST(cp, issue1693_recursive_command_line_dir_symlink_follows_with_H) {
  TempDir tmp;
  tmp.write("dir/f.txt", "F\n");

  std::error_code ec;
  std::filesystem::create_symlink("dir", tmp.path / "linkdir", ec);
  if (ec) {
    std::cout
        << "  SKIPPED (requires administrator privileges for symbolic links)\n";
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"-H", L"linkdir", L"dstH"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dstH"));
  EXPECT_FALSE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dstH")));
  EXPECT_EQ(tmp.read("dstH/f.txt"), "F\n");
}

// Lock the twin: plain -r keeps the command-line link a link, so a future
// -H fix cannot leak into the default dispatch.
TEST(cp, issue1693_recursive_default_keeps_command_line_dir_link) {
  TempDir tmp;
  tmp.write("dir/f.txt", "F\n");

  std::error_code ec;
  std::filesystem::create_symlink("dir", tmp.path / "linkdir", ec);
  if (ec) {
    std::cout
        << "  SKIPPED (requires administrator privileges for symbolic links)\n";
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"linkdir", L"dstLD"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dstLD", ec)));
  EXPECT_EQ(std::filesystem::read_symlink(tmp.path / "dstLD", ec)
                .generic_string(),
            "dir");
}

// The unprivileged form of the same dispatch: a junction is a directory link
// Win32 can traverse, so this cell runs locally and pins that -H follows.
TEST(cp, issue1693_recursive_junction_command_line_link_follows_with_H) {
  TempDir tmp;
  tmp.write("dir/f.txt", "F\n");
  if (!cp_create_directory_junction_or_skip(tmp.path / "linkdir",
                                            tmp.path / "dir")) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"-H", L"linkdir", L"dstH"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dstH"));
  EXPECT_EQ(tmp.read("dstH/f.txt"), "F\n");
}

// Issue #1693 shape without needing symlink privilege: a LINK whose reparse
// point is file-shaped (no FILE_ATTRIBUTE_DIRECTORY) but whose target is a
// directory.  That is exactly what --no-dereference sees for a symlink made
// with std::filesystem::create_symlink("dir", ...); -H must stat the target
// and recurse, not try to open the link as a file.
TEST(cp, issue1693_file_shaped_directory_link_follows_with_H) {
  TempDir tmp;
  tmp.write("dir/f.txt", "F\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "linkdir", "dir",
                                    /*link_is_directory=*/false)) {
    return;
  }
  const DWORD link_attrs =
      GetFileAttributesW((tmp.path / "linkdir").c_str());
  EXPECT_TRUE(link_attrs != INVALID_FILE_ATTRIBUTES);
  EXPECT_EQ(link_attrs & FILE_ATTRIBUTE_DIRECTORY, 0u);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"-H", L"linkdir", L"dstH"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dstH"));
  EXPECT_FALSE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dstH")));
  EXPECT_EQ(tmp.read("dstH/f.txt"), "F\n");
}

// The LX shape of #1693: Win32 cannot traverse the tag at all, so -H must
// resolve the command-line link before walking it.
TEST(cp, issue1693_lx_directory_link_follows_with_H) {
  TempDir tmp;
  tmp.write("dir/f.txt", "F\n");
  if (!cp_create_lx_symlink_or_skip(tmp.path / "linkdir", "dir", true)) {
    return;
  }

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"-r", L"-H", L"linkdir", L"dstH"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::is_directory(tmp.path / "dstH"));
  EXPECT_FALSE(std::filesystem::is_symlink(
      std::filesystem::symlink_status(tmp.path / "dstH")));
  EXPECT_EQ(tmp.read("dstH/f.txt"), "F\n");
}

// ---------------------------------------------------------------------------
// Issue #1726: an explicit empty operand is a path, never the cwd. The
// Rust cp face already guards "" in Copier::api; this pin locks the
// command-level behavior (GNU 9.4: `cp "" dst` -> "cannot stat '': No
// such file or directory", rc 1) against a shared-layer regression.
// ---------------------------------------------------------------------------
TEST(cp, issue1726_empty_source_cannot_stat) {
  TempDir tmp;
  tmp.write("keep.txt", "keep");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cp.exe", {L"", L"dst.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "cp: cannot stat '': No such file or directory\n");
  EXPECT_TRUE(std::filesystem::exists(tmp.path / "keep.txt"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / "dst.txt"));
}

// [GNU] /dev/full fails the copy with ENOSPC while /dev/zero is a
// discarding destination (niubash#993 §5).
TEST(cp, cp_to_synthesized_devices) {
  TempDir tmp;
  tmp.write("src.txt", "payload");

  Pipeline full;
  full.set_cwd(tmp.wpath());
  full.add(L"cp.exe", {L"src.txt", L"/dev/full"});
  auto rf = full.run();
  EXPECT_NE(rf.exit_code, 0);
  EXPECT_TRUE(rf.stderr_text.find("No space left on device") !=
              std::string::npos);

  Pipeline zero;
  zero.set_cwd(tmp.wpath());
  zero.add(L"cp.exe", {L"src.txt", L"/dev/zero"});
  auto rz = zero.run();
  EXPECT_EQ(rz.exit_code, 0);
}
