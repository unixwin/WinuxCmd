// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
//
// unixwin/WinuxCmd#2018: `wpm --scope user|machine` and the two writable
// roots of a per-machine installation (the wpm side of unixwin/niubash#1144).
//
// Every fixture runs a copy of the built winuxcmd.exe from inside a fake
// installation root, so wpm infers that root from its own image exactly as a
// real installation does; LOCALAPPDATA points the user scope into the same
// temporary tree. Installs pass --no-path: these tests never touch the real
// user PATH.
#include "framework/winuxtest.h"

namespace {

namespace fs = std::filesystem;

auto built_winuxcmd() -> fs::path {
  const auto build_dir = fs::path(WINUXCMD_BIN_DIR);
  const auto installed = build_dir / L"usr" / L"bin" / L"winuxcmd.exe";
  if (fs::is_regular_file(installed)) return installed;
  return build_dir / L"winuxcmd.exe";
}

auto arch_key() -> std::string {
#if defined(_M_ARM64) || defined(__aarch64__)
  return "windows-arm64";
#else
  return "windows-x64";
#endif
}

auto file_url(fs::path path) -> std::string {
  auto text = path.string();
  std::ranges::replace(text, '\\', '/');
  return "file://" + text;
}

auto count_of(const std::string& text, std::string_view needle) -> size_t {
  size_t count = 0;
  for (size_t at = text.find(needle); at != std::string::npos;
       at = text.find(needle, at + needle.size()))
    ++count;
  return count;
}

// sha256 of "external exe\n", the payload the install fixture serves.
constexpr std::string_view kJqSha =
    "5140f4f6bf8b5691b7bccc1c4f00a2027dae00b2110d38a1e090af291226f322";

/// jq (an exe artifact served from `jq_url`) and ripgrep, both installable.
auto scope_index_json(const std::string& jq_url, std::string_view jq_version)
    -> std::string {
  return "{\"schema\":1,\"name\":\"fixture\",\"version\":\"fixture-scope\","
         "\"packages\":["
         "{\"name\":\"jq\",\"version\":\"" +
         std::string(jq_version) +
         "\",\"description\":\"JSON processor\",\"kind\":\"external\","
         "\"category\":\"data\",\"commands\":[\"jq\"],\"artifacts\":{\"" +
         arch_key() + "\":{\"type\":\"exe\",\"sha256\":\"" +
         std::string(kJqSha) + "\",\"urls\":[\"" + jq_url +
         "\"],\"files\":[{\"from\":\"bin/jq.exe\"}]}}},"
         "{\"name\":\"ripgrep\",\"version\":\"15.2.0\","
         "\"description\":\"Recursive search\",\"kind\":\"external\","
         "\"category\":\"search\",\"commands\":[\"rg\"],\"artifacts\":{\"" +
         arch_key() +
         "\":{\"type\":\"zip\",\"sha256\":\"present\","
         "\"urls\":[\"https://example.invalid/rg.zip\"],"
         "\"files\":[{\"from\":\"rg.exe\"}]}}}"
         "]}\n";
}

/// The receipt `wpm install` leaves for a flat package in usr\bin.
auto receipt_json(const fs::path& root, const std::string& name,
                  const std::string& version, const std::string& file)
    -> std::string {
  const auto destination = (root / L"usr" / L"bin" / file).generic_string();
  return "{\"name\":\"" + name + "\",\"version\":\"" + version +
         "\",\"sha256\":\"present\",\"layout\":\"flat\",\"destinations\":[\"" +
         destination + "\"]}\n";
}

/// A per-machine installation: <tmp>\machine is the installation root (the
/// copied winuxcmd.exe, the `.wpm/install-scope` marker, a local index), and
/// LOCALAPPDATA=<tmp>\local puts the user scope at <tmp>\local\Niubash\root.
struct MachineInstallation {
  TempDir tmp;
  fs::path machine = tmp.path / L"machine";
  fs::path local = tmp.path / L"local";
  fs::path user = local / L"Niubash" / L"root";
  fs::path exe = machine / L"usr" / L"bin" / L"winuxcmd.exe";
  bool ready = false;

  explicit MachineInstallation(bool marker = true) {
    std::error_code ec;
    fs::create_directories(exe.parent_path(), ec);
    fs::copy_file(built_winuxcmd(), exe, fs::copy_options::overwrite_existing,
                  ec);
    ready = !ec;
    if (marker) tmp.write("machine/.wpm/install-scope", "machine\n");
    tmp.write("source/jq.exe", "external exe\n");
    tmp.write(
        "machine/.wpm/indexes/official.json",
        scope_index_json(file_url(tmp.path / L"source" / L"jq.exe"), "1.8.2"));
  }

