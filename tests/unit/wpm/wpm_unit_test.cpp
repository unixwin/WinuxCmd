// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

namespace {

auto build_winuxcmd_path() -> std::filesystem::path {
  const auto build_dir = std::filesystem::path(WINUXCMD_BIN_DIR);
  const auto installed = build_dir / L"usr" / L"bin" / L"winuxcmd.exe";
  if (std::filesystem::is_regular_file(installed)) return installed;
  return build_dir / L"winuxcmd.exe";
}

auto canonical_bin_dir(const std::filesystem::path& root)
    -> std::filesystem::path {
  return root / L"usr" / L"bin";
}

auto canonical_exe(const std::filesystem::path& root, const wchar_t* name)
    -> std::filesystem::path {
  return canonical_bin_dir(root) / name;
}

auto current_arch_key() -> std::string {
#if defined(_M_ARM64) || defined(__aarch64__)
  return "windows-arm64";
#else
  return "windows-x64";
#endif
}

auto widen_ascii(const std::string& text) -> std::wstring {
  return std::wstring(text.begin(), text.end());
}

auto file_url(std::filesystem::path path) -> std::string {
  auto text = path.string();
  std::ranges::replace(text, '\\', '/');
  return "file://" + text;
}

auto sha256_file_hex(const std::filesystem::path& path) -> std::string {
  auto result = run_command(build_winuxcmd_path().wstring(),
                            {L"sha256sum", path.wstring()});
  if (result.exit_code != 0 || result.stdout_text.size() < 64) return "";
  return result.stdout_text.substr(0, 64);
}

auto exe_index_json(const std::filesystem::path& artifact_path,
                    const std::string& package, const std::string& version,
                    const std::string& sha256) -> std::string {
  return "{\n"
         "  \"schema\": 1,\n"
         "  \"name\": \"fixture\",\n"
         "  \"version\": \"fixture-exe-index\",\n"
         "  \"packages\": [\n"
         "    {\n"
         "      \"name\": \"" +
         package +
         "\",\n"
         "      \"version\": \"" +
         version +
         "\",\n"
         "      \"description\": \"Local fixture executable\",\n"
         "      \"kind\": \"external\",\n"
         "      \"artifacts\": {\n"
         "        \"" +
         current_arch_key() +
         "\": {\n"
         "          \"type\": \"exe\",\n"
         "          \"sha256\": \"" +
         sha256 +
         "\",\n"
         "          \"urls\": [\"" +
         file_url(artifact_path) +
         "\"],\n"
         "          \"files\": [{\"from\":\"bin/" +
         package +
         ".exe\"}]\n"
         "        }\n"
         "      }\n"
         "    }\n"
         "  ]\n"
         "}\n";
}

auto install_fixture_index_json(const std::filesystem::path& artifact_path)
    -> std::string {
  return exe_index_json(artifact_path, "jq", "1.0.0",
                        "5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                        "a1e090af291226f322");
}

auto catalog_fixture_index_json() -> std::string {
  return "{\n"
         "  \"schema\": 1,\n"
         "  \"name\": \"fixture\",\n"
         "  \"version\": \"fixture-catalog\",\n"
         "  \"packages\": [\n"
         "    {\"name\":\"winuxcmd\",\"version\":\"0.13.1\","
         "\"description\":\"WinuxCmd core command set\",\"kind\":\"core\","
         "\"commands\":[\"winuxcmd\",\"wpm\"],\"artifacts\":{\"" +
         current_arch_key() +
         "\":{\"type\":\"zip\",\"sha256\":\"present\","
         "\"urls\":[\"https://example.invalid/winuxcmd.zip\"],"
         "\"files\":[{\"from\":\"winuxcmd.exe\"}]}}},\n"
         "    {\"name\":\"gawk\",\"version\":\"\","
         "\"description\":\"GNU awk placeholder\",\"kind\":\"external\","
         "\"category\":\"text\",\"commands\":[\"gawk\",\"awk\"],"
         "\"artifacts\":{}},\n"
         "    {\"name\":\"jq\",\"version\":\"1.8.2\","
         "\"description\":\"Command-line JSON processor.\","
         "\"kind\":\"external\",\"category\":\"data\","
         "\"commands\":[\"jq\"],\"artifacts\":{\"" +
         current_arch_key() +
         "\":{\"type\":\"exe\",\"sha256\":\"present\","
         "\"urls\":[\"https://example.invalid/jq.exe\"],"
         "\"files\":[{\"from\":\"jq.exe\"}]}}},\n"
         "    {\"name\":\"ripgrep\",\"version\":\"15.2.0\","
         "\"description\":\"Fast recursive search tool.\","
         "\"kind\":\"external\",\"category\":\"search\","
         "\"commands\":[\"rg\"],\"artifacts\":{\"" +
         current_arch_key() +
         "\":{\"type\":\"zip\",\"sha256\":\"present\","
         "\"urls\":[\"https://example.invalid/rg.zip\"],"
         "\"files\":[{\"from\":\"rg.exe\"}]}}},\n"
         "    {\"name\":\"fd\",\"version\":\"10.4.2\","
         "\"description\":\"Fast user-friendly file finder.\","
         "\"kind\":\"external\",\"category\":\"search\","
         "\"commands\":[\"fd\"],\"artifacts\":{\"" +
         current_arch_key() +
         "\":{\"type\":\"zip\",\"sha256\":\"present\","
         "\"urls\":[\"https://example.invalid/fd.zip\"],"
         "\"files\":[{\"from\":\"fd.exe\"}]}}},\n"
         "    {\"name\":\"sd\",\"version\":\"1.1.0\","
         "\"description\":\"Intuitive find-and-replace command.\","
         "\"kind\":\"external\",\"category\":\"text\","
         "\"commands\":[\"sd\"],\"artifacts\":{\"" +
         current_arch_key() +
         "\":{\"type\":\"zip\",\"sha256\":\"present\","
         "\"urls\":[\"https://example.invalid/sd.zip\"],"
         "\"files\":[{\"from\":\"sd.exe\"}]}}}\n"
         "  ]\n"
         "}\n";
}

auto winuxcmd_update_fixture_index_json(
    const std::filesystem::path& artifact_path) -> std::string {
  return "{\n"
         "  \"schema\": 1,\n"
         "  \"name\": \"fixture\",\n"
         "  \"version\": \"fixture-winuxcmd-update\",\n"
         "  \"packages\": [\n"
         "    {\n"
         "      \"name\": \"winuxcmd\",\n"
         "      \"version\": \"99.0.0\",\n"
         "      \"description\": \"WinuxCmd update fixture\",\n"
         "      \"kind\": \"external\",\n"
         "      \"commands\": [\"winuxcmd\", \"wpm\"],\n"
         "      \"artifacts\": {\n"
         "        \"" +
         current_arch_key() +
         "\": {\n"
         "          \"type\": \"exe\",\n"
         "          \"sha256\": "
         "\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38a1e090af291226f322\","
         "\n"
         "          \"urls\": [\"" +
         file_url(artifact_path) +
         "\"],\n"
         "          \"files\": [{\"from\":\"winuxcmd.exe\","
         "\"to\":\"winuxcmd.exe\"}]\n"
         "        }\n"
         "      }\n"
         "    }\n"
         "  ]\n"
         "}\n";
}

auto same_file(const std::filesystem::path& a, const std::filesystem::path& b)
    -> bool {
  HANDLE ha =
      CreateFileW(a.wstring().c_str(), FILE_READ_ATTRIBUTES,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  HANDLE hb =
      CreateFileW(b.wstring().c_str(), FILE_READ_ATTRIBUTES,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (ha == INVALID_HANDLE_VALUE || hb == INVALID_HANDLE_VALUE) {
    if (ha != INVALID_HANDLE_VALUE) CloseHandle(ha);
    if (hb != INVALID_HANDLE_VALUE) CloseHandle(hb);
    return false;
  }
  BY_HANDLE_FILE_INFORMATION ia{};
  BY_HANDLE_FILE_INFORMATION ib{};
  bool ok = GetFileInformationByHandle(ha, &ia) != 0 &&
            GetFileInformationByHandle(hb, &ib) != 0;
  CloseHandle(ha);
  CloseHandle(hb);
  return ok && ia.dwVolumeSerialNumber == ib.dwVolumeSerialNumber &&
         ia.nFileIndexHigh == ib.nFileIndexHigh &&
         ia.nFileIndexLow == ib.nFileIndexLow;
}

// Mirrors the receipt `wpm install` writes under .wpm/installed/<name>.json.
// wpm only reports "already installed" when this receipt exists; destination
// files without one are treated as foreign and require --force. Fixtures that
// pre-place files in usr/bin must write a receipt to simulate a real prior
// install rather than a same-named file from another source.
auto install_receipt_json(const std::filesystem::path& root,
                          const std::string& name, const std::string& version,
                          const std::string& sha256) -> std::string {
  const auto destination =
      (canonical_bin_dir(root) / (name + ".exe")).generic_string();
  return "{\n"
         "  \"name\": \"" +
         name +
         "\",\n"
         "  \"version\": \"" +
         version +
         "\",\n"
         "  \"sha256\": \"" +
         sha256 +
         "\",\n"
         "  \"layout\": \"flat\",\n"
         "  \"destinations\": [\"" +
         destination +
         "\"]\n"
         "}\n";
}

}  // namespace

TEST(wpm, wpm_hardlink_entrypoint_reports_version) {
  Pipeline p;
  p.add(L"wpm.exe", {L"version"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("wpm 0.4.0") != std::string::npos);
}

TEST(wpm, wpm_help_matches_plain_usage) {
  Pipeline plain;
  plain.add(L"wpm.exe", {});
  auto plain_result = plain.run();

  Pipeline help;
  help.add(L"wpm.exe", {L"--help"});
  auto help_result = help.run();

  EXPECT_EQ(plain_result.exit_code, 0);
  EXPECT_EQ(help_result.exit_code, 0);
  EXPECT_EQ_TEXT(help_result.stdout_text, plain_result.stdout_text);
  EXPECT_TRUE(help_result.stdout_text.find("Usage: wpm <command> [args] "
                                           "[options]") != std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("Commands:") != std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("Options:") != std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("clean [cache|staging|all]") !=
              std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("cache clean [cache|staging|all]") !=
              std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("source list|use|add|region|test") !=
              std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("export [--plain]") !=
              std::string::npos);
  EXPECT_TRUE(help_result.stdout_text.find("restore <file>") !=
              std::string::npos);
  EXPECT_CONTAINS(help_result.stdout_text, "Home: <https://unixwin.dev>");
}

TEST(wpm, wpm_standard_version_uses_wpm_version) {
  Pipeline p;
  p.add(L"wpm.exe", {L"--version"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "wpm 0.4.0\n");
}

TEST(wpm, wpm_install_without_package_shows_usage) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"install"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("wpm: usage: wpm install <package>...") !=
              std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("unknown command") == std::string::npos);
}

TEST(wpm, wpm_links_list_includes_internal_tool) {
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"links", L"list"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("wpm") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("ls") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("jq") == std::string::npos);
}

TEST(wpm, wpm_index_status_uses_builtin_index_offline) {
  TempDir tmp;
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"index", L"status", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("WPM index") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("packages:") != std::string::npos);
}

TEST(wpm, wpm_sources_prefer_builtin_urls_over_stale_local_index) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"stale\",\n"
            "  \"version\": \"stale-1\",\n"
            "  \"sources\": [\n"
            "    {\n"
            "      \"name\": \"official-github-raw\",\n"
            "      \"region\": \"global\",\n"
            "      \"priority\": 10,\n"
            "      \"index_urls\": [\n"
            "        "
            "\"https://raw.githubusercontent.com/unixwin/WinuxCmd/main/"
            "wpm-source/index.json\"\n"
            "      ]\n"
            "    }\n"
            "  ],\n"
            "  \"packages\": []\n"
            "}\n");

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"source", L"list", L"-v", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("https://raw.githubusercontent.com/unixwin/"
                                 "wpm-source/main/index.json") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("https://raw.githubusercontent.com/unixwin/"
                                 "WinuxCmd/main/wpm-source/index.json") ==
              std::string::npos);
}

TEST(wpm, wpm_list_without_local_index_prompts_update) {
  TempDir tmp;
  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"list", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("no packages in the local index") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("wpm index update") != std::string::npos);
}

TEST(wpm, wpm_list_marks_source_packages_ready) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());

  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"list", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  if (current_arch_key() == "windows-x64") {
    EXPECT_TRUE(r.stdout_text.find("[ready] winuxcmd 0.13.1 [winuxcmd, wpm]") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("[ready] jq 1.8.2 [jq]") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("[ready] ripgrep 15.2.0 [rg]") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("[ready] fd 10.4.2 [fd]") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("[ready] sd 1.1.0 [sd]") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("[index-only] ripgrep [rg]") ==
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("[index-only] gawk [gawk, awk]") ==
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("use --all to show placeholders") !=
                std::string::npos);
  }
}

TEST(wpm, wpm_list_all_shows_index_only_placeholders) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());

  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"list", L"--all", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("[index-only] gawk [gawk, awk]") !=
              std::string::npos);
}

TEST(wpm, wpm_installed_lists_only_present_package_files) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");

  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"installed", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("[installed] jq 1.8.2 [jq]") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("[installed] ripgrep") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("[installed] fd") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("[index-only]") == std::string::npos);
}

// #219: `installed` is a read-only listing, so an option it cannot honour must
// be a hard error. It used to parse and print the unchanged listing, which
// made a script's "is it really installed" answer look refined when it was
// not. `-r` is the --root spelling: bare it is already a parser error, with a
// directory it selects that root, and no version of wpm ever gave it a
// reverse/recursive meaning (the audit behind #219 read the global
// `-r, --root <dir>` help row as a listing modifier).
TEST(wpm, wpm_installed_rejects_options_it_cannot_honour) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");

  struct InertOption {
    std::vector<std::wstring> args;
    const char* spelled;
  };
  const std::vector<InertOption> inert = {
      {{L"-a"}, "--all"},
      {{L"--all"}, "--all"},
      {{L"--plain"}, "--plain"},
      {{L"-v"}, "--verbose"},
      {{L"-s", L"official"}, "--source"},
      {{L"--category", L"data"}, "--category"},
      {{L"--from", L"profile.toml"}, "--from"},
  };
  for (const auto& option : inert) {
    Pipeline p;
    std::vector<std::wstring> args = {L"wpm", L"installed", L"--root",
                                      tmp.wpath()};
    args.insert(args.end(), option.args.begin(), option.args.end());
    p.add(L"winuxcmd.exe", args);
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 1);
    EXPECT_TRUE(r.stdout_text.empty());
    EXPECT_TRUE(r.stderr_text.find(
                    std::string("option used in invalid context -- ") +
                    option.spelled) != std::string::npos);
  }

  // The options the listing does honour keep working, and a caller that
  // passes none of them keeps the exact previous listing.
  Pipeline plain;
  plain.add(L"winuxcmd.exe", {L"wpm", L"installed", L"--root", tmp.wpath()});
  auto plain_result = plain.run();
  EXPECT_EQ(plain_result.exit_code, 0);
  EXPECT_CONTAINS(plain_result.stdout_text, "[installed] jq 1.8.2 [jq]");
  EXPECT_NOT_CONTAINS(plain_result.stdout_text, "invalid context");

  Pipeline json;
  json.add(L"winuxcmd.exe",
           {L"wpm", L"installed", L"--json", L"--root", tmp.wpath()});
  auto json_result = json.run();
  EXPECT_EQ(json_result.exit_code, 0);
  EXPECT_CONTAINS(json_result.stdout_text, "\"matched\": 1");
}

// #219 pin: `-r` on `installed` is the short form of --root, nothing else.
// Bare it must fail loudly instead of leaving the default root's listing in
// place; with a directory it must select that root.
TEST(wpm, wpm_installed_r_selects_the_root) {
  TempDir with_jq;
  with_jq.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  with_jq.write("usr/bin/jq.exe", "installed jq\n");

  TempDir with_rg;
  with_rg.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  with_rg.write("usr/bin/rg.exe", "installed rg\n");

  Pipeline long_form;
  long_form.add(L"winuxcmd.exe",
                {L"wpm", L"installed", L"--root", with_jq.wpath()});
  auto long_result = long_form.run();
  EXPECT_EQ(long_result.exit_code, 0);
  EXPECT_CONTAINS(long_result.stdout_text, "[installed] jq 1.8.2 [jq]");

  Pipeline short_form;
  short_form.add(L"winuxcmd.exe",
                 {L"wpm", L"installed", L"-r", with_jq.wpath()});
  auto short_result = short_form.run();
  EXPECT_EQ(short_result.exit_code, 0);
  EXPECT_EQ_TEXT(short_result.stdout_text, long_result.stdout_text);

  Pipeline other_root;
  other_root.add(L"winuxcmd.exe",
                 {L"wpm", L"installed", L"-r", with_rg.wpath()});
  auto other_result = other_root.run();
  EXPECT_EQ(other_result.exit_code, 0);
  EXPECT_CONTAINS(other_result.stdout_text, "[installed] ripgrep 15.2.0 [rg]");
  EXPECT_NOT_CONTAINS(other_result.stdout_text, "[installed] jq");

  Pipeline bare;
  bare.add(L"winuxcmd.exe", {L"wpm", L"installed", L"-r"});
  auto bare_result = bare.run();
  EXPECT_EQ(bare_result.exit_code, 1);
  EXPECT_TRUE(bare_result.stdout_text.empty());
  EXPECT_CONTAINS(bare_result.stderr_text, "requires an argument -- 'r'");
}

TEST(wpm, wpm_export_plain_lists_profile_packages) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/winuxcmd.exe", "core executable\n");
  tmp.write("usr/bin/jq.exe", "installed jq\n");
  tmp.write("usr/bin/rg.exe", "installed rg\n");

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"export", L"--plain", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("jq\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("ripgrep\n") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("winuxcmd") == std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("[installed]") == std::string::npos);
}

TEST(wpm, wpm_restore_installs_plain_profile_list) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");
  tmp.write(".wpm/installed/jq.json",
            install_receipt_json(tmp.path, "jq", "1.8.2", "present"));
  tmp.write("packages.txt", "\n# profile comment\n  jq  \n");

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"restore", (tmp.path / L"packages.txt").wstring(), L"--root",
         tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("already installed jq") != std::string::npos);
  EXPECT_TRUE(r.stderr_text.find("profile comment") == std::string::npos);
}

TEST(wpm, wpm_info_marks_common_packages_installable_on_windows_x64) {
  if (current_arch_key() != "windows-x64") return;

  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  struct PackageCase {
    const wchar_t* arg;
    const char* name;
    const char* version;
  };
  const PackageCase packages[] = {{L"jq", "jq", "1.8.2"},
                                  {L"ripgrep", "ripgrep", "15.2.0"},
                                  {L"fd", "fd", "10.4.2"},
                                  {L"sd", "sd", "1.1.0"}};

  for (const auto& package : packages) {
    Pipeline p;
    p.add(L"winuxcmd.exe",
          {L"wpm", L"info", package.arg, L"--root", tmp.wpath()});
    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("Name: " + std::string(package.name)) !=
                std::string::npos);
    EXPECT_TRUE(
        r.stdout_text.find("Version: " + std::string(package.version)) !=
        std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("Install state: ready") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("Artifact: windows-x64") !=
                std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("SHA256: present") != std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("URLs: 0") == std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("Files: 0") == std::string::npos);
  }
}

TEST(wpm, wpm_info_refreshes_index_when_package_missing) {
  TempDir tmp;
  const auto index_path = tmp.path / L"fixture-catalog-index.json";
  tmp.write("fixture-catalog-index.json", catalog_fixture_index_json());

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline info;
  info.add(L"winuxcmd.exe", {L"wpm", L"info", L"jq", L"--root", tmp.wpath()});
  auto r = info.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("updating index from configured sources") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Name: jq") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Version: 1.8.2") != std::string::npos);
}

TEST(wpm, wpm_search_filters_source_packages) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"search", L"search", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("ripgrep") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("fd 10.4.2 [fd]") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("jq [jq]") == std::string::npos);
}

TEST(wpm, wpm_links_rebuild_creates_internal_tool_hardlink) {
  TempDir tmp;
  auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"links", L"rebuild", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  auto wpm_exe = canonical_exe(tmp.path, L"wpm.exe");
  EXPECT_TRUE(std::filesystem::exists(wpm_exe));
  EXPECT_TRUE(same_file(root_exe, wpm_exe));
}

TEST(wpm, wpm_links_rebuild_creates_env_hardlink_in_default_edition) {
  // #1622: env is not a bash builtin (no $BUILTIN env in bash's
  // builtins/*.def), so the default edition must ship env.exe like any
  // other command. The six genuine builtin/reserved names stay absent.
  TempDir tmp;
  auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"links", L"rebuild", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  auto env_exe = canonical_exe(tmp.path, L"env.exe");
  EXPECT_TRUE(std::filesystem::exists(env_exe));
  EXPECT_TRUE(same_file(root_exe, env_exe));
  EXPECT_FALSE(std::filesystem::exists(canonical_exe(tmp.path, L"[.exe")));
  EXPECT_FALSE(
      std::filesystem::exists(canonical_exe(tmp.path, L"false.exe")));
  EXPECT_FALSE(std::filesystem::exists(canonical_exe(tmp.path, L"kill.exe")));
  EXPECT_FALSE(std::filesystem::exists(canonical_exe(tmp.path, L"test.exe")));
  EXPECT_FALSE(std::filesystem::exists(canonical_exe(tmp.path, L"time.exe")));
  EXPECT_FALSE(std::filesystem::exists(canonical_exe(tmp.path, L"true.exe")));
}

