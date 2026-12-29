
#include "framework/winuxtest.h"

TEST(cygpath, default_converts_windows_path_to_unix) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"C:\\Users\\Alice\\Documents"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "/c/Users/Alice/Documents\n");
}

TEST(cygpath, explicit_windows_and_mixed_modes_convert_posix_drive_paths) {
  Pipeline windows;
  windows.add(L"cygpath.exe", {L"-w", L"/c/Users/Alice/Documents"});
  auto windows_result = windows.run();

  EXPECT_EQ(windows_result.exit_code, 0);
  EXPECT_EQ_TEXT(windows_result.stdout_text, "C:\\Users\\Alice\\Documents\n");

  Pipeline mixed;
  mixed.add(L"cygpath.exe", {L"-m", L"/c/Users/Alice/Documents"});
  auto mixed_result = mixed.run();

  EXPECT_EQ(mixed_result.exit_code, 0);
  EXPECT_EQ_TEXT(mixed_result.stdout_text, "C:/Users/Alice/Documents\n");
}

TEST(cygpath, type_option_selects_output_mode) {
  Pipeline unix_mode;
  unix_mode.add(L"cygpath.exe",
                {L"--type=unix", L"C:\\Users\\Alice\\Documents"});
  auto unix_result = unix_mode.run();

  EXPECT_EQ(unix_result.exit_code, 0);
  EXPECT_EQ_TEXT(unix_result.stdout_text, "/c/Users/Alice/Documents\n");

  Pipeline mixed_mode;
  mixed_mode.add(L"cygpath.exe",
                 {L"--type", L"mixed", L"/c/Users/Alice/Documents"});
  auto mixed_result = mixed_mode.run();

  EXPECT_EQ(mixed_result.exit_code, 0);
  EXPECT_EQ_TEXT(mixed_result.stdout_text, "C:/Users/Alice/Documents\n");
}

TEST(cygpath, path_list_conversion_uses_platform_separators) {
  Pipeline to_unix;
  to_unix.add(L"cygpath.exe", {L"-p", L"-u", L"C:\\A;D:\\B"});
  auto unix_result = to_unix.run();

  EXPECT_EQ(unix_result.exit_code, 0);
  EXPECT_EQ_TEXT(unix_result.stdout_text, "/c/A:/d/B\n");

  Pipeline to_windows;
  to_windows.add(L"cygpath.exe", {L"-p", L"-w", L"/c/A:/d/B"});
  auto windows_result = to_windows.run();

  EXPECT_EQ(windows_result.exit_code, 0);
  EXPECT_EQ_TEXT(windows_result.stdout_text, "C:\\A;D:\\B\n");
}

TEST(cygpath, path_list_mixed_mode_uses_semicolon_and_forward_slashes) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"-p", L"-m", L"/c/A:/d/B"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "C:/A;D:/B\n");
}

TEST(cygpath, conflicting_output_modes_are_rejected) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"-u", L"-w", L"C:\\A"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "Usage: cygpath (-d|-m|-u|-w|-t TYPE)");
}

TEST(cygpath, option_lines_in_file_apply_issue1954) {
  TempDir tmp;
  tmp.write("opts.txt", "-w /c/A\n-u C:\\B\nfoo\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cygpath.exe", {L"--option", L"-f", L"opts.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "C:\\A\n/c/B\nfoo\n");
}

TEST(cygpath, ignore_allows_missing_operands) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"--ignore"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "");
}

TEST(cygpath, file_option_reads_paths_line_by_line) {
  TempDir tmp;
  tmp.write("paths.txt", "C:\\A\nD:\\B\r\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cygpath.exe", {L"-f", L"paths.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // Newline normalization would hide a dropped CR from the second name.
  EXPECT_EQ(r.stdout_text, "/c/A\n/d/B\r\n");
}

TEST(cygpath, proc_cygdrive_uses_cygwin_style_prefix) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"-U", L"C:\\Users\\Alice"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "/proc/cygdrive/c/Users/Alice\n");
}

TEST(cygpath, mode_reports_native_binmode) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"-M", L"C:\\A"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "C:\\A: binary\n");
}