  auto wpm(std::vector<std::wstring> args) -> CommandResult {
    args.insert(args.begin(), L"wpm");
    Pipeline p;
    p.set_env(L"LOCALAPPDATA", local.wstring());
    p.add(exe.wstring(), args);
    return p.run();
  }

  /// A package already present in a scope: its payload, and a receipt when
  /// wpm put it there (no receipt = shipped with the installation).
  void place(const fs::path& root, const std::string& file,
             const std::string& name, const std::string& receipt_version) {
    const auto rel = fs::relative(root, tmp.path).generic_string();
    tmp.write(rel + "/usr/bin/" + file, name + " payload\n");
    if (!receipt_version.empty())
      tmp.write(rel + "/.wpm/installed/" + name + ".json",
                receipt_json(root, name, receipt_version, file));
  }

  /// The user scope already in use: its own copy of the machine's index.
  void seed_user_index() {
    tmp.write("local/Niubash/root/.wpm/indexes/official.json",
              tmp.read("machine/.wpm/indexes/official.json"));
  }
};

/// Denies everyone write access to a directory tree for the guard's
/// lifetime: the shape of a Program Files root seen from a non-elevated
/// shell (an elevated one is refused too - deny entries bind every token).
/// Only the data rights are denied: icacls' generic W also carries
/// SYNCHRONIZE, and denying that would stop the copied image from starting.
struct DenyWrites {
  fs::path dir;
  bool active = false;
  explicit DenyWrites(fs::path target) : dir(std::move(target)) {
    auto r = run_command(
        L"icacls.exe",
        {dir.wstring(), L"/deny", L"*S-1-1-0:(OI)(CI)(WD,AD,WEA,WA)", L"/Q"});
    active = r.exit_code == 0;
  }
  ~DenyWrites() {
    if (active)
      run_command(L"icacls.exe",
                  {dir.wstring(), L"/remove:d", L"*S-1-1-0", L"/T", L"/Q"});
  }
  DenyWrites(const DenyWrites&) = delete;
  DenyWrites& operator=(const DenyWrites&) = delete;
};

}  // namespace

// A per-user installation has one scope: --scope user is the status quo,
// --scope machine is refused with the remedy, and --scope never combines
// with an explicit --root.
TEST(wpm_scope, per_user_installation_has_no_machine_scope) {
  MachineInstallation inst(/*marker=*/false);
  ASSERT_TRUE(inst.ready);

  auto machine = inst.wpm({L"installed", L"--scope", L"machine"});
  EXPECT_EQ(machine.exit_code, 1);
  EXPECT_EQ(machine.stderr_text,
            std::string("wpm: this installation has no machine scope; "
                        "reinstall per-machine or use --scope user\n"));

  auto user = inst.wpm({L"installed", L"--scope", L"user"});
  EXPECT_EQ(user.exit_code, 0);
  EXPECT_FALSE(fs::exists(inst.user));

  auto bogus = inst.wpm({L"installed", L"--scope", L"everyone"});
  EXPECT_EQ(bogus.exit_code, 1);
  EXPECT_EQ(bogus.stderr_text,
            std::string("wpm: invalid scope 'everyone': use 'user' or "
                        "'machine'\n"));

  auto with_root = inst.wpm(
      {L"installed", L"--scope", L"user", L"--root", inst.machine.wstring()});
  EXPECT_EQ(with_root.exit_code, 1);
  EXPECT_EQ(with_root.stderr_text,
            std::string("wpm: --scope cannot be combined with --root\n"));
}

// Acceptance 1 (per-user): `wpm install` still writes the installation root.
TEST(wpm_scope, per_user_installation_installs_into_its_own_root) {
  MachineInstallation inst(/*marker=*/false);
  ASSERT_TRUE(inst.ready);
  auto r = inst.wpm({L"install", L"jq", L"--no-path"});
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(inst.tmp.read("machine/usr/bin/jq.exe"),
            std::string("external exe\n"));
  EXPECT_TRUE(fs::exists(inst.machine / L".wpm" / L"installed" / L"jq.json"));
  EXPECT_FALSE(fs::exists(inst.user));
}

// Acceptance 2: in a per-machine installation an ordinary install lands in
// the user scope - the machine root is not touched - and the user scope is
// provisioned with the machine's index, so the name resolves offline.
TEST(wpm_scope, machine_installation_installs_into_the_user_scope) {
  MachineInstallation inst;
  ASSERT_TRUE(inst.ready);
  auto r = inst.wpm({L"install", L"jq", L"--no-path"});
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text, "installed jq 1.8.2");
  EXPECT_EQ(inst.tmp.read("local/Niubash/root/usr/bin/jq.exe"),
            std::string("external exe\n"));
  EXPECT_TRUE(fs::exists(inst.user / L".wpm" / L"installed" / L"jq.json"));
  EXPECT_TRUE(fs::exists(inst.user / L".wpm" / L"indexes" / L"official.json"));
  EXPECT_FALSE(fs::exists(inst.machine / L"usr" / L"bin" / L"jq.exe"));
  EXPECT_FALSE(fs::exists(inst.machine / L".wpm" / L"installed"));
}

