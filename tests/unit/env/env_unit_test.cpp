#include "framework/winuxtest.h"

namespace {

auto system_cmd() -> std::wstring {
  wchar_t buffer[MAX_PATH]{};
  UINT len = GetSystemDirectoryW(buffer, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) return L"cmd.exe";
  std::wstring path(buffer, len);
  path += L"\\cmd.exe";
  return path;
}

auto csharp_compiler() -> std::wstring {
  wchar_t buffer[MAX_PATH]{};
  UINT len = GetWindowsDirectoryW(buffer, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) return L"csc.exe";
  std::wstring path(buffer, len);
  path += L"\\Microsoft.NET\\Framework64\\v4.0.30319\\csc.exe";
  return path;
}

auto write_argv0_helper(const TempDir& tmp) -> std::filesystem::path {
  auto source = tmp.path / "argv0check.cs";
  auto exe = tmp.path / "argv0check.exe";
  std::ofstream out(source, std::ios::binary);
  out << "using System;\n"
         "class P {\n"
         "  static void Main(string[] args) {\n"
         "    Console.WriteLine(Environment.GetCommandLineArgs()[0]);\n"
         "  }\n"
         "}\n";
  out.close();

  Pipeline build;
  build.set_cwd(tmp.wpath());
  build.add(csharp_compiler(),
            {L"/nologo", L"/out:argv0check.exe", L"argv0check.cs"});
  auto result = build.run();
  if (result.exit_code != 0 || !std::filesystem::exists(exe)) {
    return {};
  }
  return exe;
}

auto has_env_line(std::string_view output, std::string_view key,
                  std::string_view value) -> bool {
  std::string needle;
  needle.reserve(key.size() + value.size() + 2);
  needle.append(key);
  needle.push_back('=');
  needle.append(value);

  if (output == needle) return true;
  if (output.find(needle + "\n") == 0) return true;
  if (output.find("\n" + needle + "\n") != std::string::npos) return true;
  if (output.size() > needle.size() &&
      output.ends_with(std::string("\n") + needle)) {
    return true;
  }
  return false;
}

// env resolves the wrapped command through PATH alone (GNU execvp
// semantics), so PATH must lead with the staged bin dir: without it the
// child is whatever foreign <cmd>.exe the machine carries.
auto bin_dir_first_path() -> std::wstring {
  std::wstring path = ProjectPaths::detect_bin_dir().wstring();
  wchar_t inherited[32768];
  if (DWORD n = GetEnvironmentVariableW(L"PATH", inherited, 32768);
      n > 0 && n < 32768) {
    path += L";";
    path.append(inherited, n);
  }
  return path;
}

}  // namespace

TEST(env, env_lists_current) {
  Pipeline p;
  p.set_env(L"FOO", L"BAR");
  p.add(L"env.exe", {});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("FOO=BAR") != std::string::npos);
}