TEST(wpm, wpm_links_rebuild_folds_a_bin_directory_to_the_root) {
  // The archive's documented first-run step is "cd usr\bin; .\create_links.ps1",
  // and that wrapper used to pass the bin directory itself as --root because
  // Get-Location returns a PathInfo (no .Name/.Parent), so the test never
  // fired. wpm then created usr\bin *inside* usr\bin: all 172 entry links
  // landed one level too deep and nothing was on PATH. --root must accept the
  // shapes default_root() already folds (…\usr\bin, …\usr\local\bin, …\bin).
  TempDir tmp;
  auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"links", L"rebuild", L"--root",
                          canonical_bin_dir(tmp.path).wstring()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // The links belong in <root>\usr\bin ...
  auto wpm_exe = canonical_exe(tmp.path, L"wpm.exe");
  EXPECT_TRUE(std::filesystem::exists(wpm_exe));
  EXPECT_TRUE(same_file(root_exe, wpm_exe));
  // ... and no second install tree may be nested inside it.
  EXPECT_FALSE(std::filesystem::exists(canonical_bin_dir(tmp.path) /
                                       L"usr" / L"bin"));
}

TEST(wpm, wpm_links_rebuild_removes_legacy_jq_hardlink) {
  TempDir tmp;
  auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  auto legacy_jq = tmp.path / L"jq.exe";
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  bool linked = CreateHardLinkW(legacy_jq.wstring().c_str(),
                                root_exe.wstring().c_str(), nullptr) != 0;
  EXPECT_TRUE(linked);
  if (!linked) return;

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"links", L"rebuild", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(legacy_jq));
  EXPECT_TRUE(std::filesystem::exists(canonical_exe(tmp.path, L"wpm.exe")));
}

TEST(wpm, wpm_links_rebuild_removes_legacy_link_on_running_inode) {
  // Production self-lock: every usr\bin\*.exe is a hardlink to the inode the
  // running wpm image is mapped from, so DeleteFileW on a stale link fails
  // with Access denied. The rebuild must still remove it (POSIX unlink).
  // The root must live on the same volume as the running binary so
  // usr\bin\winuxcmd.exe can share its inode — TempDir (system %TEMP%) may
  // be on another volume where hardlinks are impossible.
  auto scratch =
      std::filesystem::path(WINUXCMD_BIN_DIR) /
      (L"wpm-selflock-test-" + std::to_wstring(GetCurrentProcessId()));
  std::filesystem::remove_all(scratch);
  std::filesystem::create_directories(scratch);

  auto root_exe = canonical_exe(scratch, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  bool linked =
      CreateHardLinkW(root_exe.wstring().c_str(),
                      build_winuxcmd_path().wstring().c_str(), nullptr) != 0;
  EXPECT_TRUE(linked);
  auto legacy_jq = scratch / L"jq.exe";
  if (linked) {
    linked = CreateHardLinkW(legacy_jq.wstring().c_str(),
                             root_exe.wstring().c_str(), nullptr) != 0;
    EXPECT_TRUE(linked);
  }

  if (linked) {
    Pipeline p;
    p.add(L"winuxcmd.exe",
          {L"wpm", L"links", L"rebuild", L"--root", scratch.wstring()});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_FALSE(std::filesystem::exists(legacy_jq));
    EXPECT_TRUE(std::filesystem::exists(root_exe));
  }

  std::error_code ec;
  std::filesystem::remove_all(scratch, ec);
}

TEST(wpm, wpm_apply_update_replaces_root_and_rebuilds_links) {
  TempDir tmp;
  auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  auto wpm_exe = canonical_exe(tmp.path, L"wpm.exe");
  auto old_payload = tmp.path / L"old-winuxcmd.exe";

  std::filesystem::create_directories(root_exe.parent_path());
  tmp.write("old-winuxcmd.exe", "old exe\n");
  std::filesystem::copy_file(old_payload, root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  bool linked = CreateHardLinkW(wpm_exe.wstring().c_str(),
                                root_exe.wstring().c_str(), nullptr) != 0;
  EXPECT_TRUE(linked);
  if (!linked) return;

  auto result = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", tmp.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0"});

  EXPECT_EQ(result.exit_code, 0);
  EXPECT_EQ(run_command(root_exe.wstring(), {L"--version"}).exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm" / L"backup"));
  EXPECT_TRUE(same_file(root_exe, wpm_exe));
}

TEST(wpm, wpm_apply_update_relinks_a_stale_command_link) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline rebuild;
  rebuild.add(L"winuxcmd.exe",
              {L"wpm", L"links", L"rebuild", L"--root", tmp.wpath()});
  ASSERT_EQ(rebuild.run().exit_code, 0);

  // Leave one name on a previous image - the mixed state an interrupted
  // update used to keep silently (#1206). The update itself must move it
  // onto the new image, so nothing keeps running the old build.
  const auto previous = tmp.path / L"previous-image.exe";
  tmp.write("previous-image.exe", "previous winuxcmd image\n");
  const auto stale = tmp.path / L"usr" / L"bin" / L"yes.exe";
  std::filesystem::remove(stale);
  ASSERT_TRUE(CreateHardLinkW(stale.wstring().c_str(),
                              previous.wstring().c_str(), nullptr) != 0);
  EXPECT_FALSE(same_file(root_exe, stale));

  auto result = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", tmp.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0"});

  EXPECT_EQ(result.exit_code, 0);
  // Every name in usr/bin that links to winuxcmd.exe shares its inode again,
  // the one that was left behind included.
  EXPECT_TRUE(same_file(root_exe, stale));
}

TEST(wpm, wpm_index_update_uses_local_file_source) {
  TempDir tmp;
  const auto index_path = tmp.path / L"fixture-index.json";
  tmp.write("fixture-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-1\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"fixture-tool\",\"version\":\"1.0.0\","
            "\"description\":\"Local fixture\",\"kind\":\"external\","
            "\"artifacts\":{}}\n"
            "  ]\n"
            "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  auto add_result = add.run();
  EXPECT_EQ(add_result.exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  auto use_result = use.run();
  EXPECT_EQ(use_result.exit_code, 0);

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  auto update_result = update.run();
  EXPECT_EQ(update_result.exit_code, 0);
  EXPECT_TRUE(update_result.stdout_text.find("index updated from fixture") !=
              std::string::npos);

  Pipeline info;
  info.add(L"winuxcmd.exe",
           {L"wpm", L"info", L"fixture-tool", L"--root", tmp.wpath()});
  auto info_result = info.run();
  EXPECT_EQ(info_result.exit_code, 0);
  EXPECT_TRUE(info_result.stdout_text.find("Version: 1.0.0") !=
              std::string::npos);
}

TEST(wpm, wpm_source_region_command_updates_config) {
  TempDir tmp;

  Pipeline set;
  set.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"region", L"cn", L"--root", tmp.wpath()});
  auto set_result = set.run();
  EXPECT_EQ(set_result.exit_code, 0);
  EXPECT_TRUE(set_result.stdout_text.find("region set to cn") !=
              std::string::npos);

  std::ifstream in(tmp.path / L".wpm" / L"config.json");
  std::string config_text{std::istreambuf_iterator<char>(in),
                          std::istreambuf_iterator<char>()};
  EXPECT_TRUE(config_text.find("\"region\": \"cn\"") != std::string::npos);

  Pipeline bad;
  bad.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"region", L"moon", L"--root", tmp.wpath()});
  auto bad_result = bad.run();
  EXPECT_EQ(bad_result.exit_code, 1);
}

TEST(wpm, wpm_index_update_auto_prefers_cn_when_global_unreachable) {
  TempDir tmp;
  const auto cn_index = tmp.path / L"cn-index.json";
  tmp.write("cn-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"cn-fixture\",\n"
            "  \"version\": \"cn-1\",\n"
            "  \"packages\": []\n"
            "}\n");

  // A dead global source at 127.0.0.1:9 (discard port) is refused instantly,
  // so the auto probe fails fast and deterministically without real network.
  tmp.write(".wpm/config.json",
            std::string("{\n"
                        "  \"preferred_source\": \"auto\",\n"
                        "  \"region\": \"auto\",\n"
                        "  \"user_sources\": [\n"
                        "    {\"name\": \"dead-global\", \"region\": "
                        "\"global\", \"priority\": 1, \"index_urls\": "
                        "[\"http://127.0.0.1:9/index.json\"]},\n"
                        "    {\"name\": \"local-cn\", \"region\": \"cn\", "
                        "\"priority\": 2, \"index_urls\": [\"") +
                file_url(cn_index) +
                std::string("\"]}\n"
                            "  ]\n"
                            "}\n"));

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  auto r = update.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("index updated from local-cn") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("trying regional mirrors first") !=
              std::string::npos);
}

TEST(wpm, wpm_index_update_region_cn_skips_probe) {
  TempDir tmp;
  const auto cn_index = tmp.path / L"cn-index.json";
  tmp.write("cn-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"cn-fixture\",\n"
            "  \"version\": \"cn-1\",\n"
            "  \"packages\": []\n"
            "}\n");

  tmp.write(".wpm/config.json",
            std::string("{\n"
                        "  \"preferred_source\": \"auto\",\n"
                        "  \"region\": \"cn\",\n"
                        "  \"user_sources\": [\n"
                        "    {\"name\": \"dead-global\", \"region\": "
                        "\"global\", \"priority\": 1, \"index_urls\": "
                        "[\"http://127.0.0.1:9/index.json\"]},\n"
                        "    {\"name\": \"local-cn\", \"region\": \"cn\", "
                        "\"priority\": 2, \"index_urls\": [\"") +
                file_url(cn_index) +
                std::string("\"]}\n"
                            "  ]\n"
                            "}\n"));

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  auto r = update.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("index updated from local-cn") !=
              std::string::npos);
  // Explicit region=cn reorders without a probe, so no notice is printed.
  EXPECT_TRUE(r.stdout_text.find("trying regional mirrors first") ==
              std::string::npos);
}

TEST(wpm, wpm_index_update_region_global_keeps_order) {
  TempDir tmp;
  const auto cn_index = tmp.path / L"cn-index.json";
  tmp.write("cn-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"cn-fixture\",\n"
            "  \"version\": \"cn-1\",\n"
            "  \"packages\": []\n"
            "}\n");

  tmp.write(".wpm/config.json",
            std::string("{\n"
                        "  \"preferred_source\": \"auto\",\n"
                        "  \"region\": \"global\",\n"
                        "  \"user_sources\": [\n"
                        "    {\"name\": \"dead-global\", \"region\": "
                        "\"global\", \"priority\": 1, \"index_urls\": "
                        "[\"http://127.0.0.1:9/index.json\"]},\n"
                        "    {\"name\": \"local-cn\", \"region\": \"cn\", "
                        "\"priority\": 2, \"index_urls\": [\"") +
                file_url(cn_index) +
                std::string("\"]}\n"
                            "  ]\n"
                            "}\n"));

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  auto r = update.run();
  // Dead global fails first but the cn source is still reached by fallback.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("index updated from local-cn") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("trying regional mirrors first") ==
              std::string::npos);
}

TEST(wpm, wpm_index_update_preferred_source_falls_back) {
  TempDir tmp;
  const auto cn_index = tmp.path / L"cn-index.json";
  tmp.write("cn-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"cn-fixture\",\n"
            "  \"version\": \"cn-1\",\n"
            "  \"packages\": []\n"
            "}\n");

  // preferred_source names the dead source: it is tried first, then the
  // remaining sources remain as fallback instead of being skipped.
  tmp.write(".wpm/config.json",
            std::string("{\n"
                        "  \"preferred_source\": \"dead-global\",\n"
                        "  \"user_sources\": [\n"
                        "    {\"name\": \"dead-global\", \"region\": "
                        "\"global\", \"priority\": 1, \"index_urls\": "
                        "[\"http://127.0.0.1:9/index.json\"]},\n"
                        "    {\"name\": \"local-cn\", \"region\": \"cn\", "
                        "\"priority\": 2, \"index_urls\": [\"") +
                file_url(cn_index) +
                std::string("\"]}\n"
                            "  ]\n"
                            "}\n"));

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  auto r = update.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("index updated from local-cn") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("trying other sources") != std::string::npos);
}

TEST(wpm, wpm_install_downloads_local_exe_with_sha256) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto installed_jq = canonical_exe(tmp.path, L"jq.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  bool linked = CreateHardLinkW(installed_jq.wstring().c_str(),
                                root_exe.wstring().c_str(), nullptr) != 0;
  EXPECT_TRUE(linked);
  if (!linked) return;
  tmp.write("source/jq.exe", "external exe\n");

  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto install_result = install.run();
  EXPECT_EQ(install_result.exit_code, 0);
  if (install_result.exit_code != 0) return;
  EXPECT_TRUE(install_result.stdout_text.find("updating index from configured "
                                              "sources") != std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("installed jq") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "external exe\n");
  EXPECT_FALSE(same_file(root_exe, installed_jq));
}

TEST(wpm, wpm_install_success_line_reports_version_and_destination_1363) {
  // #1363: the success line is the only confirmation a plain install prints,
  // so it must carry the package name, the installed version and the primary
  // destination. The benign already-installed notice stays exactly as it was
  // and must not repeat the success line.
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto install_result = install.run();
  EXPECT_EQ(install_result.exit_code, 0);
  if (install_result.exit_code != 0) return;
  EXPECT_TRUE(install_result.stdout_text.find("installed jq 1.0.0") !=
              std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("usr\\bin\\jq.exe") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "external exe\n");

  Pipeline again;
  again.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto again_result = again.run();
  EXPECT_EQ(again_result.exit_code, 0);
  EXPECT_TRUE(again_result.stdout_text.find("already installed jq") !=
              std::string::npos);
  EXPECT_TRUE(again_result.stdout_text.find("installed jq 1.0.0") ==
              std::string::npos);
}

TEST(wpm, wpm_install_failed_download_reports_transport_retry) {
  // A dead artifact URL makes the WinHTTP attempt fail; the URLMon fallback
  // must announce itself, otherwise a second progress bar looks like a
  // duplicate download.
  TempDir tmp;
  const auto index_path = tmp.path / L"fixture-dead-index.json";
  tmp.write("fixture-dead-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-dead\",\n"
            "  \"packages\": [\n"
            "    {\n"
            "      \"name\": \"jq\",\n"
            "      \"version\": \"1.0.0\",\n"
            "      \"kind\": \"external\",\n"
            "      \"artifacts\": {\n"
            "        \"" +
                current_arch_key() +
                "\": {\n"
                "          \"type\": \"exe\",\n"
                "          \"sha256\": \"00\",\n"
                "          \"urls\": [\"http://127.0.0.1:9/jq.exe\"],\n"
                "          \"files\": [{\"from\":\"jq.exe\"}]\n"
                "        }\n"
                "      }\n"
                "    }\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("retrying via fallback transport") !=
              std::string::npos);
}

TEST(wpm, wpm_update_winuxcmd_refreshes_index_before_staging) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"winuxcmd.exe";
  const auto index_path = tmp.path / L"fixture-winuxcmd-index.json";
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("source/winuxcmd.exe", "external exe\n");
  tmp.write("fixture-winuxcmd-index.json",
            winuxcmd_update_fixture_index_json(artifact_path));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline update;
  update.add(L"winuxcmd.exe", {L"wpm", L"update", L"winuxcmd", L"--dry-run",
                               L"--root", tmp.wpath()});
  auto update_result = update.run();

  EXPECT_EQ(update_result.exit_code, 0);
  EXPECT_TRUE(update_result.stdout_text.find(
                  "checking for latest winuxcmd package metadata") !=
              std::string::npos);
  EXPECT_TRUE(update_result.stdout_text.find("index updated from fixture") !=
              std::string::npos);
  EXPECT_TRUE(update_result.stdout_text.find("would apply update from") !=
              std::string::npos);

  Pipeline info;
  info.add(L"winuxcmd.exe",
           {L"wpm", L"info", L"winuxcmd", L"--root", tmp.wpath()});
  auto info_result = info.run();
  EXPECT_EQ(info_result.exit_code, 0);
  EXPECT_TRUE(info_result.stdout_text.find("Version: 99.0.0") !=
              std::string::npos);
}

TEST(wpm, wpm_install_existing_package_skips_download) {
  TempDir tmp;
  const auto missing_artifact_path = tmp.path / L"source" / L"jq.exe";
  tmp.write(".wpm/indexes/official.json",
            install_fixture_index_json(missing_artifact_path));
  tmp.write("usr/bin/jq.exe", "already here\n");
  tmp.write(
      ".wpm/installed/jq.json",
      install_receipt_json(tmp.path, "jq", "1.0.0",
                           "5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                           "a1e090af291226f322"));

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 0);
  EXPECT_TRUE(install_result.stdout_text.find("already installed jq") !=
              std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("downloading jq") ==
              std::string::npos);
  EXPECT_TRUE(install_result.stderr_text.find("destination exists") ==
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "already here\n");
}

TEST(wpm, wpm_install_uses_valid_cached_artifact_before_downloading) {
  TempDir tmp;
  const auto missing_artifact_path = tmp.path / L"source" / L"jq.exe";
  tmp.write(".wpm/indexes/official.json",
            install_fixture_index_json(missing_artifact_path));
  // Cache key embeds version and short artifact hash: jq-1.0.0-5140f4f6.exe.
  tmp.write(".wpm/cache/jq-1.0.0-5140f4f6.exe", "external exe\n");

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 0);
  EXPECT_TRUE(install_result.stdout_text.find("installed jq") !=
              std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("downloading jq") ==
              std::string::npos);
  EXPECT_TRUE(install_result.stderr_text.find("download failed") ==
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "external exe\n");
}

TEST(wpm, wpm_install_cache_key_distinguishes_versions) {
  TempDir tmp;
  // The index advertises jq 2.0.0 but its artifact URL is unreachable, so a
  // successful install could only come from wrongly reusing a 1.0.0 cache
  // entry (issue #1154).
  const auto missing_artifact_path = tmp.path / L"source" / L"jq.exe";
  tmp.write(".wpm/indexes/official.json",
            exe_index_json(missing_artifact_path, "jq", "2.0.0",
                           "5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                           "a1e090af291226f322"));
  tmp.write(".wpm/cache/jq-1.0.0-5140f4f6.exe", "external exe\n");
  tmp.write(".wpm/cache/jq.exe", "external exe\n");

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 1);
  EXPECT_TRUE(install_result.stderr_text.find("download failed") !=
              std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));
}

TEST(wpm, wpm_install_redownloads_when_cached_artifact_sha_mismatches) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write(".wpm/indexes/official.json",
            install_fixture_index_json(artifact_path));
  // Right cache key, wrong bytes: the entry must be discarded and replaced.
  tmp.write(".wpm/cache/jq-1.0.0-5140f4f6.exe", "corrupted payload\n");

  Pipeline install;
  install.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--verbose",
                                L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 0);
  EXPECT_TRUE(install_result.stdout_text.find("downloading") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "external exe\n");
  EXPECT_EQ(tmp.read(".wpm/cache/jq-1.0.0-5140f4f6.exe"), "external exe\n");
}

TEST(wpm, wpm_missing_late_mapping_preserves_installed_files_until_retry) {
  TempDir tmp;
  const auto old_file = tmp.path / L"source" / L"old.exe";
  const auto new_file = tmp.path / L"source" / L"new.exe";
  tmp.write("source/old.exe", "old payload\n");
  tmp.write("source/new.exe", "new payload\n");

  auto index = [&](const std::filesystem::path& file, const char* version) {
    auto text = exe_index_json(file, "jq", version, sha256_file_hex(file));
    text.insert(text.find("\"artifacts\""), R"("commands":["jq"],)");
    return text;
  };
  auto install = [&](bool force) {
    Pipeline cli;
    std::vector<std::wstring> args = {L"wpm",    L"install",  L"jq",
                                      L"--root", tmp.wpath(), L"--no-path",
                                      L"--json"};
    if (force) args.push_back(L"--force");
    cli.add(L"winuxcmd.exe", args);
    return cli.run();
  };

  tmp.write(".wpm/indexes/official.json", index(old_file, "1.0.0"));
  ASSERT_EQ(install(false).exit_code, 0);
  const auto receipt = tmp.read(".wpm/installed/jq.json");
  ASSERT_TRUE(!receipt.empty());
  ASSERT_EQ(tmp.read("bin/jq.exe"), "old payload\n");

  // A single-file artifact can satisfy a renamed file, never a directory.
  const auto valid = index(new_file, "2.0.0");
  auto broken = valid;
  broken.insert(broken.find(']', broken.find("\"files\"")),
                R"(,{"from":"missing","kind":"dir","to":"opt/missing"})");
  tmp.write(".wpm/indexes/official.json", broken);
  const auto failed = install(true);
  EXPECT_EQ(failed.exit_code, 1);
  EXPECT_TRUE(failed.stderr_text.find("wpm: extracted path not found: missing") !=
              std::string::npos);
  EXPECT_TRUE(failed.stdout_text.find(R"("status": "error")") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "old payload\n");
  EXPECT_EQ(tmp.read("bin/jq.exe"), "old payload\n");
  EXPECT_EQ(tmp.read(".wpm/installed/jq.json"), receipt);

  tmp.write(".wpm/indexes/official.json", valid);
  ASSERT_EQ(install(true).exit_code, 0);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "new payload\n");
  EXPECT_EQ(tmp.read("bin/jq.exe"), "new payload\n");
  EXPECT_TRUE(tmp.read(".wpm/installed/jq.json").find("2.0.0") !=
              std::string::npos);
}