// Acceptance 2: a machine-scope write from a shell that cannot write the
// installation root is refused before anything is downloaded or changed,
// with the remedy - wpm never elevates itself. Reads keep working.
TEST(wpm_scope, machine_scope_writes_need_a_writable_root) {
  MachineInstallation inst;
  ASSERT_TRUE(inst.ready);
  DenyWrites deny(inst.machine);
  ASSERT_TRUE(deny.active);

  auto install =
      inst.wpm({L"install", L"jq", L"--scope", L"machine", L"--no-path"});
  EXPECT_EQ(install.exit_code, 1);
  EXPECT_EQ(install.stderr_text,
            std::string("wpm: this scope requires an elevated shell; or "
                        "install to your user scope (default)\n"));
  EXPECT_FALSE(fs::exists(inst.machine / L"usr" / L"bin" / L"jq.exe"));
  EXPECT_FALSE(fs::exists(inst.machine / L".wpm" / L"cache"));

  // `update winuxcmd` replaces the machine-owned core: the same gate with
  // its own hint, and --scope user cannot redirect it.
  auto update = inst.wpm({L"update", L"winuxcmd"});
  EXPECT_EQ(update.exit_code, 1);
  EXPECT_CONTAINS(update.stderr_text,
                  "wpm: winuxcmd belongs to the machine scope");
  auto update_user = inst.wpm({L"update", L"winuxcmd", L"--scope", L"user"});
  EXPECT_EQ(update_user.exit_code, 1);
  EXPECT_CONTAINS(update_user.stderr_text,
                  "wpm: winuxcmd belongs to the machine scope");

  auto read = inst.wpm({L"installed", L"--scope", L"machine"});
  EXPECT_EQ(read.exit_code, 0);

  // The user scope stays writable for the same user.
  auto user_install = inst.wpm({L"install", L"jq", L"--no-path"});
  EXPECT_EQ(user_install.exit_code, 0);
  EXPECT_TRUE(fs::exists(inst.user / L"usr" / L"bin" / L"jq.exe"));
}

// Acceptance 3/5: `installed` merges the scopes - the user's own copies as
// [installed], the machine scope's wpm installs as [shared] and its shipped
// packages as [system] - and marks a user copy the machine has overtaken.
TEST(wpm_scope, installed_merges_user_and_machine_scopes) {
  MachineInstallation inst;
  ASSERT_TRUE(inst.ready);
  inst.place(inst.machine, "jq.exe", "jq", "");             // shipped
  inst.place(inst.machine, "rg.exe", "ripgrep", "15.2.0");  // wpm, machine
  inst.place(inst.user, "jq.exe", "jq", "1.0.0");           // the user's
  inst.seed_user_index();

  auto r = inst.wpm({L"installed"});
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text,
                  "  [installed] jq 1.0.0 [jq] {data} - JSON processor "
                  "(machine has 1.8.2)\n");
  EXPECT_CONTAINS(r.stdout_text,
                  "  [system] jq 1.8.2 [jq] {data} - JSON processor "
                  "(shadowed by your copy)\n");
  EXPECT_CONTAINS(r.stdout_text,
                  "  [shared] ripgrep 15.2.0 [rg] {search} - Recursive "
                  "search\n");

  auto user_only = inst.wpm({L"installed", L"--scope", L"user"});
  EXPECT_EQ(user_only.exit_code, 0);
  EXPECT_EQ(count_of(user_only.stdout_text, "  ["), 1u);
  EXPECT_CONTAINS(user_only.stdout_text, "  [installed] jq 1.0.0");
  auto machine_only = inst.wpm({L"installed", L"--scope", L"machine"});
  EXPECT_EQ(machine_only.exit_code, 0);
  EXPECT_NOT_CONTAINS(machine_only.stdout_text, "[installed]");
  EXPECT_CONTAINS(machine_only.stdout_text, "  [shared] ripgrep 15.2.0");
  EXPECT_CONTAINS(machine_only.stdout_text, "  [system] jq 1.8.2");

  auto json = inst.wpm({L"installed", L"--json"});
  EXPECT_EQ(json.exit_code, 0);
  EXPECT_CONTAINS(json.stdout_text, "\"source\": \"system\"");
  EXPECT_CONTAINS(json.stdout_text, "\"source\": \"shared\"");
  EXPECT_CONTAINS(json.stdout_text, "\"source\": \"user\"");
  EXPECT_CONTAINS(json.stdout_text, "\"behind_machine\": true");
  EXPECT_CONTAINS(json.stdout_text, "\"shadowed\": true");
}