TEST(env, env_ignore_environment_and_set) {
  Pipeline p;
  p.set_env(L"SHOULD_NOT", L"SEE");
  p.add(L"env.exe", {L"-i", L"X=1"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("X=1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("SHOULD_NOT") == std::string::npos);
}

TEST(env, env_lone_dash_implies_ignore_environment) {
  Pipeline p;
  p.set_env(L"SHOULD_NOT", L"SEE");
  p.add(L"env.exe", {L"-", L"X=1"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(has_env_line(r.stdout_text, "X", "1"));
  EXPECT_TRUE(r.stdout_text.find("SHOULD_NOT") == std::string::npos);
}

TEST(env, env_unset_variable) {
  Pipeline p;
  p.set_env(L"KEEP", L"1");
  p.set_env(L"DROP", L"1");
  p.add(L"env.exe", {L"-u", L"DROP", L"KEEP=2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("DROP=") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("KEEP=2") != std::string::npos);
}

TEST(env, env_unset_can_be_repeated) {
  Pipeline p;
  p.set_env(L"DROP1", L"1");
  p.set_env(L"DROP2", L"1");
  p.set_env(L"KEEP", L"1");
  p.add(L"env.exe", {L"-u", L"DROP1", L"--unset", L"DROP2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("DROP1=") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("DROP2=") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("KEEP=1") != std::string::npos);
}

TEST(env, env_runs_command_with_assignment) {
  Pipeline p;
  p.add(L"env.exe", {L"FOO=BAR", system_cmd(), L"/C", L"echo", L"%FOO%"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("BAR") != std::string::npos);
}

TEST(env, env_file_loads_simple_assignments_for_printing) {
  TempDir tmp;
  tmp.write("vars.env", "A=1\n#comment\nC = spaced\nEMPTY=\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-f", L"vars.env"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(has_env_line(r.stdout_text, "A", "1"));
  EXPECT_TRUE(has_env_line(r.stdout_text, "C", "spaced"));
  EXPECT_TRUE(has_env_line(r.stdout_text, "EMPTY", ""));
}

TEST(env, env_file_applies_before_unset_and_cli_assignments) {
  TempDir tmp;
  tmp.write("vars.env", "A=1\nB=two\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-f", L"vars.env", L"-u", L"A", L"B=3"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(has_env_line(r.stdout_text, "A", "1"));
  EXPECT_TRUE(has_env_line(r.stdout_text, "B", "3"));
  EXPECT_FALSE(has_env_line(r.stdout_text, "B", "two"));
}

TEST(env, env_file_supplies_command_environment) {
  TempDir tmp;
  tmp.write("vars.env", "A=1\nB=two\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe",
        {L"-f", L"vars.env", system_cmd(), L"/C", L"echo", L"%A% %B%"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("1 two") != std::string::npos);
}

TEST(env, env_file_missing_path_reports_read_error) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-f", L"missing.env"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: cannot read env file 'missing.env': No such file or "
                 "directory\n");
}

TEST(env, env_file_directory_reports_is_a_directory) {
  TempDir tmp;
  tmp.mkdir("indir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"--file", L"indir"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: cannot read env file 'indir': Is a directory\n");
}

TEST(env, env_runs_command_with_empty_environment) {
  Pipeline p;
  p.set_env(L"SHOULD_NOT", L"SEE");
  p.add(L"env.exe",
        {L"-i", L"FOO=BAR", system_cmd(), L"/C", L"echo", L"%FOO%"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("BAR") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("SHOULD_NOT") == std::string::npos);
}

TEST(env, env_modified_path_is_used_for_command_lookup) {
  TempDir tmp;
  std::filesystem::copy_file(system_cmd(), tmp.path / "mycmd.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.add(L"env.exe",
        {L"-i", L"PATH=" + tmp.wpath(), L"mycmd", L"/C", L"echo", L"PATH_OK"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("PATH_OK") != std::string::npos);
}

TEST(env, env_null_with_command_reports_usage_error) {
  Pipeline p;
  p.add(L"env.exe", {L"--null", system_cmd(), L"/C", L"echo", L"ok"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 125);
  EXPECT_TRUE(r.stdout_text.empty());
  // [GNU] usage (EXIT_CANCELED) appends the try-help line (probed 9.4).
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: cannot specify --null (-0) with command\n"
                 "Try 'env --help' for more information.\n");
}

TEST(env, env_split_string_rejects_unterminated_quote) {
  Pipeline p;
  p.add(L"env.exe", {L"-S", L"cmd /C \"echo"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 125);
  EXPECT_TRUE(r.stderr_text.find("no terminating quote in -S string") !=
              std::string::npos);
}

TEST(env, env_split_string_treats_newlines_as_separators) {
  Pipeline p;
  p.add(L"env.exe", {L"-S", L"A=1\nB=2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("A=1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("B=2") != std::string::npos);
}

TEST(env, env_split_string_backslash_underscore_splits_arguments) {
  Pipeline p;
  p.add(L"env.exe", {L"-S", L"A=1\\_B=2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("A=1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("B=2") != std::string::npos);
}

TEST(env, env_split_string_double_quoted_backslash_underscore_becomes_space) {
  Pipeline p;
  p.add(L"env.exe", {L"-S", L"A=\"left\\_right\""});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("A=left right") != std::string::npos);
}

TEST(env, env_split_string_backslash_c_ignores_remaining_text) {
  Pipeline p;
  p.add(L"env.exe", {L"-S", L"A=1\\c B=2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("A=1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("B=2") == std::string::npos);
}

TEST(env, env_split_string_reparses_options_and_multiple_assignments) {
  Pipeline p;
  p.add(L"env.exe", {L"-S", L"-i A=1 B=2"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(has_env_line(r.stdout_text, "A", "1"));
  EXPECT_TRUE(has_env_line(r.stdout_text, "B", "2"));
  EXPECT_TRUE(r.stdout_text.find("PATH=") == std::string::npos);
}

TEST(env, env_split_string_reparsed_command_receives_assignments) {
  Pipeline p;
  p.add(L"env.exe",
        {L"-S", L"-i FOO=BAR", system_cmd(), L"/C", L"echo", L"%FOO%"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("BAR") != std::string::npos);
}

TEST(env, env_chdir_runs_command_in_directory) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "work");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-C", L"work", system_cmd(), L"/C", L"cd"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find((tmp.path / "work").string()) !=
              std::string::npos);
}

TEST(env, env_chdir_rejects_missing_directory) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"--chdir", L"missing", system_cmd(), L"/C", L"cd"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 125);
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: cannot change directory to 'missing': No such file or "
                 "directory\n");
}

TEST(env, env_chdir_requires_command) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "work");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-C", L"work"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 125);
  EXPECT_TRUE(r.stderr_text.find("must specify command with --chdir") !=
              std::string::npos);
  // [GNU] usage (EXIT_CANCELED) appends the try-help line (probed 9.4).
  EXPECT_TRUE(r.stderr_text.find("Try 'env --help' for more information.") !=
              std::string::npos);
}

TEST(env, env_chdir_last_occurrence_wins_across_aliases) {
  TempDir tmp;
  std::filesystem::create_directories(tmp.path / "work1");
  std::filesystem::create_directories(tmp.path / "work2");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe",
        {L"--chdir", L"work1", L"-C", L"work2", system_cmd(), L"/C", L"cd"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find((tmp.path / "work2").string()) !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find((tmp.path / "work1").string()) ==
              std::string::npos);
}

TEST(env, env_short_debug_flag_emits_diagnostics) {
  Pipeline p;
  p.add(L"env.exe", {L"-v", system_cmd(), L"/C", L"echo", L"ok"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("ok") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("executing: ") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("arg[0]= ") != std::string::npos);
}

TEST(env, env_debug_shows_overridden_argv0) {
  TempDir tmp;
  auto helper = write_argv0_helper(tmp);
  EXPECT_TRUE(!helper.empty());
  if (helper.empty()) return;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-v", L"--argv0", L"debug-name", L".\\argv0check.exe"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // [GNU] env.c uses quoteaf/quote: both lines are single-quoted.
  EXPECT_TRUE(r.stderr_text.find("argv0:     'debug-name'") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("arg[0]= 'debug-name'") != std::string::npos);
}

// [GNU] -vv is identical to -v: there is no extra verbosity level
// (env.c 'v' just sets dev_debug).
TEST(env, env_double_debug_traces_like_single_debug) {
  Pipeline p;
  p.add(L"env.exe", {L"-vv", system_cmd(), L"/C", L"echo", L"ok"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("executing: ") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("arg[0]= ") != std::string::npos);
}

TEST(env, env_mixed_debug_flags_accumulate_level) {
  Pipeline p;
  p.add(L"env.exe", {L"-v", L"--debug", system_cmd(), L"/C", L"echo", L"ok"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("executing: ") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("arg[0]= ") != std::string::npos);
}

TEST(env, env_argv0_overrides_child_command_line_argv0) {
  TempDir tmp;
  auto helper = write_argv0_helper(tmp);
  EXPECT_TRUE(!helper.empty());
  if (helper.empty()) return;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"--argv0", L"hijacked-name", L".\\argv0check.exe"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "hijacked-name\r\n");
}

TEST(env, env_argv0_last_occurrence_wins) {
  TempDir tmp;
  auto helper = write_argv0_helper(tmp);
  EXPECT_TRUE(!helper.empty());
  if (helper.empty()) return;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-a", L"first-name", L"--argv0", L"final-name",
                     L".\\argv0check.exe"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "final-name\r\n");
}

TEST(env, env_argv0_last_occurrence_wins_across_aliases) {
  TempDir tmp;
  auto helper = write_argv0_helper(tmp);
  EXPECT_TRUE(!helper.empty());
  if (helper.empty()) return;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"--argv0", L"first-name", L"-a", L"final-name",
                     L".\\argv0check.exe"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text, "final-name\r\n");
}

// [GNU] -S restarts the option scan after it expands, so a second -S token
// is scanned as the COMMAND "-S" (probed 9.4: `env -S A=first -S A=second`
// prints "env: '-S': No such file or directory", rc 127). The useful
// last-wins shape is a plain assignment operand after the split string.
TEST(env, env_split_string_last_occurrence_wins_across_aliases) {
  Pipeline p;
  // -i keeps the listing to exactly the two assignments; a bare dump would
  // carry the inherited block (and differ per machine).
  p.add(L"env.exe", {L"-i", L"--split-string", L"WXSPLIT=first",
                     L"WXSPLIT=second"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // The split assignment and the later operand are the same name, so the
  // later one replaces it in place: one line, the last value.
  EXPECT_EQ_TEXT(r.stdout_text, "WXSPLIT=second\n");
}

TEST(env, env_missing_command_reports_gnu_style_error_and_127) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"definitely-not-a-command"});

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("env missing command stderr", r.stderr_text);

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: 'definitely-not-a-command': No such file or directory\n");
}

TEST(env, env_ignore_environment_missing_command_reports_gnu_style_error) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"-i", L"definitely-not-a-command"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: 'definitely-not-a-command': No such file or directory\n");
}

TEST(env, env_non_executable_command_returns_126) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "not-executable");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L".\\not-executable"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 126);
  EXPECT_TRUE(r.stdout_text.empty());
  // The C++ string literal L".\\not-executable" is one backslash, which
  // gnulib's quote() leaves as-is inside the single quotes (probed 9.4:
  // `env .\\not-executable` -> "env: '.\\not-executable'" printed with a
  // single backslash).
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: '.\\not-executable': Permission denied\n");
}

TEST(env, env_argv0_non_executable_command_returns_126) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "not-executable");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"--argv0", L"fake-name", L".\\not-executable"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 126);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: '.\\not-executable': Permission denied\n");
}

TEST(env, env_invalid_option_returns_125_with_help_hint) {
  Pipeline p;
  p.add(L"env.exe", {L"--definitely-invalid"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 125);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: unrecognized option '--definitely-invalid'\n"
                 "Try 'env --help' for more information.\n");
}

namespace {

// #1230/#1275: the MSYS single-letter drive spelling of a native path
// ("D:\tmp\x" -> "/d/tmp/x"). env -f must resolve the operand through the
// shared normalize_api_operand boundary; the raw "/d/..." text decays to a
// cwd-drive-relative path and misses the named file.
auto drive_dialect_spelling(const std::filesystem::path& native)
    -> std::wstring {
  const std::wstring text = native.wstring();
  wchar_t drive = text[0];
  if (drive >= L'A' && drive <= L'Z') {
    drive = static_cast<wchar_t>(drive - L'A' + L'a');
  }
  std::wstring dialect;
  dialect.push_back(L'/');
  dialect.push_back(drive);
  for (size_t i = 2; i < text.size(); ++i) {
    dialect.push_back(text[i] == L'\\' ? L'/' : text[i]);
  }
  return dialect;
}

}  // namespace

TEST(env, env_file_drive_dialect_operand_resolves_named_drive) {
  TempDir tmp;
  TempDir cwd;
  tmp.write("vars.env", "WX_DIALECT_FILE=from_dialect\n");

  Pipeline p;
  p.set_cwd(cwd.wpath());
  p.add(L"env.exe", {L"-f", drive_dialect_spelling(tmp.path / "vars.env")});
  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("env stderr", r.stderr_text);
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(has_env_line(r.stdout_text, "WX_DIALECT_FILE", "from_dialect"));
}

// #1352: [GNU] -i starts from an empty environment block: the child
// receives exactly the command-line assignments, in the order given.
TEST(env, env_ignore_environment_child_block_exact_and_ordered) {
  TempDir tmp;
  // #1438: no env.exe entry in the default edition; the multicall binary
  // copied under the entry name dispatches the same way.
  std::filesystem::copy_file(
      ProjectPaths::entry_binary(L"env.exe"), tmp.path / "env.exe",
      std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_env(L"AMBIENT_LEAK", L"must-not-appear");
  p.add(L"env.exe", {L"-i", L"Z=1", L"A=2", L".\\env.exe"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "Z=1\nA=2\n");
  EXPECT_TRUE(r.stdout_text.find("AMBIENT_LEAK") == std::string::npos);
}

// #1352: [GNU] printed listings keep order too: inherited order is
// preserved and assignments append in command-line order instead of
// being re-sorted alphabetically.
TEST(env, env_listing_preserves_assignment_order) {
  Pipeline p;
  p.set_env(L"SHOULD_NOT", L"SEE");
  p.add(L"env.exe", {L"-i", L"B=2", L"A=1"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "B=2\nA=1\n");
}

// #1352: [GNU] a repeated assignment replaces the value at the first
// occurrence's position; it does not move or duplicate the entry.
TEST(env, env_duplicate_assignment_replaces_in_place) {
  Pipeline p;
  p.add(L"env.exe", {L"-i", L"X=1", L"Y=2", L"X=3"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "X=3\nY=2\n");
}

// #1352: [GNU] -u removes an entry without disturbing the relative
// order of the survivors. DROP comes from the inherited environment
// (GNU applies -u to the inherited block before assignments, and per
// #1353 an option after the first non-option argument is the utility
// name, not an env option).
TEST(env, env_unset_preserves_survivor_order) {
  Pipeline p;
  p.set_env(L"DROP", L"2");
  p.add(L"env.exe", {L"-u", L"DROP", L"KEEP1=1", L"KEEP2=3"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("DROP=") == std::string::npos);
  const size_t keep1 = r.stdout_text.find("KEEP1=1\n");
  const size_t keep2 = r.stdout_text.find("KEEP2=3\n");
  EXPECT_NE(keep1, std::string::npos);
  EXPECT_NE(keep2, std::string::npos);
  EXPECT_LT(keep1, keep2);
}

// #1353: [GNU] option processing stops at the first non-option
// argument: a path-form command launches, and dash tokens after it
// belong to the command, not to env.
TEST(env, env_path_form_command_runs_with_child_options) {
  TempDir tmp;
  std::filesystem::copy_file(std::filesystem::path(WINUXCMD_BIN_DIR) /
                                 "echo.exe",
                             tmp.path / "echo.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L".\\echo.exe", L"-n", L"hi"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hi");
}

TEST(env, env_options_after_assignment_belong_to_command) {
  TempDir tmp;
  std::filesystem::copy_file(std::filesystem::path(WINUXCMD_BIN_DIR) /
                                 "echo.exe",
                             tmp.path / "echo.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"A=1", L".\\echo.exe", L"-n", L"hi"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hi");
}

// #1353: [GNU] a dash token in the command position is the command to
// run (and simply not found), not an env option to reject with 125.
TEST(env, env_dash_token_after_assignment_is_command) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"env.exe", {L"FOO=1", L"-i"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 127);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_EQ_TEXT(r.stderr_text,
                 "env: '-i': No such file or directory\n");
}

// #1303: --version after the command name belongs to the command, not
// to env: `env echo.exe --version` prints echo's version, not env's.
TEST(env, env_wrapped_command_version_is_not_intercepted) {
  Pipeline p;
  // env resolves the wrapped command through PATH alone (GNU execvp
  // semantics; the application directory is deliberately not
  // searched), so PATH must lead with the staged bin dir: without it
  // the child is whatever foreign echo.exe the machine carries (on
  // the CI runner, Git's coreutils echo, whose banner reads
  // "echo (GNU coreutils)...") and the identity assertion below can
  // never see this package's echo.
  std::wstring path = ProjectPaths::detect_bin_dir().wstring();
  wchar_t inherited[32768];
  if (DWORD n = GetEnvironmentVariableW(L"PATH", inherited, 32768);
      n > 0 && n < 32768) {
    path += L";";
    path.append(inherited, n);
  }
  p.set_env(L"PATH", path);
  p.add(L"env.exe", {L"echo.exe", L"--version"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("echo (WinuxCmd)") != std::string::npos);
}

// #1303: env's option scan ends at the first non-option token, so an
// assignment ends it too: `env FOO=bar --help` treats --help as the
// command to run (which fails) instead of printing env's help.
TEST(env, env_option_scan_ends_at_first_assignment) {
  Pipeline p;
  p.add(L"env.exe", {L"FOO=bar", L"--help"});
  auto r = p.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.find("env: '--help':") != std::string::npos);
}

// #1839: env -a/--argv0 replaces the child's argv[0]. Suite applets are
// links of the same multicall binary, so the dispatcher falls back to the
// module filename (<cmd>.exe) when argv[0] names no registered command.
TEST(env, env_argv0_dispatches_multicall_suite_command) {
  Pipeline p;
  p.set_env(L"PATH", bin_dir_first_path());
  p.add(L"env.exe", {L"-a", L"myname", L"echo", L"hi"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hi\n");
}

TEST(env, env_argv0_long_form_dispatches_multicall_suite_command) {
  Pipeline p;
  p.set_env(L"PATH", bin_dir_first_path());
  p.add(L"env.exe", {L"--argv0=myname", L"echo", L"hi"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hi\n");
}

// #1839: the module-filename fallback needs no dispatcher hint in the
// child's environment. With -i and a single known variable, a leaked hint
// variable would show up as an extra line in printenv's output.
TEST(env, env_argv0_printenv_empty_environment_shows_no_dispatch_hint) {
  Pipeline p;
  p.set_env(L"PATH", bin_dir_first_path());
  p.add(L"env.exe", {L"-i", L"--argv0=myname", L"ONLY_VAR=1", L"printenv"});
  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("env -i argv0 printenv stderr", r.stderr_text);
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "ONLY_VAR=1\n");
}

TEST(env, env_argv0_printenv_dispatches_and_lists_environment) {
  Pipeline p;
  p.set_env(L"PATH", bin_dir_first_path());
  p.set_env(L"ENV_SENTINEL", L"present");
  p.add(L"env.exe", {L"-a", L"myname", L"printenv"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(has_env_line(r.stdout_text, "ENV_SENTINEL", "present"));
}

// #1839: the default edition ships no true.exe entry link, so stage the
// multicall binary under that name in a private PATH dir — the same shape
// an entry link has — and verify the argv[0] fallback still dispatches.
TEST(env, env_argv0_dispatches_staged_entry_name) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             tmp.path / "true.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-a", L"myname", L"true"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

// #1839: `env -a <x> winuxcmd <cmd>` launches winuxcmd.exe itself with a
// foreign argv[0]; the module stem "winuxcmd" routes back to the verb form.
TEST(env, env_argv0_dispatches_through_winuxcmd_verb_image) {
  Pipeline p;
  p.set_env(L"PATH", bin_dir_first_path());
  p.add(L"env.exe", {L"-a", L"myname", L"winuxcmd", L"echo", L"hi"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "hi\n");
}

// #1839: argv[0] stays authoritative while it names a registered command —
// `env -a echo printenv HOME` dispatches echo (the busybox argv[0] rule),
// not the printenv.exe image that was launched.
TEST(env, env_argv0_applet_name_takes_precedence_over_image) {
  Pipeline p;
  p.set_env(L"PATH", bin_dir_first_path());
  p.add(L"env.exe", {L"-a", L"echo", L"printenv", L"HOME"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "HOME\n");
}


// #1837: `env -i` with no assignments hands the child a zero-entry
// environment block.  On the installed 1.2.1 suite that launch failed
// for some applets (printenv, od, hostname, winuxcmd) with
// ERROR_INVALID_PARAMETER -- "env: failed to run command '<name>':
// Invalid argument", rc126 -- while any single block entry (even `A=`)
// made the same launch succeed.  These pins stage the applet entries in
// a temp dir on env's own process PATH (the block itself stays empty,
// so command resolution reads the process PATH exactly like the
// reported shape) and assert the launches succeed with the empty block.
TEST(env, env_empty_environment_block_launches_printenv) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"printenv.exe"),
                             tmp.path / "printenv.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-i", L"printenv"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("failed to run command") ==
              std::string::npos);
}

TEST(env, env_empty_environment_block_launches_hostname) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"hostname.exe"),
                             tmp.path / "hostname.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-i", L"hostname"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("failed to run command") ==
              std::string::npos);
}

TEST(env, env_empty_environment_block_launches_od) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"od.exe"),
                             tmp.path / "od.exe",
                             std::filesystem::copy_options::overwrite_existing);
  {
    std::ofstream out(tmp.path / "data.bin", std::ios::binary);
    out << "AB";
  }
  const std::wstring data_arg = (tmp.path / "data.bin").wstring();

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-i", L"od", L"-c", data_arg});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("A") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("failed to run command") ==
              std::string::npos);
}

TEST(env, env_empty_environment_block_launches_winuxcmd) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"winuxcmd.exe"),
                             tmp.path / "winuxcmd.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-i", L"winuxcmd", L"env"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("failed to run command") ==
              std::string::npos);
}

// #1837 / differential env/03 child half: the empty-name assignment is
// accepted and dropped from the child block (see build_environment_block),
// which leaves the child block empty; launching the child must still
// succeed instead of failing the spawn.
TEST(env, env_empty_name_assignment_child_block_launches) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"printenv.exe"),
                             tmp.path / "printenv.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-i", L"=x", L"printenv"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_TRUE(r.stderr_text.find("failed to run command") ==
              std::string::npos);
}

// #1838 / differential env/70: the child `env` is resolved by bare name
// through the entry-link set, so `env ... env` chains work end to end.
// The block carries the two assignments; resolution of the bare name
// reads env's process PATH (staged here), as in the shipped suite where
// usr/bin is on PATH.
TEST(env, env_nested_env_by_bare_name_prints_child_block) {
  TempDir tmp;
  std::filesystem::copy_file(ProjectPaths::entry_binary(L"env.exe"),
                             tmp.path / "env.exe",
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.set_env(L"PATH", tmp.wpath());
  p.add(L"env.exe", {L"-i", L"Z=1", L"A=2", L"env"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "Z=1\nA=2\n");
}