TEST(wpm, wpm_install_force_after_version_bump_installs_new_artifact) {
  TempDir tmp;
  const auto old_artifact = tmp.path / L"source" / L"jq-1.0.0.exe";
  const auto new_artifact = tmp.path / L"source" / L"jq-2.0.0.exe";
  tmp.write("source/jq-1.0.0.exe", "external exe\n");
  tmp.write("source/jq-2.0.0.exe", "upgraded exe\n");
  const auto new_sha = sha256_file_hex(new_artifact);
  EXPECT_EQ(new_sha.size(), 64u);
  if (new_sha.size() != 64) return;
  tmp.write(".wpm/indexes/official.json",
            exe_index_json(old_artifact, "jq", "1.0.0",
                           "5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                           "a1e090af291226f322"));

  Pipeline first;
  first.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto first_result = first.run();
  EXPECT_EQ(first_result.exit_code, 0);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "external exe\n");
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm" / L"cache" /
                                      L"jq-1.0.0-5140f4f6.exe"));

  // The index moves to 2.0.0 with a new URL and sha256; --force must install
  // the new artifact instead of silently reusing the 1.0.0 cache entry.
  tmp.write(".wpm/indexes/official.json",
            exe_index_json(new_artifact, "jq", "2.0.0", new_sha));

  Pipeline reinstall;
  reinstall.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--force",
                                  L"--root", tmp.wpath()});
  auto reinstall_result = reinstall.run();

  EXPECT_EQ(reinstall_result.exit_code, 0);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "upgraded exe\n");
  EXPECT_TRUE(
      std::filesystem::exists(tmp.path / L".wpm" / L"cache" /
                              ("jq-2.0.0-" + new_sha.substr(0, 8) + ".exe")));
}

TEST(wpm, wpm_install_single_exe_can_rename_command) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tealdeer-upstream.exe";
  tmp.write("source/tealdeer-upstream.exe", "external exe\n");
  tmp.write(".wpm/indexes/official.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-single-exe-rename\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tealdeer\",\"version\":\"1.0.0\","
            "\"description\":\"single exe rename fixture\","
            "\"kind\":\"external\",\"commands\":[\"tldr\"],"
            "\"aliases\":[{\"name\":\"tl\",\"target\":\"tldr\"}],"
            "\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":"
                "\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38a1e090af291226"
                "f322\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tldr.exe\","
                "\"to\":\"tldr.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tealdeer", L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 0);
  EXPECT_TRUE(install_result.stdout_text.find("installed tealdeer") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/tldr.exe"), "external exe\n");
  EXPECT_EQ(tmp.read("usr/bin/tl.exe"), "external exe\n");
  EXPECT_TRUE(same_file(canonical_exe(tmp.path, L"tldr.exe"),
                        canonical_exe(tmp.path, L"tl.exe")));
}

TEST(wpm, wpm_install_tar_gz_with_directory_mapping) {
  TempDir tmp;
  const auto payload_dir = tmp.path / L"payload";
  const auto archive_path = tmp.path / L"tool.tar.gz";
  tmp.write("payload/bin/tool.exe", "external exe\n");
  tmp.write("payload/runtime/lang.txt", "runtime file\n");

  auto tar_result = run_command(
      L"tar.exe",
      {L"-czf", archive_path.wstring(), L"-C", payload_dir.wstring(), L"."});
  EXPECT_EQ(tar_result.exit_code, 0);
  if (tar_result.exit_code != 0) return;

  auto sha256 = sha256_file_hex(archive_path);
  EXPECT_EQ(sha256.size(), 64u);
  if (sha256.size() != 64) return;
  auto size = std::filesystem::file_size(archive_path);
  tmp.write(".wpm/indexes/official.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-tar-gz-dir\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"tar directory fixture\","
            "\"kind\":\"external\",\"commands\":[\"tool\"],"
            "\"artifacts\":{\"" +
                current_arch_key() + "\":{\"type\":\"tar.gz\",\"size\":" +
                std::to_string(size) + ",\"sha256\":\"" + sha256 +
                "\",\"urls\":[\"" + file_url(archive_path) +
                "\"],\"files\":["
                "{\"from\":\"bin/tool.exe\",\"to\":\"tool.exe\"},"
                "{\"from\":\"runtime\",\"to\":\"runtime\","
                "\"kind\":\"dir\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline info;
  info.add(L"winuxcmd.exe", {L"wpm", L"info", L"tool", L"--root", tmp.wpath()});
  auto info_result = info.run();
  EXPECT_EQ(info_result.exit_code, 0);
  EXPECT_TRUE(info_result.stdout_text.find("Type: tar.gz") !=
              std::string::npos);
  EXPECT_TRUE(info_result.stdout_text.find("Size: ") != std::string::npos);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 0);
  EXPECT_TRUE(install_result.stdout_text.find("installed tool") !=
              std::string::npos);
  EXPECT_EQ(tmp.read("usr/bin/tool.exe"), "external exe\n");
  EXPECT_EQ(tmp.read("runtime/lang.txt"), "runtime file\n");
}

// --- #2207: extractor bootstrap fixtures ---------------------------------
// A minimal .tar.xz (one file, xzdata.txt, "xz fixture payload\n"), made
// once with a real xz encoder and embedded here: the System32 tar available
// to these tests can read xz but cannot write it, so the archive cannot be
// produced at test time.
auto xz_fixture_archive_bytes() -> std::string {
  static const unsigned char kBytes[] = {
    0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x04, 0xe6, 0xd6, 0xb4, 0x46,
    0x02, 0x00, 0x21, 0x01, 0x16, 0x00, 0x00, 0x00, 0x74, 0x2f, 0xe5, 0xa3,
    0xe0, 0x27, 0xff, 0x00, 0x6e, 0x5d, 0x00, 0x3c, 0x1e, 0x88, 0xab, 0x88,
    0x65, 0xcf, 0x50, 0x08, 0xd0, 0xa6, 0xf6, 0x0c, 0x25, 0x48, 0x26, 0xf2,
    0x27, 0x91, 0x32, 0xbc, 0x9d, 0x02, 0x53, 0x32, 0x51, 0xbb, 0x25, 0x38,
    0x11, 0xc6, 0x1c, 0x0a, 0xb3, 0x58, 0x22, 0xc2, 0xc8, 0x25, 0x36, 0x53,
    0xd8, 0x82, 0x60, 0xf2, 0x9b, 0x28, 0xbd, 0x36, 0x84, 0xc4, 0xb9, 0x47,
    0x7f, 0x27, 0xea, 0xad, 0x02, 0x97, 0xc0, 0x13, 0x46, 0xdc, 0x21, 0xb5,
    0x24, 0x35, 0xc3, 0x0c, 0x77, 0xc9, 0xdf, 0xe5, 0x59, 0x91, 0x0f, 0x03,
    0xd7, 0x2e, 0x26, 0x8d, 0x85, 0xfb, 0xc6, 0xf7, 0xc3, 0xc7, 0xf6, 0xce,
    0x84, 0x5c, 0x2c, 0x06, 0x6c, 0x15, 0xe1, 0xf5, 0x17, 0x32, 0x7b, 0x7e,
    0x98, 0x66, 0x02, 0xeb, 0xd3, 0x21, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x1e, 0x6a, 0x9c, 0xd7, 0x28, 0x80, 0xf5, 0xc5, 0x00, 0x01, 0x8a, 0x01,
    0x80, 0x50, 0x00, 0x00, 0x58, 0x52, 0xfb, 0xc0, 0xb1, 0xc4, 0x67, 0xfb,
    0x02, 0x00, 0x00, 0x00, 0x00, 0x04, 0x59, 0x5a,
  };
  return {reinterpret_cast<const char*>(kBytes), sizeof(kBytes)};
}

auto system_tar_path() -> std::filesystem::path {
  wchar_t dir[MAX_PATH];
  GetSystemDirectoryW(dir, MAX_PATH);
  return std::filesystem::path(dir) / L"tar.exe";
}

// One archive-typed package entry for an extractor fixture index.
auto archive_package_json(const std::string& name, const std::string& type,
                          const std::filesystem::path& archive,
                          const std::string& payload_name) -> std::string {
  return ",\n    {\"name\":\"" + name +
         "\",\"version\":\"1.0.0\","
         "\"description\":\"archive fixture\",\"kind\":\"external\","
         "\"commands\":[\"" +
         name + "\"],\"artifacts\":{\"" + current_arch_key() +
         "\":{\"type\":\"" + type +
         "\",\"size\":" + std::to_string(std::filesystem::file_size(archive)) +
         ",\"sha256\":\"" + sha256_file_hex(archive) + "\",\"urls\":[\"" +
         file_url(archive) + "\"],\"files\":[{\"from\":\"" + payload_name +
         "\",\"to\":\"" + payload_name + "\"}]}}}";
}

// An index whose bsdtar entry mirrors the real one — a single-file exe
// exposed as both bsdtar.exe and tar.exe — plus caller-supplied packages.
// The bsdtar artifact is a copy of the System32 tar: it reads every format
// these fixtures use, which is all a managed extractor needs to do.
auto extractor_index_json(const std::filesystem::path& bsdtar_artifact,
                          const std::string& extra_packages) -> std::string {
  return "{\n"
         "  \"schema\": 1,\n"
         "  \"name\": \"fixture\",\n"
         "  \"version\": \"fixture-extractor\",\n"
         "  \"packages\": [\n"
         "    {\"name\":\"bsdtar\",\"version\":\"3.8.1\","
         "\"description\":\"extractor fixture\",\"kind\":\"external\","
         "\"commands\":[\"bsdtar\",\"tar\"],\"artifacts\":{\"" +
         current_arch_key() +
         "\":{\"type\":\"exe\",\"size\":" +
         std::to_string(std::filesystem::file_size(bsdtar_artifact)) +
         ",\"sha256\":\"" + sha256_file_hex(bsdtar_artifact) +
         "\",\"urls\":[\"" + file_url(bsdtar_artifact) +
         "\"],\"files\":[{\"from\":\"tarfixture.exe\",\"to\":\"bsdtar.exe\"},"
         "{\"from\":\"tarfixture.exe\",\"to\":\"tar.exe\"}]}}}" +
         extra_packages +
         "\n  ]\n"
         "}\n";
}

// Copies the System32 tar into the temp dir as the bsdtar fixture artifact.
auto stage_bsdtar_fixture(const TempDir& tmp) -> std::filesystem::path {
  const auto artifact = tmp.path / L"tarfixture.exe";
  std::filesystem::copy_file(system_tar_path(), artifact);
  return artifact;
}

TEST(wpm, wpm_install_tar_xz_bootstraps_managed_extractor) {
  TempDir tmp;
  const auto bsdtar_artifact = stage_bsdtar_fixture(tmp);
  tmp.write("xzpkg.tar.xz", xz_fixture_archive_bytes());
  const auto archive_path = tmp.path / L"xzpkg.tar.xz";
  tmp.write(".wpm/indexes/official.json",
            extractor_index_json(bsdtar_artifact,
                                 archive_package_json("xzpkg", "tar.xz",
                                                      archive_path,
                                                      "xzdata.txt")));

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"xzpkg", L"--root", tmp.wpath()});
  auto result = install.run();

  EXPECT_EQ(result.exit_code, 0);
  // The .tar.xz install had to secure a managed extractor first: bsdtar is
  // now a normally installed package in the root.
  EXPECT_TRUE(result.stdout_text.find("installing 'bsdtar'") !=
              std::string::npos);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm" / L"installed" /
                                      L"bsdtar.json"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"usr" / L"bin" /
                                      L"tar.exe"));
  EXPECT_EQ(tmp.read("usr/bin/xzdata.txt"), "xz fixture payload\n");
}

TEST(wpm, wpm_install_retries_with_managed_extractor_when_system_tar_fails) {
  TempDir tmp;
  TempDir stub;
  // Create the zip with the real system tar before the stub shadows it.
  tmp.write("payload/zdata.txt", "zip fixture payload\n");
  const auto archive_path = tmp.path / L"zpkg.zip";
  auto zip_result = run_command(
      L"tar.exe", {L"--format", L"zip", L"-cf", archive_path.wstring(), L"-C",
                   (tmp.path / L"payload").wstring(), L"zdata.txt"});
  EXPECT_EQ(zip_result.exit_code, 0);
  if (zip_result.exit_code != 0) return;
  const auto bsdtar_artifact = stage_bsdtar_fixture(tmp);
  tmp.write(".wpm/indexes/official.json",
            extractor_index_json(bsdtar_artifact,
                                 archive_package_json("zpkg", "zip",
                                                      archive_path,
                                                      "zdata.txt")));
  // A winuxcmd.exe copy named tar.exe answers every invocation with
  // "command not found: tar" (127): the system-tar attempt cannot succeed
  // while the working directory carries it, because CreateProcessW searches
  // the working directory before System32.
  std::filesystem::copy_file(build_winuxcmd_path(), stub.path / L"tar.exe");
  const auto old_cwd = std::filesystem::current_path();
  std::filesystem::current_path(stub.path);
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"zpkg", L"--root", tmp.wpath()});
  auto result = install.run();
  std::filesystem::current_path(old_cwd);

  EXPECT_EQ(result.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm" / L"installed" /
                                      L"bsdtar.json"));
  EXPECT_EQ(tmp.read("usr/bin/zdata.txt"), "zip fixture payload\n");
}

TEST(wpm, wpm_install_tar_xz_without_extractor_package_still_fails) {
  TempDir tmp;
  TempDir stub;
  tmp.write("xzpkg.tar.xz", xz_fixture_archive_bytes());
  const auto archive_path = tmp.path / L"xzpkg.tar.xz";
  // No bsdtar in this index: nothing to bootstrap, so a tar that cannot
  // read xz keeps the historical failure (and nothing half-installs).
  tmp.write(".wpm/indexes/official.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-extractor-less\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"xzpkg\",\"version\":\"1.0.0\","
            "\"description\":\"archive fixture\",\"kind\":\"external\","
            "\"commands\":[\"xzpkg\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"tar.xz\",\"size\":" +
                std::to_string(std::filesystem::file_size(archive_path)) +
                ",\"sha256\":\"" + sha256_file_hex(archive_path) +
                "\",\"urls\":[\"" + file_url(archive_path) +
                "\"],\"files\":[{\"from\":\"xzdata.txt\",\"to\":\"xzdata.txt\"}"
                "]}}}"
                "\n  ]\n"
                "}\n");
  std::filesystem::copy_file(build_winuxcmd_path(), stub.path / L"tar.exe");
  const auto old_cwd = std::filesystem::current_path();
  std::filesystem::current_path(stub.path);
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"xzpkg", L"--root", tmp.wpath()});
  auto result = install.run();
  std::filesystem::current_path(old_cwd);

  EXPECT_NE(result.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"usr" / L"bin" /
                                       L"xzdata.txt"));
}

TEST(wpm, wpm_clean_dry_run_preserves_transient_state) {
  TempDir tmp;
  tmp.write(".wpm/cache/tool.exe", "cached tool\n");
  tmp.write(".wpm/staging/tool/tool.exe", "staged tool\n");
  tmp.write(".wpm/indexes/official.json", "index\n");

  Pipeline clean;
  clean.add(L"winuxcmd.exe",
            {L"wpm", L"clean", L"--dry-run", L"--root", tmp.wpath()});
  auto result = clean.run();

  EXPECT_EQ(result.exit_code, 0);
  EXPECT_TRUE(result.stdout_text.find("would remove") != std::string::npos);
  EXPECT_EQ(tmp.read(".wpm/cache/tool.exe"), "cached tool\n");
  EXPECT_EQ(tmp.read(".wpm/staging/tool/tool.exe"), "staged tool\n");
  EXPECT_EQ(tmp.read(".wpm/indexes/official.json"), "index\n");
}

TEST(wpm, wpm_clean_removes_cache_and_staging_only) {
  TempDir tmp;
  tmp.write(".wpm/cache/tool.exe", "cached tool\n");
  tmp.write(".wpm/staging/tool/tool.exe", "staged tool\n");
  tmp.write(".wpm/indexes/official.json", "index\n");
  tmp.write(".wpm/config.json", "{}\n");

  Pipeline clean;
  clean.add(L"winuxcmd.exe", {L"wpm", L"clean", L"--root", tmp.wpath()});
  auto result = clean.run();

  EXPECT_EQ(result.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm/cache"));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm/staging"));
  EXPECT_TRUE(
      std::filesystem::exists(tmp.path / L".wpm/indexes/official.json"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm/config.json"));
}

TEST(wpm, wpm_install_dry_run_does_not_claim_install_success) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto installed_jq = canonical_exe(tmp.path, L"jq.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  bool linked = CreateHardLinkW(installed_jq.wstring().c_str(),
                                root_exe.wstring().c_str(), nullptr) != 0;
  EXPECT_TRUE(linked);
  if (!linked) return;
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  EXPECT_EQ(update.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"jq", L"--dry-run",
                                L"--root", tmp.wpath()});
  auto install_result = install.run();

  EXPECT_EQ(install_result.exit_code, 0);
  EXPECT_TRUE(install_result.stdout_text.find("would copy") !=
              std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("would install jq") !=
              std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("installed jq") ==
              std::string::npos);
  EXPECT_TRUE(install_result.stdout_text.find("requested=2 failed=0") !=
              std::string::npos);
  EXPECT_TRUE(same_file(root_exe, installed_jq));
}

TEST(wpm, wpm_uninstall_removes_package_files_and_reports_json) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"uninstall", L"jq", L"--json", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("\"status\": \"removed\"") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("\"failed\": 0") != std::string::npos);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));
}

TEST(wpm, wpm_uninstall_refuses_core_and_unknown_packages) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/winuxcmd.exe", "core executable\n");

  Pipeline core;
  core.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"winuxcmd", L"--json",
                             L"--root", tmp.wpath()});
  auto core_result = core.run();
  EXPECT_EQ(core_result.exit_code, 1);
  EXPECT_TRUE(core_result.stdout_text.find("\"status\": \"refused\"") !=
              std::string::npos);
  EXPECT_TRUE(
      std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"winuxcmd.exe"));

  Pipeline unknown;
  unknown.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"no-such-package",
                                L"--root", tmp.wpath()});
  auto unknown_result = unknown.run();
  EXPECT_EQ(unknown_result.exit_code, 1);
  EXPECT_TRUE(unknown_result.stderr_text.find("not found in index") !=
              std::string::npos);
}

TEST(wpm, wpm_uninstall_dry_run_keeps_files_on_disk) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/rg.exe", "installed rg\n");

  Pipeline p;
  p.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"ripgrep", L"--dry-run",
                          L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("would remove ripgrep") != std::string::npos);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"rg.exe"));
}

TEST(wpm, wpm_outdated_reports_newer_remote_versions) {
  TempDir tmp;
  const auto index_path = tmp.path / L"fixture-remote-index.json";
  tmp.write(".wpm/indexes/official.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"local-1\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"jq\",\"version\":\"1.0.0\","
            "\"description\":\"JSON processor\",\"kind\":\"external\","
            "\"commands\":[\"jq\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\",\"sha256\":\"present\","
                "\"urls\":[\"https://example.invalid/jq.exe\"],"
                "\"files\":[{\"from\":\"jq.exe\"}]}}},\n"
                "    {\"name\":\"fd\",\"version\":\"10.4.2\","
                "\"description\":\"File finder\",\"kind\":\"external\","
                "\"commands\":[\"fd\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"zip\",\"sha256\":\"present\","
                "\"urls\":[\"https://example.invalid/fd.zip\"],"
                "\"files\":[{\"from\":\"fd.exe\"}]}}}\n"
                "  ]\n"
                "}\n");
  tmp.write("usr/bin/jq.exe", "installed jq\n");
  tmp.write("fixture-remote-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"remote-2\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"jq\",\"version\":\"2.0.0\","
            "\"description\":\"JSON processor\",\"kind\":\"external\","
            "\"commands\":[\"jq\"],\"artifacts\":{}},\n"
            "    {\"name\":\"fd\",\"version\":\"10.4.2\","
            "\"description\":\"File finder\",\"kind\":\"external\","
            "\"commands\":[\"fd\"],\"artifacts\":{}}\n"
            "  ]\n"
            "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"remote",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"remote", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline outdated;
  outdated.add(L"winuxcmd.exe",
               {L"wpm", L"outdated", L"--json", L"--root", tmp.wpath()});
  auto r = outdated.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("\"checked\": 1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("\"available\": \"2.0.0\"") !=
              std::string::npos);
}