TEST(cygpath, special_folder_options_emit_paths) {
  Pipeline p;
  p.add(L"cygpath.exe", {L"-W"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "/");
}

// #1364 (enclave rule): with a shell root configured, `cygpath -w /` prints
// the payload root; the drive spelling `/c` still prints the drive root.
TEST(cygpath, shell_root_bare_slash_converts_to_payload_root_issue1364) {
  TempDir payload;

  Pipeline p;
  p.set_env(L"WINUXSH_ROOT", payload.wpath());
  p.add(L"cygpath.exe", {L"-w", L"/"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, payload.path.string() + "\n");

  Pipeline drive;
  drive.set_env(L"WINUXSH_ROOT", payload.wpath());
  drive.add(L"cygpath.exe", {L"-w", L"/c"});
  auto drive_result = drive.run();
  EXPECT_EQ(drive_result.exit_code, 0);
  EXPECT_EQ_TEXT(drive_result.stdout_text, "C:\\\n");
}

// #1385 (display side of the -u direction): with a shell root configured, a
// native path under the payload root converts to its shell-namespace
// spelling, not to the /z/... drive spelling the raw drive fold would emit;
// native paths under no shell mount keep the drive spelling.
TEST(cygpath, shell_root_native_path_converts_to_shell_spelling_issue1385) {
  TempDir payload;
  std::filesystem::create_directories(payload.path / L"sub");

  Pipeline root_itself;
  root_itself.set_env(L"WINUXSH_ROOT", payload.wpath());
  root_itself.add(L"cygpath.exe", {L"-u", payload.path.wstring()});
  auto root_result = root_itself.run();
  EXPECT_EQ(root_result.exit_code, 0);
  EXPECT_EQ_TEXT(root_result.stdout_text, "/\n");

  Pipeline under_root;
  under_root.set_env(L"WINUXSH_ROOT", payload.wpath());
  under_root.add(L"cygpath.exe", {L"-u", (payload.path / L"sub").wstring()});
  auto under_result = under_root.run();
  EXPECT_EQ(under_result.exit_code, 0);
  EXPECT_EQ_TEXT(under_result.stdout_text, "/sub\n");

  // A native path under no shell mount keeps the drive spelling.
  Pipeline outside;
  outside.set_env(L"WINUXSH_ROOT", payload.wpath());
  outside.add(L"cygpath.exe", {L"-u", L"C:\\Program Files\\Tools"});
  auto outside_result = outside.run();
  EXPECT_EQ(outside_result.exit_code, 0);
  EXPECT_EQ_TEXT(outside_result.stdout_text, "/c/Program Files/Tools\n");
}

TEST(cygpath, form_options_require_windows_output_issue1954) {
  const std::vector<std::vector<std::wstring>> rejected = {
      {L"-u", L"-d", L"x"}, {L"-u", L"-s", L"x"}, {L"-w", L"-l", L"-s", L"x"},
      {L"-M", L"-w", L"x"}, {L"-r", L"-m", L"x"}, {L"-t", L"bogus", L"x"},
  };
  for (const auto &args : rejected) {
    Pipeline p;
    p.add(L"cygpath.exe", args);
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 1);
    EXPECT_CONTAINS(r.stderr_text, "Usage: cygpath");
  }

  Pipeline no_arguments;
  no_arguments.add(L"cygpath.exe", {});
  auto r = no_arguments.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "Usage: cygpath");
}

TEST(cygpath, root_local_and_close_options_issue1954) {
  Pipeline root_local;
  root_local.add(L"cygpath.exe", {L"-r", L"-w", L"/c/A"});
  auto r = root_local.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "\\\\?\\C:\\A\n");

  Pipeline close_handle;
  close_handle.add(L"cygpath.exe",
                   {L"-c", L"0", L"-C", L"UTF8", L"-w", L"/c/A"});
  auto closed = close_handle.run();
  EXPECT_EQ(closed.exit_code, 0);
  EXPECT_EQ_TEXT(closed.stdout_text, "C:\\A\n");
}

TEST(cygpath, system_folders_take_last_option_and_no_names_issue1954) {
  Pipeline windir;
  windir.add(L"cygpath.exe", {L"-w", L"-W"});
  auto expected = windir.run();

  // 0x24 is CSIDL_WINDOWS; -F comes last, so -S is ignored.
  Pipeline by_id;
  by_id.add(L"cygpath.exe", {L"-w", L"-S", L"-F", L"0x24"});
  auto actual = by_id.run();
  EXPECT_EQ(actual.exit_code, 0);
  EXPECT_EQ(actual.stdout_text.size(), expected.stdout_text.size());

  Pipeline with_name;
  with_name.add(L"cygpath.exe", {L"-W", L"extra"});
  auto rejected = with_name.run();
  EXPECT_EQ(rejected.exit_code, 1);
  EXPECT_CONTAINS(rejected.stderr_text, "Usage: cygpath");
}

TEST(cygpath, posix_and_proc_cygdrive_inputs_issue1954) {
  Pipeline absolute;
  absolute.add(L"cygpath.exe", {L"-a", L"/usr/bin"});
  auto kept = absolute.run();
  EXPECT_EQ_TEXT(kept.stdout_text, "/usr/bin\n");

  Pipeline proc;
  proc.add(L"cygpath.exe", {L"-w", L"/proc/cygdrive/c/x"});
  auto restored = proc.run();
  EXPECT_EQ_TEXT(restored.stdout_text, "C:\\x\n");
}

TEST(cygpath, file_open_failure_and_extra_operand_issue1954) {
  TempDir tmp;
  tmp.write("paths.txt", "C:\\A\n");

  Pipeline missing;
  missing.set_cwd(tmp.wpath());
  missing.add(L"cygpath.exe", {L"-f", L"absent.txt"});
  auto r = missing.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "cygpath: No such file or directory");

  Pipeline extra;
  extra.set_cwd(tmp.wpath());
  extra.add(L"cygpath.exe", {L"-f", L"paths.txt", L"more"});
  auto rejected = extra.run();
  EXPECT_EQ(rejected.exit_code, 1);
  EXPECT_CONTAINS(rejected.stderr_text, "Usage: cygpath");
}

TEST(cygpath, clustered_file_option_reads_stdin_issue1954) {
  Pipeline p;
  p.set_stdin("/c/A\n/d/B\n");
  p.add(L"cygpath.exe", {L"-wf-"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "C:\\A\nD:\\B\n");
}