// Acceptance 4: uninstall in the user scope removes only the user's copy and
// says the command now resolves to the machine copy; a package only the
// machine scope provides is refused with the elevated-shell spelling.
TEST(wpm_scope, uninstall_removes_the_user_copy_and_falls_back) {
  MachineInstallation inst;
  ASSERT_TRUE(inst.ready);
  inst.place(inst.machine, "jq.exe", "jq", "");
  inst.place(inst.machine, "rg.exe", "ripgrep", "15.2.0");
  inst.place(inst.user, "jq.exe", "jq", "1.0.0");
  inst.seed_user_index();

  auto first = inst.wpm({L"uninstall", L"jq", L"--yes"});
  EXPECT_EQ(first.exit_code, 0);
  EXPECT_CONTAINS(first.stdout_text, "wpm: uninstalled jq\n");
  EXPECT_CONTAINS(first.stdout_text,
                  "wpm: 'jq' now resolves to the machine scope copy "
                  "(1.8.2)\n");
  EXPECT_FALSE(fs::exists(inst.user / L"usr" / L"bin" / L"jq.exe"));
  EXPECT_TRUE(fs::exists(inst.machine / L"usr" / L"bin" / L"jq.exe"));

  auto jq = inst.wpm({L"uninstall", L"jq", L"--yes"});
  EXPECT_EQ(jq.exit_code, 1);
  EXPECT_CONTAINS(jq.stderr_text,
                  "wpm: 'jq' is provided by the installation; use 'wpm "
                  "uninstall jq --scope machine' in an elevated shell\n");
  auto ripgrep = inst.wpm({L"uninstall", L"ripgrep", L"--yes", L"--json"});
  EXPECT_EQ(ripgrep.exit_code, 1);
  EXPECT_CONTAINS(ripgrep.stdout_text, "\"status\": \"provided_by_machine\"");
  EXPECT_TRUE(fs::exists(inst.machine / L"usr" / L"bin" / L"jq.exe"));
  EXPECT_TRUE(fs::exists(inst.machine / L"usr" / L"bin" / L"rg.exe"));
}

// Acceptance 5: `outdated` checks both scopes against the index and reports
// a user copy the machine scope has overtaken.
TEST(wpm_scope, outdated_reports_user_copies_behind_the_machine) {
  MachineInstallation inst;
  ASSERT_TRUE(inst.ready);
  inst.place(inst.machine, "jq.exe", "jq", "");
  inst.place(inst.user, "jq.exe", "jq", "1.0.0");
  inst.seed_user_index();
  inst.tmp.write("remote.json",
                 scope_index_json("https://example.invalid/jq.exe", "2.0.0"));

  const auto remote_url = file_url(inst.tmp.path / L"remote.json");
  EXPECT_EQ(inst.wpm({L"source", L"add", L"remote",
                      std::wstring(remote_url.begin(), remote_url.end())})
                .exit_code,
            0);
  EXPECT_EQ(inst.wpm({L"source", L"use", L"remote"}).exit_code, 0);

  auto text = inst.wpm({L"outdated"});
  EXPECT_EQ(text.exit_code, 0);
  EXPECT_CONTAINS(text.stdout_text,
                  "wpm: update available: jq 1.0.0 -> 2.0.0\n");
  EXPECT_CONTAINS(text.stdout_text,
                  "wpm: update available: jq 1.8.2 -> 2.0.0 [machine]\n");
  EXPECT_CONTAINS(text.stdout_text,
                  "wpm: user copy behind machine: jq 1.0.0 [user] (machine "
                  "has 1.8.2)\n");

  auto json = inst.wpm({L"outdated", L"--json"});
  EXPECT_EQ(json.exit_code, 0);
  EXPECT_CONTAINS(json.stdout_text, "\"behind_machine\"");
  EXPECT_CONTAINS(json.stdout_text, "\"machine_version\": \"1.8.2\"");
  EXPECT_CONTAINS(json.stdout_text, "\"scope\": \"machine\"");
}

// `links rebuild` in the user scope reconciles that scope's package links
// only: the WinuxCmd command links belong to the machine root, and linking
// the machine-owned image into a user's root would pin it there.
TEST(wpm_scope, user_scope_links_rebuild_leaves_command_links_alone) {
  MachineInstallation inst;
  ASSERT_TRUE(inst.ready);
  auto r = inst.wpm({L"links", L"rebuild"});
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stdout_text,
                  "wpm: links created=0 unchanged=0 stale_removed=0 "
                  "failed=0\n");
  EXPECT_FALSE(fs::exists(inst.user / L"usr" / L"bin" / L"wpm.exe"));
  EXPECT_FALSE(fs::exists(inst.user / L"usr" / L"bin" / L"ls.exe"));
  EXPECT_FALSE(fs::exists(inst.user / L"usr" / L"bin" / L"winuxcmd.exe"));
}