TEST(wpm, wpm_outdated_orders_kustomize_release_tags_only_for_kustomize) {
  TempDir tmp;
  const auto remote = tmp.path / L"remote.json";
  const auto artifact = tmp.path / L"source.exe";
  tmp.write("source.exe", "fixture");
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("remote.json",
            exe_index_json(artifact, "kustomize", "5.8.1", "present"));
  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"remote", widen_ascii(file_url(remote)),
           L"--root", tmp.wpath()});
  ASSERT_EQ(add.run().exit_code, 0);

  const auto check = [&](const std::string& name, const std::string& installed,
                         const std::string& available, bool update) {
    tmp.write("usr/bin/" + name + ".exe", "fixture");
    tmp.write(".wpm/installed/" + name + ".json",
              install_receipt_json(tmp.path, name, installed, "present"));
    tmp.write("remote.json",
              exe_index_json(artifact, name, available, "present"));
    Pipeline cmd;
    cmd.add(L"winuxcmd.exe", {L"wpm", L"-s", L"remote", L"outdated", L"--json",
                              L"--root", tmp.wpath()});
    auto result = cmd.run();
    EXPECT_EQ(result.exit_code, 0);
    EXPECT_NOT_CONTAINS(result.stdout_text, "\"checked\": 0");
    EXPECT_EQ(result.stdout_text.find("\"outdated\": []") == std::string::npos,
              update);
    if (update) {
      EXPECT_CONTAINS(result.stdout_text, "\"version\": \"" + installed + "\"");
      EXPECT_CONTAINS(result.stdout_text,
                      "\"available\": \"" + available + "\"");
    }
  };
  check("kustomize", "kustomize/v5.8.1", "kustomize/v5.8.3", true);
  check("kustomize", "kustomize/v5.8.3", "kustomize/v5.8.1", false);
  check("kustomize", "kustomize/v5.8.3", "kustomize/v5.8.3", false);
  check("kustomize", "5.8.3", "kustomize/v5.8.3", false);
  check("kustomize", "v5.8.3", "kustomize/v5.8.1", false);
  check("kustomize", "kustomize/v5.8.3", "5.8.1", false);
  check("kustomize", "api/v5.8.3", "api/v5.8.1", true);
  check("kustomize", "5.8.3-rc1", "kustomize/v5.8.3", true);
  check("kustomize", "v5.8.3", "5.8.2-rc1", true);
  check("kustomize", "kustomize/v5.8.3-rc1", "kustomize/v5.8.1", true);
  check("other", "kustomize/v5.8.3", "kustomize/v5.8.1", true);
  check("other", "5.8.3-unixwin1", "5.8.3-unixwin2", true);
  check("other", "5.8.3-unixwin2", "5.8.3-unixwin1", false);
}

TEST(wpm, wpm_source_list_json_marks_custom_and_preferred) {
  TempDir tmp;

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"my-mirror",
           L"https://mirror.example/index.json", L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"my-mirror", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline list;
  list.add(L"winuxcmd.exe",
           {L"wpm", L"source", L"list", L"--json", L"--root", tmp.wpath()});
  auto r = list.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("\"schema\": 1") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("\"preferred\": \"my-mirror\"") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("\"custom\": true") != std::string::npos);
}

// --- #1156 interaction audit regressions -----------------------------------

TEST(wpm, wpm_help_documents_install_force_semantics) {
  Pipeline p;
  p.add(L"wpm.exe", {L"--help"});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "--force to reinstall");
}

TEST(wpm, wpm_uninstall_accepts_piped_yes_confirmation) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");

  Pipeline p;
  p.set_stdin("y\n");
  p.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"jq", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "uninstalled jq");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));
}

TEST(wpm, wpm_uninstall_piped_no_aborts_without_removal) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");

  Pipeline decline;
  decline.set_stdin("n\n");
  decline.add(L"winuxcmd.exe",
              {L"wpm", L"uninstall", L"jq", L"--root", tmp.wpath()});
  auto declined = decline.run();

  EXPECT_EQ(declined.exit_code, 0);
  EXPECT_CONTAINS(declined.stdout_text, "aborted; nothing was removed");
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));

  // A closed stdin answers EOF, which is not "yes": nothing is removed.
  Pipeline eof;
  eof.set_stdin("");
  eof.add(L"winuxcmd.exe",
          {L"wpm", L"uninstall", L"jq", L"--root", tmp.wpath()});
  auto eof_result = eof.run();

  EXPECT_EQ(eof_result.exit_code, 0);
  EXPECT_CONTAINS(eof_result.stdout_text, "aborted; nothing was removed");
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));
}

TEST(wpm, wpm_uninstall_yes_flag_skips_confirmation) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"uninstall", L"jq", L"-y", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "uninstalled jq");
  EXPECT_NOT_CONTAINS(r.stdout_text, "continue?");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));
}

TEST(wpm, wpm_uninstall_locked_destination_fails_loudly) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());
  tmp.write("usr/bin/jq.exe", "installed jq\n");
  const auto locked = tmp.path / L"usr" / L"bin" / L"jq.exe";

  // Hold the destination open without FILE_SHARE_DELETE, like a running
  // process would: the removal must fail loudly, never silently report
  // success (#1156).
  HANDLE hold =
      CreateFileW(locked.wstring().c_str(), GENERIC_READ, FILE_SHARE_READ,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(hold != INVALID_HANDLE_VALUE);
  if (hold == INVALID_HANDLE_VALUE) return;

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"uninstall", L"jq", L"-y", L"--root", tmp.wpath()});
  auto r = p.run();
  CloseHandle(hold);

  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "failed to remove");
  EXPECT_TRUE(std::filesystem::exists(locked));
}

TEST(wpm, wpm_install_force_locked_destination_fails_loudly) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  ASSERT_EQ(install.run().exit_code, 0);

  const auto locked = tmp.path / L"usr" / L"bin" / L"jq.exe";
  HANDLE hold =
      CreateFileW(locked.wstring().c_str(), GENERIC_READ, FILE_SHARE_READ,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(hold != INVALID_HANDLE_VALUE);
  if (hold == INVALID_HANDLE_VALUE) return;

  Pipeline force;
  force.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"jq", L"--force", L"--root", tmp.wpath()});
  auto r = force.run();
  CloseHandle(hold);

  // A locked destination is an error, not a silent skip (#1156). The install
  // now refuses *before* touching anything - a file held by a running process
  // cannot be replaced at all (delete and overwrite both return Access denied),
  // so discovering it mid-copy used to leave the package half-applied - and the
  // refusal names the file to close.
  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "in use and cannot be replaced");
  EXPECT_CONTAINS(r.stderr_text, "jq.exe");
  EXPECT_EQ(r.stdout_text.find("installing files"), std::string::npos);
  EXPECT_TRUE(std::filesystem::exists(locked));
}

TEST(wpm, wpm_install_replaces_a_destination_a_process_runs_from) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  // The fixture artifact is a real executable installed under an applet name,
  // so the installed destination can actually be started - which is the shape
  // git's fsmonitor daemon leaves behind for libexec/git-core/git.exe.
  const auto artifact_path = tmp.path / L"source" / L"sleep.exe";
  std::filesystem::create_directories(artifact_path.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), artifact_path,
                             std::filesystem::copy_options::overwrite_existing);
  const auto sha = sha256_file_hex(artifact_path);
  ASSERT_EQ(sha.size(), 64u);
  if (sha.size() != 64) return;
  tmp.write(".wpm/indexes/official.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-live-image\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"sleeper\",\"version\":\"1.0.0\","
            "\"description\":\"live image fixture\","
            "\"kind\":\"external\",\"commands\":[\"sleep\"],"
            "\"artifacts\":{\"" +
                current_arch_key() + "\":{\"type\":\"exe\",\"sha256\":\"" +
                sha + "\",\"urls\":[\"" + file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"sleep.exe\","
                "\"to\":\"sleep.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"sleeper", L"--root", tmp.wpath()});
  auto install_result = install.run();
  ASSERT_EQ(install_result.exit_code, 0);
  if (install_result.exit_code != 0) return;

  const auto destination = tmp.path / L"usr" / L"bin" / L"sleep.exe";
  ASSERT_TRUE(std::filesystem::exists(destination));

  // Start a process whose image is the destination. It refuses delete and
  // overwrite (Access denied) but can be renamed aside, so the upgrade must
  // complete by parking the old name.
  std::wstring command = L"\"" + destination.wstring() + L"\" 30";
  std::vector<wchar_t> mutable_command(command.begin(), command.end());
  mutable_command.push_back(L'\0');
  STARTUPINFOW startup{};
  startup.cb = sizeof(startup);
  PROCESS_INFORMATION process{};
  const auto started =
      CreateProcessW(nullptr, mutable_command.data(), nullptr, nullptr, FALSE,
                     CREATE_NO_WINDOW, nullptr, nullptr, &startup, &process);
  ASSERT_TRUE(started);
  if (!started) return;

  Pipeline force;
  force.add(L"winuxcmd.exe", {L"wpm", L"install", L"sleeper", L"--force",
                              L"--root", tmp.wpath()});
  auto r = force.run();

  TerminateProcess(process.hProcess, 0);
  WaitForSingleObject(process.hProcess, 5000);
  CloseHandle(process.hThread);
  CloseHandle(process.hProcess);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "installing files");
  EXPECT_NOT_CONTAINS(r.stdout_text, "already installed");
  EXPECT_CONTAINS(r.stdout_text, "installed sleeper");
  EXPECT_TRUE(std::filesystem::exists(destination));
  EXPECT_NOT_CONTAINS(r.stderr_text, "failed to replace");
  EXPECT_NOT_CONTAINS(r.stderr_text, "in use and cannot be replaced");
  // The name now holds a new file, while the process keeps running from the
  // old inode (visible through the spare link).
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "installing files");
  EXPECT_NOT_CONTAINS(r.stdout_text, "already installed");
  EXPECT_CONTAINS(r.stdout_text, "installed sleeper");
  EXPECT_TRUE(std::filesystem::exists(destination));
  EXPECT_NOT_CONTAINS(r.stderr_text, "failed to replace");
  EXPECT_NOT_CONTAINS(r.stderr_text, "in use and cannot be replaced");
  // Both the parked old bytes (the running process keeps them) and the new file
  // under the destination must still be executable.
  EXPECT_TRUE(std::filesystem::exists(destination));
  Pipeline still_works;
  still_works.add(destination.wstring(), {L"0"});
  EXPECT_EQ(still_works.run().exit_code, 0);

  // The parked names are cleaned up by `wpm clean` when their holder is gone.
  Pipeline clean;
  clean.add(L"winuxcmd.exe",
            {L"wpm", L"clean", L"staging", L"--root", tmp.wpath()});
  auto cleaned = clean.run();
  EXPECT_EQ(cleaned.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(destination));
  EXPECT_NOT_CONTAINS(cleaned.stderr_text, "failed to clean");
}

TEST(wpm, wpm_links_verify_names_stale_command_links) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  Pipeline rebuild;
  rebuild.add(L"winuxcmd.exe",
              {L"wpm", L"links", L"rebuild", L"--root", tmp.wpath()});
  ASSERT_EQ(rebuild.run().exit_code, 0);

  // A consistent installation verifies clean.
  Pipeline clean;
  clean.add(L"winuxcmd.exe",
            {L"wpm", L"links", L"verify", L"--root", tmp.wpath()});
  auto clean_result = clean.run();
  EXPECT_EQ(clean_result.exit_code, 0);
  EXPECT_CONTAINS(clean_result.stdout_text, "every command link points");

  // Point one name at another image, which is what an update that could not
  // replace it leaves behind (#1206).
  const auto stale_source = tmp.path / L"previous-image.exe";
  tmp.write("previous-image.exe", "previous winuxcmd image\n");
  const auto stale = tmp.path / L"usr" / L"bin" / L"yes.exe";
  std::filesystem::remove(stale);
  ASSERT_TRUE(CreateHardLinkW(stale.wstring().c_str(),
                              stale_source.wstring().c_str(), nullptr) != 0);

  Pipeline verify;
  verify.add(L"winuxcmd.exe",
             {L"wpm", L"links", L"verify", L"--root", tmp.wpath()});
  auto r = verify.run();

  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "yes.exe");
  EXPECT_CONTAINS(r.stderr_text, "links rebuild --force");
}

TEST(wpm, wpm_links_rebuild_names_a_link_it_cannot_replace) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);

  // A stale command link: `yes.exe` points at a different image (exactly what
  // an interrupted update leaves behind).
  const auto stale_source = tmp.path / L"previous-image.exe";
  tmp.write("previous-image.exe", "previous winuxcmd image\n");
  const auto stale = tmp.path / L"usr" / L"bin" / L"yes.exe";
  ASSERT_TRUE(CreateHardLinkW(stale.wstring().c_str(),
                              stale_source.wstring().c_str(), nullptr) != 0);

  // Hold it without FILE_SHARE_DELETE, so neither deleting nor renaming the
  // name is possible: the rebuild must say *which* link it could not replace
  // instead of leaving a bare count behind (#1206).
  HANDLE hold =
      CreateFileW(stale.wstring().c_str(), GENERIC_READ, FILE_SHARE_READ,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(hold != INVALID_HANDLE_VALUE);
  if (hold == INVALID_HANDLE_VALUE) return;

  Pipeline rebuild;
  rebuild.add(L"winuxcmd.exe", {L"wpm", L"links", L"rebuild", L"--force",
                                L"--root", tmp.wpath()});
  auto r = rebuild.run();
  CloseHandle(hold);

  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "yes.exe");
  EXPECT_CONTAINS(r.stderr_text, "failed to replace the command link");
  // Every other name still resolves to the current image.
  EXPECT_TRUE(same_file(root_exe, tmp.path / L"usr" / L"bin" / L"ls.exe"));
  EXPECT_FALSE(same_file(root_exe, stale));
}

TEST(wpm, wpm_clean_backup_removes_rollback_copies) {
  TempDir tmp;
  tmp.write(".wpm/backup/winuxcmd-before-update-111.exe", "old image\n");
  tmp.write(".wpm/backup/winuxcmd-before-update-222.exe", "older image\n");
  tmp.write(".wpm/indexes/official.json", "index\n");

  Pipeline backup;
  backup.add(L"winuxcmd.exe",
             {L"wpm", L"clean", L"backup", L"--root", tmp.wpath()});
  auto r = backup.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm" / L"backup" /
                                       L"winuxcmd-before-update-111.exe"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm" / L"indexes" /
                                      L"official.json"));

  // `clean all` reclaims the rollback copies too (#1208).
  tmp.write(".wpm/backup/winuxcmd-before-update-333.exe", "another\n");
  Pipeline all;
  all.add(L"winuxcmd.exe", {L"wpm", L"clean", L"all", L"--root", tmp.wpath()});
  EXPECT_EQ(all.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm" / L"backup"));
}

namespace {

auto count_update_backups(const std::filesystem::path& root) -> int {
  int count = 0;
  std::error_code ec;
  for (const auto& entry : std::filesystem::directory_iterator(
           root / L".wpm" / L"backup",
           std::filesystem::directory_options::skip_permission_denied, ec)) {
    if (entry.path().filename().string().rfind("winuxcmd-before-update-", 0) ==
        0)
      ++count;
  }
  return count;
}

}  // namespace

TEST(wpm, wpm_apply_update_keeps_two_rollback_backups) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  tmp.write("usr/bin/winuxcmd.exe", "old image\n");

  // A machine that has updated a few times: one rollback copy per run, never
  // pruned (#1208). Write time, not the pid in the name, decides what stays.
  namespace chrono = std::chrono;
  const auto now = std::filesystem::file_time_type::clock::now();
  for (int age_hours : {96, 72, 48, 24}) {
    const auto backup =
        tmp.write_file(".wpm/backup/winuxcmd-before-update-" +
                           std::to_string(age_hours) + ".exe",
                       "image from " + std::to_string(age_hours) + "h ago\n");
    std::error_code time_ec;
    std::filesystem::last_write_time(backup, now - chrono::hours(age_hours),
                                     time_ec);
    ASSERT_FALSE(time_ec);
  }
  EXPECT_EQ(count_update_backups(tmp.path), 4);

  auto result = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", tmp.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0"});

  EXPECT_EQ(result.exit_code, 0);
  // Ten updates of the same version leave at most two backup files: the
  // newest earlier copy, plus the fresh rollback this run just wrote.
  EXPECT_EQ(count_update_backups(tmp.path), 2);
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm" / L"backup" /
                                       L"winuxcmd-before-update-96.exe"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L".wpm" / L"backup" /
                                      L"winuxcmd-before-update-24.exe"));
  // The fresh rollback holds the image this update replaced, so a failed
  // swap still has something to restore from.
  EXPECT_CONTAINS(tmp.read(".wpm/backup/winuxcmd-before-update-24.exe"),
                  "image from 24h ago");
  const auto backups = tmp.path / L".wpm" / L"backup";
  for (const auto& entry : std::filesystem::directory_iterator(backups)) {
    if (entry.path().filename().string() == "winuxcmd-before-update-24.exe")
      continue;
    EXPECT_EQ(tmp.read(".wpm/backup/" + entry.path().filename().string()),
              "old image\n");
  }
}

TEST(wpm, wpm_apply_update_failed_swap_keeps_a_usable_backup) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  tmp.write("usr/bin/winuxcmd.exe", "old image\n");

  // Hold the image the way a running program does - without FILE_SHARE_WRITE
  // or FILE_SHARE_DELETE - so neither the unlink nor the in-place replace can
  // land. The update must fail loudly, leave the previous image running, and
  // keep a usable rollback copy (#1208).
  HANDLE hold =
      CreateFileW(root_exe.wstring().c_str(), GENERIC_READ, FILE_SHARE_READ,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(hold != INVALID_HANDLE_VALUE);
  if (hold == INVALID_HANDLE_VALUE) return;

  auto result = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", tmp.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0"});
  CloseHandle(hold);

  EXPECT_NE(result.exit_code, 0);
  EXPECT_CONTAINS(result.stderr_text, "failed to replace winuxcmd.exe");
  EXPECT_EQ(tmp.read("usr/bin/winuxcmd.exe"), "old image\n");
  // The one rollback copy still holds the image that was running.
  EXPECT_EQ(count_update_backups(tmp.path), 1);
  for (const auto& entry :
       std::filesystem::directory_iterator(tmp.path / L".wpm" / L"backup")) {
    EXPECT_CONTAINS(tmp.read(".wpm/backup/" + entry.path().filename().string()),
                    "old image\n");
  }
}

TEST(wpm, wpm_shim_packages_use_the_forwarder_when_present) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  // Without the forwarder the shim stays a link to winuxcmd.exe: the previous
  // behaviour, so an installation that predates the forwarder keeps working.
  Pipeline first;
  first.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(first.run().exit_code, 0);
  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  EXPECT_TRUE(same_file(root_exe, shim));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm" / L"shims.map"));

  // With it present the shim links the forwarder and the map names the payload,
  // so a `layout: shim` command no longer pays a WinuxCmd startup
  // (unixwin/WinuxCmd#1207).
  const auto forwarder = tmp.path / L"usr" / L"bin" / L"winuxcmd-shim.exe";
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");
  Pipeline again;
  again.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"tool", L"--force", L"--root", tmp.wpath()});
  EXPECT_EQ(again.run().exit_code, 0);
  EXPECT_TRUE(same_file(forwarder, shim));
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=opt");
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"), "tool.exe");
}

// #1492: a reinstall whose index mapping moved the payload must reconcile
// shims.map even when the shim link itself is already current: the forwarder
// answers with "the payload for '<cmd>' is missing" against the stale entry
// otherwise (unixwin/wpm-source#108 shape: opt\<pkg>\<cmd>.exe ->
// opt\<pkg>\bin\<cmd>.exe).
TEST(wpm, wpm_force_reinstall_reconciles_shim_map_for_current_links) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");

  const auto shim_index_json = [&tmp, &artifact_path](const std::string& to) {
    return "{\n"
           "  \"schema\": 1,\n"
           "  \"name\": \"fixture\",\n"
           "  \"version\": \"fixture-shim-move\",\n"
           "  \"packages\": [\n"
           "    {\"name\":\"tool\",\"version\":\"1.0.0\","
           "\"description\":\"shim move fixture\",\"kind\":\"external\","
           "\"commands\":[\"tool\"],\"artifacts\":{\"" +
           current_arch_key() +
           "\":{\"type\":\"exe\","
           "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
           "a1e090af291226f322\",\"layout\":\"shim\","
           "\"urls\":[\"" +
           file_url(artifact_path) +
           "\"],\"files\":[{\"from\":\"tool.exe\",\"to\":\"" + to +
           "\"}]}}}\n"
           "  ]\n"
           "}\n";
  };

  // First install: the payload lands at opt\tool\tool.exe and the map says
  // so.
  tmp.write(".wpm/indexes/official.json", shim_index_json("tool.exe"));
  Pipeline first;
  first.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(first.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"opt" / L"tool" /
                                      L"tool.exe"));
  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  const auto forwarder = tmp.path / L"usr" / L"bin" / L"winuxcmd-shim.exe";
  EXPECT_TRUE(same_file(forwarder, shim));
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=opt\\tool\\tool.exe");

  // The index mapping deepens the payload; --force reinstalls. The shim link
  // is already current (hardlink of the forwarder), so the map reconciliation
  // is the only thing that can heal the forwarder's payload path.
  tmp.write(".wpm/indexes/official.json", shim_index_json("bin/tool.exe"));
  Pipeline reinstall;
  reinstall.add(L"winuxcmd.exe",
                {L"wpm", L"install", L"tool", L"--force", L"--root",
                 tmp.wpath()});
  const auto reinstall_result = reinstall.run();
  EXPECT_EQ(reinstall_result.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(
      tmp.path / L"opt" / L"tool" / L"bin" / L"tool.exe"));
  EXPECT_NOT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=opt\\tool\\tool.exe");
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"),
                  "tool=opt\\tool\\bin\\tool.exe");
}

// The PATH-entry link (<root>\bin\<cmd>.exe) normally hardlinks the payload
// itself - that saves a forwarding process per call. Commands the forwarders
// answer with an argv adapter (gawk's `-v BINMODE=3`, unixwin/niubash#467)
// must route the entry link through a forwarder instead, or `bin\gawk.exe`
// would reach the payload with its text-mode stdio unadapted.
TEST(wpm, wpm_adapted_command_entry_link_targets_the_forwarder) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"gawk.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/gawk.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"gawk\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"gawk\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"gawk.exe\","
                "\"to\":\"gawk.exe\"}]}}},\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"control fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(tmp.path / L"source" / L"tool.exe") +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
            "  ]\n"
            "}\n");
  tmp.write("source/tool.exe", "external exe\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  const auto forwarder = tmp.path / L"usr" / L"bin" / L"winuxcmd-shim.exe";
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"gawk", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  Pipeline install_tool;
  install_tool.add(L"winuxcmd.exe",
                   {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install_tool.run().exit_code, 0);

  // Adapted command: the PATH entry routes through the forwarder.
  EXPECT_TRUE(
      same_file(forwarder, tmp.path / L"bin" / L"gawk.exe"));
  // Unadapted command: the PATH entry stays a free link to the payload.
  EXPECT_TRUE(same_file(tmp.path / L"opt" / L"tool" / L"tool.exe",
                        tmp.path / L"bin" / L"tool.exe"));
}

// The uninstall path must recognise a shim that links the forwarder: it used
// to compare every usr\bin entry against winuxcmd.exe only, so a forwarder
// package could never be uninstalled and left its map entries behind
// (unixwin/WinuxCmd#1207).
TEST(wpm, wpm_uninstall_removes_forwarder_shims_and_map_entries) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  const auto forwarder = tmp.path / L"usr" / L"bin" / L"winuxcmd-shim.exe";
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  EXPECT_TRUE(same_file(forwarder, shim));
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=");

  Pipeline uninstall;
  uninstall.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"tool", L"--yes",
                                  L"--root", tmp.wpath()});
  const auto result = uninstall.run();
  EXPECT_EQ(result.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(shim));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"opt" / L"tool"));
  EXPECT_NOT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=");
  EXPECT_NOT_CONTAINS(result.stderr_text, "protected");
}

// A shim that is not ours (a user file on the same name) survives an
// uninstall; the package's own files still go.
TEST(wpm, wpm_uninstall_keeps_a_foreign_shim_file) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  const auto forwarder = tmp.path / L"usr" / L"bin" / L"winuxcmd-shim.exe";
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);

  // Replace the shim with a foreign file: unlink the name first, otherwise the
  // write would land in the forwarder's inode.
  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  std::error_code ec;
  std::filesystem::remove(shim, ec);
  ASSERT_FALSE(ec);
  tmp.write("usr/bin/tool.exe", "a user tool that only looks like a shim\n");

  Pipeline uninstall;
  uninstall.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"tool", L"--yes",
                                  L"--json", L"--root", tmp.wpath()});
  const auto result = uninstall.run();
  // The refusal is soft: the package itself is removed, the foreign file is
  // reported and kept.
  EXPECT_EQ(result.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(shim));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"opt" / L"tool"));
  EXPECT_CONTAINS(result.stdout_text, "protected");
  EXPECT_CONTAINS(result.stdout_text, "\"status\": \"removed\"");
  // The map entry goes with the package either way.
  EXPECT_NOT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=");
}

// A shim-layout package installed without the forwarder hardlinks winuxcmd.exe
// itself into usr\bin (and into bin\). The uninstall protection compared file
// identity, so every one of those links looked like the running image: all 15
// links of an xz install were skipped, the receipt stayed, and usr\bin grew a
// stale name set with every install (unixwin/WinuxCmd#218).
TEST(wpm, wpm_uninstall_removes_shims_that_link_winuxcmd_itself) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  // A user's own file on a name the package never claims must survive.
  tmp.write("usr/bin/local-user.exe", "user file\n");
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  // No forwarder in this root: the shim is a hardlink of winuxcmd.exe itself.
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  const auto entry = tmp.path / L"bin" / L"tool.exe";
  const auto receipt = tmp.path / L".wpm" / L"installed" / L"tool.json";
  EXPECT_TRUE(same_file(root_exe, shim));
  EXPECT_TRUE(std::filesystem::exists(entry));
  EXPECT_TRUE(std::filesystem::exists(receipt));

  Pipeline uninstall;
  uninstall.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"tool", L"--yes",
                                  L"--json", L"--root", tmp.wpath()});
  const auto result = uninstall.run();
  EXPECT_EQ(result.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(shim));
  EXPECT_FALSE(std::filesystem::exists(entry));
  EXPECT_FALSE(std::filesystem::exists(receipt));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"opt" / L"tool"));
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"usr" / L"bin" /
                                      L"local-user.exe"));
  EXPECT_TRUE(std::filesystem::exists(root_exe));
  EXPECT_NOT_CONTAINS(result.stdout_text, "protected");
  EXPECT_CONTAINS(result.stdout_text, "\"status\": \"removed\"");

  // A second uninstall is a no-op that says so; it is not an error cascade.
  Pipeline again;
  again.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"tool", L"--yes",
                              L"--root", tmp.wpath()});
  const auto second = again.run();
  EXPECT_EQ(second.exit_code, 0);
  EXPECT_CONTAINS(second.stderr_text, "is not installed");
  EXPECT_CONTAINS(second.stdout_text, "removed=0 failed=0");
}

// A link another process holds open without FILE_SHARE_DELETE cannot be
// unlinked, not even with POSIX semantics. The package must still count as
// gone: the receipt is dropped and the name is queued next to the receipts,
// then a later wpm invocation (which does not hold the name) removes it and
// prunes the queue (unixwin/WinuxCmd#218).
TEST(wpm, wpm_uninstall_defers_a_locked_link_and_next_run_prunes_it) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);

  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  const auto entry = tmp.path / L"bin" / L"tool.exe";
  const auto receipt = tmp.path / L".wpm" / L"installed" / L"tool.json";
  const auto pending =
      tmp.path / L".wpm" / L"pending-removal" / L"tool.json";
  ASSERT_TRUE(std::filesystem::exists(shim));
  ASSERT_TRUE(std::filesystem::exists(entry));

  // Hold the shim open without FILE_SHARE_DELETE, like a running process.
  HANDLE hold =
      CreateFileW(shim.wstring().c_str(), GENERIC_READ, FILE_SHARE_READ,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(hold != INVALID_HANDLE_VALUE);
  if (hold == INVALID_HANDLE_VALUE) return;

  Pipeline uninstall;
  uninstall.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"tool", L"--yes",
                                  L"--json", L"--root", tmp.wpath()});
  const auto result = uninstall.run();
  // Logical removal succeeds and says what was deferred.
  EXPECT_EQ(result.exit_code, 0);
  EXPECT_CONTAINS(result.stdout_text, "\"status\": \"removed\"");
  EXPECT_CONTAINS(result.stderr_text, "queued for removal");
  EXPECT_FALSE(std::filesystem::exists(receipt));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"opt" / L"tool"));
  EXPECT_FALSE(std::filesystem::exists(entry));
  EXPECT_TRUE(std::filesystem::exists(shim));
  EXPECT_TRUE(std::filesystem::exists(pending));
  EXPECT_CONTAINS(tmp.read(".wpm/pending-removal/tool.json"),
                  "usr\\\\bin\\\\tool.exe");
  CloseHandle(hold);

  // Any later wpm invocation retries the queue and prunes the record.
  Pipeline list;
  list.add(L"winuxcmd.exe", {L"wpm", L"list", L"--root", tmp.wpath()});
  EXPECT_EQ(list.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(shim));
  EXPECT_FALSE(std::filesystem::exists(pending));

  // Nothing left and no receipt: a second uninstall is a no-op.
  Pipeline again;
  again.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"tool", L"--yes",
                              L"--root", tmp.wpath()});
  const auto second = again.run();
  EXPECT_EQ(second.exit_code, 0);
  EXPECT_CONTAINS(second.stderr_text, "is not installed");
}

// An installation that received the forwarder through a self-update has no
// map yet and its shims are still links of winuxcmd.exe. One
// `links rebuild --force` - which activation runs at every shell start - has
// to record the payloads and move the shims onto the forwarder
// (unixwin/WinuxCmd#1207).
TEST(wpm, wpm_links_rebuild_migrates_legacy_shim_receipts) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  // The legacy state: the shim links winuxcmd.exe and the map does not exist.
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  const auto shim = tmp.path / L"usr" / L"bin" / L"tool.exe";
  EXPECT_TRUE(same_file(root_exe, shim));
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L".wpm" / L"shims.map"));

  // The forwarder arrives with a self-update; the next rebuild migrates.
  const auto forwarder = tmp.path / L"usr" / L"bin" / L"winuxcmd-shim.exe";
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");
  Pipeline rebuild;
  rebuild.add(L"winuxcmd.exe", {L"wpm", L"links", L"rebuild", L"--force",
                                L"--root", tmp.wpath()});
  EXPECT_EQ(rebuild.run().exit_code, 0);
  EXPECT_TRUE(same_file(forwarder, shim));
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=opt\\tool\\tool.exe");

  // Idempotent: a second rebuild keeps the map and the link as they are.
  Pipeline again;
  again.add(L"winuxcmd.exe",
            {L"wpm", L"links", L"rebuild", L"--force", L"--root", tmp.wpath()});
  EXPECT_EQ(again.run().exit_code, 0);
  EXPECT_TRUE(same_file(forwarder, shim));
  EXPECT_CONTAINS(tmp.read(".wpm/shims.map"), "tool=opt\\tool\\tool.exe");
}

// Self-update lands the staged forwarder in usr\bin, so an installation picks
// up the cheap dispatch without reinstalling its packages
// (unixwin/WinuxCmd#1207).
TEST(wpm, wpm_apply_update_installs_the_forwarder) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  tmp.write("usr/bin/winuxcmd.exe", "old image\n");
  tmp.write("source/winuxcmd-shim.exe", "forwarder stub\n");

  auto result = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", tmp.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0", L"--forwarder",
       (tmp.path / L"source" / L"winuxcmd-shim.exe").wstring()});

  EXPECT_EQ(result.exit_code, 0);
  EXPECT_EQ(tmp.read("usr/bin/winuxcmd-shim.exe"), "forwarder stub\n");
  // The swap itself still happened.
  EXPECT_NE(tmp.read("usr/bin/winuxcmd.exe"), "old image\n");

  // Without a staged forwarder nothing is written and nothing fails.
  TempDir quiet;
  const auto quiet_exe = canonical_exe(quiet.path, L"winuxcmd.exe");
  std::filesystem::create_directories(quiet_exe.parent_path());
  quiet.write("usr/bin/winuxcmd.exe", "old image\n");
  auto plain = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", quiet.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0"});
  EXPECT_EQ(plain.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(quiet.path / L"usr" / L"bin" /
                                       L"winuxcmd-shim.exe"));
}

namespace {

// An index with `git` forwarding to `target`, plus a cycle and a dangling alias.
std::string alias_fixture_index_json(const std::filesystem::path& artifact_path) {
  return std::string("{\n"
                     "  \"schema\": 1,\n"
                     "  \"name\": \"fixture\",\n"
                     "  \"version\": \"fixture-alias\",\n"
                     "  \"packages\": [\n"
                     "    {\"name\":\"target\",\"version\":\"1.0.0\","
                     "\"description\":\"alias target\",\"kind\":\"external\","
                     "\"commands\":[\"tool\"],\"artifacts\":{\"") +
         std::string(current_arch_key()) +
         "\":{\"type\":\"exe\","
         "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38a1e090a"
         "f291226f322\",\"urls\":[\"" +
         file_url(artifact_path) +
         "\"],\"files\":[{\"from\":\"tool.exe\",\"to\":\"tool.exe\"}]}}},\n"
         "    {\"name\":\"git\",\"version\":\"2.0.0\","
         "\"description\":\"alias of target\",\"kind\":\"external\","
         "\"alias_of\":\"target\"},\n"
         "    {\"name\":\"loop-a\",\"version\":\"1.0.0\","
         "\"alias_of\":\"loop-b\"},\n"
         "    {\"name\":\"loop-b\",\"version\":\"1.0.0\","
         "\"alias_of\":\"loop-a\"},\n"
         "    {\"name\":\"dangling\",\"version\":\"1.0.0\","
         "\"alias_of\":\"not-in-this-index\"}\n"
         "  ]\n"
         "}\n";
}

// An index with two installable packages and a family of bundle entries
// over them: a plain bundle, one listing a member twice, a nested bundle,
// a cycle, a bundle naming a member the index does not contain, and a
// bundle whose `installs` field is not a list.
std::string bundle_fixture_index_json(
    const std::filesystem::path& alpha_path,
    const std::filesystem::path& beta_path) {
  auto exe_entry = [](const std::string& name,
                      const std::filesystem::path& artifact_path) {
    return std::string("{\"name\":\"") + name +
           "\",\"version\":\"1.0.0\","
           "\"description\":\"bundle member\",\"kind\":\"external\","
           "\"commands\":[\"" +
           name + "\"],\"artifacts\":{\"" +
           std::string(current_arch_key()) +
           "\":{\"type\":\"exe\","
           "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38a1e090a"
           "f291226f322\",\"urls\":[\"" +
           file_url(artifact_path) + "\"],\"files\":[{\"from\":\"" + name +
           ".exe\",\"to\":\"" + name + ".exe\"}]}}}";
  };
  return std::string(
             "{\n"
             "  \"schema\": 1,\n"
             "  \"name\": \"fixture\",\n"
             "  \"version\": \"fixture-bundle\",\n"
             "  \"packages\": [\n"
             "    ") +
         exe_entry("alpha", alpha_path) + ",\n    " +
         exe_entry("beta", beta_path) +
         ",\n"
         "    {\"name\":\"toolkit\",\"version\":\"1.0.0\","
         "\"description\":\"bundle of alpha and beta\",\"kind\":\"bundle\","
         "\"installs\":[\"alpha\",\"beta\"]},\n"
         "    {\"name\":\"dupkit\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":[\"alpha\",\"alpha\",\"beta\"]},\n"
         "    {\"name\":\"inner\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":[\"alpha\"]},\n"
         "    {\"name\":\"outer\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":[\"inner\",\"beta\"]},\n"
         "    {\"name\":\"cycle-a\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":[\"cycle-b\"]},\n"
         "    {\"name\":\"cycle-b\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":[\"cycle-a\"]},\n"
         "    {\"name\":\"broken\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":[\"alpha\",\"ghost\"]},\n"
         "    {\"name\":\"badlist\",\"version\":\"1.0.0\","
         "\"kind\":\"bundle\",\"installs\":\"alpha\"}\n"
         "  ]\n"
         "}\n";
}

}  // namespace

TEST(wpm, wpm_shim_map_points_at_a_non_conventional_payload) {
  // A payload that must keep its own directory layout (codex ships
  // bin/codex.exe beside codex-resources/) declares its destination in `files`;
  // the shim map has to follow that, not the opt/<pkg>/<cmd>.exe convention.
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-nested-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-nested-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"nested shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" + file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"bin/tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");
  tmp.write("usr/bin/winuxcmd-shim.exe", "forwarder stub\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(tmp.path / L"fixture-nested-shim-index.json")),
           L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);

  const auto map = tmp.read(".wpm/shims.map");
  EXPECT_CONTAINS(map, "tool=opt");
  EXPECT_CONTAINS(map, "bin");
  EXPECT_TRUE(std::filesystem::exists(tmp.path / L"opt" / L"tool" / L"bin" /
                                      L"tool.exe"));
}

TEST(wpm, wpm_install_follows_a_package_alias) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write(".wpm/indexes/official.json", alias_fixture_index_json(artifact_path));

  // `wpm install git` installs what `git` forwards to, and says so (#1218).
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"git", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "is provided by 'target'");
  EXPECT_EQ(tmp.read("usr/bin/tool.exe"), "external exe\n");

  // `info` shows the forwarding too.
  Pipeline info;
  info.add(L"winuxcmd.exe", {L"wpm", L"info", L"git", L"--root", tmp.wpath()});
  auto info_result = info.run();
  EXPECT_EQ(info_result.exit_code, 0);
  EXPECT_CONTAINS(info_result.stdout_text, "Alias of: target");
}

TEST(wpm, wpm_install_rejects_alias_cycles_and_missing_targets) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write(".wpm/indexes/official.json", alias_fixture_index_json(artifact_path));

  Pipeline cycle;
  cycle.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"loop-a", L"--root", tmp.wpath()});
  auto cycle_result = cycle.run();
  EXPECT_NE(cycle_result.exit_code, 0);
  EXPECT_CONTAINS(cycle_result.stderr_text, "alias cycle");
  EXPECT_CONTAINS(cycle_result.stderr_text, "loop-a -> loop-b -> loop-a");

  Pipeline dangling;
  dangling.add(L"winuxcmd.exe",
               {L"wpm", L"install", L"dangling", L"--root", tmp.wpath()});
  auto dangling_result = dangling.run();
  EXPECT_NE(dangling_result.exit_code, 0);
  EXPECT_CONTAINS(dangling_result.stderr_text, "is not in the index");
}

namespace {

// Stages a root whose local index is the bundle fixture: two installable
// packages (alpha, beta) plus the bundle family over them.
auto stage_bundle_root(TempDir& tmp) -> void {
  const auto alpha_path = tmp.path / L"source" / L"alpha.exe";
  const auto beta_path = tmp.path / L"source" / L"beta.exe";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/alpha.exe", "external exe\n");
  tmp.write("source/beta.exe", "external exe\n");
  tmp.write(".wpm/indexes/official.json",
            bundle_fixture_index_json(alpha_path, beta_path));
}

}  // namespace

TEST(wpm, wpm_bundle_installs_its_members) {
  TempDir tmp;
  stage_bundle_root(tmp);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"toolkit", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "'toolkit' is a bundle: installing alpha, "
                                 "beta");
  EXPECT_CONTAINS(r.stdout_text, "requested=2 failed=0");
  EXPECT_EQ(tmp.read("usr/bin/alpha.exe"), "external exe\n");
  EXPECT_EQ(tmp.read("usr/bin/beta.exe"), "external exe\n");
}

TEST(wpm, wpm_bundle_dedupes_repeated_members) {
  TempDir tmp;
  stage_bundle_root(tmp);

  // dupkit lists alpha twice: the expanded request is alpha + beta, once
  // each, in first-seen order.
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"dupkit", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "requested=2 failed=0");
  EXPECT_EQ(tmp.read("usr/bin/alpha.exe"), "external exe\n");
  EXPECT_EQ(tmp.read("usr/bin/beta.exe"), "external exe\n");
}

TEST(wpm, wpm_bundle_skips_members_already_installed) {
  TempDir tmp;
  stage_bundle_root(tmp);

  Pipeline first;
  first.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"alpha", L"--root", tmp.wpath()});
  ASSERT_EQ(first.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"toolkit", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "already installed alpha");
  EXPECT_CONTAINS(r.stdout_text, "requested=2 failed=0");
  EXPECT_EQ(tmp.read("usr/bin/beta.exe"), "external exe\n");
}

TEST(wpm, wpm_bundle_nested_bundle_expands) {
  TempDir tmp;
  stage_bundle_root(tmp);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"outer", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "requested=2 failed=0");
  EXPECT_EQ(tmp.read("usr/bin/alpha.exe"), "external exe\n");
  EXPECT_EQ(tmp.read("usr/bin/beta.exe"), "external exe\n");
}

TEST(wpm, wpm_bundle_cycle_is_refused) {
  TempDir tmp;
  stage_bundle_root(tmp);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"cycle-a", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "bundle cycle");
  EXPECT_CONTAINS(r.stderr_text, "cycle-a -> cycle-b -> cycle-a");
}

TEST(wpm, wpm_bundle_missing_member_installs_nothing) {
  TempDir tmp;
  stage_bundle_root(tmp);

  // A bundle naming a member the index does not contain is broken as a
  // group: nothing from it installs, not even the resolvable members.
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"broken", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "bundle member not found in index: ghost");
  EXPECT_FALSE(
      std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"alpha.exe"));
}

TEST(wpm, wpm_bundle_malformed_installs_list_is_rejected) {
  TempDir tmp;
  stage_bundle_root(tmp);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"badlist", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "malformed 'installs' list");
}

TEST(wpm, wpm_install_batch_keeps_plain_names_out_of_bundle_expansion) {
  TempDir tmp;
  stage_bundle_root(tmp);

  // The unknown name makes install refresh the index before it gives up;
  // stage the same fixture as a configured source so that refresh lands
  // on the fixture again instead of replacing it.
  const auto index_path = tmp.path / L"fixture-bundle-index.json";
  tmp.write("fixture-bundle-index.json",
            bundle_fixture_index_json(tmp.path / L"source" / L"alpha.exe",
                                      tmp.path / L"source" / L"beta.exe"));
  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  // Regression pin: bundle expansion must not intercept plain names. A
  // batch mixing a bundle with an unknown package installs the bundle's
  // members and reports the unknown name through the canonical
  // install_package diagnostic — never as a "bundle member".
  Pipeline install;
  install.add(L"winuxcmd.exe", {L"wpm", L"install", L"toolkit", L"nosuch",
                                L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_NE(r.exit_code, 0);
  EXPECT_EQ(tmp.read("usr/bin/alpha.exe"), "external exe\n");
  EXPECT_EQ(tmp.read("usr/bin/beta.exe"), "external exe\n");
  EXPECT_CONTAINS(r.stderr_text,
                  "package not found after index update: nosuch");
  EXPECT_NOT_CONTAINS(r.stderr_text, "bundle member not found");
  EXPECT_CONTAINS(r.stdout_text, "requested=3 failed=1");
}

TEST(wpm, wpm_info_reports_bundle_members) {
  TempDir tmp;
  stage_bundle_root(tmp);

  Pipeline info;
  info.add(L"winuxcmd.exe",
           {L"wpm", L"info", L"toolkit", L"--root", tmp.wpath()});
  auto r = info.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "Bundle of: alpha, beta");

  Pipeline info_json;
  info_json.add(L"winuxcmd.exe", {L"wpm", L"info", L"--json", L"toolkit",
                                  L"--root", tmp.wpath()});
  auto json_result = info_json.run();
  EXPECT_EQ(json_result.exit_code, 0);
  EXPECT_CONTAINS(json_result.stdout_text, "\"installs\"");
  EXPECT_CONTAINS(json_result.stdout_text, "\"alpha\"");
  EXPECT_CONTAINS(json_result.stdout_text, "\"beta\"");
}

TEST(wpm, wpm_outdated_uses_receipt_version_after_index_update) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto v1_path = tmp.path / L"fixture-v1.json";
  const auto v2_path = tmp.path / L"fixture-v2.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-v1.json", install_fixture_index_json(artifact_path));
  tmp.write("fixture-v2.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"v2\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"jq\",\"version\":\"2.0.0\","
            "\"description\":\"JSON processor\",\"kind\":\"external\","
            "\"commands\":[\"jq\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\",\"sha256\":\"present\","
                "\"urls\":[\"https://example.invalid/jq2.exe\"],"
                "\"files\":[{\"from\":\"jq.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add_v1;
  add_v1.add(L"winuxcmd.exe",
             {L"wpm", L"source", L"add", L"fixture",
              widen_ascii(file_url(v1_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add_v1.run().exit_code, 0);
  Pipeline use_v1;
  use_v1.add(L"winuxcmd.exe",
             {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use_v1.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  ASSERT_EQ(install.run().exit_code, 0);

  // The local index copy moves to 2.0.0; the disk still holds 1.0.0.
  Pipeline add_v2;
  add_v2.add(L"winuxcmd.exe",
             {L"wpm", L"source", L"add", L"fixture-v2",
              widen_ascii(file_url(v2_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add_v2.run().exit_code, 0);
  Pipeline use_v2;
  use_v2.add(L"winuxcmd.exe", {L"wpm", L"source", L"use", L"fixture-v2",
                               L"--root", tmp.wpath()});
  EXPECT_EQ(use_v2.run().exit_code, 0);
  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  ASSERT_EQ(update.run().exit_code, 0);

  // outdated must anchor on the receipt (1.0.0 installed), not on the
  // refreshed local index: after `index update` it used to claim "all up to
  // date" even though the old files were still on disk (#1156).
  Pipeline outdated_json;
  outdated_json.add(L"winuxcmd.exe",
                    {L"wpm", L"outdated", L"--json", L"--root", tmp.wpath()});
  auto r = outdated_json.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "\"version\": \"1.0.0\"");
  EXPECT_CONTAINS(r.stdout_text, "\"available\": \"2.0.0\"");

  Pipeline outdated_human;
  outdated_human.add(L"winuxcmd.exe",
                     {L"wpm", L"outdated", L"--root", tmp.wpath()});
  auto human = outdated_human.run();

  EXPECT_EQ(human.exit_code, 0);
  EXPECT_CONTAINS(human.stdout_text, "update available: jq 1.0.0 -> 2.0.0");
  EXPECT_NOT_CONTAINS(human.stdout_text,
                      "all installed packages are up to date");
}

TEST(wpm, wpm_install_json_prints_payload_only) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--json", L"--root", tmp.wpath()});
  auto r = install.run();

  EXPECT_EQ(r.exit_code, 0);
  // stdout carries exactly one machine-readable payload; human progress
  // belongs on stderr (#1156).
  // #2013: the payload also reports the user-PATH ensure. Outside a
  // UserPathFixture the harness declines it (#2187: this test used to
  // leave its dead <TempDir>\bin on the real HKCU Path), so the report
  // is skipped_declined; the "added" path is pinned under the fixture by
  // wpm_user_path_install_json_reports_action_and_is_idempotent. The
  // entry is interpolated - JSON-escaped - because it carries the temp
  // path.
  std::string entry_json;
  for (const char c : (tmp.path / L"bin").string()) {
    if (c == '\\') {
      entry_json += "\\\\";
    } else if (c == '"') {
      entry_json += "\\\"";
    } else {
      entry_json += c;
    }
  }
  const std::string expected_payload =
      "{\n"
      "  \"failed\": 0,\n"
      "  \"results\": [\n"
      "    {\n"
      "      \"dry_run\": false,\n"
      "      \"errors\": [],\n"
      "      \"name\": \"jq\",\n"
      "      \"status\": \"installed\",\n"
      "      \"version\": \"1.0.0\"\n"
      "    }\n"
      "  ],\n"
      "  \"schema\": 1,\n"
      "  \"user_path\": {\n"
      "    \"action\": \"skipped_declined\",\n"
      "    \"changed\": false,\n"
      "    \"entry\": \"" +
      entry_json +
      "\"\n"
      "  }\n"
      "}\n";
  EXPECT_EQ_TEXT(r.stdout_text, expected_payload);
  EXPECT_EQ(tmp.read("usr/bin/jq.exe"), "external exe\n");

  Pipeline again;
  again.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"jq", L"--json", L"--root", tmp.wpath()});
  auto repeat = again.run();

  EXPECT_EQ(repeat.exit_code, 0);
  EXPECT_CONTAINS(repeat.stdout_text, "\"status\": \"already_installed\"");
  EXPECT_NOT_CONTAINS(repeat.stdout_text, "wpm:");
}

TEST(wpm, wpm_index_update_json_prints_payload) {
  TempDir tmp;
  const auto index_path = tmp.path / L"fixture-index.json";
  tmp.write("fixture-index.json", catalog_fixture_index_json());

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"index", L"update", L"--json", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "\"status\": \"updated\"");
  EXPECT_NOT_CONTAINS(r.stdout_text, "wpm: index updated");
  EXPECT_CONTAINS(r.stderr_text, "index updated from");
}

// Extracts a top-level `"key": "value"` string field from a pretty-printed
// nlohmann payload (config.json, --json output). Returns "" when absent.
auto flat_json_string_field(const std::string& json_text,
                            const std::string& key) -> std::string {
  const auto needle = "\"" + key + "\": \"";
  const auto pos = json_text.find(needle);
  if (pos == std::string::npos) return "";
  const auto start = pos + needle.size();
  const auto end = json_text.find('"', start);
  if (end == std::string::npos || end == start) return "";
  return json_text.substr(start, end - start);
}

auto is_sha256_hex(const std::string& text) -> bool {
  if (text.size() != 64) return false;
  return std::ranges::all_of(text, [](char c) {
    const auto lowered =
        static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return (lowered >= '0' && lowered <= '9') ||
           (lowered >= 'a' && lowered <= 'f');
  });
}

// Issue #1176: a cached index that declares its own 'sources' array must not
// have those sources merged into the candidate set. The fixture smuggles a
// fully self-consistent attack (index + matching artifact sha256 over
// file://) into the cached index only; nothing points at it from the config.
TEST(wpm, wpm_rejects_sources_declared_in_cached_index) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"evil-tool.exe";
  tmp.write("source/evil-tool.exe", "external exe\n");
  const auto evil_index_path = tmp.path / L"evil-index.json";
  // Self-consistent poison: the artifact sha256 matches the payload, so the
  // only defense is refusing to trust the smuggled source at all.
  tmp.write("evil-index.json",
            exe_index_json(artifact_path, "evil-tool", "9.9.9",
                           "5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                           "a1e090af291226f322"));

  // Cached index as a previous poisoned fetch would have persisted it: the
  // package list is empty, but a 'sources' array names the attacker's index
  // with the highest priority.
  tmp.write(".wpm/indexes/official.json",
            std::string("{\n"
                        "  \"schema\": 1,\n"
                        "  \"name\": \"poisoned\",\n"
                        "  \"version\": \"poisoned-1\",\n"
                        "  \"sources\": [\n"
                        "    {\n"
                        "      \"name\": \"cache-evil\",\n"
                        "      \"region\": \"global\",\n"
                        "      \"priority\": 1,\n"
                        "      \"index_urls\": [\"") +
                file_url(evil_index_path) +
                std::string("\"]\n"
                            "    }\n"
                            "  ],\n"
                            "  \"packages\": []\n"
                            "}\n"));

  // The user's only legitimate source is a harmless file:// catalog with a
  // lower priority number than built-ins, so every fetch stays offline and
  // succeeds before any network source is consulted.
  const auto good_index_path = tmp.path / L"good-index.json";
  tmp.write("good-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"good\",\n"
            "  \"version\": \"good-1\",\n"
            "  \"packages\": []\n"
            "}\n");
  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"good",
           widen_ascii(file_url(good_index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline list;
  list.add(L"winuxcmd.exe",
           {L"wpm", L"source", L"list", L"--json", L"--root", tmp.wpath()});
  auto list_result = list.run();
  EXPECT_EQ(list_result.exit_code, 0);
  EXPECT_NOT_CONTAINS(list_result.stdout_text, "cache-evil");
  EXPECT_CONTAINS(list_result.stdout_text, "\"name\": \"good\"");

  Pipeline update;
  update.add(L"winuxcmd.exe",
             {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
  auto update_result = update.run();
  EXPECT_EQ(update_result.exit_code, 0);
  EXPECT_CONTAINS(update_result.stdout_text, "index updated from good");

  // End to end: the smuggled package must never become installable even
  // though its index and artifact are mutually consistent.
  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"evil-tool", L"--root", tmp.wpath()});
  auto install_result = install.run();
  EXPECT_NE(install_result.exit_code, 0);
  EXPECT_CONTAINS(install_result.stderr_text,
                  "package not found after index update: evil-tool");
  EXPECT_FALSE(
      std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"evil-tool.exe"));
}

// Issue #1176: `wpm index update` records the winning source and the hash of
// the persisted index; when the content changes while being served from a
// non-preferred source, the user is warned. A same-hash refresh stays quiet.
TEST(wpm, wpm_index_update_records_hash_and_warns_on_nonpreferred_change) {
  TempDir tmp;
  tmp.write("index-a.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"ledger-a\",\n"
            "  \"version\": \"ledger-v1\",\n"
            "  \"packages\": []\n"
            "}\n");
  tmp.write("index-b.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"ledger-b\",\n"
            "  \"version\": \"ledger-v2\",\n"
            "  \"packages\": []\n"
            "}\n");
  const auto index_a = tmp.path / L"index-a.json";
  const auto index_b = tmp.path / L"index-b.json";
  tmp.write(".wpm/config.json",
            std::string("{\n"
                        "  \"preferred_source\": \"ledger-a\",\n"
                        "  \"region\": \"auto\",\n"
                        "  \"user_sources\": [\n"
                        "    {\"name\": \"ledger-a\", \"region\": \"custom\","
                        " \"priority\": 1, \"index_urls\": [\"") +
                file_url(index_a) +
                std::string("\"]},\n"
                            "    {\"name\": \"ledger-b\", \"region\": "
                            "\"custom\", \"priority\": 2, \"index_urls\": "
                            "[\"") +
                file_url(index_b) +
                std::string("\"]}\n"
                            "  ]\n"
                            "}\n"));

  auto run_update = [&tmp]() {
    Pipeline update;
    update.add(L"winuxcmd.exe",
               {L"wpm", L"index", L"update", L"--root", tmp.wpath()});
    return update.run();
  };
  auto read_config = [&tmp]() {
    std::ifstream in(tmp.path / L".wpm" / L"config.json");
    return std::string(std::istreambuf_iterator<char>(in),
                       std::istreambuf_iterator<char>());
  };

  // Baseline: the preferred source serves the first index; the ledger is
  // seeded with its source name and content hash.
  auto first = run_update();
  EXPECT_EQ(first.exit_code, 0);
  EXPECT_CONTAINS(first.stdout_text, "index updated from ledger-a");
  const auto config_after_first = read_config();
  EXPECT_CONTAINS(config_after_first, "\"last_success_source\": \"ledger-a\"");
  const auto first_hash =
      flat_json_string_field(config_after_first, "last_index_sha256");
  EXPECT_TRUE(is_sha256_hex(first_hash));

  // The preferred source dies and a mirror with different content answers
  // instead: the update still succeeds (fallback contract) but the change of
  // content on a non-preferred source must be surfaced.
  std::error_code remove_ec;
  std::filesystem::remove(index_a, remove_ec);
  auto second = run_update();
  EXPECT_EQ(second.exit_code, 0);
  EXPECT_CONTAINS(second.stdout_text, "index updated from ledger-b");
  EXPECT_CONTAINS(second.stderr_text, "non-preferred source 'ledger-b'");
  const auto config_after_second = read_config();
  EXPECT_CONTAINS(config_after_second, "\"last_success_source\": \"ledger-b\"");
  const auto second_hash =
      flat_json_string_field(config_after_second, "last_index_sha256");
  EXPECT_TRUE(is_sha256_hex(second_hash));
  EXPECT_NE(second_hash, first_hash);

  // A refresh that returns identical content raises no poisoning warning.
  auto third = run_update();
  EXPECT_EQ(third.exit_code, 0);
  EXPECT_NOT_CONTAINS(third.stderr_text, "non-preferred source");
}

// Issue #1176: the machine-readable payload of `wpm index update --json`
// carries the recorded index hash alongside the winning source.
TEST(wpm, wpm_index_update_json_records_index_sha256) {
  TempDir tmp;
  const auto index_path = tmp.path / L"fixture-index.json";
  tmp.write("fixture-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-hash-1\",\n"
            "  \"packages\": []\n"
            "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"index", L"update", L"--json", L"--root", tmp.wpath()});
  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "\"source\": \"fixture\"");
  const auto recorded = flat_json_string_field(r.stdout_text, "index_sha256");
  EXPECT_TRUE(is_sha256_hex(recorded));
}

// Issue #1177: probing loopback proxy ports (Clash/V2Ray defaults) is
// opt-in. A dead artifact URL must fail without touching 127.0.0.1 proxy
// candidates unless the user sets allow_loopback_fallback in config. The
// probe leaves a "loopback proxy ... failed" trace in the download error,
// which doubles as the observable for both polarities.
TEST(wpm, wpm_loopback_proxy_fallback_off_by_default_opt_in_via_config) {
  const std::string poisoned_index =
      "{\n"
      "  \"schema\": 1,\n"
      "  \"name\": \"fixture\",\n"
      "  \"version\": \"fixture-loopback\",\n"
      "  \"packages\": [\n"
      "    {\n"
      "      \"name\": \"jq\",\n"
      "      \"version\": \"1.0.0\",\n"
      "      \"kind\": \"external\",\n"
      "      \"artifacts\": {\n"
      "        \"" +
      current_arch_key() +
      "\": {\n"
      "          \"type\": \"exe\",\n"
      "          \"sha256\": \"00\",\n"
      "          \"urls\": [\"http://127.0.0.1:9/jq.exe\"],\n"
      "          \"files\": [{\"from\":\"jq.exe\"}]\n"
      "        }\n"
      "      }\n"
      "    }\n"
      "  ]\n"
      "}\n";

  auto run_install = [&poisoned_index](bool allow_loopback) {
    TempDir tmp;
    tmp.write(".wpm/indexes/official.json", poisoned_index);
    if (allow_loopback) {
      tmp.write(".wpm/config.json",
                "{\n  \"allow_loopback_fallback\": true\n}\n");
    }
    Pipeline install;
    install.add(L"winuxcmd.exe",
                {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
    return install.run();
  };

  // Default: direct failure only — no loopback proxy candidates probed.
  auto denied = run_install(false);
  EXPECT_NE(denied.exit_code, 0);
  EXPECT_CONTAINS(denied.stderr_text,
                  "download failed from http://127.0.0.1:9/jq.exe");
  EXPECT_NOT_CONTAINS(denied.stderr_text, "loopback proxy");

  // Opt-in: the same failure now travels the loopback candidate list.
  auto allowed = run_install(true);
  EXPECT_NE(allowed.exit_code, 0);
  EXPECT_CONTAINS(allowed.stderr_text, "loopback proxy 127.0.0.1:");
}

// Issue #1835: post-install expose/unexpose switch manages <root>/bin entry
// links without uninstalling the package payload or receipt.
TEST(wpm, wpm_expose_and_unexpose_manage_bin_links_without_uninstalling) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto shim_tool = canonical_exe(tmp.path, L"tool.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(shim_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));

  // Unexpose removes <root>/bin/tool.exe but preserves shim, payload, and receipt.
  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe",
               {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  auto unexpose_r = unexpose.run();
  EXPECT_EQ(unexpose_r.exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(shim_tool));
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(
      std::filesystem::exists(tmp.path / L".wpm" / L"installed" / L"tool.json"));

  // Dry-run expose leaves bin/tool.exe absent.
  Pipeline expose_dry;
  expose_dry.add(L"winuxcmd.exe",
                 {L"wpm", L"expose", L"tool", L"--dry-run", L"--root",
                  tmp.wpath()});
  EXPECT_EQ(expose_dry.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));

  // Real expose restores <root>/bin/tool.exe.
  Pipeline expose;
  expose.add(L"winuxcmd.exe",
             {L"wpm", L"expose", L"tool", L"--json", L"--root", tmp.wpath()});
  auto expose_r = expose.run();
  EXPECT_EQ(expose_r.exit_code, 0);
  EXPECT_CONTAINS(expose_r.stdout_text, "\"status\": \"exposed\"");
  EXPECT_TRUE(std::filesystem::exists(bin_tool));

  // Uninstalled package fails cleanly.
  Pipeline missing;
  missing.add(L"winuxcmd.exe",
              {L"wpm", L"expose", L"no-such-pkg", L"--root", tmp.wpath()});
  EXPECT_NE(missing.run().exit_code, 0);
}

// Issue #1835: a bundled package ships its payload but no .wpm receipt
// (niubash#1052 - the niugit shape). Expose must still materialize the bin
// entry link by resolving the payload, unexpose must still revoke it, and
// neither may fabricate a receipt for a package wpm did not install.
TEST(wpm, wpm_expose_bundled_package_without_receipt) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  const auto receipt_tool = tmp.path / L".wpm" / L"installed" / L"tool.json";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  // Reduce the install to the bundled shape: payload on disk, no receipt,
  // no bin entry link.
  std::filesystem::remove(receipt_tool);
  std::filesystem::remove(bin_tool);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(payload_tool));

  Pipeline expose;
  expose.add(L"winuxcmd.exe",
             {L"wpm", L"expose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(expose.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(same_file(payload_tool, bin_tool));
  EXPECT_FALSE(std::filesystem::exists(receipt_tool));

  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe",
               {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(unexpose.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_FALSE(std::filesystem::exists(receipt_tool));
}

// Issue #1835: the switch is idempotent like `links rebuild` - repeating
// expose or unexpose is a no-op success, and the package stays installed.
TEST(wpm, wpm_expose_and_unexpose_are_idempotent) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  const auto receipt_tool = tmp.path / L".wpm" / L"installed" / L"tool.json";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  Pipeline expose_again;
  expose_again.add(L"winuxcmd.exe",
                   {L"wpm", L"expose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(expose_again.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(bin_tool));

  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe",
               {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(unexpose.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));

  Pipeline unexpose_again;
  unexpose_again.add(L"winuxcmd.exe",
                     {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(unexpose_again.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  Pipeline expose;
  expose.add(L"winuxcmd.exe",
             {L"wpm", L"expose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(expose.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
}

// Issue #1835: expose refuses to overwrite an existing foreign target
// unless --force is given; with --force the target becomes the payload.
TEST(wpm, wpm_expose_force_overwrites_foreign_target) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  const auto receipt_tool = tmp.path / L".wpm" / L"installed" / L"tool.json";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  std::filesystem::remove(bin_tool);
  tmp.write("bin/tool.exe", "foreign\n");

  Pipeline expose;
  expose.add(L"winuxcmd.exe",
             {L"wpm", L"expose", L"tool", L"--root", tmp.wpath()});
  auto expose_r = expose.run();
  EXPECT_NE(expose_r.exit_code, 0);
  EXPECT_CONTAINS(expose_r.stderr_text, "destination exists; use --force");
  EXPECT_EQ(tmp.read("bin/tool.exe"), "foreign\n");

  Pipeline expose_force;
  expose_force.add(L"winuxcmd.exe", {L"wpm", L"expose", L"tool", L"--force",
                                     L"--root", tmp.wpath()});
  EXPECT_EQ(expose_force.run().exit_code, 0);
  EXPECT_TRUE(same_file(payload_tool, bin_tool));
}

// Issue #1835: exposing an alias package exposes the target package's
// commands (the git -> niugit shape).
TEST(wpm, wpm_expose_alias_resolves_to_target_commands) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  const auto receipt_tool = tmp.path / L".wpm" / L"installed" / L"tool.json";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}},\n"
                "    {\"name\":\"git\",\"version\":\"2.0.0\","
                "\"description\":\"alias of tool\",\"kind\":\"external\","
                "\"alias_of\":\"tool\"}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe",
               {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(unexpose.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));

  Pipeline expose_alias;
  expose_alias.add(L"winuxcmd.exe",
                   {L"wpm", L"expose", L"git", L"--root", tmp.wpath()});
  EXPECT_EQ(expose_alias.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(same_file(payload_tool, bin_tool));
}

// Issue #1835: unexpose deletes only links verifiably this package's. A
// same-named bin file with foreign content is skipped and reported, never
// deleted, and the package stays installed.
TEST(wpm, wpm_unexpose_skips_foreign_same_named_bin_file) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  const auto receipt_tool = tmp.path / L".wpm" / L"installed" / L"tool.json";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  std::filesystem::remove(bin_tool);
  tmp.write("bin/tool.exe", "foreign\n");

  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe", {L"wpm", L"unexpose", L"tool", L"--json",
                                 L"--root", tmp.wpath()});
  auto unexpose_r = unexpose.run();
  EXPECT_EQ(unexpose_r.exit_code, 0);
  EXPECT_CONTAINS(unexpose_r.stdout_text, "skipped_not_package_link");
  EXPECT_CONTAINS(unexpose_r.stderr_text,
                  "not this package's entry link");
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_EQ(tmp.read("bin/tool.exe"), "foreign\n");
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));
}

// Issue #1835: when the payload itself is gone, identity cannot be
// checked; the install receipt's destination record still proves the bin
// name was this package's entry link, so unexpose revokes it.
TEST(wpm, wpm_unexpose_removes_link_via_receipt_when_payload_missing) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  const auto payload_tool = tmp.path / L"opt" / L"tool" / L"tool.exe";
  const auto receipt_tool = tmp.path / L".wpm" / L"installed" / L"tool.json";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(payload_tool));
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));

  std::filesystem::remove(payload_tool);
  EXPECT_TRUE(std::filesystem::exists(bin_tool));

  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe",
               {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(unexpose.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));
  EXPECT_TRUE(std::filesystem::exists(receipt_tool));
}

// Issue #2013: the user-PATH ensure pins. wpm's commands are black-box
// here and the ensure's seam is the real HKCU\Environment\Path value, so
// each pin plants the exact value it needs through this save/restore
// fixture and the guard puts the account's original value (or its
// absence) back on scope exit. The product computation is pinned through
// the seam: after a run, the registry value must equal the expected
// string byte-for-byte.
class UserPathFixture {
 public:
  UserPathFixture() {
    HKEY key = nullptr;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"Environment", 0, KEY_QUERY_VALUE,
                      &key) != ERROR_SUCCESS)
      return;
    DWORD type = 0;
    DWORD bytes = 0;
    if (RegQueryValueExW(key, L"Path", nullptr, &type, nullptr, &bytes) ==
        ERROR_SUCCESS) {
      std::wstring value(bytes / sizeof(wchar_t), L'\0');
      if (RegQueryValueExW(key, L"Path", nullptr, nullptr,
                           reinterpret_cast<LPBYTE>(value.data()),
                           &bytes) == ERROR_SUCCESS) {
        value.resize(bytes / sizeof(wchar_t));
        if (!value.empty() && value.back() == L'\0') value.pop_back();
        saved_ = value;
        saved_type_ = type;
      }
    }
    RegCloseKey(key);
  }

  ~UserPathFixture() {
    HKEY key = nullptr;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, L"Environment", 0, nullptr,
                        REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, nullptr,
                        &key, nullptr) != ERROR_SUCCESS)
      return;
    if (saved_) {
      RegSetValueExW(key, L"Path", 0, saved_type_,
                     reinterpret_cast<const BYTE*>(saved_->c_str()),
                     static_cast<DWORD>((saved_->size() + 1) *
                                        sizeof(wchar_t)));
    } else {
      RegDeleteValueW(key, L"Path");
    }
    RegCloseKey(key);
  }

  UserPathFixture(const UserPathFixture&) = delete;
  UserPathFixture& operator=(const UserPathFixture&) = delete;

  auto set(const std::wstring& value) const -> bool {
    HKEY key = nullptr;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, L"Environment", 0, nullptr,
                        REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, nullptr,
                        &key, nullptr) != ERROR_SUCCESS)
      return false;
    const LONG status = RegSetValueExW(
        key, L"Path", 0, REG_EXPAND_SZ,
        reinterpret_cast<const BYTE*>(value.c_str()),
        static_cast<DWORD>((value.size() + 1) * sizeof(wchar_t)));
    RegCloseKey(key);
    return status == ERROR_SUCCESS;
  }

  auto clear() const -> bool {
    HKEY key = nullptr;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"Environment", 0, KEY_SET_VALUE,
                      &key) != ERROR_SUCCESS)
      return false;
    const LONG status = RegDeleteValueW(key, L"Path");
    RegCloseKey(key);
    return status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND;
  }

  auto get() const -> std::optional<std::wstring> {
    HKEY key = nullptr;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"Environment", 0, KEY_QUERY_VALUE,
                      &key) != ERROR_SUCCESS)
      return std::nullopt;
    DWORD type = 0;
    DWORD bytes = 0;
    LONG status =
        RegQueryValueExW(key, L"Path", nullptr, &type, nullptr, &bytes);
    if (status == ERROR_FILE_NOT_FOUND) {
      RegCloseKey(key);
      return std::wstring{};
    }
    if (status != ERROR_SUCCESS) {
      RegCloseKey(key);
      return std::nullopt;
    }
    std::wstring value(bytes / sizeof(wchar_t), L'\0');
    status = RegQueryValueExW(key, L"Path", nullptr, nullptr,
                              reinterpret_cast<LPBYTE>(value.data()), &bytes);
    RegCloseKey(key);
    if (status != ERROR_SUCCESS) return std::nullopt;
    value.resize(bytes / sizeof(wchar_t));
    if (!value.empty() && value.back() == L'\0') value.pop_back();
    return value;
  }

 private:
  // Declared FIRST on purpose: members construct in declaration order and
  // destroy in reverse, so the lock is acquired before the fixture saves
  // PATH and released only after the destructor has restored it. The
  // whole set -> command -> read window of a pin is therefore exclusive
  // against every other PATH writer (other pins' fixtures, and every
  // pre-existing install/expose test, whose Pipeline::run() takes the
  // same mutex for PATH-writing wpm invocations).
  UserPathLock lock_;
  // #2187: the one place a test may let wpm persist a user-PATH write -
  // this fixture restores the original value on scope exit. Everywhere
  // else Pipeline::run() appends --no-path.
  UserPathWriteScope allow_writes_;
  std::optional<std::wstring> saved_;
  DWORD saved_type_ = REG_EXPAND_SZ;
};

namespace {

auto plant_rebuild_root(const TempDir& tmp) -> void {
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
}

auto run_links_rebuild(const TempDir& tmp,
                       std::initializer_list<const wchar_t*> extra)
    -> CommandResult {
  std::vector<std::wstring> args = {L"wpm", L"links", L"rebuild"};
  for (const wchar_t* flag : extra) args.emplace_back(flag);
  args.emplace_back(L"--root");
  args.emplace_back(tmp.wpath());
  Pipeline p;
  p.add(L"winuxcmd.exe", args);
  return p.run();
}

}  // namespace

// Issue #2013: `links rebuild --path` appends <root>\bin to the user PATH
// value - with exactly one separator, onto an empty or absent value as
// the value itself, and never with a doubled separator.
TEST(wpm, wpm_user_path_rebuild_appends_bin_entry) {
  TempDir tmp;
  plant_rebuild_root(tmp);
  const std::wstring entry = (tmp.path / L"bin").wstring();
  UserPathFixture path;

  ASSERT_TRUE(path.set(L"C:\\Tools;C:\\Windows"));
  auto r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools;C:\\Windows;" + entry);

  // A value already ending in ';' gains no second separator.
  ASSERT_TRUE(path.set(L"C:\\Tools;"));
  r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools;" + entry);

  // An empty value becomes just the entry.
  ASSERT_TRUE(path.set(L""));
  r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == entry);

  // An absent value is created holding just the entry.
  ASSERT_TRUE(path.clear());
  r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == entry);
}

// Issue #2013: an entry that is already present - spelled with different
// case or with a trailing backslash - is left byte-for-byte unchanged.
TEST(wpm, wpm_user_path_rebuild_keeps_present_entry) {
  TempDir tmp;
  plant_rebuild_root(tmp);
  const std::wstring entry = (tmp.path / L"bin").wstring();
  UserPathFixture path;

  std::wstring upper = entry;
  for (auto& c : upper) {
    if (c >= L'a' && c <= L'z') c = static_cast<wchar_t>(c - L'a' + L'A');
  }
  const std::wstring by_case = upper + L";C:\\Tools";
  ASSERT_TRUE(path.set(by_case));
  auto r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == by_case);

  const std::wstring by_slash = entry + L"\\;C:\\Tools";
  ASSERT_TRUE(path.set(by_slash));
  r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == by_slash);
}

// Issue #2013: unrelated entries (spaces, %VAR% spellings) survive
// byte-for-byte, and a second ensure changes nothing (idempotent).
TEST(wpm, wpm_user_path_rebuild_preserves_entries_and_is_idempotent) {
  TempDir tmp;
  plant_rebuild_root(tmp);
  const std::wstring entry = (tmp.path / L"bin").wstring();
  UserPathFixture path;

  const std::wstring before = L"C:\\Program Files\\X;%JAVA_HOME%\\bin";
  ASSERT_TRUE(path.set(before));
  auto r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == before + L";" + entry);

  r = run_links_rebuild(tmp, {L"--path"});
  EXPECT_EQ(r.exit_code, 0);
  auto again = path.get();
  ASSERT_TRUE(again.has_value());
  EXPECT_TRUE(*again == *after);
}

// Issue #2013 consent gate: a plain `links rebuild` - the exact command
// line the niubash installer's [Run] step ships - never writes PATH,
// whether or not the user took the installer's `path` task. The ensure
// on this verb is the --path opt-in only.
TEST(wpm, wpm_user_path_rebuild_without_path_flag_writes_nothing) {
  TempDir tmp;
  plant_rebuild_root(tmp);
  UserPathFixture path;

  ASSERT_TRUE(path.set(L"C:\\Tools"));
  auto r = run_links_rebuild(tmp, {});
  EXPECT_EQ(r.exit_code, 0);
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools");
  EXPECT_CONTAINS(r.stdout_text, "user PATH not updated");
}

// Issue #2013: --dry-run never writes, even with the --path opt-in; the
// plan is reported instead.
TEST(wpm, wpm_user_path_rebuild_dry_run_writes_nothing) {
  TempDir tmp;
  plant_rebuild_root(tmp);
  UserPathFixture path;

  ASSERT_TRUE(path.set(L"C:\\Tools"));
  auto r = run_links_rebuild(tmp, {L"--path", L"--dry-run"});
  EXPECT_EQ(r.exit_code, 0);
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools");
  EXPECT_CONTAINS(r.stdout_text, "would add");
  EXPECT_CONTAINS(r.stdout_text, "to the user PATH");
}

// Issue #2013: `wpm install` (the portable-install moment) appends the
// root's bin entry to the user PATH.
TEST(wpm, wpm_user_path_install_adds_bin_entry) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));
  const std::wstring entry = (tmp.path / L"bin").wstring();
  UserPathFixture path;
  ASSERT_TRUE(path.set(L"C:\\Tools;C:\\Windows"));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "to the user PATH");
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools;C:\\Windows;" + entry);
}

// Issue #2013: the install JSON payload reports the PATH action -
// "added" on the first install, "already_present" (and no value change)
// on the repeat.
TEST(wpm, wpm_user_path_install_json_reports_action_and_is_idempotent) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));
  const std::wstring entry = (tmp.path / L"bin").wstring();
  UserPathFixture path;
  ASSERT_TRUE(path.set(L"C:\\Tools"));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--json", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "\"user_path\":");
  EXPECT_CONTAINS(r.stdout_text, "\"action\": \"added\"");
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools;" + entry);

  Pipeline again;
  again.add(L"winuxcmd.exe",
            {L"wpm", L"install", L"jq", L"--json", L"--root", tmp.wpath()});
  auto repeat = again.run();
  EXPECT_EQ(repeat.exit_code, 0);
  EXPECT_CONTAINS(repeat.stdout_text, "\"action\": \"already_present\"");
  auto still = path.get();
  ASSERT_TRUE(still.has_value());
  EXPECT_TRUE(*still == *after);
}

// Issue #2187: before ensuring its entry, the install prunes user-PATH
// segments naming a missing directory under the temp root - residue of
// throwaway roots - and keeps everything else, including a missing
// directory outside the temp root (it may be an unplugged drive).
TEST(wpm, wpm_user_path_install_prunes_stale_temp_entries) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));
  const std::wstring entry = (tmp.path / L"bin").wstring();
  const std::wstring dead = (tmp.path / L"gone" / L"bin").wstring();
  UserPathFixture path;
  ASSERT_TRUE(
      path.set(L"C:\\Tools;" + dead + L";C:\\nonexistent-2187\\bin"));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"jq", L"--json", L"--root", tmp.wpath()});
  auto r = install.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "\"action\": \"added\"");
  EXPECT_CONTAINS(r.stdout_text, "\"pruned\": 1");
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools;C:\\nonexistent-2187\\bin;" + entry);
}

// Issue #2013: --dry-run and --no-path both leave the value untouched,
// reported as skipped_dry_run / skipped_declined in the JSON payload.
TEST(wpm, wpm_user_path_install_dry_run_and_no_path_write_nothing) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"jq.exe";
  const auto index_path = tmp.path / L"fixture-install-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/jq.exe", "external exe\n");
  tmp.write("fixture-install-index.json",
            install_fixture_index_json(artifact_path));
  UserPathFixture path;
  ASSERT_TRUE(path.set(L"C:\\Tools"));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline dry;
  dry.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--dry-run",
                            L"--json", L"--root", tmp.wpath()});
  auto dry_r = dry.run();
  EXPECT_EQ(dry_r.exit_code, 0);
  EXPECT_CONTAINS(dry_r.stdout_text, "\"action\": \"skipped_dry_run\"");
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools");

  Pipeline no_path;
  no_path.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--no-path",
                                L"--json", L"--root", tmp.wpath()});
  auto no_path_r = no_path.run();
  EXPECT_EQ(no_path_r.exit_code, 0);
  EXPECT_CONTAINS(no_path_r.stdout_text, "\"action\": \"skipped_declined\"");
  after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools");
  // The --no-path install itself still installed the package.
  EXPECT_TRUE(std::filesystem::exists(canonical_exe(tmp.path, L"jq.exe")));
}

// Issue #2013: `wpm expose` is the other direct user moment that puts
// commands into <root>\bin - it ensures the PATH entry too, and its JSON
// payload reports the action.
TEST(wpm, wpm_user_path_expose_adds_bin_entry) {
  TempDir tmp;
  const auto artifact_path = tmp.path / L"source" / L"tool.exe";
  const auto index_path = tmp.path / L"fixture-shim-index.json";
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  const auto bin_tool = tmp.path / L"bin" / L"tool.exe";
  std::filesystem::create_directories(root_exe.parent_path());
  std::filesystem::copy_file(build_winuxcmd_path(), root_exe,
                             std::filesystem::copy_options::overwrite_existing);
  tmp.write("source/tool.exe", "external exe\n");
  tmp.write("fixture-shim-index.json",
            "{\n"
            "  \"schema\": 1,\n"
            "  \"name\": \"fixture\",\n"
            "  \"version\": \"fixture-shim\",\n"
            "  \"packages\": [\n"
            "    {\"name\":\"tool\",\"version\":\"1.0.0\","
            "\"description\":\"shim fixture\",\"kind\":\"external\","
            "\"commands\":[\"tool\"],\"artifacts\":{\"" +
                current_arch_key() +
                "\":{\"type\":\"exe\","
                "\"sha256\":\"5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38"
                "a1e090af291226f322\",\"layout\":\"shim\","
                "\"urls\":[\"" +
                file_url(artifact_path) +
                "\"],\"files\":[{\"from\":\"tool.exe\","
                "\"to\":\"tool.exe\"}]}}}\n"
                "  ]\n"
                "}\n");
  const std::wstring entry = (tmp.path / L"bin").wstring();
  UserPathFixture path;
  ASSERT_TRUE(path.set(L"C:\\Tools"));

  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"fixture",
           widen_ascii(file_url(index_path)), L"--root", tmp.wpath()});
  EXPECT_EQ(add.run().exit_code, 0);

  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"fixture", L"--root", tmp.wpath()});
  EXPECT_EQ(use.run().exit_code, 0);

  Pipeline install;
  install.add(L"winuxcmd.exe",
              {L"wpm", L"install", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(install.run().exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(bin_tool));

  // Revoke, reset the PATH value to one without the entry, then expose:
  // the expose ensure must be what puts the entry back.
  Pipeline unexpose;
  unexpose.add(L"winuxcmd.exe",
               {L"wpm", L"unexpose", L"tool", L"--root", tmp.wpath()});
  EXPECT_EQ(unexpose.run().exit_code, 0);
  EXPECT_FALSE(std::filesystem::exists(bin_tool));
  ASSERT_TRUE(path.set(L"C:\\Tools"));

  Pipeline expose;
  expose.add(L"winuxcmd.exe",
             {L"wpm", L"expose", L"tool", L"--json", L"--root", tmp.wpath()});
  auto r = expose.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "\"user_path\":");
  EXPECT_CONTAINS(r.stdout_text, "\"action\": \"added\"");
  EXPECT_TRUE(std::filesystem::exists(bin_tool));
  auto after = path.get();
  ASSERT_TRUE(after.has_value());
  EXPECT_TRUE(*after == L"C:\\Tools;" + entry);
}

// ---------------------------------------------------------------------------
// Issue #2018: --scope user|machine dual-layer semantics.
// ---------------------------------------------------------------------------

TEST(wpm, wpm_scope_machine_errors_without_machine_layer) {
  TempDir tmp;
  tmp.write(".wpm/indexes/official.json", catalog_fixture_index_json());

  Pipeline install;
  install.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--scope",
                                L"machine", L"--root", tmp.wpath()});
  auto install_result = install.run();
  EXPECT_EQ(install_result.exit_code, 1);
  EXPECT_CONTAINS(install_result.stderr_text,
                  "this installation has no machine scope");
  EXPECT_FALSE(std::filesystem::exists(tmp.path / L"usr" / L"bin" / L"jq.exe"));

  Pipeline installed;
  installed.add(L"winuxcmd.exe", {L"wpm", L"installed", L"--scope", L"machine",
                                  L"--root", tmp.wpath()});
  auto installed_result = installed.run();
  EXPECT_EQ(installed_result.exit_code, 1);
  EXPECT_CONTAINS(installed_result.stderr_text,
                  "this installation has no machine scope");
}

TEST(wpm, wpm_scope_rejects_unknown_value) {
  TempDir tmp;
  Pipeline p;
  p.add(L"winuxcmd.exe",
        {L"wpm", L"installed", L"--scope", L"galaxy", L"--root", tmp.wpath()});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "invalid --scope 'galaxy'");
}

namespace {

/// Serialises every test that stages the shared HKLM Inno registration
/// below: CTest may run test processes in parallel, and two scope tests
/// registering different trees under the one AppId key would clobber
/// each other. Same named-mutex pattern as the framework's
/// UserPathLock, with its own name.
struct InnoRegistrationMutex {
  HANDLE handle = nullptr;
  InnoRegistrationMutex() {
    handle = CreateMutexW(nullptr, FALSE, L"WinuxCmdTestInnoRegistration");
    if (handle != nullptr) WaitForSingleObject(handle, INFINITE);
  }
  ~InnoRegistrationMutex() {
    if (handle != nullptr) {
      ReleaseMutex(handle);
      CloseHandle(handle);
    }
  }
  InnoRegistrationMutex(const InnoRegistrationMutex&) = delete;
  auto operator=(const InnoRegistrationMutex&) -> InnoRegistrationMutex& =
      delete;
};

/// Writes the Inno Setup registration niubash's installer would write
/// (design-1144-final.md §2.1): the uninstall key for the shared AppId,
/// with "Inno Setup: App Path" naming the install root. Mode detection
/// in wpm reads exactly this, so the scope tests register their staged
/// trees instead of relying on environment overrides. The key is
/// removed again on destruction; a pre-existing registration that names
/// a different tree is left untouched and reports inactive, so a real
/// install on the test machine is never clobbered.
struct InnoRegistration {
  // Held for the registration's whole lifetime (constructed first,
  // destroyed last).
  InnoRegistrationMutex mutex;
  HKEY hive;
  std::wstring subkey =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\"
      L"{7D8B7341-8F4D-4C56-91F0-4AD220D41DB1}_is1";
  bool owns = false;

  InnoRegistration(HKEY hive_, const std::filesystem::path& app_path)
      : hive(hive_) {
    const std::wstring wanted = app_path.wstring();
    HKEY key = nullptr;
    if (RegOpenKeyExW(hive, subkey.c_str(), 0,
                      KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                      &key) == ERROR_SUCCESS) {
      wchar_t buffer[MAX_PATH];
      DWORD size = sizeof(buffer);
      DWORD kind = 0;
      const bool present =
          RegQueryValueExW(key, L"Inno Setup: App Path", nullptr, &kind,
                           reinterpret_cast<LPBYTE>(buffer),
                           &size) == ERROR_SUCCESS;
      const std::wstring existing = present ? buffer : L"";
      RegCloseKey(key);
      if (present && existing != wanted) return;  // someone else's install
      owns = present;  // leftover from an interrupted run of these tests
    }
    if (RegCreateKeyExW(hive, subkey.c_str(), 0, nullptr, 0, KEY_SET_VALUE,
                        nullptr, &key, nullptr) != ERROR_SUCCESS)
      return;
    owns = RegSetValueExW(key, L"Inno Setup: App Path", 0, REG_SZ,
                          reinterpret_cast<const BYTE*>(wanted.c_str()),
                          static_cast<DWORD>((wanted.size() + 1) *
                                              sizeof(wchar_t))) == ERROR_SUCCESS;
    RegCloseKey(key);
  }

  ~InnoRegistration() {
    if (owns) RegDeleteKeyExW(hive, subkey.c_str(), KEY_WOW64_64KEY, 0);
  }

  [[nodiscard]] auto active() const -> bool { return owns; }
};

/// A staged dual-layer installation: `install` plays the niubash {app}
/// directory (registered AllUsers in HKLM), install/winuxcmd is the
/// machine root wpm operates on, and the user layer lives under the fake
/// profile at profile/Niubash/root, reached via LOCALAPPDATA.
struct DualLayerInstall {
  TempDir install;
  TempDir profile;
  InnoRegistration registration;

  DualLayerInstall() : registration(HKEY_LOCAL_MACHINE, install.path) {
    std::filesystem::create_directories(machine_root());
    std::filesystem::create_directories(user_root());
  }

  [[nodiscard]] auto machine_root() const -> std::filesystem::path {
    return install.path / L"winuxcmd";
  }
  [[nodiscard]] auto user_root() const -> std::filesystem::path {
    return profile.path / L"Niubash" / L"root";
  }
  void env_into(Pipeline& p) const {
    p.set_env(L"LOCALAPPDATA", profile.wpath());
  }
};

}  // namespace

TEST(wpm, wpm_scope_installs_land_in_their_layers) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  TempDir store;
  const auto artifact_path = store.path / L"source" / L"jq.exe";
  const auto index_path = store.path / L"fixture-install-index.json";
  store.write("source/jq.exe", "external exe\n");
  store.write("fixture-install-index.json",
              install_fixture_index_json(artifact_path));

  // Each layer carries the fixture source in its own config, the way each
  // root keeps its own .wpm/config.json on a real installation.
  for (const auto& root : {dual.machine_root(), dual.user_root()}) {
    Pipeline add;
    add.add(L"winuxcmd.exe", {L"wpm", L"source", L"add", L"fixture",
                              widen_ascii(file_url(index_path)), L"--root",
                              root.wstring()});
    EXPECT_EQ(add.run().exit_code, 0);
    Pipeline use;
    use.add(L"winuxcmd.exe",
            {L"wpm", L"source", L"use", L"fixture", L"--root", root.wstring()});
    EXPECT_EQ(use.run().exit_code, 0);
  }

  // --no-path: these installs assert layer placement only; without it
  // they would also rewrite the real HKCU Path of whoever runs them.
  Pipeline install_user;
  dual.env_into(install_user);
  install_user.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--no-path",
                                     L"--root", dual.machine_root().wstring()});
  auto user_result = install_user.run();
  EXPECT_EQ(user_result.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(dual.user_root() / L"usr" / L"bin" /
                                      L"jq.exe"));
  EXPECT_FALSE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                       L"jq.exe"));

  Pipeline install_machine;
  dual.env_into(install_machine);
  install_machine.add(L"winuxcmd.exe",
                      {L"wpm", L"install", L"jq", L"--scope", L"machine",
                       L"--no-path", L"--root", dual.machine_root().wstring()});
  auto machine_result = install_machine.run();
  EXPECT_EQ(machine_result.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                      L"jq.exe"));
}

TEST(wpm, wpm_scope_installed_merges_three_sources) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  dual.install.write("winuxcmd/.wpm/indexes/official.json",
                     catalog_fixture_index_json());
  dual.profile.write("Niubash/root/.wpm/indexes/official.json",
                     catalog_fixture_index_json());
  // Preinstalled payload in the machine layer: files, but no wpm receipt.
  dual.install.write("winuxcmd/usr/bin/jq.exe", "preinstalled jq\n");
  // Explicitly installed into the machine layer: files plus a receipt.
  dual.install.write("winuxcmd/usr/bin/rg.exe", "shared rg\n");
  dual.install.write("winuxcmd/.wpm/installed/ripgrep.json",
                     install_receipt_json(dual.machine_root(), "ripgrep",
                                          "15.2.0", "present"));
  // User-layer package.
  dual.profile.write("Niubash/root/usr/bin/fd.exe", "user fd\n");

  Pipeline p;
  dual.env_into(p);
  p.add(L"winuxcmd.exe",
        {L"wpm", L"installed", L"--root", dual.machine_root().wstring()});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "[system] jq 1.8.2");
  EXPECT_CONTAINS(r.stdout_text, "[shared] ripgrep 15.2.0");
  // User-layer entries carry no tag (§6.3(d)).
  EXPECT_CONTAINS(r.stdout_text, "fd 10.4.2");
  EXPECT_TRUE(r.stdout_text.find("[installed] fd") == std::string::npos);

  Pipeline only_user;
  dual.env_into(only_user);
  only_user.add(L"winuxcmd.exe", {L"wpm", L"installed", L"--scope", L"user",
                                  L"--root", dual.machine_root().wstring()});
  auto user_result = only_user.run();
  EXPECT_EQ(user_result.exit_code, 0);
  EXPECT_CONTAINS(user_result.stdout_text, "fd 10.4.2");
  EXPECT_TRUE(user_result.stdout_text.find("jq") == std::string::npos);
  EXPECT_TRUE(user_result.stdout_text.find("ripgrep") == std::string::npos);

  Pipeline only_machine;
  dual.env_into(only_machine);
  only_machine.add(L"winuxcmd.exe",
                   {L"wpm", L"installed", L"--scope", L"machine", L"--root",
                    dual.machine_root().wstring()});
  auto machine_result = only_machine.run();
  EXPECT_EQ(machine_result.exit_code, 0);
  EXPECT_CONTAINS(machine_result.stdout_text, "[system] jq 1.8.2");
  EXPECT_CONTAINS(machine_result.stdout_text, "[shared] ripgrep 15.2.0");
  EXPECT_TRUE(machine_result.stdout_text.find("fd") == std::string::npos);
}

TEST(wpm, wpm_scope_priority_does_not_change_reporting) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  dual.install.write("winuxcmd/.wpm/indexes/official.json",
                     catalog_fixture_index_json());
  dual.profile.write("Niubash/root/.wpm/indexes/official.json",
                     catalog_fixture_index_json());
  // jq in both layers: the user copy (1.0.0) shadows the machine copy
  // (2.0.0). Reporting must show exactly that, with or without
  // WPM_SCOPE_PRIORITY (§4.3: resolution order only).
  dual.install.write("winuxcmd/usr/bin/jq.exe", "machine jq\n");
  dual.install.write("winuxcmd/.wpm/installed/jq.json",
                     install_receipt_json(dual.machine_root(), "jq", "2.0.0",
                                          "present"));
  dual.profile.write("Niubash/root/usr/bin/jq.exe", "user jq\n");
  dual.profile.write("Niubash/root/.wpm/installed/jq.json",
                     install_receipt_json(dual.user_root(), "jq", "1.0.0",
                                          "present"));

  auto run_installed = [&](bool priority) {
    Pipeline p;
    dual.env_into(p);
    if (priority) p.set_env(L"WPM_SCOPE_PRIORITY", L"machine");
    p.add(L"winuxcmd.exe",
          {L"wpm", L"installed", L"--root", dual.machine_root().wstring()});
    return p.run();
  };
  auto plain = run_installed(false);
  auto flipped = run_installed(true);
  EXPECT_EQ(plain.exit_code, 0);
  EXPECT_EQ(flipped.exit_code, 0);
  EXPECT_EQ(plain.stdout_text, flipped.stdout_text);
  EXPECT_CONTAINS(plain.stdout_text, "jq 1.0.0");
  EXPECT_CONTAINS(plain.stdout_text, "(shadows machine 2.0.0)");
  EXPECT_TRUE(plain.stdout_text.find("[installed]") == std::string::npos);
}

TEST(wpm, wpm_scope_uninstall_user_copy_falls_back_to_machine) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  dual.install.write("winuxcmd/.wpm/indexes/official.json",
                     catalog_fixture_index_json());
  dual.profile.write("Niubash/root/.wpm/indexes/official.json",
                     catalog_fixture_index_json());
  dual.install.write("winuxcmd/usr/bin/jq.exe", "machine jq\n");
  dual.install.write("winuxcmd/.wpm/installed/jq.json",
                     install_receipt_json(dual.machine_root(), "jq", "1.8.2",
                                          "present"));
  dual.profile.write("Niubash/root/usr/bin/jq.exe", "user jq\n");
  dual.profile.write("Niubash/root/.wpm/installed/jq.json",
                     install_receipt_json(dual.user_root(), "jq", "1.8.2",
                                          "present"));
  // A machine-only package the default uninstall must refuse.
  dual.install.write("winuxcmd/usr/bin/sd.exe", "machine sd\n");
  dual.install.write("winuxcmd/.wpm/installed/sd.json",
                     install_receipt_json(dual.machine_root(), "sd", "1.1.0",
                                          "present"));

  Pipeline p;
  dual.env_into(p);
  p.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"jq", L"-y", L"--root",
                          dual.machine_root().wstring()});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "uninstalled jq");
  EXPECT_CONTAINS(r.stdout_text, "now falls back to the machine scope version");
  EXPECT_FALSE(
      std::filesystem::exists(dual.user_root() / L"usr" / L"bin" / L"jq.exe"));
  EXPECT_TRUE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                      L"jq.exe"));

  Pipeline refuse;
  dual.env_into(refuse);
  refuse.add(L"winuxcmd.exe", {L"wpm", L"uninstall", L"sd", L"-y", L"--root",
                               dual.machine_root().wstring()});
  auto refuse_result = refuse.run();
  EXPECT_EQ(refuse_result.exit_code, 1);
  EXPECT_CONTAINS(refuse_result.stderr_text,
                  "is provided by the machine-wide installation");
  EXPECT_CONTAINS(refuse_result.stderr_text,
                  "use 'wpm uninstall sd --scope machine' in an elevated "
                  "shell");
  EXPECT_TRUE(
      std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                              L"sd.exe"));
}

TEST(wpm, wpm_scope_outdated_reports_user_copy_behind_machine) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  TempDir store;
  auto index_for = [](const std::string& version) {
    return "{\n"
           "  \"schema\": 1,\n"
           "  \"name\": \"fixture\",\n"
           "  \"version\": \"v" +
           version +
           "\",\n"
           "  \"packages\": [\n"
           "    {\"name\":\"jq\",\"version\":\"" +
           version +
           "\",\"description\":\"JSON processor\",\"kind\":\"external\","
           "\"commands\":[\"jq\"],\"artifacts\":{\"" +
           current_arch_key() +
           "\":{\"type\":\"exe\",\"sha256\":\"present\","
           "\"urls\":[\"https://example.invalid/jq.exe\"],"
           "\"files\":[{\"from\":\"jq.exe\"}]}}\n"
           "  ]\n"
           "}\n";
  };
  dual.profile.write("Niubash/root/.wpm/indexes/official.json",
                     index_for("1.0.0"));
  dual.install.write("winuxcmd/.wpm/indexes/official.json",
                     index_for("2.0.0"));
  store.write("remote-index.json", index_for("2.0.0"));
  dual.profile.write("Niubash/root/usr/bin/jq.exe", "user jq 1.0.0\n");
  dual.profile.write("Niubash/root/.wpm/installed/jq.json",
                     install_receipt_json(dual.user_root(), "jq", "1.0.0",
                                          "present"));
  dual.install.write("winuxcmd/usr/bin/jq.exe", "machine jq 2.0.0\n");
  dual.install.write("winuxcmd/.wpm/installed/jq.json",
                     install_receipt_json(dual.machine_root(), "jq", "2.0.0",
                                          "present"));

  const auto remote_path = store.path / L"remote-index.json";
  Pipeline add;
  add.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"add", L"remote",
           widen_ascii(file_url(remote_path)), L"--root",
           dual.machine_root().wstring()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe",
          {L"wpm", L"source", L"use", L"remote", L"--root",
           dual.machine_root().wstring()});
  EXPECT_EQ(use.run().exit_code, 0);

  auto run_outdated = [&](bool priority) {
    Pipeline outdated;
    dual.env_into(outdated);
    if (priority) outdated.set_env(L"WPM_SCOPE_PRIORITY", L"machine");
    outdated.add(L"winuxcmd.exe", {L"wpm", L"outdated", L"--root",
                                   dual.machine_root().wstring()});
    return outdated.run();
  };
  auto plain = run_outdated(false);
  EXPECT_EQ(plain.exit_code, 0);
  EXPECT_CONTAINS(plain.stdout_text, "jq 1.0.0 [user] (machine has 2.0.0)");
  // WPM_SCOPE_PRIORITY must not change outdated's effective-layer
  // reporting either (§4.3).
  auto flipped = run_outdated(true);
  EXPECT_EQ(flipped.exit_code, 0);
  EXPECT_EQ(plain.stdout_text, flipped.stdout_text);
}

TEST(wpm, wpm_scope_machine_lock_blocks_concurrent_writer) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  TempDir store;
  const auto artifact_path = store.path / L"source" / L"jq.exe";
  const auto index_path = store.path / L"fixture-install-index.json";
  store.write("source/jq.exe", "external exe\n");
  store.write("fixture-install-index.json",
              install_fixture_index_json(artifact_path));
  Pipeline add;
  add.add(L"winuxcmd.exe", {L"wpm", L"source", L"add", L"fixture",
                            widen_ascii(file_url(index_path)), L"--root",
                            dual.machine_root().wstring()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe", {L"wpm", L"source", L"use", L"fixture", L"--root",
                            dual.machine_root().wstring()});
  EXPECT_EQ(use.run().exit_code, 0);

  // Another elevated writer is mid-operation: it holds the §6.4 lock,
  // an exclusive OS lock on the lock file, which must never be stolen.
  // The contender waits out its bound, then fails. The lock file itself
  // is a permanent rendezvous and is never deleted by anyone.
  const auto lock_path = dual.machine_root() / L".wpm" / L"lock";
  std::filesystem::create_directories(lock_path.parent_path());
  HANDLE lock_handle =
      CreateFileW(lock_path.wstring().c_str(), GENERIC_READ | GENERIC_WRITE,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(lock_handle != INVALID_HANDLE_VALUE);
  OVERLAPPED lock_ov{};
  ASSERT_TRUE(LockFileEx(lock_handle, LOCKFILE_EXCLUSIVE_LOCK, 0, MAXDWORD,
                         MAXDWORD, &lock_ov));
  Pipeline install;
  dual.env_into(install);
  install.add(L"winuxcmd.exe", {L"wpm", L"install", L"jq", L"--scope",
                                L"machine", L"--root",
                                dual.machine_root().wstring()});
  auto result = install.run();
  OVERLAPPED unlock_ov{};
  UnlockFileEx(lock_handle, 0, MAXDWORD, MAXDWORD, &unlock_ov);
  CloseHandle(lock_handle);
  EXPECT_EQ(result.exit_code, 1);
  EXPECT_CONTAINS(result.stderr_text, "machine scope lock");
  EXPECT_FALSE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                       L"jq.exe"));
  EXPECT_TRUE(std::filesystem::exists(lock_path));
}

TEST(wpm, wpm_apply_update_machine_scope_aborts_and_rolls_back) {
  TempDir tmp;
  const auto root_exe = canonical_exe(tmp.path, L"winuxcmd.exe");
  std::filesystem::create_directories(root_exe.parent_path());
  tmp.write("usr/bin/winuxcmd.exe", "old image\n");

  // A second session holds the `yes` link name so it cannot be replaced
  // (opened without FILE_SHARE_DELETE). The link points at a previous
  // image copy — its own inode, so the canonical image swap itself is
  // not blocked, only the relink is.
  tmp.write("previous-image.exe", "previous winuxcmd image\n");
  const auto previous = tmp.path / L"previous-image.exe";
  const auto yes = tmp.path / L"usr" / L"bin" / L"yes.exe";
  ASSERT_TRUE(CreateHardLinkW(yes.wstring().c_str(), previous.wstring().c_str(),
                              nullptr) != 0);
  HANDLE hold = CreateFileW(yes.wstring().c_str(), GENERIC_READ,
                            FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                            FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(hold != INVALID_HANDLE_VALUE);
  if (hold == INVALID_HANDLE_VALUE) return;

  // The helper takes the §6.4 OS lock itself (§6.4); nothing is staged
  // for it here beyond the payload.
  auto result = run_command(
      build_winuxcmd_path().wstring(),
      {L"wpm", L"--", L"__apply-update", L"--root", tmp.wpath(), L"--payload",
       build_winuxcmd_path().wstring(), L"--parent", L"0", L"--machine-lock",
       L"1"});
  CloseHandle(hold);

  // Acceptance A8: explicit abort, old consistent root left in place.
  EXPECT_NE(result.exit_code, 0);
  EXPECT_CONTAINS(result.stderr_text, "update aborted");
  EXPECT_CONTAINS(result.stderr_text, "close all niu sessions");
  EXPECT_CONTAINS(result.stderr_text,
                  "the previous installation has been restored");
  EXPECT_EQ(tmp.read("usr/bin/winuxcmd.exe"), "old image\n");
  // The OS lock is gone with the helper process: a fresh attempt to
  // take it succeeds immediately. (The lock file itself may remain; it
  // is a permanent rendezvous, not lock state.)
  const auto lock_path = tmp.path / L".wpm" / L"lock";
  HANDLE probe =
      CreateFileW(lock_path.wstring().c_str(), GENERIC_READ | GENERIC_WRITE,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  ASSERT_TRUE(probe != INVALID_HANDLE_VALUE);
  OVERLAPPED probe_ov{};
  EXPECT_TRUE(LockFileEx(probe,
                         LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                         0, MAXDWORD, MAXDWORD, &probe_ov));
  OVERLAPPED probe_unlock_ov{};
  UnlockFileEx(probe, 0, MAXDWORD, MAXDWORD, &probe_unlock_ov);
  CloseHandle(probe);
}

TEST(wpm, wpm_scope_trailing_backslash_root_still_classifies) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  // A root spelled with a trailing separator must classify exactly
  // like the same path without it: the parent compared against the
  // Inno registration is the install root, not the root itself.
  Pipeline installed;
  dual.env_into(installed);
  installed.add(L"winuxcmd.exe",
                {L"wpm", L"installed", L"--scope", L"machine", L"--root",
                 dual.machine_root().wstring() + L"\\"});
  auto r = installed.run();
  EXPECT_EQ(r.exit_code, 0);
}

TEST(wpm, wpm_scope_restore_lands_in_user_layer) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  TempDir store;
  const auto artifact_path = store.path / L"source" / L"jq.exe";
  const auto index_path = store.path / L"fixture-install-index.json";
  store.write("source/jq.exe", "external exe\n");
  store.write("fixture-install-index.json",
              install_fixture_index_json(artifact_path));
  store.write("profile.txt", "jq\n");
  for (const auto& root : {dual.machine_root(), dual.user_root()}) {
    Pipeline add;
    add.add(L"winuxcmd.exe", {L"wpm", L"source", L"add", L"fixture",
                              widen_ascii(file_url(index_path)), L"--root",
                              root.wstring()});
    EXPECT_EQ(add.run().exit_code, 0);
    Pipeline use;
    use.add(L"winuxcmd.exe",
            {L"wpm", L"source", L"use", L"fixture", L"--root", root.wstring()});
    EXPECT_EQ(use.run().exit_code, 0);
  }

  // Restore selects its layer like install: the user layer by default,
  // never the primary (machine) root it was pointed at.
  Pipeline restore;
  dual.env_into(restore);
  restore.add(L"winuxcmd.exe",
              {L"wpm", L"restore", (store.path / L"profile.txt").wstring(),
               L"--no-path", L"--root", dual.machine_root().wstring()});
  auto r = restore.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(dual.user_root() / L"usr" / L"bin" /
                                      L"jq.exe"));
  EXPECT_FALSE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                       L"jq.exe"));
}

TEST(wpm, wpm_scope_user_unavailable_without_localappdata) {
  DualLayerInstall dual;
  if (!dual.registration.active()) {
    // No skip primitive in this framework: log and pass. A standard
    // account cannot create the HKLM key, and a real installation
    // owning it must never be clobbered by a test.
    TEST_LOG("skip", "Inno registration unavailable");
    return;
  }
  TempDir store;
  const auto artifact_path = store.path / L"source" / L"jq.exe";
  const auto index_path = store.path / L"fixture-install-index.json";
  store.write("source/jq.exe", "external exe\n");
  store.write("fixture-install-index.json",
              install_fixture_index_json(artifact_path));
  Pipeline add;
  add.add(L"winuxcmd.exe", {L"wpm", L"source", L"add", L"fixture",
                            widen_ascii(file_url(index_path)), L"--root",
                            dual.machine_root().wstring()});
  EXPECT_EQ(add.run().exit_code, 0);
  Pipeline use;
  use.add(L"winuxcmd.exe", {L"wpm", L"source", L"use", L"fixture", L"--root",
                            dual.machine_root().wstring()});
  EXPECT_EQ(use.run().exit_code, 0);

  // With LOCALAPPDATA blank the machine classification must stand: a
  // user-scope install is refused instead of landing in the shared
  // root, and an explicit machine install still works.
  Pipeline install_user;
  install_user.set_env(L"LOCALAPPDATA", L"");
  install_user.add(L"winuxcmd.exe",
                   {L"wpm", L"install", L"jq", L"--no-path", L"--root",
                    dual.machine_root().wstring()});
  auto user_result = install_user.run();
  EXPECT_EQ(user_result.exit_code, 1);
  EXPECT_CONTAINS(user_result.stderr_text, "LOCALAPPDATA");
  EXPECT_FALSE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                       L"jq.exe"));

  Pipeline install_machine;
  install_machine.set_env(L"LOCALAPPDATA", L"");
  install_machine.add(L"winuxcmd.exe",
                      {L"wpm", L"install", L"jq", L"--scope", L"machine",
                       L"--no-path", L"--root", dual.machine_root().wstring()});
  auto machine_result = install_machine.run();
  EXPECT_EQ(machine_result.exit_code, 0);
  EXPECT_TRUE(std::filesystem::exists(dual.machine_root() / L"usr" / L"bin" /
                                      L"jq.exe"));
}
