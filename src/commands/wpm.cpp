// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: Winux Package Manager internal command.
/// @Version: 0.2.0
/// @License: MIT

#include <bcrypt.h>
#include <tlhelp32.h>
#include <urlmon.h>
#include <winhttp.h>

#include "core/command_macros.h"
#include "pch/pch.h"
#include "shared/argv_adapters.h"

#pragma comment(lib, "bcrypt.lib")
#pragma comment(lib, "urlmon.lib")
#pragma comment(lib, "winhttp.lib")

import std;
import core;
import utils;
import version;

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

auto constexpr WPM_OPTIONS = std::array{
    // [EXT] option
    OPTION("-r", "--root", "manage a specific WinuxCmd root", STRING_TYPE),
    // [EXT] option
    OPTION("", "--scope", "install scope: user (default) or machine",
           STRING_TYPE),
    // [EXT] option
    OPTION("-s", "--source", "use a specific index source", STRING_TYPE),
    // [EXT] option
    OPTION("-a", "--all", "show index-only packages in list output"),
    // [EXT] option
    OPTION("-f", "--force", "overwrite existing files when safe"),
    // [EXT] option
    OPTION("-n", "--dry-run", "show planned changes without writing"),
    // [EXT] option
    OPTION("-v", "--verbose", "print detailed progress"),
    // [EXT] option
    OPTION("-y", "--yes", "assume yes for interactive prompts"),
    // [EXT] option
    OPTION("", "--category", "filter list/search output by category",
           STRING_TYPE),
    // [EXT] option
    OPTION("", "--json", "print machine-readable JSON"),
    // [EXT] option
    OPTION("", "--plain", "print only package names for export"),
    // [EXT] option
    OPTION("", "--proxy", "use the given HTTP proxy for downloads",
           STRING_TYPE),
    // [EXT] option
    OPTION("", "--from", "install packages from a manifest file or URL",
           STRING_TYPE),
    // [EXT] option
    OPTION("", "--path",
           "add the root's bin directory to the user PATH (links rebuild)"),
    // [EXT] option
    OPTION("", "--no-path",
           "do not add the root's bin directory to the user PATH")};

namespace wpm {
namespace fs = std::filesystem;

constexpr std::string_view kVersion = "0.4.0";
constexpr std::string_view kInternalToolName = "wpm";

template <typename... Args>
auto wpm_text(std::string_view key, std::string_view fallback, Args&&... args)
    -> std::string {
  return winux::i18n::format(key, fallback, std::forward<Args>(args)...);
}

constexpr std::string_view kBuiltinIndex = R"json(
{
  "schema": 1,
  "name": "official",
  "version": "builtin-2026.10.20",
  "updated": "2026-10-20",
  "sources": [
    {
      "name": "official-github-raw",
      "region": "global",
      "priority": 10,
      "description": "Canonical raw GitHub index for the official WinuxCmd WPM source.",
      "homepage": "https://github.com/unixwin/wpm-source",
      "index_urls": [
        "https://raw.githubusercontent.com/unixwin/wpm-source/main/index.json"
      ]
    },
    {
      "name": "official-jsdelivr",
      "region": "global",
      "priority": 15,
      "description": "CDN mirror of the canonical WPM index.",
      "homepage": "https://cdn.jsdelivr.net/gh/unixwin/wpm-source@main/index.json",
      "index_urls": [
        "https://cdn.jsdelivr.net/gh/unixwin/wpm-source@main/index.json"
      ]
    },
    {
      "name": "official-github-release",
      "region": "global",
      "priority": 20,
      "description": "Release-pinned WPM index for stable WinuxCmd packages.",
      "homepage": "https://github.com/unixwin/wpm-source/releases",
      "index_urls": [
        "https://github.com/unixwin/wpm-source/releases/latest/download/wpm-index.json"
      ]
    },
    {
      "name": "official-cn",
      "region": "cn",
      "priority": 30,
      "description": "China mirror index served via gh.caomengxuan666.com; artifact URLs point at the nginx cache proxy, GitHub origins kept as fallback.",
      "homepage": "https://gh.caomengxuan666.com/wpm/index.json",
      "index_urls": [
        "https://gh.caomengxuan666.com/wpm/index.json"
      ]
    }
  ],
  "packages": []
}
)json";

struct HttpResult {
  bool ok = false;
  std::vector<std::byte> data;
  DWORD status = 0;
  std::string error;
};

struct Options {
  fs::path root;
  std::string scope;
  std::string source;
  std::string category;
  std::string proxy;
  std::string from;
  bool all = false;
  bool force = false;
  bool dry_run = false;
  bool verbose = false;
  bool json = false;
  bool plain = false;
  bool yes = false;
  bool path = false;
  bool no_path = false;
};

struct FileId {
  DWORD volume = 0;
  DWORD high = 0;
  DWORD low = 0;
};

auto lower_ascii(std::string s) -> std::string {
  std::ranges::transform(s, s.begin(), [](unsigned char c) {
    return static_cast<char>(std::tolower(c));
  });
  return s;
}

auto starts_with_ci(std::string_view text, std::string_view prefix) -> bool {
  if (text.size() < prefix.size()) return false;
  for (size_t i = 0; i < prefix.size(); ++i) {
    if (std::tolower(static_cast<unsigned char>(text[i])) !=
        std::tolower(static_cast<unsigned char>(prefix[i]))) {
      return false;
    }
  }
  return true;
}

auto exe_suffix(std::string_view name) -> std::string {
  std::string out(name);
  if (!out.ends_with(".exe")) out += ".exe";
  return out;
}

auto current_exe_path() -> fs::path {
  std::wstring buffer(MAX_PATH, L'\0');
  DWORD size = GetModuleFileNameW(nullptr, buffer.data(),
                                  static_cast<DWORD>(buffer.size()));
  while (size == buffer.size()) {
    buffer.resize(buffer.size() * 2, L'\0');
    size = GetModuleFileNameW(nullptr, buffer.data(),
                              static_cast<DWORD>(buffer.size()));
  }
  buffer.resize(size);
  return fs::path(buffer);
}

/// Fold a directory that names a bin directory to the install root above it.
///
/// Callers hand us whatever directory they happen to sit in, not a root:
/// `create_links.ps1` used to pass `usr\bin` (its PathInfo test never fired),
/// and wpm then created a second `usr\bin` inside it, so every entry link
/// landed one level too deep and a zip install had no command on PATH. The
/// shapes accepted here are the ones `default_root()` already infers from the
/// running image's own path: `<root>\usr\bin`, `<root>\usr\local\bin`,
/// `<root>\bin`. A directory that is not named `bin` is returned unchanged, so
/// a genuine root is never rewritten.
auto fold_bin_dir(fs::path dir) -> fs::path {
  if (dir.filename() != L"bin") return dir;
  auto parent = dir.parent_path();
  if (parent.filename() == L"usr") return parent.parent_path();
  if (parent.filename() == L"local" &&
      parent.parent_path().filename() == L"usr") {
    return parent.parent_path().parent_path();
  }
  return parent;
}

auto default_root() -> fs::path {
  auto exe_dir = current_exe_path().parent_path();
  if (exe_dir.empty()) return fs::current_path();
  return fold_bin_dir(std::move(exe_dir));
}

auto canonical_bin_dir(const fs::path& root) -> fs::path {
  return root / "usr" / "bin";
}

auto canonical_winuxcmd_path(const fs::path& root) -> fs::path {
  return canonical_bin_dir(root) / "winuxcmd.exe";
}

// /tmp is deliberately absent: it is a per-user namespace backed by the real
// Windows temp directory (unixwin/niubash#94), never the install tree, so no
// <root>\tmp is created or consulted anywhere.
auto ensure_install_layout(const fs::path& root) -> bool {
  std::error_code ec;
  for (const auto* relative :
       {"bin", "usr/bin", "usr/local/bin", "etc", "var", "dev", "opt"}) {
    fs::create_directories(root / relative, ec);
    if (ec) return false;
  }
  return true;
}

auto normalized_package_target(std::string target, bool directory) -> fs::path {
  std::ranges::replace(target, '\\', '/');
  while (!target.empty() && target.front() == '/') target.erase(target.begin());
  if (!directory && target.find('/') == std::string::npos) {
    return fs::path("usr") / "bin" / target;
  }
  return fs::path(target);
}

// Shim-layout packages keep their payload (exe + private DLLs) self-contained
// under <root>\opt\<pkg>\; usr\bin only gets wpm-shim forwarders. Flat layout
// (default) installs mapped files directly into usr\bin as before.
auto artifact_layout(const nlohmann::json& artifact) -> std::string {
  const std::string layout = artifact.value("layout", "flat");
  return layout == "shim" ? "shim" : "flat";
}

auto package_payload_dir(const fs::path& root, std::string_view package)
    -> fs::path {
  return root / "opt" / fs::path(std::string(package));
}

auto state_dir(const fs::path& root) -> fs::path { return root / ".wpm"; }
auto cache_dir(const fs::path& root) -> fs::path {
  return state_dir(root) / "cache";
}
auto index_dir(const fs::path& root) -> fs::path {
  return state_dir(root) / "indexes";
}
auto staging_dir(const fs::path& root) -> fs::path {
  return state_dir(root) / "staging";
}
auto backup_dir(const fs::path& root) -> fs::path {
  return state_dir(root) / "backup";
}
auto config_path(const fs::path& root) -> fs::path {
  return state_dir(root) / "config.json";
}
auto local_index_path(const fs::path& root) -> fs::path {
  return index_dir(root) / "official.json";
}
auto read_text(const fs::path& path) -> std::optional<std::string> {
  std::ifstream in(path, std::ios::binary);
  if (!in.is_open()) return std::nullopt;
  return std::string(std::istreambuf_iterator<char>(in),
                     std::istreambuf_iterator<char>());
}

auto write_text(const fs::path& path, std::string_view text) -> bool {
  std::error_code ec;
  fs::create_directories(path.parent_path(), ec);
  std::ofstream out(path, std::ios::binary | std::ios::trunc);
  if (!out.is_open()) return false;
  out.write(text.data(), static_cast<std::streamsize>(text.size()));
  return out.good();
}

/// The package-shim forwarder (`winuxcmd-shim.exe`) reads its payload from
/// this map: one line per command, `<command>=<payload relative to the
/// installation root>`. Shims used to be hardlinks to winuxcmd.exe, which spent
/// a whole WinuxCmd startup dispatching to `opt\<pkg>\<command>.exe`
/// (unixwin/WinuxCmd#1207).
auto shim_map_path(const fs::path& root) -> fs::path {
  return state_dir(root) / "shims.map";
}

auto read_shim_map(const fs::path& root)
    -> std::vector<std::pair<std::string, std::string>> {
  std::vector<std::pair<std::string, std::string>> entries;
  auto text = read_text(shim_map_path(root));
  if (!text) return entries;
  const std::string_view view(*text);
  size_t position = 0;
  while (position <= view.size()) {
    const size_t end = view.find('\n', position);
    std::string_view line = view.substr(
        position, end == std::string_view::npos ? std::string_view::npos
                                                : end - position);
    position = end == std::string_view::npos ? view.size() + 1 : end + 1;
    while (!line.empty() && (line.back() == '\r' || line.back() == ' ' ||
                             line.back() == '\t'))
      line.remove_suffix(1);
    if (line.empty() || line.front() == '#') continue;
    const auto equals = line.find('=');
    if (equals == std::string_view::npos || equals == 0) continue;
    entries.emplace_back(std::string(line.substr(0, equals)),
                         std::string(line.substr(equals + 1)));
  }
  return entries;
}

auto write_shim_map(const fs::path& root,
                    const std::vector<std::pair<std::string, std::string>>& entries)
    -> bool {
  std::string text =
      "# Package shim payloads, maintained by wpm: <command>=<payload> where the\n"
      "# payload is relative to this installation root.\n";
  for (const auto& [command, payload] : entries)
    text += command + "=" + payload + "\n";
  return write_text(shim_map_path(root), text);
}

auto set_shim_map_entry(const fs::path& root, const std::string& command,
                        const std::string& payload) -> bool {
  auto entries = read_shim_map(root);
  for (auto& [name, target] : entries) {
    if (name != command) continue;
    if (target == payload) return true;  // already correct
    target = payload;
    return write_shim_map(root, entries);
  }
  entries.emplace_back(command, payload);
  return write_shim_map(root, entries);
}

/// Drop the map entries of these commands (uninstall path).
void remove_shim_map_entries(const fs::path& root,
                             const std::vector<std::string>& commands) {
  auto entries = read_shim_map(root);
  const size_t before = entries.size();
  std::erase_if(entries, [&](const auto& entry) {
    return std::ranges::find(commands, entry.first) != commands.end();
  });
  if (entries.size() != before) write_shim_map(root, entries);
}

/// The forwarder that replaced "spend a winuxcmd startup to spawn the payload",
/// when this installation has it.
auto package_shim_source(const fs::path& root) -> fs::path {
  const fs::path forwarder = canonical_bin_dir(root) / "winuxcmd-shim.exe";
  std::error_code ec;
  return fs::is_regular_file(forwarder, ec) ? forwarder : fs::path{};
}

auto write_bytes(const fs::path& path, std::span<const std::byte> data)
    -> bool {
  std::error_code ec;
  fs::create_directories(path.parent_path(), ec);
  std::ofstream out(path, std::ios::binary | std::ios::trunc);
  if (!out.is_open()) return false;
  out.write(reinterpret_cast<const char*>(data.data()),
            static_cast<std::streamsize>(data.size()));
  return out.good();
}

auto parse_json_text(std::string_view text) -> std::optional<nlohmann::json> {
  // The winuxcmd binary is built without /EHsc (the top-level CMakeLists
  // strips it): a throw cannot unwind to a catch here - it terminates the
  // process with 0xc0000409 (see tests/CMakeLists.txt). Parse without
  // exceptions so a malformed document fails cleanly (nullopt, which every
  // caller already treats as "invalid/absent") instead of killing the
  // process. A malformed index fetched during `wpm install` used to do
  // exactly that: the fetch path is the only one that can meet a
  // never-before-parsed document, and no pin had fed it one until #2013's
  // expose pin (whose fixture JSON was missing a brace).
  const nlohmann::json parsed =
      nlohmann::json::parse(text.begin(), text.end(), nullptr, false);
  if (parsed.is_discarded()) {
    // Keep the one {} argument the catalog strings carry (every locale
    // spells this key with a placeholder); the non-throwing parse gives
    // no error detail, so the detail is the fact itself.
    safeErrorPrintLn(wpm_text("command.wpm.error.invalid_json",
                              "wpm: invalid JSON: {}", "malformed document"));
    return std::nullopt;
  }
  return parsed;
}

auto load_config(const fs::path& root) -> nlohmann::json {
  if (auto text = read_text(config_path(root))) {
    if (auto parsed = parse_json_text(*text)) return *parsed;
  }
  return nlohmann::json{{"preferred_source", "auto"},
                        {"region", "auto"},
                        {"user_sources", nlohmann::json::array()}};
}

auto save_config(const fs::path& root, const nlohmann::json& config) -> bool {
  return write_text(config_path(root), config.dump(2));
}

auto load_index(const fs::path& root) -> nlohmann::json {
  if (auto text = read_text(local_index_path(root))) {
    if (auto parsed = parse_json_text(*text)) return *parsed;
  }
  if (auto parsed = parse_json_text(kBuiltinIndex)) return *parsed;
  return nlohmann::json::object();
}

// Candidate index sources are the built-in registry plus sources the user
// explicitly configured (`wpm source add` or config user_sources). Sources
// declared inside the cached index file are deliberately NOT merged: the
// cached index is itself fetched from those sources, so honoring its
// 'sources' array let one poisoned fetch persistently inject new download
// locations that later fetches would trust (issue #1176). New mirrors must
// be added by the user or shipped in the built-in registry.
auto merged_sources(const fs::path& root) -> std::vector<nlohmann::json> {
  std::vector<nlohmann::json> sources;
  if (auto builtin = parse_json_text(kBuiltinIndex);
      builtin && builtin->contains("sources") &&
      (*builtin)["sources"].is_array()) {
    for (const auto& source : (*builtin)["sources"]) {
      if (!source.is_object()) continue;
      sources.push_back(source);
    }
  }

  auto config = load_config(root);
  if (config.contains("user_sources") && config["user_sources"].is_array()) {
    for (const auto& source : config["user_sources"]) sources.push_back(source);
  }

  std::ranges::sort(
      sources, [](const nlohmann::json& a, const nlohmann::json& b) {
        return a.value("priority", 1000) < b.value("priority", 1000);
      });
  return sources;
}

auto package_array(const nlohmann::json& index) -> std::vector<nlohmann::json> {
  std::vector<nlohmann::json> out;
  if (!index.contains("packages") || !index["packages"].is_array()) return out;
  for (const auto& pkg : index["packages"]) {
    if (pkg.is_object()) out.push_back(pkg);
  }
  return out;
}

auto find_package(const nlohmann::json& index, std::string_view name)
    -> std::optional<nlohmann::json> {
  auto wanted = lower_ascii(std::string(name));
  for (const auto& pkg : package_array(index)) {
    if (lower_ascii(pkg.value("name", "")) == wanted) return pkg;
  }
  return std::nullopt;
}

/// A package may be an alias: an index entry that installs nothing of its own
/// and names the package which actually provides the command. That keeps one
/// name per tool - `git` and `niugit` both claimed `commands: ["git"]`, so an
/// install depended on which entry a user happened to pick, and the same shape
/// exists for `awk`/`gawk` in the index
/// (unixwin/WinuxCmd#1218).
constexpr size_t kMaxPackageAliasDepth = 4;

auto package_alias_target(const nlohmann::json& pkg) -> std::string {
  if (!pkg.contains("alias_of") || !pkg["alias_of"].is_string()) return {};
  return pkg["alias_of"].get<std::string>();
}

struct ResolvedPackageAlias {
  /// The package that installs something.
  std::string name;
  /// Requested name first, target last.
  std::vector<std::string> chain;
  bool cycle = false;
};

auto resolve_package_alias(const nlohmann::json& index,
                           std::string_view requested) -> ResolvedPackageAlias {
  ResolvedPackageAlias resolved{std::string(requested), {std::string(requested)},
                                false};
  for (size_t depth = 0; depth < kMaxPackageAliasDepth; ++depth) {
    auto pkg = find_package(index, resolved.name);
    if (!pkg) break;
    const auto target = package_alias_target(*pkg);
    if (target.empty()) break;
    if (std::ranges::find(resolved.chain, target) != resolved.chain.end()) {
      // Show the closing hop too, so the message reads as the loop it is:
      // loop-a -> loop-b -> loop-a.
      resolved.chain.push_back(target);
      resolved.cycle = true;
      break;
    }
    resolved.name = target;
    resolved.chain.push_back(target);
  }
  return resolved;
}

auto format_package_alias_chain(const std::vector<std::string>& chain)
    -> std::string {
  std::string text;
  for (size_t i = 0; i < chain.size(); ++i) {
    if (i != 0) text += " -> ";
    text += chain[i];
  }
  return text;
}

// A bundle is an index entry that installs nothing of its own — it carries
// no artifacts — and names a group of packages via `installs`: [...] — the
// toolchain-bundle shape the `mingw`/`build-base` entries use. Expansion
// happens once at the install entry points, against the same index view
// install_package resolves through: the bundle name itself never reaches
// install_package, members recurse with a visiting chain so bundles
// referencing bundles cannot loop, and expansion output is deduplicated
// order-preserving so a member listed twice (or already installed) is one
// download at most — the per-package already_installed skip then makes
// re-runs free.
//
// Only names the index actually contains take part in expansion. A
// requested name the index does not contain passes through untouched:
// install_package owns the refresh-and-report flow for it and answers with
// the canonical "package not found after index update" diagnostic. Failing
// such a name here, against a possibly stale local index, would break
// every install staged through a not-yet-fetched source.
constexpr size_t kMaxPackageBundleDepth = 4;

auto package_has_artifacts(const nlohmann::json& pkg) -> bool {
  return pkg.contains("artifacts") && pkg["artifacts"].is_object() &&
         !pkg["artifacts"].empty();
}

// The bundle's member names, or std::nullopt when the entry declares an
// `installs` field that is not a list of names. An entry without an
// `installs` field yields an empty list.
auto package_bundle_members(const nlohmann::json& pkg)
    -> std::optional<std::vector<std::string>> {
  if (!pkg.contains("installs")) return std::vector<std::string>{};
  if (!pkg["installs"].is_array()) return std::nullopt;
  std::vector<std::string> members;
  for (const auto& member : pkg["installs"]) {
    if (!member.is_string()) return std::nullopt;
    members.push_back(member.get<std::string>());
  }
  return members;
}

// A bundle installs nothing of its own: an entry with artifacts installs
// itself, and its `installs` field, if any, is inert metadata.
auto package_is_bundle(const nlohmann::json& pkg) -> bool {
  if (package_has_artifacts(pkg)) return false;
  const auto members = package_bundle_members(pkg);
  return members.has_value() && !members->empty();
}

// Expands one bundle entry into `out`. `chain` holds the bundles currently
// being expanded (cycle detection); `seen` holds every name expansion has
// already emitted (dedupe). Members resolve in the same index: a member
// the index does not contain is a broken bundle, not a pass-through case.
auto expand_bundle_entry(const nlohmann::json& index, const nlohmann::json& pkg,
                         std::string_view name,
                         std::vector<std::string>& chain,
                         std::vector<std::string>& seen,
                         std::vector<std::string>& out) -> bool {
  const auto members = package_bundle_members(pkg);
  if (!members) {
    safeErrorPrintLn("wpm: bundle '" + std::string(name) +
                     "' has a malformed 'installs' list");
    return false;
  }
  std::string member_list;
  for (const auto& member : *members) {
    if (!member_list.empty()) member_list += ", ";
    member_list += member;
  }
  // [bundle] progress on stderr: install --json keeps stdout pure (#1156).
  safeErrorPrintLn("wpm: '" + std::string(name) +
                   "' is a bundle: installing " + member_list);
  chain.push_back(std::string(name));
  if (chain.size() > kMaxPackageBundleDepth) {
    safeErrorPrintLn("wpm: bundle nesting too deep at '" +
                     std::string(name) + "'");
    chain.pop_back();
    return false;
  }
  for (const auto& member : *members) {
    if (std::ranges::find(chain, member) != chain.end()) {
      auto cycle_chain = chain;
      cycle_chain.push_back(member);
      safeErrorPrintLn("wpm: '" + member +
                       "' is part of a bundle cycle: " +
                       format_package_alias_chain(cycle_chain));
      chain.pop_back();
      return false;
    }
    if (std::ranges::find(seen, member) != seen.end()) continue;
    auto member_pkg = find_package(index, member);
    if (!member_pkg) {
      safeErrorPrintLn("wpm: bundle member not found in index: " + member);
      chain.pop_back();
      return false;
    }
    if (package_is_bundle(*member_pkg)) {
      if (!expand_bundle_entry(index, *member_pkg, member, chain, seen, out)) {
        chain.pop_back();
        return false;
      }
      continue;
    }
    if (!package_has_artifacts(*member_pkg) &&
        member_pkg->contains("installs") &&
        !package_bundle_members(*member_pkg).has_value()) {
      safeErrorPrintLn("wpm: bundle '" + member +
                       "' has a malformed 'installs' list");
      chain.pop_back();
      return false;
    }
    seen.push_back(member);
    out.push_back(member);
  }
  chain.pop_back();
  return true;
}

// Expands bundle entries in the requested list, keeping order. Plain
// packages, aliases and names the index does not contain pass through in
// place — install_package resolves each of them. Returns std::nullopt
// after printing a diagnostic when a bundle is malformed (cycle, missing
// member, bad `installs` list, nesting overflow); the caller should fail
// that install rather than half-install the group.
auto expand_package_bundles(const nlohmann::json& index,
                            std::span<const std::string_view> packages)
    -> std::optional<std::vector<std::string>> {
  std::vector<std::string> out;
  std::vector<std::string> seen;
  for (const auto package : packages) {
    const auto pkg = find_package(index, package);
    if (!pkg || !package_is_bundle(*pkg)) {
      if (pkg && !package_has_artifacts(*pkg) && pkg->contains("installs") &&
          !package_bundle_members(*pkg).has_value()) {
        safeErrorPrintLn("wpm: bundle '" + std::string(package) +
                         "' has a malformed 'installs' list");
        return std::nullopt;
      }
      out.push_back(std::string(package));
      continue;
    }
    std::vector<std::string> chain;
    if (!expand_bundle_entry(index, *pkg, package, chain, seen, out))
      return std::nullopt;
  }
  return out;
}

auto detect_arch_key() -> std::string {
  SYSTEM_INFO info{};
  GetNativeSystemInfo(&info);
  switch (info.wProcessorArchitecture) {
    case PROCESSOR_ARCHITECTURE_ARM64:
      return "windows-arm64";
    case PROCESSOR_ARCHITECTURE_AMD64:
    default:
      return "windows-x64";
  }
}

auto file_id(const fs::path& path) -> std::optional<FileId> {
  HANDLE h =
      CreateFileW(path.wstring().c_str(), FILE_READ_ATTRIBUTES,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) return std::nullopt;

  BY_HANDLE_FILE_INFORMATION info{};
  if (!GetFileInformationByHandle(h, &info)) {
    CloseHandle(h);
    return std::nullopt;
  }
  CloseHandle(h);
  return FileId{info.dwVolumeSerialNumber, info.nFileIndexHigh,
                info.nFileIndexLow};
}

auto same_file(const fs::path& a, const fs::path& b) -> bool {
  auto fa = file_id(a);
  auto fb = file_id(b);
  return fa && fb && fa->volume == fb->volume && fa->high == fb->high &&
         fa->low == fb->low;
}

auto normalized_path_key(const fs::path& path) -> std::wstring {
  std::error_code ec;
  fs::path normalized = fs::weakly_canonical(path, ec);
  if (ec) {
    ec.clear();
    normalized = fs::absolute(path, ec);
    if (ec) normalized = path;
  }
  normalized = normalized.lexically_normal();

  std::wstring key = normalized.wstring();
  std::ranges::replace(key, L'/', L'\\');
  std::ranges::transform(key, key.begin(),
                         [](wchar_t ch) { return std::towlower(ch); });
  return key;
}

auto same_path_name(const fs::path& a, const fs::path& b) -> bool {
  return normalized_path_key(a) == normalized_path_key(b);
}

auto win32_error_text(DWORD error) -> std::string {
  LPWSTR buffer = nullptr;
  DWORD size = FormatMessageW(
      FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM |
          FORMAT_MESSAGE_IGNORE_INSERTS,
      nullptr, error, 0, reinterpret_cast<LPWSTR>(&buffer), 0, nullptr);
  if (size == 0 || buffer == nullptr) {
    return std::system_category().message(static_cast<int>(error));
  }
  std::wstring text(buffer, size);
  LocalFree(buffer);
  while (!text.empty() && (text.back() == L'\r' || text.back() == L'\n' ||
                           text.back() == L' ' || text.back() == L'\t')) {
    text.pop_back();
  }
  return wstring_to_utf8(text);
}

auto command_names() -> std::vector<std::string> {
  std::vector<std::string> names;
  for (const auto& [name, desc] : CommandRegistry::getAllCommands()) {
    (void)desc;
    // Edition split (#1438): the default edition never advertises the
    // shell-builtin shadow names as entry links, whatever the registry
    // holds. The single name list lives in core:dispatcher's
    // winux_edition namespace.
    if constexpr (!winux_edition::ships_full_entries()) {
      if (winux_edition::is_full_only_command(name)) continue;
    }
    names.emplace_back(name);
  }
  if (std::ranges::find(names, std::string(kInternalToolName)) == names.end()) {
    names.emplace_back(kInternalToolName);
  }
  std::ranges::sort(names);
  names.erase(std::ranges::unique(names).begin(), names.end());
  return names;
}

auto legacy_link_names() -> std::vector<std::string> {
  // Removed built-in commands that may still exist as hardlinks in old
  // installs. 'link' was removed because its hardlink shadows the MSVC
  // toolchain linker link.exe on PATH.
  return {"jq", "link"};
}

/// Names this build owns in usr\bin even though it never creates them: the
/// historical legacy links, plus - in the default edition - the full-only
/// names of the #1438 split. Drives the uninstall sweep
/// (`wpm links remove`) and the package-mapping takeover rule (a stale name
/// may be replaced without --force); the upgrade retirement itself runs in
/// retire_edition_links.
auto link_sweep_names() -> std::vector<std::string> {
  std::vector<std::string> names = legacy_link_names();
  if constexpr (!winux_edition::ships_full_entries()) {
    for (const auto& name : winux_edition::kFullOnlyCommandNames) {
      names.emplace_back(std::string(name));
    }
  }
  return names;
}

/// Stale-link names a package file mapping may take over without --force:
/// the historical legacy links plus, in the default edition, the full-only
/// entry names of the #1438 split (this image no longer creates them, so a
/// payload claiming the name must not be blocked by its leftover hardlink).
auto is_legacy_link_name(std::string_view name) -> bool {
  std::string wanted = exe_suffix(name);
  wanted = lower_ascii(wanted);
  for (const auto& legacy : link_sweep_names()) {
    if (wanted == lower_ascii(exe_suffix(legacy))) return true;
  }
  return false;
}

auto cleanup_link_names() -> std::vector<std::string> {
  auto names = command_names();
  for (const auto& sweep : link_sweep_names()) names.emplace_back(sweep);
  std::ranges::sort(names);
  names.erase(std::ranges::unique(names).begin(), names.end());
  return names;
}

#ifndef FILE_DISPOSITION_DELETE
#define FILE_DISPOSITION_DELETE 0x00000001
#define FILE_DISPOSITION_POSIX_SEMANTICS 0x00000002
#define FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE 0x00000010
#endif

auto delete_file_name(const fs::path& target) -> bool {
  // POSIX-style unlink: removes this directory entry even while the file
  // stays alive elsewhere. Every command link in usr\bin is a hardlink to
  // the same inode as the running wpm/winuxcmd image, so plain DeleteFileW
  // fails with Access denied — the classic self-lock of link-style
  // packaging. FILE_DISPOSITION_POSIX_SEMANTICS removes only this name.
  HANDLE h = CreateFileW(target.wstring().c_str(), DELETE,
                         FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                         nullptr, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT,
                         nullptr);
  if (h != INVALID_HANDLE_VALUE) {
    FILE_DISPOSITION_INFO_EX info{};
    info.Flags = FILE_DISPOSITION_DELETE | FILE_DISPOSITION_POSIX_SEMANTICS |
                 FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE;
    if (SetFileInformationByHandle(h, FileDispositionInfoEx, &info,
                                   sizeof(info))) {
      CloseHandle(h);
      return true;
    }
    CloseHandle(h);
  }
  return DeleteFileW(target.wstring().c_str()) != 0;
}

auto remove_link_if_safe(const fs::path& source, const fs::path& target,
                         const fs::path& current, bool force, bool dry_run)
    -> bool {
  std::error_code ec;
  if (!fs::exists(target, ec)) return true;
  if (same_file(source, target)) return true;
  if (same_path_name(current, target)) {
    safePrintLn(wpm_text("command.wpm.status.keep_running",
                         "wpm: keeping running executable: {}",
                         target.string()));
    return true;
  }
  if (dry_run) return true;
  if (fs::is_directory(target, ec)) {
    safeErrorPrintLn(wpm_text("command.wpm.error.refuse_directory",
                              "wpm: refusing to replace directory: {}",
                              target.string()));
    return false;
  }
  if (!delete_file_name(target)) {
    safeErrorPrintLn(wpm_text("command.wpm.error.remove",
                              "wpm: failed to remove '{}': {}", target.string(),
                              win32_error_text(GetLastError())));
    return false;
  }
  return true;
}

auto remove_stale_legacy_links(const fs::path& root, const fs::path& source,
                               const fs::path& current, bool dry_run,
                               bool verbose) -> std::pair<int, int> {
  const auto current_names = command_names();
  int removed = 0;
  int failed = 0;

  for (const auto& name : legacy_link_names()) {
    if (std::ranges::find(current_names, name) != current_names.end()) continue;
    fs::path target = root / exe_suffix(name);
    if (same_path_name(current, target)) continue;
    std::error_code ec;
    if (!fs::exists(target, ec)) continue;
    if (!same_file(source, target)) continue;

    if (dry_run) {
      safePrintLn(wpm_text("command.wpm.status.remove_legacy",
                           "remove legacy link {}", target.string()));
      ++removed;
      continue;
    }
    if (delete_file_name(target)) {
      ++removed;
      if (verbose)
        safePrintLn(wpm_text("command.wpm.status.removed_legacy",
                             "removed legacy link {}", target.string()));
    } else {
      safeErrorPrintLn(wpm_text("command.wpm.error.remove_legacy",
                                "wpm: failed to remove legacy link '{}': {}",
                                target.string(),
                                win32_error_text(GetLastError())));
      ++failed;
    }
  }

  return {removed, failed};
}

/// Default-edition retirement of the full-only entry names (#1438). A 1.1.x
/// install - or a previous full-edition install - carries kill.exe/test.exe/
/// ... hardlinks in usr\bin; on a default-edition image those entries must
/// go, or the upgrade leaves an exe entry shadowing the host-shell builtin
/// on PATH. The names are WinuxCmd's own command namespace inside
/// usr\bin (the same contract the relink loop applies to every current
/// command name, unixwin/WinuxCmd#1206): any regular file sitting at one of
/// them is retired, whatever inode it currently points at - the upgrade
/// path rewrites winuxcmd.exe, so the stale links usually hardlink the
/// PREVIOUS image and a same_file guard would never fire. The running
/// image's own name and directories are spared; the single name list comes
/// from core:dispatcher's edition namespace.
auto retire_edition_links(const fs::path& root, const fs::path& current,
                          bool dry_run, bool verbose) -> std::pair<int, int> {
  int removed = 0;
  int failed = 0;
  if constexpr (winux_edition::ships_full_entries()) {
    (void)root;
    (void)current;
    (void)dry_run;
    (void)verbose;
    return {removed, failed};
  }
  const fs::path target_dir = canonical_bin_dir(root);
  for (const auto& name : winux_edition::kFullOnlyCommandNames) {
    const fs::path target = target_dir / exe_suffix(name);
    std::error_code ec;
    if (!fs::exists(target, ec)) continue;
    if (same_path_name(current, target)) {
      safePrintLn(wpm_text("command.wpm.status.keep_running",
                           "wpm: keeping running executable: {}",
                           target.string()));
      continue;
    }
    if (fs::is_directory(target, ec)) {
      safeErrorPrintLn(wpm_text("command.wpm.error.refuse_directory",
                                "wpm: refusing to replace directory: {}",
                                target.string()));
      ++failed;
      continue;
    }
    if (dry_run) {
      safePrintLn(wpm_text("command.wpm.status.remove_legacy",
                           "remove legacy link {}", target.string()));
      ++removed;
      continue;
    }
    if (delete_file_name(target)) {
      ++removed;
      if (verbose)
        safePrintLn(wpm_text("command.wpm.status.removed_legacy",
                             "removed legacy link {}", target.string()));
    } else {
      safeErrorPrintLn(wpm_text("command.wpm.error.remove_legacy",
                                "wpm: failed to remove legacy link '{}': {}",
                                target.string(),
                                win32_error_text(GetLastError())));
      ++failed;
    }
  }
  return {removed, failed};
}

auto materialize_command_link(const fs::path& source, const fs::path& target)
    -> std::error_code {
  if (CreateHardLinkW(target.wstring().c_str(), source.wstring().c_str(),
                      nullptr)) {
    return {};
  }

  if (CreateSymbolicLinkW(target.wstring().c_str(), source.wstring().c_str(),
                          SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE)) {
    return {};
  }

  std::error_code ec;
  fs::copy_file(source, target, fs::copy_options::overwrite_existing, ec);
  return ec;
}

/// Defined with the package-upgrade path below; the command-link rebuild needs
/// it too, to park a stale name it cannot delete.
auto move_aside(const fs::path& target, fs::path* parked_out) -> bool;

/// Defined with the install-receipt helpers below; the command-link rebuild
/// walks the receipts to find shim packages the map does not know yet.
auto receipts_dir(const fs::path& root) -> fs::path;

/// Defined with the shim helpers below; the command-link rebuild resolves a
/// package's payloads through the same resolver the install path uses.
auto shim_payload_for(const fs::path& root, const std::string& package,
                      const std::string& command,
                      const nlohmann::json& artifact) -> fs::path;

/// Defined with the index helpers below; the command-link rebuild needs the
/// current-arch artifact of an installed package to resolve its payloads.
auto artifact_for_current_arch(const nlohmann::json& pkg)
    -> std::optional<nlohmann::json>;

/// Commands of installed `layout: shim` packages that the map does not know
/// yet. An installation that received the forwarder through a self-update has
/// receipts and payloads but no `.wpm/shims.map`, and its shims are still
/// links of winuxcmd.exe; these entries are what that migration records
/// (unixwin/WinuxCmd#1207).
auto missing_shim_map_entries(
    const fs::path& root,
    const std::vector<std::pair<std::string, std::string>>& entries)
    -> std::vector<std::pair<std::string, std::string>> {
  std::vector<std::pair<std::string, std::string>> missing;
  // First pass over the receipts alone: an installation without shim packages
  // pays only a directory listing, never the index parse.
  std::vector<std::string> shim_packages;
  std::error_code ec;
  for (const auto& item :
       fs::directory_iterator(receipts_dir(root),
                              fs::directory_options::skip_permission_denied,
                              ec)) {
    if (ec) break;
    std::error_code file_ec;
    if (!item.is_regular_file(file_ec) || file_ec) continue;
    if (item.path().extension() != ".json") continue;
    auto text = read_text(item.path());
    if (!text) continue;
    auto receipt = parse_json_text(*text);
    if (!receipt || !receipt->is_object()) continue;
    if (receipt->value("layout", "") != "shim") continue;
    const std::string package = receipt->value("name", "");
    if (!package.empty()) shim_packages.push_back(package);
  }
  if (shim_packages.empty()) return missing;

  const auto index = load_index(root);
  for (const auto& package : shim_packages) {
    const auto pkg = find_package(index, package);
    if (!pkg || !(*pkg).contains("commands") ||
        !(*pkg)["commands"].is_array())
      continue;
    for (const auto& command_json : (*pkg)["commands"]) {
      if (!command_json.is_string()) continue;
      const std::string command = command_json.get<std::string>();
      const bool known =
          std::ranges::any_of(entries, [&](const auto& entry) {
            return entry.first == command;
          }) || std::ranges::any_of(missing, [&](const auto& entry) {
            return entry.first == command;
          });
      if (known) continue;
      // Resolve through the install path's resolver, not the naming
      // convention alone: a directory-mapped payload (mingw's tree under
      // opt\<pkg>\bin) is invisible to the convention, so the rebuild could
      // never register it and the forwarder stayed mute (unixwin/WinuxCmd
      // #1537).
      const auto artifact = artifact_for_current_arch(*pkg);
      const fs::path payload =
          artifact ? shim_payload_for(root, package, command, *artifact)
                   : package_payload_dir(root, package) / exe_suffix(command);
      std::error_code payload_ec;
      if (!fs::is_regular_file(payload, payload_ec)) continue;
      const fs::path relative = fs::relative(payload, root, ec);
      if (ec) continue;
      missing.emplace_back(command, relative.string());
    }
  }
  return missing;
}

auto rebuild_links(const fs::path& root, bool force, bool dry_run, bool verbose)
    -> int {
  const fs::path canonical_source = canonical_winuxcmd_path(root);
  const fs::path legacy_source = root / "winuxcmd.exe";
  const fs::path source = fs::exists(canonical_source) ? canonical_source
                          : fs::exists(legacy_source)  ? legacy_source
                                                       : current_exe_path();
  const fs::path current = current_exe_path();

  if (!fs::exists(source)) {
    safeErrorPrintLn(wpm_text("command.wpm.error.executable_missing",
                              "wpm: winuxcmd.exe not found in root: {}",
                              root.string()));
    return 1;
  }

  int created = 0;
  int unchanged = 0;
  int failed = 0;
  auto [stale_removed, stale_failed] =
      remove_stale_legacy_links(root, source, current, dry_run, verbose);
  failed += stale_failed;
  // The default edition also retires the full-only entry names a previous
  // image left in usr\bin (#1438); the full edition is a no-op here.
  auto [edition_removed, edition_failed] =
      retire_edition_links(root, current, dry_run, verbose);
  stale_removed += edition_removed;
  failed += edition_failed;

  for (const auto& name : command_names()) {
    fs::path target = canonical_bin_dir(root) / exe_suffix(name);
    if (same_file(source, target)) {
      ++unchanged;
      continue;
    }
    if (!remove_link_if_safe(source, target, current, force, dry_run)) {
      // A stale name that cannot be deleted - a process still holding it, or a
      // name some other tool created - must not leave this command on the
      // previous image. Park it and link the new one over the freed name, the
      // same way a package upgrade replaces a held payload file
      // (unixwin/WinuxCmd#1194); if even the rename is refused, say which name
      // it was instead of leaving a bare count behind.
      fs::path parked;
      if (!dry_run && move_aside(target, &parked)) {
        auto relink_error = materialize_command_link(source, target);
        if (!relink_error) {
          std::error_code parked_ec;
          fs::remove(parked, parked_ec);
          ++created;
          if (verbose)
            safePrintLn("wpm: relinked " + target.string() +
                        " (parked the previous name)");
          continue;
        }
        std::error_code restore_ec;
        fs::rename(parked, target, restore_ec);
      }
      safeErrorPrintLn("wpm: failed to replace the command link '" +
                       target.string() + "'");
      ++failed;
      continue;
    }
    if (dry_run) {
      safePrintLn(wpm_text("command.wpm.status.link", "link {} -> {}",
                           target.string(), source.string()));
      ++created;
      continue;
    }
    auto link_error = materialize_command_link(source, target);
    if (!link_error) {
      ++created;
      if (verbose)
        safePrintLn(wpm_text("command.wpm.status.linked", "linked {}",
                             target.string()));
    } else {
      if (same_file(source, target)) {
        ++unchanged;
        continue;
      }
      safeErrorPrintLn(wpm_text("command.wpm.error.create_link",
                                "wpm: failed to create hard link '{}': {}",
                                target.string(), link_error.message()));
      // Say what the consequence is: this name keeps running the previous
      // image until something relinks it.
      safeErrorPrintLn("wpm: '" + target.string() +
                       "' still points at the previous winuxcmd.exe");
      ++failed;
    }
  }

  // Package shims live in the same directory and point at the forwarder when it
  // is present. Refreshing them here means an update brings the cheaper
  // dispatch to an existing installation without reinstalling every package
  // (unixwin/WinuxCmd#1207), and that a stale one heals with the rest.
  const fs::path forwarder = package_shim_source(root);
  if (!forwarder.empty() && !dry_run) {
    auto entries = read_shim_map(root);
    // An installation that received the forwarder through a self-update has
    // receipts and payloads but no map yet, and its shims are still links of
    // winuxcmd.exe. Record those payloads so the same pass that relinks the
    // builtins migrates the package shims too; activation runs this rebuild at
    // every shell start, so the migration is one shell start away.
    const auto missing = missing_shim_map_entries(root, entries);
    if (!missing.empty()) {
      for (const auto& [command, payload] : missing) {
        if (verbose)
          safePrintLn("wpm: registered the payload for '" + command + "' in " +
                      shim_map_path(root).string());
      }
      entries.insert(entries.end(), missing.begin(), missing.end());
      write_shim_map(root, entries);
    }
    for (const auto& [command, payload] : entries) {
      const fs::path target = canonical_bin_dir(root) / exe_suffix(command);
      std::error_code payload_ec;
      if (!fs::is_regular_file(root / payload, payload_ec)) continue;
      if (same_file(forwarder, target)) {
        ++unchanged;
        continue;
      }
      if (!remove_link_if_safe(forwarder, target, current, force, dry_run)) {
        // Same contract as the builtin links above: a stale name that cannot
        // be deleted is parked and the forwarder linked over the freed name,
        // so one held shim cannot keep its package on the old dispatcher.
        fs::path parked;
        if (move_aside(target, &parked)) {
          auto relink_error = materialize_command_link(forwarder, target);
          if (!relink_error) {
            std::error_code parked_ec;
            fs::remove(parked, parked_ec);
            ++created;
            if (verbose)
              safePrintLn("wpm: relinked " + target.string() +
                          " (parked the previous name)");
            continue;
          }
          std::error_code restore_ec;
          fs::rename(parked, target, restore_ec);
        }
        safeErrorPrintLn("wpm: failed to replace the package shim '" +
                         target.string() + "'");
        ++failed;
        continue;
      }
      auto link_error = materialize_command_link(forwarder, target);
      if (!link_error) {
        ++created;
        if (verbose) safePrintLn("wpm: relinked " + target.string());
      } else {
        safeErrorPrintLn("wpm: failed to link the package shim '" +
                         target.string() + "': " + link_error.message());
        ++failed;
      }
    }
  }

  safePrintLn(
      wpm_text("command.wpm.status.links_summary",
               "wpm: links created={} unchanged={} stale_removed={} failed={}",
               created, unchanged, stale_removed, failed));
  return failed == 0 ? 0 : 1;
}

/// Names in `usr/bin` that should point at this installation's `winuxcmd.exe`
/// but point somewhere else. That is the residue of an update which could not
/// replace one of them - the command then runs an older build forever, and
/// nothing else notices (unixwin/WinuxCmd#1206). Absent names are not stale:
/// the command set is created, never guaranteed complete. In the default
/// edition the full-only entry names are stale whenever their file exists:
/// the image no longer creates them at all (#1438).
auto stale_command_links(const fs::path& root) -> std::vector<std::string> {
  std::vector<std::string> stale;
  const fs::path canonical_source = canonical_winuxcmd_path(root);
  const fs::path legacy_source = root / "winuxcmd.exe";
  const fs::path source = fs::exists(canonical_source) ? canonical_source
                          : fs::exists(legacy_source)  ? legacy_source
                                                       : current_exe_path();
  std::error_code exists_ec;
  if (!fs::exists(source, exists_ec)) return stale;
  const fs::path current = current_exe_path();
  for (const auto& name : command_names()) {
    const fs::path target = canonical_bin_dir(root) / exe_suffix(name);
    std::error_code target_ec;
    if (!fs::exists(target, target_ec)) continue;
    if (same_file(source, target)) continue;
    if (same_path_name(current, target)) continue;  // the running image
    stale.emplace_back(name);
  }
  if constexpr (!winux_edition::ships_full_entries()) {
    const fs::path target_dir = canonical_bin_dir(root);
    for (const auto& name : winux_edition::kFullOnlyCommandNames) {
      std::error_code target_ec;
      if (fs::exists(target_dir / exe_suffix(name), target_ec))
        stale.emplace_back(std::string(name));
    }
  }
  return stale;
}

/// `wpm links verify`: report, by name, the commands that do not run the
/// installed image.
auto verify_links(const Options& opts) -> int {
  const auto stale = stale_command_links(opts.root);
  if (stale.empty()) {
    safePrintLn(wpm_text("command.wpm.status.links_verified",
                         "wpm: every command link points at the installed "
                         "winuxcmd.exe"));
    return 0;
  }
  safeErrorPrintLn(wpm_text("command.wpm.error.links_stale",
                            "wpm: {} command link(s) point at a different "
                            "winuxcmd.exe:",
                            stale.size()));
  for (const auto& name : stale)
    safeErrorPrintLn("  " + (canonical_bin_dir(opts.root) / exe_suffix(name)).string());
  safeErrorPrintLn(
      "wpm: 'wpm links rebuild --force' replaces them from the installed image");
  return 1;
}

auto remove_links(const fs::path& root, bool dry_run) -> int {
  fs::path canonical_source = canonical_winuxcmd_path(root);
  fs::path legacy_source = root / "winuxcmd.exe";
  fs::path source = fs::exists(canonical_source) ? canonical_source
                    : fs::exists(legacy_source)  ? legacy_source
                                                 : current_exe_path();
  fs::path current = current_exe_path();
  int removed = 0;
  int failed = 0;

  for (const auto& name : cleanup_link_names()) {
    fs::path target = canonical_bin_dir(root) / exe_suffix(name);
    if (same_path_name(current, target)) continue;
    std::error_code ec;
    if (!fs::exists(target, ec)) continue;
    if (!same_file(source, target)) continue;
    if (dry_run) {
      safePrintLn(
          wpm_text("command.wpm.status.remove", "remove {}", target.string()));
      ++removed;
      continue;
    }
    // Cluster links name the running image; POSIX unlink only (see
    // delete_file_name) — plain DeleteFileW fails with Access denied.
    if (delete_file_name(target)) {
      ++removed;
    } else {
      safeErrorPrintLn(
          wpm_text("command.wpm.error.remove", "wpm: failed to remove '{}': {}",
                   target.string(), win32_error_text(GetLastError())));
      ++failed;
    }
  }

  safePrintLn(wpm_text("command.wpm.status.links_removed",
                       "wpm: links removed={} failed={}", removed, failed));
  return failed == 0 ? 0 : 1;
}

auto allow_progress_bar_output() -> bool {
  auto terminal = get_terminal_info();
  return terminal.is_tty ||
         GetEnvironmentVariableA("WT_SESSION", nullptr, 0) > 0 ||
         GetEnvironmentVariableA("WINUXSH_WPM_PROGRESS", nullptr, 0) > 0;
}

auto human_size(unsigned long long bytes) -> std::string;

auto make_wpm_progress_bar(std::string_view label,
                           std::optional<unsigned long long> total_bytes)
    -> std::unique_ptr<ProgressBar> {
  std::string message(label);
  if (total_bytes && *total_bytes > 0) {
    message += " (" + human_size(*total_bytes) + ")";
  }

  auto progress = std::make_unique<ProgressBar>(100, message, 40);
  progress->set_style(PresetStyles::modern());
  progress->set_foreground_color(Color(56, 189, 248));
  return progress;
}

class UrlmonProgressCallback : public IBindStatusCallback {
 public:
  UrlmonProgressCallback(std::string label, bool allow_progress_bar)
      : label_(std::move(label)), allow_progress_bar_(allow_progress_bar) {}

  auto finish() -> void {
    if (progress_) {
      progress_->finish();
      progress_.reset();
    }
  }

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid,
                                           void** object) override {
    if (!object) return E_POINTER;
    if (riid == IID_IUnknown || riid == IID_IBindStatusCallback) {
      *object = static_cast<IBindStatusCallback*>(this);
      return S_OK;
    }
    *object = nullptr;
    return E_NOINTERFACE;
  }

  ULONG STDMETHODCALLTYPE AddRef() override { return 1; }

  ULONG STDMETHODCALLTYPE Release() override { return 1; }

  HRESULT STDMETHODCALLTYPE OnStartBinding(DWORD, IBinding*) override {
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE GetPriority(LONG*) override { return E_NOTIMPL; }

  HRESULT STDMETHODCALLTYPE OnLowResource(DWORD) override { return S_OK; }

  HRESULT STDMETHODCALLTYPE OnProgress(ULONG progress, ULONG progress_max,
                                       ULONG, LPCWSTR) override {
    if (label_.empty()) return S_OK;

    if (allow_progress_bar_ && progress_max > 0) {
      if (!progress_) {
        progress_ = make_wpm_progress_bar(label_, progress_max);
      }
      int percent = static_cast<int>(
          std::min<ULONG>(100, (progress * 100) / progress_max));
      if (percent != last_percent_) {
        progress_->update(percent);
        last_percent_ = percent;
      }
    } else if (!allow_progress_bar_ && !announced_) {
      safePrintLn(label_);
      announced_ = true;
    }
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE OnStopBinding(HRESULT, LPCWSTR) override {
    finish();
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE GetBindInfo(DWORD* bind_flags,
                                        BINDINFO* bind_info) override {
    if (bind_flags) *bind_flags = 0;
    if (bind_info) {
      auto size = bind_info->cbSize;
      std::memset(bind_info, 0, sizeof(BINDINFO));
      bind_info->cbSize = size ? size : sizeof(BINDINFO);
    }
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE OnDataAvailable(DWORD, DWORD, FORMATETC*,
                                            STGMEDIUM*) override {
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE OnObjectAvailable(REFIID, IUnknown*) override {
    return S_OK;
  }

 private:
  std::string label_;
  bool allow_progress_bar_;
  bool announced_ = false;
  int last_percent_ = -1;
  std::unique_ptr<ProgressBar> progress_;
};

auto http_get_urlmon(std::wstring_view url,
                     std::string_view progress_label = {}) -> HttpResult {
  HttpResult result;

  std::array<wchar_t, MAX_PATH> temp_dir{};
  DWORD temp_len =
      GetTempPathW(static_cast<DWORD>(temp_dir.size()), temp_dir.data());
  if (temp_len == 0 || temp_len >= temp_dir.size()) {
    result.error = "URLMon fallback failed to get temp path";
    return result;
  }

  std::array<wchar_t, MAX_PATH> temp_file{};
  if (GetTempFileNameW(temp_dir.data(), L"wpm", 0, temp_file.data()) == 0) {
    result.error = "URLMon fallback failed to create temp file";
    return result;
  }

  UrlmonProgressCallback progress(std::string(progress_label),
                                  allow_progress_bar_output());
  auto* callback = progress_label.empty()
                       ? nullptr
                       : static_cast<IBindStatusCallback*>(&progress);
  HRESULT hr = URLDownloadToFileW(nullptr, std::wstring(url).c_str(),
                                  temp_file.data(), 0, callback);
  progress.finish();
  if (FAILED(hr)) {
    DeleteFileW(temp_file.data());
    result.error =
        std::format("URLMon fallback failed: 0x{:08x}",
                    static_cast<unsigned int>(static_cast<ULONG>(hr)));
    return result;
  }

  std::ifstream in{fs::path(temp_file.data()), std::ios::binary};
  if (!in.is_open()) {
    DeleteFileW(temp_file.data());
    result.error = "URLMon fallback failed to read temp file";
    return result;
  }

  std::string payload{std::istreambuf_iterator<char>(in),
                      std::istreambuf_iterator<char>()};
  result.data.resize(payload.size());
  std::memcpy(result.data.data(), payload.data(), payload.size());
  result.ok = true;
  result.status = 200;
  DeleteFileW(temp_file.data());
  return result;
}

auto with_urlmon_fallback(HttpResult result, std::wstring_view url,
                          std::string_view progress_label = {}) -> HttpResult {
  if (!progress_label.empty() && !result.error.empty()) {
    // The primary transport's progress bar already rendered to 100%; say why
    // a second bar is starting instead of looking like a duplicate download.
    safePrintLn(wpm_text("command.wpm.status.retry_fallback_transport",
                         "wpm: download failed ({}); retrying via fallback "
                         "transport",
                         result.error));
  }
  auto fallback = http_get_urlmon(url, progress_label);
  if (fallback.ok) return fallback;
  if (result.error.empty()) return fallback;
  if (!fallback.error.empty()) result.error += "; " + fallback.error;
  return result;
}

auto human_size(unsigned long long bytes) -> std::string {
  constexpr std::array<std::string_view, 5> units = {"B", "KiB", "MiB", "GiB",
                                                     "TiB"};
  double value = static_cast<double>(bytes);
  size_t unit = 0;
  while (value >= 1024.0 && unit + 1 < units.size()) {
    value /= 1024.0;
    ++unit;
  }
  if (unit == 0) return std::to_string(bytes) + " B";
  return std::format("{:.1f} {}", value, units[unit]);
}

struct CleanupStats {
  unsigned long long bytes = 0;
  size_t files = 0;
  std::error_code ec;
};

auto directory_stats(const fs::path& root) -> CleanupStats {
  CleanupStats stats;
  std::error_code ec;
  if (!fs::exists(root, ec)) return stats;
  for (const auto& entry : fs::recursive_directory_iterator(root, ec)) {
    if (ec) break;
    if (!entry.is_regular_file(ec)) continue;
    stats.bytes += entry.file_size(ec);
    if (!ec) ++stats.files;
  }
  return stats;
}

auto collect_cleanup_files(const fs::path& root)
    -> std::vector<std::pair<fs::path, unsigned long long>> {
  std::vector<std::pair<fs::path, unsigned long long>> files;
  std::error_code ec;
  fs::recursive_directory_iterator it{root, ec};
  fs::recursive_directory_iterator end;
  while (!ec && it != end) {
    std::error_code file_ec;
    if (it->is_regular_file(file_ec) && !file_ec) {
      files.emplace_back(it->path(), it->file_size(file_ec));
    }
    it.increment(ec);
  }
  return files;
}

auto print_cleanup_progress(std::string_view key, std::string_view kind,
                            size_t done, size_t total, unsigned long long bytes)
    -> void {
  const int percent = total == 0 ? 100 : static_cast<int>(done * 100 / total);
  safePrint(std::string("\r") +
            wpm_text(key, "wpm: removing {}... {}% ({}/{} files, {})", kind,
                     percent, done, total, human_size(bytes)));
}

/// The name a replaced file is parked under until the install commits;
/// leftovers of an interrupted run are swept by `wpm clean`.
constexpr std::string_view kReplacedMarker = ".wpm-old-";

/// Parked names a previous install had to leave behind (their holder has
/// usually exited by now).
auto sweep_replaced_leftovers(const fs::path& root, bool dry_run, bool verbose)
    -> std::pair<size_t, uintmax_t> {
  size_t files = 0;
  uintmax_t bytes = 0;
  for (const char* sub : {"opt", "usr/bin", "bin"}) {
    const fs::path base = root / sub;
    std::error_code exists_ec;
    if (!fs::exists(base, exists_ec)) continue;
    std::error_code walk_ec;
    for (const auto& entry : fs::recursive_directory_iterator(
             base, fs::directory_options::skip_permission_denied, walk_ec)) {
      if (walk_ec) break;
      std::error_code type_ec;
      if (!entry.is_regular_file(type_ec)) continue;
      if (entry.path().filename().string().find(kReplacedMarker) ==
          std::string::npos)
        continue;
      std::error_code size_ec;
      const uintmax_t size = fs::file_size(entry.path(), size_ec);
      if (dry_run) {
        if (verbose) safePrintLn("wpm: would remove " + entry.path().string());
        ++files;
        if (!size_ec) bytes += size;
        continue;
      }
      std::error_code remove_ec;
      fs::remove(entry.path(), remove_ec);
      if (remove_ec) {
        if (verbose)
          safeErrorPrintLn("wpm: could not remove " + entry.path().string() +
                           ": " + remove_ec.message());
        continue;
      }
      ++files;
      if (!size_ec) bytes += size;
    }
  }
  return {files, bytes};
}

auto remove_tree(const fs::path& target, std::string_view kind, bool verbose,
                 bool show_progress = true,
                 std::string_view progress_key =
                     "command.wpm.status.clean_progress") -> CleanupStats {
  CleanupStats removed;
  const auto files = collect_cleanup_files(target);
  const size_t total = files.size();
  size_t done = 0;
  bool progress_shown = false;
  for (const auto& [path, size] : files) {
    if (verbose) {
      safePrintLn(wpm_text("command.wpm.status.clean_file", "wpm: - {}",
                           path.string()));
    }
    std::error_code ec;
    fs::remove(path, ec);
    if (!ec) {
      removed.bytes += size;
      ++removed.files;
    }
    ++done;
    if (!verbose && show_progress && (done % 16 == 0 || done == total)) {
      print_cleanup_progress(progress_key, kind, done, total, removed.bytes);
      progress_shown = true;
    }
  }
  std::error_code ec;
  fs::remove_all(target, ec);
  if (ec) removed.ec = ec;
  if (progress_shown) {
    safePrint(std::string("\r") + std::string(72, ' ') + "\r");
  }
  return removed;
}

auto clean_state_directory(const fs::path& root, std::string_view kind,
                           bool dry_run, bool verbose) -> int {
  const fs::path target = state_dir(root) / std::string(kind);
  const auto stats = directory_stats(target);
  std::error_code ec;
  if (!fs::exists(target, ec)) {
    safePrintLn(wpm_text("command.wpm.status.clean_empty",
                         "wpm: {} is already clean", target.string()));
    return 0;
  }
  if (dry_run) {
    safePrintLn(wpm_text("command.wpm.status.clean_dry_run",
                         "wpm: would remove {} ({} in {} files)",
                         target.string(), human_size(stats.bytes),
                         stats.files));
    return 0;
  }
  const auto started = std::chrono::steady_clock::now();
  const auto removed = remove_tree(target, kind, verbose);
  const std::chrono::duration<double> elapsed =
      std::chrono::steady_clock::now() - started;
  if (removed.ec) {
    safeErrorPrintLn(wpm_text("command.wpm.error.clean",
                              "wpm: failed to clean '{}': {}", target.string(),
                              removed.ec.message()));
    return 1;
  }
  safePrintLn(wpm_text("command.wpm.status.clean_summary",
                       "wpm: removed {} ({} in {} files) in {:.1f}s",
                       target.string(), human_size(removed.bytes),
                       removed.files, elapsed.count()));
  return 0;
}

/// Remove the parked names installs had to leave behind (their holder has
/// usually exited by the time anyone runs this).
auto clean_replaced_leftovers(const Options& opts) -> int {
  const auto [files, bytes] =
      sweep_replaced_leftovers(opts.root, opts.dry_run, opts.verbose);
  if (files == 0) return 0;
  if (opts.dry_run) {
    safePrintLn(wpm_text("command.wpm.status.clean_leftovers_dry_run",
                         "wpm: would remove {} parked file(s) ({})", files,
                         human_size(bytes)));
    return 0;
  }
  safePrintLn(wpm_text("command.wpm.status.clean_leftovers",
                       "wpm: removed {} parked file(s) ({})", files,
                       human_size(bytes)));
  return 0;
}

auto clean_state(const Options& opts, std::string_view selection) -> int {
  std::string kind(selection);
  if (kind.empty() || kind == "all") {
    int result =
        clean_state_directory(opts.root, "cache", opts.dry_run, opts.verbose);
    if (result != 0) return result;
    result = clean_state_directory(opts.root, "staging", opts.dry_run,
                                   opts.verbose);
    if (result != 0) return result;
    // Rollback copies are the third thing that grows without bound, and
    // `clean all` is what a user types when reclaiming space.
    result =
        clean_state_directory(opts.root, "backup", opts.dry_run, opts.verbose);
    if (result != 0) return result;
    return clean_replaced_leftovers(opts);
  }
  if (kind == "cache")
    return clean_state_directory(opts.root, kind, opts.dry_run, opts.verbose);
  if (kind == "staging") {
    int result =
        clean_state_directory(opts.root, kind, opts.dry_run, opts.verbose);
    if (result != 0) return result;
    return clean_replaced_leftovers(opts);
  }
  if (kind == "backup")
    return clean_state_directory(opts.root, kind, opts.dry_run, opts.verbose);
  safeErrorPrintLn(
      winux::i18n::translate("command.wpm.error.usage.clean",
                             "wpm: usage: wpm clean [cache|staging|backup|all]"));
  return 1;
}

auto env_var_present(const char* name) -> bool {
  return GetEnvironmentVariableA(name, nullptr, 0) > 0;
}

auto env_var_value(const char* name) -> std::optional<std::string> {
  DWORD size = GetEnvironmentVariableA(name, nullptr, 0);
  if (size == 0) return std::nullopt;
  std::string value(size, '\0');
  DWORD written = GetEnvironmentVariableA(name, value.data(), size);
  if (written == 0 || written >= size) return std::nullopt;
  value.resize(written);
  return value;
}

auto trim_ascii(std::string value) -> std::string;

/// Dual-layer install scopes (unixwin/WinuxCmd#2018, consuming
/// unixwin/niubash#1144). A per-machine installation has two roots:
///
///   machine layer: the install root itself ({commonpf}\Niubash\winuxcmd),
///                  writable only from an elevated shell, readable by all;
///   user layer:    %LOCALAPPDATA%\Niubash\root, writable by the current
///                  user, and shadowing the machine layer command by
///                  command because the host puts it first on PATH.
///
/// A per-user installation has no machine layer at all: its single root is
/// the install root, installs keep landing in the install directory
/// exactly as before, and `--scope machine` is an error.
///
/// Which mode an installation is in is decided by exactly one source of
/// truth, shared with niubash (design-1144-final.md §2.1): the Inno Setup
/// registration. Inno records each mode's install directory in that
/// mode's uninstall key ("Inno Setup: App Path" under
/// `Software\Microsoft\Windows\CurrentVersion\Uninstall\<AppId>_is1`,
/// HKLM for all-users, HKCU for per-user), and classifying the install
/// root (the parent of the winuxcmd root) against those two registrations
/// is the whole test. There is no marker file, no Program Files path
/// heuristic and no environment override, so wpm and niubash can never
/// disagree. A tree neither registration names (Portable, Scoop, MSIX, a
/// dev build) is single-root and has no machine scope.
struct ScopeLayers {
  fs::path primary;
  fs::path user;
  std::optional<fs::path> machine;
  /// True when the installation is dual-layer but the user root cannot
  /// be resolved because LOCALAPPDATA is unset or blank. The machine
  /// classification stands in that case: user-scope writes are refused
  /// instead of silently landing in the shared root.
  bool user_unavailable = false;
  auto dual() const -> bool { return machine.has_value(); }
};

auto env_path_value(const char* name) -> std::optional<fs::path> {
  auto value = env_var_value(name);
  if (!value || trim_ascii(*value).empty()) return std::nullopt;
  return fs::path(trim_ascii(*value));
}

/// The installer's Inno Setup AppId, braces included. Must equal the
/// AppId define in niubash's installer/niubash.iss and the INNO_APP_ID
/// constant in niubash-runtime's install_scope module.
constexpr std::string_view kInnoAppId =
    "{7D8B7341-8F4D-4C56-91F0-4AD220D41DB1}";

/// The uninstall-key value in which Inno Setup records the install
/// directory of a registration.
constexpr std::string_view kInnoAppPathValue = "Inno Setup: App Path";

auto inno_uninstall_subkey() -> std::wstring {
  return L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\" +
         utf8_to_wstring(std::string(kInnoAppId)) + L"_is1";
}

/// The install directory one Inno registration names, or nothing when
/// that registration does not exist (or carries no usable string).
auto read_inno_app_path(HKEY hive) -> std::optional<fs::path> {
  const std::wstring subkey = inno_uninstall_subkey();
  const std::wstring value_name =
      utf8_to_wstring(std::string(kInnoAppPathValue));
  HKEY key = nullptr;
  // KEY_WOW64_64KEY: the installer runs in 64-bit install mode, so its
  // all-users registration lives in the 64-bit registry view whatever
  // this process's own bitness (the flag is ignored for the shared HKCU
  // tree).
  if (RegOpenKeyExW(hive, subkey.c_str(), 0,
                    KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                    &key) != ERROR_SUCCESS)
    return std::nullopt;
  DWORD kind = 0;
  DWORD size = 0;
  std::optional<fs::path> result;
  if (RegQueryValueExW(key, value_name.c_str(), nullptr, &kind, nullptr,
                       &size) == ERROR_SUCCESS &&
      (kind == REG_SZ || kind == REG_EXPAND_SZ) && size > 0) {
    // One spare unit so a value stored without its terminating NUL still
    // decodes cleanly.
    std::wstring buffer(size / sizeof(wchar_t) + 1, L'\0');
    DWORD len = static_cast<DWORD>(buffer.size() * sizeof(wchar_t));
    if (RegQueryValueExW(key, value_name.c_str(), nullptr, &kind,
                         reinterpret_cast<LPBYTE>(buffer.data()),
                         &len) == ERROR_SUCCESS) {
      buffer.resize(len / sizeof(wchar_t));
      std::wstring text = buffer.c_str();  // stops at the stored NUL
      while (!text.empty() && (text.back() == L' ' || text.back() == L'\t'))
        text.pop_back();
      if (!text.empty()) result = fs::path(text);
    }
  }
  RegCloseKey(key);
  return result;
}

/// The install directories the two installer registrations name, when
/// present.
struct InnoRegistrations {
  std::optional<fs::path> all_users;
  std::optional<fs::path> current_user;

  static auto read() -> InnoRegistrations {
    return {read_inno_app_path(HKEY_LOCAL_MACHINE),
            read_inno_app_path(HKEY_CURRENT_USER)};
  }
};

/// Which installer registration owns an installation tree.
enum class InstallScope { AllUsers, CurrentUser, Unregistered };

/// Whether two spellings name the same install directory, with Windows
/// path semantics (niubash's `same_install_dir` rule): the spelling
/// compare first (case, separator style, trailing separators and the
/// `\\?\` prefix are normalised by normalized_path_key), then a canonical
/// compare so 8.3 short names and junctions still match.
auto same_install_dir(const fs::path& a, const fs::path& b) -> bool {
  if (same_path_name(a, b)) return true;
  std::error_code ec_a;
  std::error_code ec_b;
  const fs::path ca = fs::canonical(a, ec_a);
  const fs::path cb = fs::canonical(b, ec_b);
  return !ec_a && !ec_b && same_path_name(ca, cb);
}

/// Classify the install tree at `root` against `registrations`. The
/// all-users registration is checked first: should both ever name the
/// same directory, that tree is administrator-owned and only an elevated,
/// all-users run can replace it.
auto classify_install_scope(const fs::path& root,
                            const InnoRegistrations& registrations)
    -> InstallScope {
  if (registrations.all_users &&
      same_install_dir(*registrations.all_users, root))
    return InstallScope::AllUsers;
  if (registrations.current_user &&
      same_install_dir(*registrations.current_user, root))
    return InstallScope::CurrentUser;
  return InstallScope::Unregistered;
}

/// The scope of the installation tree at `root`, read from this machine's
/// installer registrations.
auto install_scope_of(const fs::path& root) -> InstallScope {
  return classify_install_scope(root, InnoRegistrations::read());
}

auto scope_layers(const fs::path& primary_in) -> ScopeLayers {
  // Normalise the root first (absolute, no trailing separator): a root
  // spelled with a trailing backslash must classify exactly like the
  // same path without it when its parent is compared against the Inno
  // registration below.
  std::error_code ec;
  fs::path primary = fs::absolute(primary_in, ec);
  if (ec) primary = primary_in;
  primary = primary.lexically_normal();
  // lexically_normal keeps a trailing separator (an empty final
  // element), and parent_path() of such a path drops only that empty
  // element — the root itself, not its parent. Strip trailing
  // separators explicitly so the parent computed below is the install
  // root for every spelling of the same directory.
  while (primary.filename().empty() && primary.has_parent_path() &&
         primary.parent_path() != primary)
    primary = primary.parent_path();
  ScopeLayers layers;
  layers.primary = primary;
  layers.user = primary;
  // The registrations name the niubash install root {app}; the winuxcmd
  // root wpm works on is its winuxcmd child. Only an AllUsers
  // registration for that parent makes this root the machine layer of a
  // dual-layer installation, with the fixed per-user layer beside it.
  const fs::path install_root = primary.parent_path();
  if (!install_root.empty() &&
      install_scope_of(install_root) == InstallScope::AllUsers) {
    layers.machine = primary;
    if (auto local = env_path_value("LOCALAPPDATA")) {
      layers.user = *local / "Niubash" / "root";
    } else {
      // No resolvable user root: keep the machine classification and
      // refuse user-scope writes rather than collapsing both layers
      // onto the shared root (which also dropped the machine lock and
      // the explicit-scope checks that depend on dual()).
      layers.user_unavailable = true;
    }
  }
  if (layers.machine && !layers.user_unavailable &&
      same_path_name(*layers.machine, layers.user))
    layers.machine.reset();
  return layers;
}

auto print_user_root_unavailable_error() -> void {
  safeErrorPrintLn(wpm_text(
      "command.wpm.error.user_root_unavailable",
      "wpm: cannot resolve the user scope root (LOCALAPPDATA is not "
      "set); use --scope machine in an elevated shell, or set "
      "LOCALAPPDATA"));
}

/// Probe that a layer root is writable *before* any package state changes:
/// a machine-scope write by a non-elevated shell must fail with the
/// actionable message and no half-written root, never mid-install.
auto scope_root_writable(const fs::path& root) -> bool {
  std::error_code ec;
  fs::create_directories(root / ".wpm", ec);
  if (ec) return false;
  const fs::path probe =
      root / ".wpm" /
      ("scope-probe-" + std::to_string(GetCurrentProcessId()) + ".tmp");
  {
    std::ofstream out(probe, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) return false;
    out << "wpm scope probe\n";
    out.flush();
    if (!out) {
      out.close();
      fs::remove(probe, ec);
      return false;
    }
  }
  fs::remove(probe, ec);
  return !ec;
}

auto print_no_machine_scope_error() -> void {
  safeErrorPrintLn(winux::i18n::translate(
      "command.wpm.error.no_machine_scope",
      "wpm: this installation has no machine scope; reinstall per-machine "
      "or use --scope user"));
}

auto print_scope_elevation_error() -> void {
  safeErrorPrintLn(winux::i18n::translate(
      "command.wpm.error.scope_requires_elevation",
      "wpm: this scope requires an elevated shell; or install to your "
      "user scope (default)"));
}

/// Resolve the machine layer for a mutating command: present and writable,
/// or the caller returns 1 after the printed, actionable error. wpm never
/// self-elevates (no UAC prompt, no gsudo spawn).
auto require_writable_machine_layer(const ScopeLayers& layers)
    -> std::optional<fs::path> {
  if (!layers.machine) {
    print_no_machine_scope_error();
    return std::nullopt;
  }
  if (!scope_root_writable(*layers.machine)) {
    print_scope_elevation_error();
    return std::nullopt;
  }
  return layers.machine;
}

/// The machine-scope write lock (design-1144-final.md §6.4): an
/// exclusive OS byte-range lock on the file `<machine>\.wpm\lock`,
/// serialising concurrent elevated writers. The lock is never stolen: a
/// contender waits a bounded time and then fails, and user-layer
/// operations never touch it.
///
/// The lock state lives in the open handle, not in the file's
/// existence: the file itself is a permanent, harmless rendezvous. A
/// holder that exits or is killed releases the lock through the OS, so
/// an interrupted writer can never strand later machine operations
/// behind a stale file, and nobody deletes a file another process may
/// be about to lock (which would let two writers hold "the" lock on
/// two different files).
struct MachineWriteLock {
  fs::path path;
  HANDLE handle = INVALID_HANDLE_VALUE;
  bool held = false;

  MachineWriteLock() = default;
  MachineWriteLock(const MachineWriteLock&) = delete;
  auto operator=(const MachineWriteLock&) -> MachineWriteLock& = delete;
  MachineWriteLock(MachineWriteLock&& other) noexcept
      : path(std::move(other.path)), handle(other.handle), held(other.held) {
    other.handle = INVALID_HANDLE_VALUE;
    other.held = false;
  }
  auto operator=(MachineWriteLock&& other) noexcept -> MachineWriteLock& {
    if (this != &other) {
      release();
      path = std::move(other.path);
      handle = other.handle;
      held = other.held;
      other.handle = INVALID_HANDLE_VALUE;
      other.held = false;
    }
    return *this;
  }
  ~MachineWriteLock() { release(); }

  auto release() -> void {
    if (handle != INVALID_HANDLE_VALUE) {
      if (held) {
        OVERLAPPED ov{};
        UnlockFileEx(handle, 0, MAXDWORD, MAXDWORD, &ov);
      }
      CloseHandle(handle);
      handle = INVALID_HANDLE_VALUE;
    }
    held = false;
  }
};

auto machine_lock_path(const fs::path& machine_root) -> fs::path {
  return state_dir(machine_root) / "lock";
}

/// Take the machine-scope write lock, waiting at most `wait` for a
/// current holder to finish. Prints the actionable error and returns
/// nothing on timeout, unless `quiet` (opportunistic attempts that have
/// their own skip reporting).
auto acquire_machine_write_lock(const fs::path& machine_root,
                                std::chrono::milliseconds wait,
                                bool quiet = false)
    -> std::optional<MachineWriteLock> {
  const fs::path path = machine_lock_path(machine_root);
  std::error_code ec;
  fs::create_directories(path.parent_path(), ec);
  HANDLE handle = CreateFileW(
      path.wstring().c_str(), GENERIC_READ | GENERIC_WRITE,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
      OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (handle == INVALID_HANDLE_VALUE) {
    if (!quiet)
      safeErrorPrintLn(wpm_text(
          "command.wpm.error.machine_lock_timeout",
          "wpm: timed out waiting for the machine scope lock ({}); "
          "another machine-scope operation may still be running, retry "
          "later",
          path.string()));
    return std::nullopt;
  }
  const auto deadline = std::chrono::steady_clock::now() + wait;
  for (;;) {
    OVERLAPPED ov{};
    if (LockFileEx(handle, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                   0, MAXDWORD, MAXDWORD, &ov)) {
      const std::string note = "wpm machine scope lock, pid " +
                               std::to_string(GetCurrentProcessId()) + "\n";
      DWORD written = 0;
      SetFilePointer(handle, 0, nullptr, FILE_BEGIN);
      WriteFile(handle, note.data(), static_cast<DWORD>(note.size()),
                &written, nullptr);
      SetEndOfFile(handle);
      MachineWriteLock lock;
      lock.path = path;
      lock.handle = handle;
      lock.held = true;
      return std::move(lock);
    }
    if (std::chrono::steady_clock::now() >= deadline) break;
    Sleep(100);
  }
  CloseHandle(handle);
  if (!quiet)
    safeErrorPrintLn(wpm_text(
        "command.wpm.error.machine_lock_timeout",
        "wpm: timed out waiting for the machine scope lock ({}); another "
        "machine-scope operation may still be running, retry later",
        path.string()));
  return std::nullopt;
}


auto trim_ascii(std::string value) -> std::string {
  auto is_space = [](unsigned char c) { return std::isspace(c) != 0; };
  while (!value.empty() &&
         is_space(static_cast<unsigned char>(value.front()))) {
    value.erase(value.begin());
  }
  while (!value.empty() && is_space(static_cast<unsigned char>(value.back()))) {
    value.pop_back();
  }
  if (value.size() >= 2 && ((value.front() == '"' && value.back() == '"') ||
                            (value.front() == '\'' && value.back() == '\''))) {
    value = value.substr(1, value.size() - 2);
  }
  return value;
}

auto normalize_proxy_server(std::string value) -> std::optional<std::wstring> {
  value = trim_ascii(std::move(value));
  if (value.empty()) return std::nullopt;

  auto lower = lower_ascii(value);
  if (lower.find("http=") != std::string::npos ||
      lower.find("https=") != std::string::npos) {
    return utf8_to_wstring(value);
  }

  auto scheme = lower.find("://");
  if (scheme != std::string::npos) {
    auto scheme_name = lower.substr(0, scheme);
    if (scheme_name != "http" && scheme_name != "https") return std::nullopt;
    value.erase(0, scheme + 3);
  }

  if (auto at = value.find('@'); at != std::string::npos) {
    value.erase(0, at + 1);
  }
  if (auto slash = value.find_first_of("/?#"); slash != std::string::npos) {
    value.resize(slash);
  }

  value = trim_ascii(std::move(value));
  if (value.empty()) return std::nullopt;
  return utf8_to_wstring(value);
}

auto proxy_from_environment(bool https) -> std::optional<std::wstring> {
  std::array<std::string_view, 8> names =
      https
          ? std::array<std::string_view, 8>{"WPM_HTTPS_PROXY", "WPM_HTTP_PROXY",
                                            "HTTPS_PROXY",     "https_proxy",
                                            "ALL_PROXY",       "all_proxy",
                                            "HTTP_PROXY",      "http_proxy"}
          : std::array<std::string_view, 8>{"WPM_HTTP_PROXY", "WPM_HTTPS_PROXY",
                                            "HTTP_PROXY",     "http_proxy",
                                            "ALL_PROXY",      "all_proxy",
                                            "HTTPS_PROXY",    "https_proxy"};
  for (auto name : names) {
    std::string key(name);
    if (auto value = env_var_value(key.c_str())) {
      if (auto proxy = normalize_proxy_server(*value)) return proxy;
    }
  }
  return std::nullopt;
}

auto user_forced_proxy(const Options& opts) -> std::optional<std::wstring> {
  if (opts.proxy.empty()) return std::nullopt;
  return normalize_proxy_server(opts.proxy);
}

// Builds a WinHTTP proxy bypass list from WPM_NO_PROXY/NO_PROXY/no_proxy.
// Entries match by host suffix; a bare hostname also matches its subdomains.
// A single "*" bypasses every host, which callers treat as "never proxy".
auto proxy_bypass_from_environment() -> std::optional<std::wstring> {
  std::optional<std::string> raw;
  for (const char* name :
       {"WPM_NO_PROXY", "wpm_no_proxy", "NO_PROXY", "no_proxy"}) {
    if (auto value = env_var_value(name); value && !value->empty()) {
      raw = std::move(*value);
      break;
    }
  }
  if (!raw) return std::nullopt;

  std::wstring bypass;
  size_t start = 0;
  while (start <= raw->size()) {
    size_t end = raw->find(',', start);
    if (end == std::string::npos) end = raw->size();
    std::string entry = trim_ascii(raw->substr(start, end - start));
    start = end + 1;

    if (entry.empty()) continue;
    if (entry == "*") return std::wstring(L"*");
    if (lower_ascii(entry) == "<local>") {
      if (!bypass.empty()) bypass += L';';
      bypass += L"<local>";
      continue;
    }
    if (lower_ascii(entry).starts_with("http://") ||
        lower_ascii(entry).starts_with("https://")) {
      entry.erase(0, entry.find("://") + 3);
    }
    if (auto at = entry.find('/'); at != std::string::npos) {
      entry.resize(at);
    }
    entry = trim_ascii(std::move(entry));
    if (entry.empty()) continue;

    if (!bypass.empty()) bypass += L';';
    std::wstring wide = utf8_to_wstring(entry);
    bypass += wide;
    if (!entry.starts_with('.')) {
      bypass += L';';
      bypass += L'.';
      bypass += wide;
    }
  }
  if (bypass.empty()) return std::nullopt;
  return bypass;
}

void free_proxy_info(WINHTTP_PROXY_INFO& info) {
  if (info.lpszProxy) GlobalFree(info.lpszProxy);
  if (info.lpszProxyBypass) GlobalFree(info.lpszProxyBypass);
  info.lpszProxy = nullptr;
  info.lpszProxyBypass = nullptr;
}

void free_ie_proxy_config(WINHTTP_CURRENT_USER_IE_PROXY_CONFIG& config) {
  if (config.lpszAutoConfigUrl) GlobalFree(config.lpszAutoConfigUrl);
  if (config.lpszProxy) GlobalFree(config.lpszProxy);
  if (config.lpszProxyBypass) GlobalFree(config.lpszProxyBypass);
  config.lpszAutoConfigUrl = nullptr;
  config.lpszProxy = nullptr;
  config.lpszProxyBypass = nullptr;
}

auto set_request_proxy(HINTERNET request, const std::wstring& proxy,
                       LPCWSTR bypass = WINHTTP_NO_PROXY_BYPASS) -> bool {
  WINHTTP_PROXY_INFO info{};
  info.dwAccessType = WINHTTP_ACCESS_TYPE_NAMED_PROXY;
  info.lpszProxy = const_cast<LPWSTR>(proxy.c_str());
  info.lpszProxyBypass = const_cast<LPWSTR>(bypass);
  return WinHttpSetOption(request, WINHTTP_OPTION_PROXY, &info, sizeof(info)) !=
         0;
}

auto apply_user_proxy(HINTERNET session, HINTERNET request,
                      std::wstring_view url, bool https) -> void {
  if (auto proxy = proxy_from_environment(https)) {
    set_request_proxy(request, *proxy);
    return;
  }

  WINHTTP_CURRENT_USER_IE_PROXY_CONFIG ie_config{};
  if (!WinHttpGetIEProxyConfigForCurrentUser(&ie_config)) return;

  if (ie_config.lpszProxy && *ie_config.lpszProxy) {
    std::wstring proxy(ie_config.lpszProxy);
    LPCWSTR bypass = ie_config.lpszProxyBypass ? ie_config.lpszProxyBypass
                                               : WINHTTP_NO_PROXY_BYPASS;
    set_request_proxy(request, proxy, bypass);
    free_ie_proxy_config(ie_config);
    return;
  }

  if (ie_config.fAutoDetect || ie_config.lpszAutoConfigUrl) {
    WINHTTP_AUTOPROXY_OPTIONS options{};
    if (ie_config.lpszAutoConfigUrl && *ie_config.lpszAutoConfigUrl) {
      options.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL;
      options.lpszAutoConfigUrl = ie_config.lpszAutoConfigUrl;
    } else {
      options.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT;
      options.dwAutoDetectFlags =
          WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
    }
    options.fAutoLogonIfChallenged = TRUE;

    WINHTTP_PROXY_INFO auto_proxy{};
    std::wstring url_copy(url);
    if (WinHttpGetProxyForUrl(session, url_copy.c_str(), &options,
                              &auto_proxy)) {
      WinHttpSetOption(request, WINHTTP_OPTION_PROXY, &auto_proxy,
                       sizeof(auto_proxy));
    }
    free_proxy_info(auto_proxy);
  }

  free_ie_proxy_config(ie_config);
}

auto loopback_proxy_candidates() -> std::vector<std::wstring> {
  return {L"127.0.0.1:7897", L"127.0.0.1:7890", L"127.0.0.1:7891",
          L"127.0.0.1:7892", L"127.0.0.1:7893", L"127.0.0.1:10808",
          L"127.0.0.1:10809"};
}

// Loopback proxy probing is opt-in (issue #1177): any unprivileged local
// process can listen on the well-known Clash/V2Ray ports above and serve
// both the index and artifacts, self-consistently passing the index's own
// sha256 checks. Enable only via config `allow_loopback_fallback: true` —
// users with a real proxy should pass --proxy or set the proxy environment
// variables instead, both of which are explicit and trusted.
auto loopback_fallback_allowed(const fs::path& root) -> bool {
  auto config = load_config(root);
  return config.value("allow_loopback_fallback", false);
}

auto response_header(HINTERNET request, DWORD query)
    -> std::optional<std::wstring> {
  DWORD size = 0;
  SetLastError(ERROR_SUCCESS);
  WinHttpQueryHeaders(request, query, WINHTTP_HEADER_NAME_BY_INDEX,
                      WINHTTP_NO_OUTPUT_BUFFER, &size, WINHTTP_NO_HEADER_INDEX);
  if (GetLastError() != ERROR_INSUFFICIENT_BUFFER || size == 0) {
    return std::nullopt;
  }

  std::wstring value(size / sizeof(wchar_t), L'\0');
  if (!WinHttpQueryHeaders(request, query, WINHTTP_HEADER_NAME_BY_INDEX,
                           value.data(), &size, WINHTTP_NO_HEADER_INDEX)) {
    return std::nullopt;
  }
  value.resize(size / sizeof(wchar_t));
  while (!value.empty() && value.back() == L'\0') value.pop_back();
  return value;
}

auto redirect_url(std::wstring_view location, bool https,
                  std::wstring_view host, INTERNET_PORT port) -> std::string {
  auto location_utf8 = wstring_to_utf8(location);
  if (starts_with_ci(location_utf8, "http://") ||
      starts_with_ci(location_utf8, "https://")) {
    return location_utf8;
  }

  std::wstring absolute = https ? L"https:" : L"http:";
  if (location.starts_with(L"//")) {
    absolute += std::wstring(location);
  } else {
    absolute += L"//";
    absolute += host;
    bool default_port = (https && port == INTERNET_DEFAULT_HTTPS_PORT) ||
                        (!https && port == INTERNET_DEFAULT_HTTP_PORT);
    if (!default_port) absolute += L":" + std::to_wstring(port);
    if (!location.empty() && location.front() != L'/') absolute += L"/";
    absolute += std::wstring(location);
  }
  return wstring_to_utf8(absolute);
}

// Every caller states allow_loopback_proxy_fallback explicitly: the loopback
// proxy probe is opt-in (issue #1177) and a silent default-on here is how the
// hazard of #1177 existed in the first place.
auto http_get(std::string_view url, std::string_view progress_label,
              int redirects_remaining, std::optional<std::wstring> forced_proxy,
              bool allow_loopback_proxy_fallback) -> HttpResult {
  HttpResult result;

  if (starts_with_ci(url, "file://")) {
    std::string raw(url.substr(7));
    if (raw.size() >= 3 && raw[0] == '/' && raw[2] == ':')
      raw.erase(raw.begin());
    std::ifstream in{fs::path(raw), std::ios::binary};
    if (!in.is_open()) {
      result.error = "failed to open local file source";
      return result;
    }
    std::string payload{std::istreambuf_iterator<char>(in),
                        std::istreambuf_iterator<char>()};
    result.data.resize(payload.size());
    std::memcpy(result.data.data(), payload.data(), payload.size());
    result.ok = true;
    result.status = 200;
    return result;
  }

  std::wstring wurl = utf8_to_wstring(std::string(url));
  URL_COMPONENTS parts{};
  parts.dwStructSize = sizeof(parts);
  parts.dwSchemeLength = static_cast<DWORD>(-1);
  parts.dwHostNameLength = static_cast<DWORD>(-1);
  parts.dwUrlPathLength = static_cast<DWORD>(-1);
  parts.dwExtraInfoLength = static_cast<DWORD>(-1);
  if (!WinHttpCrackUrl(wurl.c_str(), 0, 0, &parts)) {
    result.error = "failed to parse URL";
    return result;
  }

  std::wstring host(parts.lpszHostName, parts.dwHostNameLength);
  std::wstring path_part;
  if (parts.lpszUrlPath) {
    path_part.assign(parts.lpszUrlPath, parts.dwUrlPathLength);
  }
  if (parts.lpszExtraInfo) {
    path_part.append(parts.lpszExtraInfo, parts.dwExtraInfoLength);
  }
  if (path_part.empty()) path_part = L"/";

  bool https = parts.nScheme == INTERNET_SCHEME_HTTPS;
  auto finish_failed = [&](HttpResult failed) -> HttpResult {
    if (!forced_proxy) {
      failed = with_urlmon_fallback(std::move(failed), wurl, progress_label);
    }
    if (failed.ok || forced_proxy || !allow_loopback_proxy_fallback) {
      return failed;
    }

    auto original_error = failed.error;
    for (const auto& proxy : loopback_proxy_candidates()) {
      auto proxied =
          http_get(url, progress_label, redirects_remaining, proxy, false);
      if (proxied.ok) return proxied;
      if (!proxied.error.empty()) {
        failed.error = original_error + "; loopback proxy " +
                       wstring_to_utf8(proxy) + " failed: " + proxied.error;
      }
    }
    return failed;
  };

  HINTERNET session =
      WinHttpOpen(L"WinuxCmd-WPM/0.2", WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                  WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
  if (!session) {
    result.error = "failed to open WinHTTP session";
    return finish_failed(std::move(result));
  }

  HINTERNET connect = WinHttpConnect(session, host.c_str(), parts.nPort, 0);
  if (!connect) {
    result.error = "failed to connect";
    WinHttpCloseHandle(session);
    return finish_failed(std::move(result));
  }

  DWORD flags = https ? WINHTTP_FLAG_SECURE : 0;
  HINTERNET request = WinHttpOpenRequest(connect, L"GET", path_part.c_str(),
                                         nullptr, WINHTTP_NO_REFERER,
                                         WINHTTP_DEFAULT_ACCEPT_TYPES, flags);
  if (!request) {
    result.error = "failed to create request";
    WinHttpCloseHandle(connect);
    WinHttpCloseHandle(session);
    return finish_failed(std::move(result));
  }

  if (forced_proxy) {
    auto bypass = proxy_bypass_from_environment();
    if (!(bypass && *bypass == L"*")) {
      set_request_proxy(request, *forced_proxy,
                        bypass ? bypass->c_str() : WINHTTP_NO_PROXY_BYPASS);
    }
  } else {
    apply_user_proxy(session, request, wurl, https);
  }

  DWORD timeout_ms = 12000;
  WinHttpSetOption(request, WINHTTP_OPTION_CONNECT_TIMEOUT, &timeout_ms,
                   sizeof(timeout_ms));
  WinHttpSetOption(request, WINHTTP_OPTION_RECEIVE_TIMEOUT, &timeout_ms,
                   sizeof(timeout_ms));
  WinHttpSetOption(request, WINHTTP_OPTION_SEND_TIMEOUT, &timeout_ms,
                   sizeof(timeout_ms));
  DWORD redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
  WinHttpSetOption(request, WINHTTP_OPTION_REDIRECT_POLICY, &redirect_policy,
                   sizeof(redirect_policy));

  if (!WinHttpSendRequest(request, WINHTTP_NO_ADDITIONAL_HEADERS, 0,
                          WINHTTP_NO_REQUEST_DATA, 0, 0, 0) ||
      !WinHttpReceiveResponse(request, nullptr)) {
    result.error = "request failed: " + win32_error_text(GetLastError());
    WinHttpCloseHandle(request);
    WinHttpCloseHandle(connect);
    WinHttpCloseHandle(session);
    return finish_failed(std::move(result));
  }

  DWORD status = 0;
  DWORD status_size = sizeof(status);
  WinHttpQueryHeaders(request,
                      WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                      WINHTTP_HEADER_NAME_BY_INDEX, &status, &status_size,
                      WINHTTP_NO_HEADER_INDEX);
  result.status = status;
  if (status >= 300 && status < 400 && redirects_remaining > 0) {
    auto location = response_header(request, WINHTTP_QUERY_LOCATION);
    WinHttpCloseHandle(request);
    WinHttpCloseHandle(connect);
    WinHttpCloseHandle(session);
    if (location && !location->empty()) {
      return http_get(redirect_url(*location, https, host, parts.nPort),
                      progress_label, redirects_remaining - 1, forced_proxy,
                      allow_loopback_proxy_fallback);
    }
    result.error = "HTTP redirect without Location header";
    return result;
  }
  if (status < 200 || status >= 300) {
    result.error = "HTTP status " + std::to_string(status);
    WinHttpCloseHandle(request);
    WinHttpCloseHandle(connect);
    WinHttpCloseHandle(session);
    return finish_failed(std::move(result));
  }

  std::optional<unsigned long long> expected_bytes;
  std::array<wchar_t, 64> content_length{};
  DWORD content_length_size =
      static_cast<DWORD>(content_length.size() * sizeof(wchar_t));
  if (WinHttpQueryHeaders(request, WINHTTP_QUERY_CONTENT_LENGTH,
                          WINHTTP_HEADER_NAME_BY_INDEX, content_length.data(),
                          &content_length_size, WINHTTP_NO_HEADER_INDEX)) {
    wchar_t* end = nullptr;
    auto value = std::wcstoull(content_length.data(), &end, 10);
    if (end != content_length.data()) expected_bytes = value;
  }

  auto terminal = get_terminal_info();
  bool allow_progress_bar = terminal.is_tty || env_var_present("WT_SESSION") ||
                            env_var_present("WINUXSH_WPM_PROGRESS");
  bool show_progress = !progress_label.empty() && allow_progress_bar &&
                       expected_bytes && *expected_bytes > 0;
  std::unique_ptr<ProgressBar> progress;
  int last_percent = -1;
  if (show_progress) {
    progress = make_wpm_progress_bar(progress_label, *expected_bytes);
    progress->update(0);
    last_percent = 0;
  } else if (!progress_label.empty()) {
    std::string message(progress_label);
    if (expected_bytes && *expected_bytes > 0) {
      message += " (" + human_size(*expected_bytes) + ")";
    }
    safePrintLn(message);
  }

  for (;;) {
    DWORD available = 0;
    if (!WinHttpQueryDataAvailable(request, &available)) break;
    if (available == 0) break;
    size_t old_size = result.data.size();
    result.data.resize(old_size + available);
    DWORD read = 0;
    if (!WinHttpReadData(request, result.data.data() + old_size, available,
                         &read)) {
      result.error = "read failed: " + win32_error_text(GetLastError());
      result.data.clear();
      break;
    }
    result.data.resize(old_size + read);
    if (progress && expected_bytes) {
      auto percent = static_cast<int>(std::min<unsigned long long>(
          100, (static_cast<unsigned long long>(result.data.size()) * 100) /
                   *expected_bytes));
      if (percent != last_percent) {
        progress->update(percent);
        last_percent = percent;
      }
    }
  }

  if (progress) {
    if (result.error.empty()) {
      progress->finish();
    } else {
      safePrintLn("");
    }
  }

  if (result.error.empty() && expected_bytes &&
      result.data.size() != *expected_bytes) {
    result.error = "incomplete download: expected " +
                   std::to_string(*expected_bytes) + " bytes, got " +
                   std::to_string(result.data.size());
    result.data.clear();
  }

  result.ok = result.error.empty();
  WinHttpCloseHandle(request);
  WinHttpCloseHandle(connect);
  WinHttpCloseHandle(session);
  if (!result.ok) {
    return finish_failed(std::move(result));
  }
  return result;
}

// Lightweight reachability check for index sources. Issues a GET but closes
// after response headers, costing one round trip. Only consulted when the
// source preference is "auto"; the result merely reorders the candidate
// list, so a wrong answer can never skip a working source.
auto probe_url(std::string_view url, DWORD timeout_ms,
               std::optional<std::wstring> forced_proxy) -> bool {
  if (starts_with_ci(url, "file://")) return true;

  std::wstring wurl = utf8_to_wstring(std::string(url));
  URL_COMPONENTS parts{};
  parts.dwStructSize = sizeof(parts);
  parts.dwSchemeLength = static_cast<DWORD>(-1);
  parts.dwHostNameLength = static_cast<DWORD>(-1);
  parts.dwUrlPathLength = static_cast<DWORD>(-1);
  parts.dwExtraInfoLength = static_cast<DWORD>(-1);
  if (!WinHttpCrackUrl(wurl.c_str(), 0, 0, &parts)) return false;
  std::wstring host(parts.lpszHostName, parts.dwHostNameLength);
  std::wstring path_part;
  if (parts.lpszUrlPath) {
    path_part.assign(parts.lpszUrlPath, parts.dwUrlPathLength);
  }
  if (parts.lpszExtraInfo) {
    path_part.append(parts.lpszExtraInfo, parts.dwExtraInfoLength);
  }
  if (path_part.empty()) path_part = L"/";
  bool https = parts.nScheme == INTERNET_SCHEME_HTTPS;

  HINTERNET session =
      WinHttpOpen(L"WinuxCmd-WPM/0.2", WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                  WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
  if (!session) return false;

  bool ok = false;
  HINTERNET connect = WinHttpConnect(session, host.c_str(), parts.nPort, 0);
  if (connect) {
    DWORD flags = https ? WINHTTP_FLAG_SECURE : 0;
    HINTERNET request = WinHttpOpenRequest(connect, L"GET", path_part.c_str(),
                                           nullptr, WINHTTP_NO_REFERER,
                                           WINHTTP_DEFAULT_ACCEPT_TYPES, flags);
    if (request) {
      if (forced_proxy) {
        auto bypass = proxy_bypass_from_environment();
        if (!(bypass && *bypass == L"*")) {
          set_request_proxy(request, *forced_proxy,
                            bypass ? bypass->c_str() : WINHTTP_NO_PROXY_BYPASS);
        }
      } else {
        apply_user_proxy(session, request, wurl, https);
      }
      WinHttpSetOption(request, WINHTTP_OPTION_RESOLVE_TIMEOUT, &timeout_ms,
                       sizeof(timeout_ms));
      WinHttpSetOption(request, WINHTTP_OPTION_CONNECT_TIMEOUT, &timeout_ms,
                       sizeof(timeout_ms));
      WinHttpSetOption(request, WINHTTP_OPTION_SEND_TIMEOUT, &timeout_ms,
                       sizeof(timeout_ms));
      WinHttpSetOption(request, WINHTTP_OPTION_RECEIVE_TIMEOUT, &timeout_ms,
                       sizeof(timeout_ms));
      DWORD redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
      WinHttpSetOption(request, WINHTTP_OPTION_REDIRECT_POLICY,
                       &redirect_policy, sizeof(redirect_policy));
      if (WinHttpSendRequest(request, WINHTTP_NO_ADDITIONAL_HEADERS, 0,
                             WINHTTP_NO_REQUEST_DATA, 0, 0, 0) &&
          WinHttpReceiveResponse(request, nullptr)) {
        DWORD status = 0;
        DWORD status_size = sizeof(status);
        WinHttpQueryHeaders(
            request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            WINHTTP_HEADER_NAME_BY_INDEX, &status, &status_size,
            WINHTTP_NO_HEADER_INDEX);
        ok = status >= 200 && status < 400;
      }
      WinHttpCloseHandle(request);
    }
    WinHttpCloseHandle(connect);
  }
  WinHttpCloseHandle(session);
  return ok;
}

auto sha256_file(const fs::path& file) -> std::optional<std::string> {
  std::ifstream in(file, std::ios::binary);
  if (!in.is_open()) return std::nullopt;

  BCRYPT_ALG_HANDLE alg = nullptr;
  BCRYPT_HASH_HANDLE hash = nullptr;
  DWORD object_size = 0;
  DWORD data_size = 0;
  DWORD hash_size = 0;

  if (BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, nullptr, 0) !=
      0) {
    return std::nullopt;
  }
  BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH,
                    reinterpret_cast<PUCHAR>(&object_size), sizeof(object_size),
                    &data_size, 0);
  BCryptGetProperty(alg, BCRYPT_HASH_LENGTH,
                    reinterpret_cast<PUCHAR>(&hash_size), sizeof(hash_size),
                    &data_size, 0);

  std::vector<UCHAR> object(object_size);
  std::vector<UCHAR> digest(hash_size);
  if (BCryptCreateHash(alg, &hash, object.data(), object_size, nullptr, 0, 0) !=
      0) {
    BCryptCloseAlgorithmProvider(alg, 0);
    return std::nullopt;
  }

  std::array<char, 8192> buffer{};
  while (in.good()) {
    in.read(buffer.data(), static_cast<std::streamsize>(buffer.size()));
    auto got = in.gcount();
    if (got > 0) {
      BCryptHashData(hash, reinterpret_cast<PUCHAR>(buffer.data()),
                     static_cast<ULONG>(got), 0);
    }
  }
  BCryptFinishHash(hash, digest.data(), hash_size, 0);
  BCryptDestroyHash(hash);
  BCryptCloseAlgorithmProvider(alg, 0);

  static constexpr char hex[] = "0123456789abcdef";
  std::string out;
  out.reserve(digest.size() * 2);
  for (auto byte : digest) {
    out.push_back(hex[(byte >> 4) & 0x0f]);
    out.push_back(hex[byte & 0x0f]);
  }
  return out;
}

auto verify_sha256(const fs::path& file, std::string expected) -> bool {
  if (expected.empty()) {
    safeErrorPrintLn("wpm: refusing remote artifact without sha256");
    return false;
  }
  expected = lower_ascii(expected);
  auto actual = sha256_file(file);
  if (!actual) {
    safeErrorPrintLn("wpm: failed to calculate sha256 for " + file.string());
    return false;
  }
  if (*actual != expected) {
    safeErrorPrintLn("wpm: sha256 mismatch for " + file.string());
    safeErrorPrintLn("wpm: expected " + expected);
    safeErrorPrintLn("wpm: actual   " + *actual);
    return false;
  }
  return true;
}

auto cached_artifact_is_valid(const fs::path& file, std::string expected)
    -> bool {
  if (expected.empty()) return false;
  std::error_code ec;
  if (!fs::is_regular_file(file, ec)) return false;
  expected = lower_ascii(expected);
  auto actual = sha256_file(file);
  return actual && *actual == expected;
}

auto supported_artifact_type(std::string_view type) -> bool {
  return type == "exe" || type == "zip" || type == "tar.gz" || type == "tgz" ||
         type == "tar.xz";
}

auto archive_artifact_type(std::string_view type) -> bool {
  return type == "zip" || type == "tar.gz" || type == "tgz" || type == "tar.xz";
}

auto artifact_cache_extension(std::string_view type) -> std::string {
  if (type == "tgz") return "tar.gz";
  return std::string(type);
}

// Keep cache file names portable across filesystems; index metadata
// (versions, names) may in principle contain separators or spaces.
auto sanitize_cache_key_component(std::string_view value) -> std::string {
  std::string out;
  out.reserve(value.size());
  for (const char c : value) {
    const bool safe = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                      (c >= '0' && c <= '9') || c == '.' || c == '-' ||
                      c == '_';
    out.push_back(safe ? c : '_');
  }
  return out;
}

// Cache entries are keyed by package, version, and a short artifact hash so a
// stale entry can never satisfy a newer index revision (issue #1154).
auto artifact_cache_filename(std::string_view package, std::string_view version,
                             std::string_view sha256, std::string_view type)
    -> std::string {
  std::string name = sanitize_cache_key_component(package);
  std::string safe_version = sanitize_cache_key_component(version);
  if (!safe_version.empty()) name += "-" + safe_version;
  std::string sha8 = lower_ascii(std::string(sha256)).substr(0, 8);
  if (sha8.size() == 8) name += "-" + sha8;
  return name + "." + artifact_cache_extension(type);
}

auto artifact_size_bytes(const nlohmann::json& artifact)
    -> std::optional<unsigned long long> {
  for (const auto* key : {"size", "size_bytes"}) {
    if (!artifact.contains(key)) continue;
    const auto& value = artifact[key];
    if (value.is_number_unsigned()) {
      return value.get<unsigned long long>();
    }
    if (value.is_number_integer()) {
      auto signed_value = value.get<long long>();
      if (signed_value >= 0)
        return static_cast<unsigned long long>(signed_value);
    }
    if (value.is_string()) {
      try {
        return std::stoull(value.get<std::string>());
      } catch (...) {
      }
    }
  }
  return std::nullopt;
}

auto run_process(const std::wstring& command, const fs::path& cwd = {}) -> int {
  std::wstring mutable_cmd = command;
  STARTUPINFOW si{};
  si.cb = sizeof(si);
  PROCESS_INFORMATION pi{};
  BOOL ok = CreateProcessW(
      nullptr, mutable_cmd.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW,
      nullptr, cwd.empty() ? nullptr : cwd.wstring().c_str(), &si, &pi);
  if (!ok) return static_cast<int>(GetLastError());
  WaitForSingleObject(pi.hProcess, INFINITE);
  DWORD exit_code = 1;
  GetExitCodeProcess(pi.hProcess, &exit_code);
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);
  return static_cast<int>(exit_code);
}

auto quote(const fs::path& p) -> std::wstring {
  std::wstring s = p.wstring();
  std::wstring out = L"\"";
  for (wchar_t ch : s) {
    if (ch == L'"') out.push_back(L'\\');
    out.push_back(ch);
  }
  out.push_back(L'"');
  return out;
}

// Extractor resolution (#2207). Extraction used to invoke a bare `tar.exe`,
// which CreateProcessW resolves through System32 before PATH — and the
// tar.exe that ships with Windows 10 is a bsdtar whose libarchive was built
// without liblzma, so every .tar.xz package was uninstallable there no
// matter what the user put on PATH. The index already carries a capable
// extractor: the `bsdtar` package (libarchive with liblzma), and its
// artifact is a single-file `exe`, so installing it never needs extraction
// itself and the bootstrap cannot chicken-and-egg. Resolution order:
//   1. the wpm-managed tar (the bsdtar package installed in this root),
//   2. for .tar.xz, bootstrap the bsdtar package first, then (1),
//   3. the system `tar.exe` (the historical behavior),
//   4. if (3) fails, bootstrap bsdtar and retry once with (1).
auto install_package(const Options& opts, std::string_view package_name,
                     nlohmann::json* json_result) -> int;
auto package_has_receipt(const fs::path& root, std::string_view package)
    -> bool;

/// The tar.exe the bsdtar package placed in this root, when wpm installed it.
auto managed_tar_path(const fs::path& root) -> std::optional<fs::path> {
  if (!package_has_receipt(root, "bsdtar")) return std::nullopt;
  const auto tar = canonical_bin_dir(root) / "tar.exe";
  std::error_code ec;
  if (!fs::is_regular_file(tar, ec)) return std::nullopt;
  return tar;
}

bool g_extractor_bootstrap_active = false;

/// Install the bsdtar package through the normal install path so its tar
/// becomes the managed extractor. Returns true when a managed tar is
/// available afterwards. Never runs during a dry run (extraction is part of
/// a dry run's rehearsal, but installing a real package is not), never for
/// the bsdtar package itself, and never recursively — the guard also covers
/// a future bsdtar artifact that is itself an archive.
auto ensure_managed_tar(const Options& opts, bool json,
                        std::string_view package_name) -> bool {
  if (managed_tar_path(opts.root)) return true;
  if (opts.dry_run || g_extractor_bootstrap_active ||
      package_name == "bsdtar") {
    return false;
  }
  const auto index = load_index(opts.root);
  if (!find_package(index, "bsdtar")) return false;
  auto progress = [json](std::string_view line) {
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  progress(wpm_text(
      "command.wpm.status.installing_extractor",
      "wpm: installing 'bsdtar' (a tar able to unpack this archive)"));
  g_extractor_bootstrap_active = true;
  nlohmann::json scratch;
  const int rc = install_package(opts, "bsdtar", json ? &scratch : nullptr);
  g_extractor_bootstrap_active = false;
  return rc == 0 && managed_tar_path(opts.root).has_value();
}

auto extract_archive(const Options& opts, const fs::path& archive,
                     const fs::path& dest, std::string_view type,
                     std::string_view package_name, bool json) -> bool {
  std::error_code ec;
  fs::create_directories(dest, ec);
  // --json keeps stdout pure JSON; progress goes to stderr (#1156).
  auto progress = [json](std::string_view line) {
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  progress(wpm_text("command.wpm.status.extracting", "wpm: extracting {}",
                    archive.filename().string()));
  auto attempt = [&archive, &dest](const std::optional<fs::path>& tar) -> int {
    const std::wstring command =
        (tar ? quote(*tar) : std::wstring(L"tar.exe")) + L" -xf " +
        quote(archive) + L" -C " + quote(dest);
    return run_process(command);
  };
  auto fail_managed = [&type](int code) -> bool {
    safeErrorPrintLn(wpm_text("command.wpm.error.extract_failed_managed",
                              "wpm: {} extraction failed; wpm's bsdtar "
                              "returned {}",
                              type, code));
    return false;
  };
  // .tar.xz is the format the Windows 10 system tar cannot read: secure a
  // managed tar up front instead of burning a doomed system attempt.
  auto managed = managed_tar_path(opts.root);
  if (!managed && type == "tar.xz" &&
      ensure_managed_tar(opts, json, package_name)) {
    managed = managed_tar_path(opts.root);
  }
  if (managed) {
    const int code = attempt(managed);
    if (code == 0) return true;
    return fail_managed(code);
  }
  const int code = attempt(std::nullopt);
  if (code == 0) return true;
  // The system tar could not read this archive. If a managed tar can be
  // bootstrapped, clear the partial extraction and retry once with it.
  if (ensure_managed_tar(opts, json, package_name)) {
    managed = managed_tar_path(opts.root);
    fs::remove_all(dest, ec);
    fs::create_directories(dest, ec);
    const int retry = attempt(managed);
    if (retry == 0) return true;
    return fail_managed(retry);
  }
  safeErrorPrintLn(wpm_text("command.wpm.error.extract_failed",
                            "wpm: {} extraction failed; Windows tar.exe "
                            "returned {}",
                            type, code));
  return false;
}

auto trim_trailing_separators(std::string value) -> std::string {
  while (!value.empty() && (value.back() == '/' || value.back() == '\\')) {
    value.pop_back();
  }
  return value;
}

auto mapping_is_directory(const nlohmann::json& mapping) -> bool {
  std::string kind = lower_ascii(mapping.value("kind", ""));
  if (kind == "dir" || kind == "directory") return true;
  std::string from = mapping.value("from", "");
  if (!from.empty() && (from.back() == '/' || from.back() == '\\')) return true;
  if (mapping.contains("to") && mapping["to"].is_string()) {
    std::string to = mapping["to"].get<std::string>();
    if (!to.empty() && (to.back() == '/' || to.back() == '\\')) return true;
  }
  return false;
}

auto mapping_default_to(const std::string& from, bool directory)
    -> std::string {
  std::string clean = directory ? trim_trailing_separators(from) : from;
  return fs::path(clean).filename().string();
}

// Resolves the install destination for one files-mapping entry, honoring the
// artifact layout: shim payloads land under opt\<pkg>\, flat ones in usr\bin.
auto artifact_destination_for_mapping(const fs::path& root,
                                      const nlohmann::json& artifact,
                                      std::string_view package,
                                      const nlohmann::json& mapping)
    -> std::optional<fs::path> {
  std::string from = mapping.value("from", "");
  bool directory = mapping_is_directory(mapping);
  std::string to = mapping.contains("to") && mapping["to"].is_string()
                       ? mapping["to"].get<std::string>()
                       : mapping_default_to(from, directory);
  if (from.empty() || to.empty()) return std::nullopt;
  if (artifact_layout(artifact) == "shim") {
    return package_payload_dir(root, package) / fs::path(to).lexically_normal();
  }
  return root / normalized_package_target(to, directory);
}

auto find_file_recursive(const fs::path& root, std::string_view filename)
    -> std::optional<fs::path> {
  std::error_code ec;
  if (!fs::exists(root, ec)) return std::nullopt;
  for (const auto& entry : fs::recursive_directory_iterator(root, ec)) {
    if (ec) break;
    if (!entry.is_regular_file(ec)) continue;
    if (lower_ascii(entry.path().filename().string()) ==
        lower_ascii(std::string(filename))) {
      return entry.path();
    }
  }
  return std::nullopt;
}

auto find_directory_recursive(const fs::path& root, std::string_view dirname)
    -> std::optional<fs::path> {
  std::error_code ec;
  if (!fs::exists(root, ec)) return std::nullopt;
  for (const auto& entry : fs::recursive_directory_iterator(root, ec)) {
    if (ec) break;
    if (!entry.is_directory(ec)) continue;
    if (lower_ascii(entry.path().filename().string()) ==
        lower_ascii(std::string(dirname))) {
      return entry.path();
    }
  }
  return std::nullopt;
}

auto find_single_regular_file(const fs::path& root) -> std::optional<fs::path> {
  std::error_code ec;
  std::optional<fs::path> only;
  if (!fs::exists(root, ec)) return std::nullopt;
  for (const auto& entry : fs::recursive_directory_iterator(root, ec)) {
    if (ec) break;
    if (!entry.is_regular_file(ec)) continue;
    if (only) return std::nullopt;
    only = entry.path();
  }
  return only;
}

auto find_artifact_path(const fs::path& root, std::string_view from,
                        bool directory, bool allow_single_file_fallback)
    -> std::optional<fs::path> {
  std::string clean = directory ? trim_trailing_separators(std::string(from))
                                : std::string(from);
  fs::path requested = fs::path(clean);
  std::error_code ec;
  auto direct = root / requested;
  if (directory) {
    if (fs::is_directory(direct, ec)) return direct;
    return find_directory_recursive(root, requested.filename().string());
  }
  if (fs::is_regular_file(direct, ec)) return direct;
  if (auto found = find_file_recursive(root, requested.filename().string()))
    return found;
  if (allow_single_file_fallback) return find_single_regular_file(root);
  return std::nullopt;
}

auto materialize_file(const fs::path& source, const fs::path& target,
                      bool force, std::error_code& ec) -> bool {
  ec.clear();
  if (force) fs::remove(target, ec);
  if (ec) return false;
  if (!force && fs::exists(target, ec)) return false;
  if (CreateHardLinkW(target.wstring().c_str(), source.wstring().c_str(),
                      nullptr))
    return true;
  const DWORD link_error = GetLastError();
  ec = std::error_code(static_cast<int>(link_error), std::system_category());
  fs::copy_file(source, target, fs::copy_options::overwrite_existing, ec);
  return !ec;
}

auto copy_directory_contents(const fs::path& src, const fs::path& dest,
                             bool force) -> bool {
  std::error_code ec;
  if (fs::exists(dest, ec) && !fs::is_directory(dest, ec)) {
    safeErrorPrintLn("wpm: destination exists and is not a directory: " +
                     dest.string());
    return false;
  }
  fs::create_directories(dest, ec);
  if (ec) {
    safeErrorPrintLn("wpm: failed to create directory '" + dest.string() +
                     "': " + ec.message());
    return false;
  }

  for (const auto& entry : fs::recursive_directory_iterator(src, ec)) {
    if (ec) {
      safeErrorPrintLn("wpm: failed to read directory '" + src.string() +
                       "': " + ec.message());
      return false;
    }
    auto relative = fs::relative(entry.path(), src, ec);
    if (ec) {
      safeErrorPrintLn("wpm: failed to map directory entry '" +
                       entry.path().string() + "': " + ec.message());
      return false;
    }
    auto target = dest / relative;
    if (entry.is_directory(ec)) {
      fs::create_directories(target, ec);
      if (ec) {
        safeErrorPrintLn("wpm: failed to create directory '" + target.string() +
                         "': " + ec.message());
        return false;
      }
      continue;
    }
    if (!entry.is_regular_file(ec)) continue;
    fs::create_directories(target.parent_path(), ec);
    if (force) {
      std::error_code exists_ec;
      if (fs::exists(target, exists_ec) && !delete_file_name(target)) {
        safeErrorPrintLn("wpm: failed to replace '" + target.string() + "'");
        return false;
      }
      // POSIX unlink rather than an in-place overwrite: a payload file can be
      // held by a process from the previous version (git's fsmonitor daemon
      // holds libexec/git-core/git.exe while any monitored repository keeps it
      // alive), and an overwrite then fails with a sharing violation and
      // aborts the upgrade half-applied. Unlinking the name leaves the holder
      // on the old inode and lets the new bytes land.
    }
    fs::copy_file(entry.path(), target, fs::copy_options::overwrite_existing,
                  ec);
    if (ec) {
      safeErrorPrintLn("wpm: failed to copy '" + entry.path().string() +
                       "' to '" + target.string() + "': " + ec.message());
      return false;
    }
  }
  return true;
}

auto artifact_for_current_arch(const nlohmann::json& pkg)
    -> std::optional<nlohmann::json> {
  if (!pkg.contains("artifacts") || !pkg["artifacts"].is_object())
    return std::nullopt;
  std::string key = detect_arch_key();
  if (pkg["artifacts"].contains(key)) return pkg["artifacts"][key];
  return std::nullopt;
}

auto artifact_urls(const nlohmann::json& artifact) -> std::vector<std::string> {
  std::vector<std::string> urls;
  if (!artifact.contains("urls")) return urls;
  if (artifact["urls"].is_array()) {
    for (const auto& item : artifact["urls"]) {
      if (item.is_string()) urls.push_back(item.get<std::string>());
      if (item.is_object() && item.contains("url"))
        urls.push_back(item["url"].get<std::string>());
    }
  }
  return urls;
}

auto join_json_string_array(const nlohmann::json& object, std::string_view key)
    -> std::string {
  if (!object.contains(std::string(key)) ||
      !object[std::string(key)].is_array()) {
    return "";
  }

  std::vector<std::string> values;
  for (const auto& item : object[std::string(key)]) {
    if (item.is_string()) values.push_back(item.get<std::string>());
  }

  std::string out;
  for (const auto& value : values) {
    if (!out.empty()) out += ", ";
    out += value;
  }
  return out;
}

auto artifact_install_state(const nlohmann::json& pkg) -> std::string {
  auto artifact = artifact_for_current_arch(pkg);
  if (!artifact) return "metadata-only (no current-arch artifact)";
  if (!supported_artifact_type(artifact->value("type", "exe")))
    return "metadata-only (unsupported artifact type)";
  if (artifact_urls(*artifact).empty())
    return "metadata-only (no download URLs)";
  if (artifact->value("sha256", "").empty())
    return "metadata-only (missing sha256)";
  if (!artifact->contains("files") || !(*artifact)["files"].is_array() ||
      (*artifact)["files"].empty())
    return "metadata-only (missing files mapping)";
  return "ready";
}

auto package_state_label(const nlohmann::json& pkg) -> std::string {
  if (!package_alias_target(pkg).empty()) return "alias";
  return artifact_install_state(pkg) == "ready" ? "ready" : "index-only";
}

auto contains_ci(std::string_view text, std::string_view needle) -> bool {
  if (needle.empty()) return true;
  return lower_ascii(std::string(text))
             .find(lower_ascii(std::string(needle))) != std::string::npos;
}

auto package_matches_query(const nlohmann::json& pkg, std::string_view query)
    -> bool {
  if (query.empty()) return true;
  if (contains_ci(pkg.value("name", ""), query)) return true;
  if (contains_ci(pkg.value("description", ""), query)) return true;
  if (contains_ci(pkg.value("category", ""), query)) return true;
  if (contains_ci(pkg.value("license", ""), query)) return true;
  return contains_ci(join_json_string_array(pkg, "commands"), query);
}

auto package_matches_category(const nlohmann::json& pkg,
                              std::string_view category) -> bool {
  if (category.empty()) return true;
  return lower_ascii(pkg.value("category", "")) ==
         lower_ascii(std::string(category));
}

auto download_artifact(const fs::path& root, const std::string& package,
                       std::string_view version, const nlohmann::json& artifact,
                       bool verbose,
                       const std::optional<std::wstring>& forced_proxy,
                       bool json) -> std::optional<fs::path> {
  // --json keeps stdout pure JSON; progress goes to stderr (#1156).
  auto progress = [json](std::string_view line) {
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  auto urls = artifact_urls(artifact);
  if (urls.empty()) {
    safeErrorPrintLn(wpm_text("command.wpm.error.no_urls",
                              "wpm: package '{}' has no URLs in the local "
                              "index",
                              package));
    safeErrorPrintLn(wpm_text("command.wpm.error.run_index_update_hint",
                              "wpm: run 'wpm index update' or choose another "
                              "source"));
    return std::nullopt;
  }

  std::string type = artifact.value("type", "exe");
  std::string expected_sha = artifact.value("sha256", "");
  fs::path out = cache_dir(root) /
                 artifact_cache_filename(package, version, expected_sha, type);
  // The cache hit is accepted only when the cached file still hashes to the
  // index artifact sha256; anything else (corruption, stale entry) falls
  // through to a fresh download below.
  if (cached_artifact_is_valid(out, expected_sha)) {
    if (verbose)
      progress(wpm_text("command.wpm.status.using_cache",
                        "wpm: using cached {}", out.string()));
    return out;
  }
  if (fs::exists(out)) {
    std::error_code ec;
    fs::remove(out, ec);
  }
  for (const auto& url : urls) {
    if (verbose) progress("wpm: downloading " + url);
    // An empty label disables the progress bar entirely: --json output must
    // stay machine-readable even when WT_SESSION would allow bar output.
    std::string progress_label;
    if (!json) {
      progress_label = wpm_text("command.wpm.status.downloading",
                                "wpm: downloading {}", package);
    }
    auto result = http_get(url, progress_label, 5, forced_proxy,
                           loopback_fallback_allowed(root));
    if (!result.ok) {
      safeErrorPrintLn(wpm_text("command.wpm.error.download_failed",
                                "wpm: download failed from {}: {}", url,
                                result.error));
      continue;
    }
    if (!write_bytes(out, result.data)) {
      safeErrorPrintLn(wpm_text("command.wpm.error.write_cache",
                                "wpm: failed to write cache file {}",
                                out.string()));
      continue;
    }
    if (!verify_sha256(out, expected_sha)) {
      std::error_code ec;
      fs::remove(out, ec);
      continue;
    }
    return out;
  }

  return std::nullopt;
}

/// When a file mapping's source also lives inside a directory mapping (the
/// flat layout maps `mingw64/` *and* `mingw64/bin/git.exe`), the authoritative
/// source is the materialized payload, not the extraction directory: linking
/// out of staging left the PATH entry as a second copy on disk and tied it to
/// a transient directory, while the manifest - and every documented upgrade -
/// talks about `opt/<pkg>/...` (unixwin/WinuxCmd#1188).
auto payload_source_for(const fs::path& extracted, const fs::path& root,
                        const nlohmann::json& artifact,
                        std::string_view package, const fs::path& source)
    -> std::optional<fs::path> {
  if (!artifact.contains("files") || !artifact["files"].is_array())
    return std::nullopt;
  const bool single_file_fallback = artifact.value("type", "exe") == "exe";
  for (const auto& mapping : artifact["files"]) {
    if (!mapping_is_directory(mapping)) continue;
    const std::string from = mapping.value("from", "");
    if (from.empty()) continue;
    auto directory_source =
        find_artifact_path(extracted, from, true, single_file_fallback);
    if (!directory_source) continue;
    std::error_code rel_ec;
    const fs::path relative = fs::relative(source, *directory_source, rel_ec);
    if (rel_ec || relative.empty() || relative.native().starts_with(L".."))
      continue;
    auto directory_dest =
        artifact_destination_for_mapping(root, artifact, package, mapping);
    if (!directory_dest) continue;
    std::error_code exists_ec;
    const fs::path candidate = *directory_dest / relative;
    if (fs::exists(candidate, exists_ec)) return candidate;
  }
  return std::nullopt;
}

/// The PATH entry directory the host puts in front of users (`\bin`, not
/// `\usr\bin`: that one carries hundreds of tools and must stay off PATH).
auto entry_dir(const fs::path& root) -> fs::path { return root / "bin"; }

/// Commands the shim/forwarder pair answers with a fixed argv prefix before
/// the payload sees its arguments (unixwin/niubash#467: ezwinports gawk is a
/// text-mode mingw build, and `-v BINMODE=3` is the only runtime lever it
/// honors for binary stdio). Their PATH-entry link must route through a
/// forwarder as well, or `bin\<cmd>` would reach the payload unadapted.
/// The adapter set itself is the single table in
/// src/shared/argv_adapters.h (this file used to keep a third hand-copied
/// spelling of the awk/gawk name check).
auto opt_forward_adapted(std::string_view command) -> bool {
  return argv_adapters::prefix_for(command.data(), command.size()) != nullptr;
}

/// Whether the payload binary keeps DLLs of its own in its directory. Such a
/// payload only runs in place: started through a hardlink in another
/// directory, the loader looks for those DLLs next to the link and the
/// process dies before main (0xC0000135, unixwin/WinuxCmd#1535).
auto payload_has_sibling_dlls(const fs::path& payload) -> bool {
  std::error_code ec;
  const fs::path dir = payload.parent_path();
  if (dir.empty()) return false;
  for (const auto& entry : fs::directory_iterator(dir, ec)) {
    if (ec) break;
    std::error_code type_ec;
    if (!entry.is_regular_file(type_ec)) continue;
    if (lower_ascii(entry.path().extension().string()) == ".dll") return true;
  }
  return false;
}

/// Where each command of a package resolves inside its payload, paired with
/// the entry link the host PATH needs: `<root>/bin/<cmd>` as a hardlink to the
/// real binary - never a launcher (a link is free, a forwarding process costs
/// ~20 ms per invocation). Two kinds of command cannot take the free link and
/// route through the forwarder instead: argv-adapted commands (the adapter
/// would be bypassed) and payloads with private DLLs beside them (the loader
/// would look for the DLLs in `bin\` and fail). Declaring the links here means
/// install, update and uninstall keep the PATH set in sync instead of leaving
/// stale binaries behind when the payload moves on (unixwin/niubash#376
/// rule 5).
auto package_entry_links(const fs::path& root, const nlohmann::json& pkg,
                         const nlohmann::json& artifact)
    -> std::vector<std::pair<fs::path, fs::path>> {
  std::vector<std::pair<fs::path, fs::path>> links;
  if (!pkg.contains("commands") || !pkg["commands"].is_array()) return links;
  const std::string package = pkg.value("name", "");
  if (package.empty()) return links;
  for (const auto& item : pkg["commands"]) {
    if (!item.is_string()) continue;
    const std::string command = item.get<std::string>();
    if (command.empty()) continue;
    fs::path payload;
    if (artifact_layout(artifact) == "shim") {
      // One resolver for every consumer of a command's payload: the naming
      // convention, per-file mappings, and directory-mapped trees
      // (unixwin/WinuxCmd#1537).
      payload = shim_payload_for(root, package, command, artifact);
      // unixwin/niubash#467: commands the forwarders answer with an argv
      // adapter (gawk's `-v BINMODE=3`) must route the PATH-entry link through
      // a forwarder as well - a link to the payload itself would bypass the
      // adapter and leak the payload's raw stdio behaviour. The same holds
      // for a payload with private DLLs beside it: a hardlink in `bin\` runs
      // the payload with `bin\` as its application directory, the DLLs stay
      // behind in the payload directory, and the process dies with
      // 0xC0000135 (unixwin/WinuxCmd#1535). Prefer the small forwarder; an
      // installation that predates it still forwards correctly through
      // winuxcmd.exe's opt-payload dispatch.
      if (opt_forward_adapted(command) || payload_has_sibling_dlls(payload)) {
        payload = package_shim_source(root);
        if (payload.empty()) payload = canonical_winuxcmd_path(root);
      }
    } else if (artifact.contains("files") && artifact["files"].is_array()) {
      // Flat layouts map the command binary itself; that mapping's destination
      // is the payload copy.
      for (const auto& mapping : artifact["files"]) {
        if (mapping_is_directory(mapping)) continue;
        auto dest =
            artifact_destination_for_mapping(root, artifact, package, mapping);
        if (!dest) continue;
        if (dest->filename() == exe_suffix(command)) {
          payload = *dest;
          break;
        }
      }
    }
    if (payload.empty()) continue;
    links.emplace_back(payload, entry_dir(root) / exe_suffix(command));
  }
  return links;
}

/// Materialize the package's entry links (idempotent: identical content is
/// left alone, a link that points at older bytes is rebuilt).
auto create_package_entry_links(const fs::path& root, const nlohmann::json& pkg,
                                const nlohmann::json& artifact, bool force,
                                bool dry_run, bool json) -> bool {
  auto progress = [json](std::string_view line) {
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  const fs::path current = current_exe_path();
  for (const auto& [payload, link] : package_entry_links(root, pkg, artifact)) {
    std::error_code ec;
    if (!fs::exists(payload, ec)) continue;
    if (same_path_name(current, link)) continue;  // never touch the running exe
    if (same_file(payload, link)) continue;       // already the right bytes
    if (dry_run) {
      if (json) {
        safeErrorPrintLn("wpm: dry-run: would link " + link.string());
      } else {
        progress("wpm: would link " + link.string());
      }
      continue;
    }
    if (materialize_file(payload, link, force, ec)) {
      progress("wpm: linked " + link.string());
      continue;
    }
    safeErrorPrintLn("wpm: failed to create the entry link '" + link.string() +
                     "': " + ec.message());
    return false;
  }
  return true;
}

/// The user-PATH ensure (unixwin/WinuxCmd#2013). `wpm install` drops entry
/// links into <root>/bin (see entry_dir), but nothing ever put that
/// directory on the user PATH: the niubash installer adds only the niu
/// root, and a zip/portable install runs no installer at all, so wpm's
/// commands stayed unreachable from a plain cmd/PowerShell. This block is
/// the single mechanism that closes the gap - given the root, it makes
/// entry_dir(root) a member of HKCU\Environment\Path (REG_EXPAND_SZ),
/// writing and broadcasting WM_SETTINGCHANGE only when the value actually
/// changes. Call sites: `install` and `expose` completion (direct user
/// moments; on by default, --no-path suppresses) and the `links rebuild`
/// dispatch (opt-in via --path only - see dispatch for the consent gate).
enum class UserPathAction {
  Added,
  AlreadyPresent,
  SkippedDeclined,
  SkippedDryRun,
  Failed,
};

struct UserPathOutcome {
  UserPathAction action = UserPathAction::Failed;
  fs::path entry;
  bool changed = false;  // a write happened, or (dry-run) would happen
  size_t pruned = 0;     // stale temp-rooted segments dropped (#2187)
  bool hint = false;     // print the "pass --path" hint with a decline
  std::string error;
};

auto user_path_action_name(UserPathAction action) -> std::string_view {
  switch (action) {
    case UserPathAction::Added:
      return "added";
    case UserPathAction::AlreadyPresent:
      return "already_present";
    case UserPathAction::SkippedDeclined:
      return "skipped_declined";
    case UserPathAction::SkippedDryRun:
      return "skipped_dry_run";
    case UserPathAction::Failed:
      return "failed";
  }
  return "failed";
}

/// Comparison form of one PATH segment (or of the entry itself):
/// surrounding whitespace and trailing backslashes are spelling, not
/// identity (a drive root keeps its one backslash), slashes fold to
/// backslashes, and the comparison is case-insensitive - the same
/// discipline the standalone installer's ModifyUserPath applies with
/// CompareText.
auto normalize_user_path_segment(std::wstring_view segment) -> std::wstring {
  while (!segment.empty() &&
         (segment.front() == L' ' || segment.front() == L'\t'))
    segment.remove_prefix(1);
  while (!segment.empty() &&
         (segment.back() == L' ' || segment.back() == L'\t'))
    segment.remove_suffix(1);
  std::wstring normalized(segment);
  for (auto& c : normalized) {
    if (c == L'/') c = L'\\';
    c = static_cast<wchar_t>(std::towlower(c));
  }
  while (normalized.size() > 1 && normalized.back() == L'\\' &&
         !(normalized.size() == 3 && normalized[1] == L':'))
    normalized.pop_back();
  return normalized;
}

auto user_path_contains(std::wstring_view current, std::wstring_view entry)
    -> bool {
  const std::wstring wanted = normalize_user_path_segment(entry);
  size_t start = 0;
  while (start <= current.size()) {
    const size_t end = current.find(L';', start);
    const auto segment = current.substr(
        start, end == std::wstring_view::npos ? end : end - start);
    if (!segment.empty() && normalize_user_path_segment(segment) == wanted)
      return true;
    if (end == std::wstring_view::npos) break;
    start = end + 1;
  }
  return false;
}

/// Pure: the PATH value with `entry` added, or nullopt when it is already
/// there. The existing value is preserved byte-for-byte; the entry is
/// appended with exactly one separator.
auto user_path_with_entry(std::wstring_view current, std::wstring_view entry)
    -> std::optional<std::wstring> {
  if (user_path_contains(current, entry)) return std::nullopt;
  std::wstring next(current);
  if (!next.empty() && next.back() != L';') next += L';';
  next += entry;
  return next;
}

/// Seam: the user's temp directory in comparison form, in both spellings
/// a stored segment may carry (GetTempPathW can return an 8.3 form such
/// as ADMINI~1). Empty when the API fails - then nothing is pruned.
auto user_temp_roots() -> std::vector<std::wstring> {
  std::vector<std::wstring> roots;
  wchar_t temp[MAX_PATH + 1];
  const DWORD len = GetTempPathW(static_cast<DWORD>(std::size(temp)), temp);
  if (len == 0 || len > MAX_PATH) return roots;
  roots.push_back(normalize_user_path_segment({temp, len}));
  wchar_t long_form[MAX_PATH * 4];
  const DWORD long_len = GetLongPathNameW(
      temp, long_form, static_cast<DWORD>(std::size(long_form)));
  if (long_len != 0 && long_len < std::size(long_form)) {
    auto normalized = normalize_user_path_segment({long_form, long_len});
    if (normalized != roots.front()) roots.push_back(std::move(normalized));
  }
  return roots;
}

/// Seam: true only when the segment definitely names nothing on disk.
/// Access denied or a sharing error is not "missing".
auto user_path_segment_missing(const std::wstring& segment) -> bool {
  if (GetFileAttributesW(segment.c_str()) != INVALID_FILE_ATTRIBUTES)
    return false;
  const DWORD error = GetLastError();
  return error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND;
}

/// Pure (#2187): `current` without the segments naming a missing
/// directory under one of `temp_roots` - the residue of throwaway roots
/// (a test's TempDir, a scratch portable install) whose <root>\bin an
/// earlier ensure added and nothing removed. Only temp-rooted segments
/// are candidates: a missing directory elsewhere may be an unplugged
/// drive or an offline share, and stays the user's to keep. Segments
/// spelling %VAR% are stored unexpanded and never candidates, nor is
/// `keep` (the entry being ensured). Every occurrence of a dead segment
/// is dropped, duplicates included. Survivors, empty segments included,
/// are preserved byte-for-byte; with nothing pruned the value is
/// returned unchanged.
auto user_path_without_stale_temp_entries(
    std::wstring_view current, const std::vector<std::wstring>& temp_roots,
    std::wstring_view keep, bool (*missing)(const std::wstring&),
    size_t& pruned) -> std::wstring {
  pruned = 0;
  if (temp_roots.empty()) return std::wstring(current);
  const std::wstring kept = normalize_user_path_segment(keep);
  std::wstring next;
  bool first = true;
  size_t start = 0;
  while (start <= current.size()) {
    const size_t end = current.find(L';', start);
    const auto segment = current.substr(
        start, end == std::wstring_view::npos ? end : end - start);
    bool drop = false;
    if (!segment.empty() && segment.find(L'%') == std::wstring_view::npos) {
      const std::wstring normalized = normalize_user_path_segment(segment);
      if (normalized != kept) {
        for (const auto& root : temp_roots) {
          if (normalized.size() > root.size() + 1 &&
              normalized.compare(0, root.size(), root) == 0 &&
              normalized[root.size()] == L'\\') {
            drop = missing(normalized);
            break;
          }
        }
      }
    }
    if (drop) {
      ++pruned;
    } else {
      if (!first) next += L';';
      next.append(segment);
      first = false;
    }
    if (end == std::wstring_view::npos) break;
    start = end + 1;
  }
  return pruned == 0 ? std::wstring(current) : next;
}

/// Seam: read HKCU\Environment\Path raw (never expanded - entries may
/// spell %VAR% and must round-trip untouched). An absent key or value
/// reads as empty; nullopt is a real read failure.
auto read_user_path_value() -> std::optional<std::wstring> {
  HKEY key = nullptr;
  const LONG open_status = RegOpenKeyExW(HKEY_CURRENT_USER, L"Environment",
                                         0, KEY_QUERY_VALUE, &key);
  if (open_status == ERROR_FILE_NOT_FOUND) return std::wstring{};
  if (open_status != ERROR_SUCCESS) return std::nullopt;
  DWORD type = 0;
  DWORD bytes = 0;
  LONG status =
      RegQueryValueExW(key, L"Path", nullptr, &type, nullptr, &bytes);
  if (status == ERROR_FILE_NOT_FOUND) {
    RegCloseKey(key);
    return std::wstring{};
  }
  if (status != ERROR_SUCCESS || (type != REG_EXPAND_SZ && type != REG_SZ)) {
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

/// Seam: write HKCU\Environment\Path as REG_EXPAND_SZ and let running
/// shells know. The installer gets the same effect from
/// ChangesEnvironment=yes; a runtime write must broadcast itself.
/// Returns the registry status (ERROR_SUCCESS on success).
auto write_user_path_value(const std::wstring& value) -> LONG {
  HKEY key = nullptr;
  LONG status = RegCreateKeyExW(HKEY_CURRENT_USER, L"Environment", 0,
                                nullptr, REG_OPTION_NON_VOLATILE,
                                KEY_SET_VALUE, nullptr, &key, nullptr);
  if (status != ERROR_SUCCESS) return status;
  const DWORD bytes =
      static_cast<DWORD>((value.size() + 1) * sizeof(wchar_t));
  status = RegSetValueExW(key, L"Path", 0, REG_EXPAND_SZ,
                          reinterpret_cast<const BYTE*>(value.c_str()),
                          bytes);
  RegCloseKey(key);
  if (status != ERROR_SUCCESS) return status;
  DWORD_PTR result = 0;
  SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0,
                      reinterpret_cast<LPARAM>(L"Environment"),
                      SMTO_ABORTIFHUNG, 5000, &result);
  return ERROR_SUCCESS;
}

/// The one ensure every call site shares. `requested` is the call site's
/// consent decision; the helper never writes when it is false, and never
/// writes under --dry-run. A failure is reported in the outcome, never
/// thrown: a PATH hiccup must not fail a package operation.
auto ensure_user_path_entry(const Options& opts, bool requested)
    -> UserPathOutcome {
  UserPathOutcome outcome;
  outcome.entry = entry_dir(opts.root);
  if (!requested) {
    outcome.action = UserPathAction::SkippedDeclined;
    return outcome;
  }
  const auto current = read_user_path_value();
  if (!current) {
    outcome.action = UserPathAction::Failed;
    outcome.error = "failed to read the user PATH";
    return outcome;
  }
  // #2187: drop dead temp-rooted segments first, so pollution left by
  // earlier throwaway roots heals on the next consented ensure.
  const std::wstring entry = outcome.entry.wstring();
  const std::wstring pruned_value = user_path_without_stale_temp_entries(
      *current, user_temp_roots(), entry, user_path_segment_missing,
      outcome.pruned);
  const auto next = user_path_with_entry(pruned_value, entry);
  if (!next && outcome.pruned == 0) {
    outcome.action = UserPathAction::AlreadyPresent;
    return outcome;
  }
  outcome.changed = true;
  if (opts.dry_run) {
    // A prune-only plan adds nothing: keep the "would add" line honest.
    outcome.changed = next.has_value();
    outcome.action = UserPathAction::SkippedDryRun;
    return outcome;
  }
  const LONG status = write_user_path_value(next ? *next : pruned_value);
  if (status != ERROR_SUCCESS) {
    outcome.action = UserPathAction::Failed;
    outcome.error = win32_error_text(static_cast<DWORD>(status));
    return outcome;
  }
  outcome.action =
      next ? UserPathAction::Added : UserPathAction::AlreadyPresent;
  return outcome;
}

/// Report an ensure outcome: a `user_path` object on the JSON payload
/// when one is being built, plus the human line (stderr under --json, so
/// stdout stays pure). Already-present and an explicit --no-path decline
/// are verbose-only; an add, a dry-run plan, a rebuild decline carrying
/// the --path hint, and a failure are always visible.
auto report_user_path(const Options& opts, const UserPathOutcome& outcome,
                      nlohmann::json* payload) -> void {
  if (payload != nullptr) {
    nlohmann::json info = {
        {"entry", outcome.entry.string()},
        {"action", std::string(user_path_action_name(outcome.action))},
        {"changed", outcome.changed}};
    if (!outcome.error.empty()) info["error"] = outcome.error;
    if (outcome.pruned != 0) info["pruned"] = outcome.pruned;
    (*payload)["user_path"] = std::move(info);
  }
  const std::string entry = outcome.entry.string();
  auto emit = [&](const std::string& line) {
    if (opts.json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  switch (outcome.action) {
    case UserPathAction::Added:
      emit(wpm_text("command.wpm.status.user_path_added",
                    "wpm: added {} to the user PATH", entry));
      break;
    case UserPathAction::AlreadyPresent:
      if (opts.verbose)
        emit(wpm_text("command.wpm.status.user_path_present",
                      "wpm: user PATH already contains {}", entry));
      break;
    case UserPathAction::SkippedDryRun:
      if (outcome.changed) {
        emit(wpm_text("command.wpm.status.user_path_would_add",
                      "wpm: would add {} to the user PATH", entry));
      } else if (opts.verbose) {
        emit(wpm_text("command.wpm.status.user_path_present",
                      "wpm: user PATH already contains {}", entry));
      }
      break;
    case UserPathAction::SkippedDeclined:
      if (outcome.hint) {
        emit(wpm_text("command.wpm.status.user_path_not_updated",
                      "wpm: user PATH not updated (pass --path to add {})",
                      entry));
      } else if (opts.verbose) {
        emit(wpm_text("command.wpm.status.user_path_skipped",
                      "wpm: user PATH update skipped for {}", entry));
      }
      break;
    case UserPathAction::Failed:
      safeErrorPrintLn(wpm_text("command.wpm.warn.user_path_failed",
                                "wpm: failed to update the user PATH: {}",
                                outcome.error));
      break;
  }
}

/// The main image of every process running from `target` (the usual holder of a
/// payload file, and the one a user can actually close).
auto processes_running_from(const fs::path& target) -> std::vector<std::string> {
  std::vector<std::string> holders;
  const auto wanted = normalized_path_key(target);  // std::wstring key
  HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snapshot == INVALID_HANDLE_VALUE) return holders;
  PROCESSENTRY32W entry{};
  entry.dwSize = sizeof(entry);
  if (Process32FirstW(snapshot, &entry)) {
    do {
      HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE,
                                   entry.th32ProcessID);
      if (process == nullptr) continue;
      WCHAR buffer[MAX_PATH * 2];
      DWORD size = static_cast<DWORD>(std::size(buffer));
      if (QueryFullProcessImageNameW(process, 0, buffer, &size) != 0) {
        const fs::path image(buffer);
        if (normalized_path_key(image) == wanted)
          holders.push_back(image.string());
      }
      CloseHandle(process);
    } while (Process32NextW(snapshot, &entry));
  }
  CloseHandle(snapshot);
  return holders;
}

/// A destination this artifact has to replace but cannot even rename, with the
/// processes to close.
struct BlockedReplacement {
  fs::path target;
  std::vector<std::string> holders;
};

/// A destination parked out of the way so the new bytes can take its name.
struct StagedReplacement {
  fs::path original;
  fs::path parked;
};

/// Park `target` so its name becomes free. Renaming - not deleting - is what
/// works on a file another process has mapped: measured on a live install,
/// `CreateFileW(DELETE)` *succeeds* against git's fsmonitor daemon holding
/// `libexec/git-core/git.exe`, while `SetFileInformationByHandle(
/// FILE_DISPOSITION_INFO)` and an in-place overwrite both fail with Access
/// denied. A "can I delete this name?" probe therefore lies in exactly the case
/// that matters, and the honest answer is the operation itself: the rename
/// leaves the running process on its old inode and is reversible until the
/// install commits (unixwin/WinuxCmd#1188).
auto move_aside(const fs::path& target, fs::path* parked_out) -> bool {
  if (parked_out == nullptr) return false;
  fs::path parked = target;
  parked += std::string(kReplacedMarker) + std::to_string(GetCurrentProcessId());
  std::error_code leftover_ec;
  fs::remove(parked, leftover_ec);  // from an interrupted install, if any
  std::error_code ec;
  fs::rename(target, parked, ec);
  if (ec) return false;
  *parked_out = std::move(parked);
  return true;
}

/// What one install parked, and what it could not park.
struct ReplacementStaging {
  std::vector<StagedReplacement> parked;
  std::vector<BlockedReplacement> blocked;
};

auto restore_parked(const std::vector<StagedReplacement>& parked) {
  for (const auto& item : parked) {
    std::error_code ec;
    fs::rename(item.parked, item.original, ec);
  }
}

/// Drop the parked copies. Best effort by design: while the old process still
/// holds them the bytes cannot be removed, so the name stays until `wpm clean`
/// (or the next install of the same package) can take it.
auto discard_parked(const ReplacementStaging& staging, bool verbose) -> size_t {
  size_t leftovers = 0;
  for (const auto& item : staging.parked) {
    std::error_code ec;
    fs::remove(item.parked, ec);
    if (ec) {
      ++leftovers;
      if (verbose)
        safeErrorPrintLn("wpm: note: '" + item.parked.string() +
                         "' is still held by a running process; `wpm clean "
                         "staging` removes it later");
    }
  }
  return leftovers;
}

/// Park every destination this artifact will replace, in one pass, before
/// anything is written. A failure anywhere restores what was already parked, so
/// the installation is either fully staged or untouched - never half-updated
/// (the failure that used to leave `opt/niugit` on the new version while the
/// PATH entry still ran the old one).
auto stage_replacements(const fs::path& extracted, const fs::path& root,
                        const nlohmann::json& artifact,
                        std::string_view package, const nlohmann::json& pkg)
    -> ReplacementStaging {
  ReplacementStaging staging;
  const fs::path core = canonical_winuxcmd_path(root);
  const fs::path current = current_exe_path();
  const bool single_file_fallback = artifact.value("type", "exe") == "exe";

  std::vector<fs::path> targets;
  auto add_target = [&](const fs::path& target) {
    std::error_code exists_ec;
    if (!fs::exists(target, exists_ec)) return;
    if (same_file(core, target) || same_path_name(current, target)) return;
    const auto key = normalized_path_key(target);
    for (const auto& existing : targets)
      if (normalized_path_key(existing) == key) return;
    targets.push_back(target);
  };

  if (artifact.contains("files") && artifact["files"].is_array()) {
    for (const auto& mapping : artifact["files"]) {
      const bool directory = mapping_is_directory(mapping);
      auto dest =
          artifact_destination_for_mapping(root, artifact, package, mapping);
      if (!dest) continue;
      if (!directory) {
        add_target(*dest);
        continue;
      }
      const std::string from = mapping.value("from", "");
      auto source =
          find_artifact_path(extracted, from, true, single_file_fallback);
      if (!source) continue;
      std::error_code walk_ec;
      for (const auto& entry : fs::recursive_directory_iterator(
               *source, fs::directory_options::skip_permission_denied,
               walk_ec)) {
        if (walk_ec) break;
        std::error_code type_ec;
        if (!entry.is_regular_file(type_ec)) continue;
        std::error_code rel_ec;
        const fs::path relative = fs::relative(entry.path(), *source, rel_ec);
        if (rel_ec) continue;
        add_target(*dest / relative);
      }
    }
  }
  // The PATH entry links this package owns are replaced too, and a program
  // running from one of them holds it just like a payload file.
  for (const auto& [payload, link] : package_entry_links(root, pkg, artifact)) {
    (void)payload;
    add_target(link);
  }

  for (const auto& target : targets) {
    fs::path parked;
    if (move_aside(target, &parked)) {
      staging.parked.push_back({target, std::move(parked)});
      continue;
    }
    staging.blocked.push_back({target, processes_running_from(target)});
  }

  if (!staging.blocked.empty()) {
    // Nothing has been written yet: put back everything that was parked so the
    // user retries from an unwounded installation.
    restore_parked(staging.parked);
    staging.parked.clear();
  }
  return staging;
}

auto copy_artifact_files(const fs::path& extracted, const fs::path& root,
                         const nlohmann::json& artifact, bool force,
                         bool dry_run, std::string_view package, bool json)
    -> bool {
  // --json keeps stdout pure JSON; progress goes to stderr (#1156).
  auto progress = [json](std::string_view line) {
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  if (!artifact.contains("files") || !artifact["files"].is_array()) {
    safeErrorPrintLn("wpm: artifact has no files mapping");
    return false;
  }

  for (const auto& mapping : artifact["files"]) {
    std::string from = mapping.value("from", "");
    bool directory = mapping_is_directory(mapping);
    std::string to = mapping.contains("to") && mapping["to"].is_string()
                         ? mapping["to"].get<std::string>()
                         : mapping_default_to(from, directory);
    if (from.empty() || to.empty()) {
      safeErrorPrintLn("wpm: invalid file mapping in artifact");
      return false;
    }

    bool single_file_fallback = artifact.value("type", "exe") == "exe";
    auto src =
        find_artifact_path(extracted, from, directory, single_file_fallback);
    if (!src) {
      safeErrorPrintLn("wpm: extracted path not found: " + from);
      return false;
    }

    auto mapped_dest =
        artifact_destination_for_mapping(root, artifact, package, mapping);
    if (!mapped_dest) {
      safeErrorPrintLn("wpm: invalid file mapping in artifact");
      return false;
    }
    fs::path dest = *mapped_dest;
    // A file mapping whose source also lives inside a directory mapping must
    // be sourced from the materialized payload (payload_source_for): taking it
    // from the extraction directory hardlinked the PATH entry to a transient
    // tree and left a second full copy on disk (unixwin/WinuxCmd#1188).
    fs::path source = *src;
    if (!directory) {
      if (auto payload =
              payload_source_for(extracted, root, artifact, package, *src))
        source = *payload;
    }
    std::error_code ec;
    bool dest_exists = fs::exists(dest, ec);
    bool dest_is_winux_link =
        dest_exists && same_file(canonical_winuxcmd_path(root), dest) &&
        !same_path_name(canonical_winuxcmd_path(root), dest);
    bool dest_is_legacy_link = is_legacy_link_name(dest.filename().string());
    if (directory && dest_exists && !fs::is_directory(dest, ec)) {
      safeErrorPrintLn("wpm: destination exists and is not a directory: " +
                       dest.string());
      return false;
    }
    if (directory && dest_exists && !force) {
      safeErrorPrintLn("wpm: destination exists; use --force: " +
                       dest.string());
      return false;
    }
    if (dest_exists && !dest_is_winux_link && !force && !directory &&
        !same_file(source, dest)) {
      safeErrorPrintLn("wpm: destination exists; use --force: " +
                       dest.string());
      return false;
    }
    if (dest_is_winux_link && !force && !dest_is_legacy_link) {
      safeErrorPrintLn(
          "wpm: destination is a WinuxCmd hardlink; use --force: " +
          dest.string());
      return false;
    }
    if (dry_run) {
      progress(
          std::string(directory ? "would copy directory " : "would copy ") +
          src->string() + " -> " + dest.string());
      continue;
    }
    fs::create_directories(dest.parent_path(), ec);
    if (directory) {
      if (!copy_directory_contents(*src, dest, force)) return false;
      continue;
    }
    if (dest_is_winux_link) {
      // dest is a name of the running wpm/winuxcmd image itself: plain
      // DeleteFileW would self-lock (Access denied). POSIX unlink removes
      // only this name, leaving the image alive (see delete_file_name).
      if (!delete_file_name(dest)) {
        safeErrorPrintLn("wpm: failed to break WinuxCmd hardlink '" +
                         dest.string() +
                         "': " + win32_error_text(GetLastError()));
        return false;
      }
    }
    if (!materialize_file(source, dest, true, ec)) {
      safeErrorPrintLn(wpm_text("command.wpm.error.materialize",
                                "wpm: failed to install '{}' to '{}': {}",
                                source.string(), dest.string(), ec.message()));
      return false;
    }
  }
  return true;
}

auto artifact_destination_paths(const fs::path& root,
                                const nlohmann::json& artifact,
                                std::string_view package)
    -> std::optional<std::vector<fs::path>> {
  if (!artifact.contains("files") || !artifact["files"].is_array()) {
    safeErrorPrintLn("wpm: artifact has no files mapping");
    return std::nullopt;
  }

  std::vector<fs::path> destinations;
  for (const auto& mapping : artifact["files"]) {
    auto dest =
        artifact_destination_for_mapping(root, artifact, package, mapping);
    if (!dest) {
      safeErrorPrintLn("wpm: invalid file mapping in artifact");
      return std::nullopt;
    }
    destinations.push_back(*dest);
  }
  return destinations;
}

// Install receipts record the packages wpm itself placed on disk. Installed
// judgments based on destination existence alone misreport same-named
// commands from other sources (an MSYS-linked gawk assembled into usr\bin,
// for example) as "already installed", skipping the download and sha256
// verification entirely. With receipts, only wpm's own installs count.
auto receipts_dir(const fs::path& root) -> fs::path {
  return root / ".wpm" / "installed";
}

auto receipt_path(const fs::path& root, std::string_view package) -> fs::path {
  return receipts_dir(root) / (std::string(package) + ".json");
}

auto package_has_receipt(const fs::path& root, std::string_view package)
    -> bool {
  std::error_code ec;
  return fs::is_regular_file(receipt_path(root, package), ec);
}

// Read the version an install receipt recorded. Receipts capture what wpm
// actually placed on disk; the local index copy is rewritten by every
// `index update`, so it cannot tell which version is installed (#1156:
// outdated compared the local index against a freshly fetched remote index
// and reported "up to date" forever after the first index update).
auto receipt_version(const nlohmann::json& receipt) -> std::string {
  if (!receipt.is_object()) return "";
  return receipt.value("version", "");
}

// Enumerate receipts as the authoritative record of wpm-installed packages:
// name -> installed version. A receipt only counts while every recorded
// destination still exists (manual deletion means the package is gone).
auto receipt_install_records(const fs::path& root)
    -> std::map<std::string, std::string> {
  std::map<std::string, std::string> installed;
  std::error_code ec;
  fs::directory_iterator it(receipts_dir(root), ec);
  if (ec) return installed;
  for (; it != fs::end(it); it.increment(ec)) {
    if (ec) break;
    std::error_code file_ec;
    if (!it->is_regular_file(file_ec)) continue;
    if (it->path().extension() != ".json") continue;
    auto text = read_text(it->path());
    if (!text) continue;
    auto parsed = parse_json_text(*text);
    if (!parsed) continue;
    const std::string name = parsed->value("name", "");
    if (name.empty() || name == "winuxcmd") continue;
    bool present = true;
    if (parsed->contains("destinations") &&
        (*parsed)["destinations"].is_array())
      for (const auto& dest : (*parsed)["destinations"]) {
        if (!dest.is_string()) continue;
        std::error_code exists_ec;
        if (!fs::exists(fs::path(dest.get<std::string>()), exists_ec) ||
            exists_ec) {
          present = false;
          break;
        }
      }
    if (!present) continue;
    installed.emplace(name, receipt_version(*parsed));
  }
  return installed;
}

/// The version one layer's receipt recorded for a package ("" when that
/// layer has no receipt for it: not wpm-installed there).
auto layer_receipt_version(const fs::path& root, std::string_view package)
    -> std::string {
  auto text = read_text(receipt_path(root, package));
  if (!text) return "";
  auto parsed = parse_json_text(*text);
  if (!parsed) return "";
  return receipt_version(*parsed);
}

auto package_commands_json(const nlohmann::json& pkg) -> nlohmann::json;

auto write_install_receipt(const fs::path& root, const nlohmann::json& pkg,
                           const nlohmann::json& artifact) -> void {
  const std::string name = pkg.value("name", "");
  if (name.empty()) return;
  auto destinations = artifact_destination_paths(root, artifact, name);
  if (!destinations) return;
  nlohmann::json receipt = {{"name", name},
                            {"version", pkg.value("version", "")},
                            {"sha256", artifact.value("sha256", "")},
                            {"layout", artifact_layout(artifact)},
                            {"destinations", nlohmann::json::array()}};
  for (const auto& dest : *destinations) {
    receipt["destinations"].push_back(dest.string());
  }
  // The PATH entry links are managed destinations too, so a later reconcile or
  // an uninstall removes them with the package.
  for (const auto& [payload, link] : package_entry_links(root, pkg, artifact)) {
    (void)payload;
    receipt["destinations"].push_back(link.string());
  }
  // Keep the installed command set, not the mutable index's command set.
  // Older receipts omitted usr/bin shims and aliases entirely.
  receipt["commands"] = package_commands_json(pkg);
  receipt["shims"] = nlohmann::json::array();
  const bool shim_layout = artifact_layout(artifact) == "shim";
  auto record_command = [&](const std::string& command) {
    const auto path = canonical_bin_dir(root) / exe_suffix(command);
    std::error_code exists_ec;
    if (!fs::is_regular_file(path, exists_ec)) return;
    receipt["destinations"].push_back(path.string());
    if (shim_layout) receipt["shims"].push_back(path.string());
  };
  if (shim_layout) {
    for (const auto& command : receipt["commands"])
      if (command.is_string()) record_command(command.get<std::string>());
  }
  if (pkg.contains("aliases") && pkg["aliases"].is_array()) {
    receipt["aliases"] = pkg["aliases"];
    for (const auto& alias : pkg["aliases"]) {
      const auto alias_name = alias.is_string() ? alias.get<std::string>()
                                               : alias.value("name", "");
      if (!alias_name.empty()) record_command(alias_name);
    }
  }
  std::error_code ec;
  fs::create_directories(receipts_dir(root), ec);
  std::ofstream out(receipt_path(root, name),
                    std::ios::binary | std::ios::trunc);
  if (!out.is_open()) return;
  out << receipt.dump(2) << "\n";
}

auto remove_install_receipt(const fs::path& root, std::string_view package)
    -> void {
  std::error_code ec;
  fs::remove(receipt_path(root, package), ec);
}

// Decides whether an install may proceed without --force. Returns nullopt to
// proceed, 0 for the benign "already installed" stop, 1 for a refusal. The
// human messages are echoed to stderr as usual; `messages` (when non-null)
// collects them for the --json result payload (#1156).
auto preflight_install_destinations(const fs::path& root,
                                    const nlohmann::json& artifact,
                                    std::string_view package, bool force,
                                    bool json,
                                    std::vector<std::string>* messages)
    -> std::optional<int> {
  auto note = [messages](std::string text) {
    if (messages != nullptr) messages->push_back(text);
  };
  auto destinations = artifact_destination_paths(root, artifact, package);
  if (!destinations) return 1;
  if (force) return std::nullopt;

  size_t already_present = 0;
  for (const auto& dest : *destinations) {
    std::error_code ec;
    bool dest_exists = fs::exists(dest, ec);
    if (!dest_exists) continue;

    bool dest_is_winux_link =
        same_file(canonical_winuxcmd_path(root), dest) &&
        !same_path_name(canonical_winuxcmd_path(root), dest);
    bool dest_is_legacy_link = is_legacy_link_name(dest.filename().string());
    if (dest_is_winux_link && dest_is_legacy_link) continue;

    if (dest_is_winux_link) {
      auto line = "wpm: destination is a WinuxCmd hardlink; use --force: " +
                  dest.string();
      safeErrorPrintLn(line);
      note(std::move(line));
      return 1;
    }

    ++already_present;
  }

  if (already_present == destinations->size() && !destinations->empty()) {
    if (!package_has_receipt(root, package)) {
      // Every destination exists, but wpm never installed this package:
      // the files came from another source. Report honestly instead of
      // claiming "already installed" (which skipped the download and the
      // sha256 verification).
      auto line =
          "wpm: '" + std::string(package) +
          "' destinations exist but are not wpm-managed; use --force to "
          "replace them with the indexed artifact";
      safeErrorPrintLn(line);
      note(std::move(line));
      return 1;
    }
    // Benign stop: in --json mode stdout stays pure, so this notice goes to
    // stderr; the result payload carries status "already_installed".
    auto line = "wpm: already installed " + std::string(package) +
                "; use --force to reinstall";
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
    return 0;
  }

  if (already_present > 0) {
    for (const auto& dest : *destinations) {
      std::error_code ec;
      if (fs::exists(dest, ec)) {
        auto line = "wpm: destination exists; use --force: " + dest.string();
        safeErrorPrintLn(line);
        note(std::move(line));
        return 1;
      }
    }
  }

  return std::nullopt;
}

auto files_equal(const fs::path& a, const fs::path& b) -> bool {
  std::error_code ec;
  if (fs::file_size(a, ec) != fs::file_size(b, ec) || ec) return false;
  std::ifstream ia(a, std::ios::binary);
  std::ifstream ib(b, std::ios::binary);
  if (!ia.is_open() || !ib.is_open()) return false;
  std::string sa((std::istreambuf_iterator<char>(ia)),
                 std::istreambuf_iterator<char>());
  std::string sb((std::istreambuf_iterator<char>(ib)),
                 std::istreambuf_iterator<char>());
  return sa == sb;
}

// The shim template ships next to wpm itself; fall back to a copy already
// present in usr\bin from a previous install.
auto package_command_count(const nlohmann::json& pkg) -> int {
  if (!pkg.contains("commands") || !pkg["commands"].is_array()) return 0;
  int count = 0;
  for (const auto& item : pkg["commands"]) {
    if (item.is_string()) ++count;
  }
  return count;
}

// Shim commands are hardlinks of winuxcmd.exe itself (same model as builtin
// command links): the dispatcher forwards non-builtin names to
// opt\<pkg>\<cmd>.exe, keeping single-binary distribution intact.
/// Where a shim-layout command's payload lands. The convention is
/// `opt\<pkg>\<command>.exe`, but a payload that must keep its own directory
/// layout (codex ships `bin/codex.exe` beside `codex-resources/`) declares the
/// destination in its `files` mapping instead - and the entry link for flat
/// layouts has always been resolved that way. A directory-level mapping (the
/// mingw shape: a whole tree mapped onto the payload root) declares no
/// per-command destination at all, so the mapped tree is searched for the
/// command's executable. Look in all three places, in that order, so a
/// package never ends up with a shim that cannot find its payload
/// (unixwin/WinuxCmd#1537).
auto shim_payload_for(const fs::path& root, const std::string& package,
                      const std::string& command, const nlohmann::json& artifact)
    -> fs::path {
  std::error_code ec;
  const fs::path conventional =
      package_payload_dir(root, package) / exe_suffix(command);
  if (fs::is_regular_file(conventional, ec)) return conventional;
  if (artifact.contains("files") && artifact["files"].is_array()) {
    for (const auto& mapping : artifact["files"]) {
      if (mapping_is_directory(mapping)) continue;
      auto destination =
          artifact_destination_for_mapping(root, artifact, package, mapping);
      if (!destination) continue;
      if (destination->filename() == exe_suffix(command)) return *destination;
    }
    for (const auto& mapping : artifact["files"]) {
      if (!mapping_is_directory(mapping)) continue;
      auto destination =
          artifact_destination_for_mapping(root, artifact, package, mapping);
      if (!destination) continue;
      if (auto found = find_file_recursive(*destination, exe_suffix(command)))
        return *found;
    }
  }
  return conventional;
}

auto create_package_shims(const fs::path& root, const nlohmann::json& pkg,
                          bool force, bool dry_run, bool json) -> bool {
  const std::string package = pkg.value("name", "");
  const int commands = package_command_count(pkg);
  if (commands == 0) return true;

  if (dry_run) {
    // --json keeps stdout pure JSON; progress goes to stderr (#1156).
    auto line = wpm_text(
        "command.wpm.status.shims_dry_run",
        "wpm: dry-run: would create {} command shim(s) in usr/bin for '{}'",
        commands, package);
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
    return true;
  }

  fs::path self_exe = canonical_winuxcmd_path(root);
  std::error_code ec;
  if (!fs::is_regular_file(self_exe, ec)) {
    safeErrorPrintLn(wpm_text("command.wpm.error.shim_template",
                              "wpm: '{}' not found; shims were not created",
                              self_exe.string()));
    return false;
  }

  fs::path bin_dir = canonical_bin_dir(root);
  // A `layout: shim` command is a link to the forwarder when this installation
  // has one; the forwarder reads the payload path from the map instead of being
  // a whole dispatcher (unixwin/WinuxCmd#1207). Installations without it keep
  // the previous behaviour, so nothing breaks on an older root.
  const fs::path forwarder = package_shim_source(root);
  const fs::path shim_source = forwarder.empty() ? self_exe : forwarder;
  // #1492: the map entry must be reconciled for EVERY command of the package,
  // including ones whose shim link is already current: a reinstall that moves
  // the payload (index `files` change) leaves the map pointing at the old
  // location otherwise, and the forwarder dies with "payload is missing".
  const auto record_shim_payload = [&](const std::string& command) -> bool {
    if (forwarder.empty()) return true;
    // Point the forwarder at this package's payload for this command.
    const auto artifact_for_shim = artifact_for_current_arch(pkg);
    ec.clear();
    const fs::path payload =
        artifact_for_shim
            ? shim_payload_for(root, package, command, *artifact_for_shim)
            : package_payload_dir(root, package) / exe_suffix(command);
    if (fs::is_regular_file(payload, ec)) {
      const fs::path relative = fs::relative(payload, root, ec);
      if (!ec && set_shim_map_entry(root, command, relative.string()) == false) {
        safeErrorPrintLn(wpm_text("command.wpm.error.shim_map",
                                  "wpm: failed to record the payload for "
                                  "'{}' in {}",
                                  command, shim_map_path(root).string()));
        return false;
      }
    }
    return true;
  };
  int created = 0;
  int unchanged = 0;
  for (const auto& item : pkg["commands"]) {
    if (!item.is_string()) continue;
    const std::string command = item.get<std::string>();
    fs::path shim = bin_dir / (command + ".exe");
    ec.clear();
    if (fs::exists(shim, ec)) {
      if (same_file(shim_source, shim) || files_equal(shim_source, shim)) {
        ++unchanged;
        // The link is current, but the payload it forwards to may have moved.
        if (!record_shim_payload(command)) return false;
        continue;
      }
      if (!force) {
        safeErrorPrintLn("wpm: destination exists; use --force: " +
                         shim.string());
        return false;
      }
    }
    fs::create_directories(bin_dir, ec);
    // Hardlink-first keeps usr\bin uniform: every entry links exactly one
    // canonical file (builtins -> winuxcmd.exe, package shims -> the forwarder).
    if (!materialize_file(shim_source, shim, true, ec)) {
      safeErrorPrintLn(wpm_text("command.wpm.error.shim_create",
                                "wpm: failed to create shim '{}': {}",
                                shim.string(), ec.message()));
      return false;
    }
    if (!record_shim_payload(command)) return false;
    ++created;
  }
  // Alias creation moved to create_package_aliases() for use with both layouts
  return true;
}

auto create_package_aliases(const fs::path& root, const nlohmann::json& pkg,
                            bool force, bool dry_run, bool json) -> bool {
  const auto package = pkg.value("name", "");
  if (!pkg.contains("aliases") || !pkg["aliases"].is_array()) return true;
  const auto bin_dir = canonical_bin_dir(root);
  std::error_code ec;
  int created = 0;
  for (const auto& alias : pkg["aliases"]) {
    const auto alias_name =
        alias.is_string() ? alias.get<std::string>() : alias.value("name", "");
    auto target_name =
        alias.is_string() ? std::string{} : alias.value("target", "");
    if (target_name.empty() && pkg.contains("commands") &&
        pkg["commands"].is_array() && !pkg["commands"].empty() &&
        pkg["commands"][0].is_string())
      target_name = pkg["commands"][0].get<std::string>();
    if (alias_name.empty() || target_name.empty()) continue;
    // Alias should point to the installed executable, not the payload directory
    const fs::path source = bin_dir / exe_suffix(target_name);
    const fs::path destination = bin_dir / exe_suffix(alias_name);
    if (!fs::is_regular_file(source, ec)) {
      safeErrorPrintLn(wpm_text("command.wpm.error.alias_target",
                                "wpm: alias target not found for '{}'",
                                alias_name));
      return false;
    }
    ec.clear();
    if (fs::exists(destination, ec)) {
      if (same_file(source, destination)) continue;
      if (!force) {
        safeErrorPrintLn(
            wpm_text("command.wpm.error.alias_exists",
                     "wpm: alias destination exists; use --force: {}",
                     destination.string()));
        return false;
      }
      // Alias destination may also be a name of the running image; POSIX
      // unlink handles cluster links and plain files alike.
      if (!delete_file_name(destination)) return false;
    }
    if (dry_run) continue;
    if (!CreateHardLinkW(destination.wstring().c_str(),
                         source.wstring().c_str(), nullptr)) {
      safeErrorPrintLn(wpm_text("command.wpm.error.alias_create",
                                "wpm: failed to create alias '{}' -> '{}': {}",
                                destination.string(), source.string(),
                                win32_error_text(GetLastError())));
      return false;
    }
    ++created;
  }
  if (created > 0) {
    // --json keeps stdout pure JSON; progress goes to stderr (#1156).
    auto line =
        wpm_text("command.wpm.status.aliases_created",
                 "wpm: created {} alias(es) for '{}'", created, package);
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  }
  return true;
}

// Migration: packages installed before the layout field existed put every
// file (DLLs included) directly into usr\bin. Reinstalling such a package as
// layout=shim would leave those stale copies behind. Remove a legacy flat
// file only when it is byte-identical to the staged payload — proving it is
// this package's own leftover, never another package's file.
auto cleanup_legacy_flat_artifacts(const fs::path& root,
                                   const fs::path& extracted,
                                   const nlohmann::json& artifact,
                                   const nlohmann::json& pkg, bool json)
    -> int {
  const std::string package = pkg.value("name", "");
  if (!artifact.contains("files") || !artifact["files"].is_array()) return 0;
  fs::path bin_dir = canonical_bin_dir(root);
  int removed = 0;
  for (const auto& mapping : artifact["files"]) {
    std::string from = mapping.value("from", "");
    bool directory = mapping_is_directory(mapping);
    if (directory) continue;
    std::string to = mapping.contains("to") && mapping["to"].is_string()
                         ? mapping["to"].get<std::string>()
                         : mapping_default_to(from, directory);
    if (from.empty() || to.empty() || to.find('/') != std::string::npos) {
      continue;
    }
    auto src = find_artifact_path(extracted, from, false, false);
    if (!src) continue;
    fs::path legacy = bin_dir / to;
    std::error_code ec;
    if (!fs::exists(legacy, ec)) continue;
    if (same_file(canonical_winuxcmd_path(root), legacy)) continue;
    if (!files_equal(*src, legacy)) continue;
    if (!DeleteFileW(legacy.wstring().c_str())) continue;
    ++removed;
  }
  if (removed > 0) {
    // --json keeps stdout pure JSON; progress goes to stderr (#1156).
    auto line =
        wpm_text("command.wpm.status.shim_migrated",
                 "wpm: removed {} stale flat file(s) from usr/bin for '{}'",
                 removed, package);
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  }
  return removed;
}

auto update_index(const Options& opts, bool json_payload) -> int;

auto refresh_index_once(const Options& opts, std::string_view reason) -> bool {
  // --json keeps stdout pure JSON; progress goes to stderr (#1156).
  auto line =
      wpm_text("command.wpm.status.auto_index_update",
               "wpm: {}; updating index from configured sources", reason);
  if (opts.json) {
    safeErrorPrintLn(line);
  } else {
    safePrintLn(line);
  }
  if (update_index(opts, false) == 0) return true;
  safeErrorPrintLn(wpm_text("command.wpm.error.auto_index_failed",
                            "wpm: automatic index update failed"));
  safeErrorPrintLn(
      wpm_text("command.wpm.error.auto_index_hint",
               "wpm: run 'wpm index update' to retry or 'wpm source list' "
               "to inspect sources"));
  return false;
}

// Version ordering for index entries: a dotted-numeric core with an optional
// packaging revision ("5.4.1-unixwin2" > "5.4.1-unixwin1" > "5.4.1"), which is
// what a repackaged artifact needs (the upstream version stays, our rebuild
// gets a revision). Returns std::nullopt when either side does not follow that
// shape - the index also carries spellings such as "9.5.0.0p1", "r42" or
// "kustomize/v5.8.1" - and callers then keep the conservative "any difference
// is an update" rule instead of guessing an order.
auto compare_versions(std::string_view left, std::string_view right)
    -> std::optional<int> {
  auto parse_core = [](std::string_view text)
      -> std::optional<std::vector<unsigned long long>> {
    std::vector<unsigned long long> parts;
    size_t begin = 0;
    while (begin <= text.size()) {
      size_t dot = text.find('.', begin);
      std::string_view segment =
          dot == std::string_view::npos ? text.substr(begin)
                                       : text.substr(begin, dot - begin);
      if (segment.empty() || segment.size() > 18) return std::nullopt;
      unsigned long long value = 0;
      for (char ch : segment) {
        if (ch < '0' || ch > '9') return std::nullopt;
        value = value * 10 + static_cast<unsigned long long>(ch - '0');
      }
      parts.push_back(value);
      if (dot == std::string_view::npos) break;
      begin = dot + 1;
    }
    return parts;
  };
  auto split_revision = [](std::string_view text)
      -> std::pair<std::string_view, std::string_view> {
    const size_t dash = text.find('-');
    if (dash == std::string_view::npos) return {text, {}};
    return {text.substr(0, dash), text.substr(dash + 1)};
  };
  auto compare_core = [](const std::vector<unsigned long long>& lhs,
                         const std::vector<unsigned long long>& rhs) -> int {
    const size_t count = std::max(lhs.size(), rhs.size());
    for (size_t i = 0; i < count; ++i) {
      const unsigned long long l = i < lhs.size() ? lhs[i] : 0;
      const unsigned long long r = i < rhs.size() ? rhs[i] : 0;
      if (l != r) return l < r ? -1 : 1;
    }
    return 0;
  };

  const auto [left_core, left_revision] = split_revision(left);
  const auto [right_core, right_revision] = split_revision(right);
  auto lhs = parse_core(left_core);
  auto rhs = parse_core(right_core);
  if (!lhs || !rhs) return std::nullopt;
  if (const int core = compare_core(*lhs, *rhs); core != 0) return core;
  if (left_revision.empty() && right_revision.empty()) return 0;
  // A repackaging revision outranks the bare upstream version.
  if (left_revision.empty()) return -1;
  if (right_revision.empty()) return 1;

  auto tokens = [](std::string_view text) {
    std::vector<std::string_view> out;
    size_t begin = 0;
    while (begin <= text.size()) {
      size_t end = text.find_first_of(".-", begin);
      std::string_view token = end == std::string_view::npos
                                   ? text.substr(begin)
                                   : text.substr(begin, end - begin);
      if (!token.empty()) out.push_back(token);
      if (end == std::string_view::npos) break;
      begin = end + 1;
    }
    return out;
  };
  const auto left_tokens = tokens(left_revision);
  const auto right_tokens = tokens(right_revision);
  for (size_t i = 0; i < std::min(left_tokens.size(), right_tokens.size()); ++i) {
    const auto l = parse_core(left_tokens[i]);
    const auto r = parse_core(right_tokens[i]);
    int order = 0;
    if (l && r) {
      order = compare_core(*l, *r);
    } else {
      const int cmp = left_tokens[i].compare(right_tokens[i]);
      order = cmp < 0 ? -1 : (cmp > 0 ? 1 : 0);
    }
    if (order != 0) return order;
  }
  if (left_tokens.size() != right_tokens.size())
    return left_tokens.size() < right_tokens.size() ? -1 : 1;
  return 0;
}

// Kustomize publishes component tags in a multi-module repository. Compare
// release numbers without rewriting the index or persisted receipt spelling.
auto compare_package_versions(std::string_view name, std::string_view left,
                              std::string_view right) -> std::optional<int> {
  if (name != "kustomize") return compare_versions(left, right);
  auto release = [](std::string_view text) -> std::optional<std::string_view> {
    constexpr std::string_view prefix = "kustomize/v";
    if (text.starts_with(prefix))
      text.remove_prefix(prefix.size());
    else if (text.starts_with('v'))
      text.remove_prefix(1);

    // Only normalize a pair of stable releases. Keep the original fallback
    // when either operand is opaque, including an unprefixed prerelease.
    if (std::count(text.begin(), text.end(), '.') != 2 ||
        text.find_first_not_of("0123456789.") != std::string_view::npos)
      return std::nullopt;
    return text;
  };
  const auto a = release(left);
  const auto b = release(right);
  if (!a || !b) return compare_versions(left, right);
  return compare_versions(*a, *b);
}

// True when `path` resolves strictly inside `root` (guards receipt-driven
// deletions against a receipt written for a different root).
auto path_is_within(const fs::path& root, const fs::path& path) -> bool {
  std::error_code ec;
  const fs::path relative = fs::relative(path, root, ec);
  if (ec) return false;
  const std::string text = relative.generic_string();
  return !text.empty() && text != "." && text != ".." &&
         !text.starts_with("../");
}

// Remove files under `installed` that the artifact source tree `source` no
// longer ships, then drop the directories that became empty. Only used on a
// version change, so a same-version reinstall does not pay for the walk.
auto prune_stale_entries(const fs::path& installed, const fs::path& source,
                         bool dry_run, bool verbose) -> void {
  std::error_code ec;
  std::vector<fs::path> directories;
  fs::recursive_directory_iterator it(
      installed, fs::directory_options::skip_permission_denied, ec);
  const fs::recursive_directory_iterator end;
  for (; !ec && it != end; it.increment(ec)) {
    const fs::path entry = it->path();
    std::error_code type_ec;
    if (it->is_directory(type_ec)) {
      directories.push_back(entry);
      continue;
    }
    if (!it->is_regular_file(type_ec)) continue;
    std::error_code rel_ec;
    const fs::path relative = fs::relative(entry, installed, rel_ec);
    if (rel_ec) continue;
    std::error_code exists_ec;
    if (fs::exists(source / relative, exists_ec)) continue;
    if (dry_run) {
      if (verbose)
        safePrintLn("wpm: would remove superseded file " + entry.string());
      continue;
    }
    if (delete_file_name(entry) && verbose)
      safePrintLn("wpm: removed superseded file " + entry.string());
  }
  if (dry_run) return;
  std::sort(directories.begin(), directories.end(),
            [](const fs::path& a, const fs::path& b) {
              return std::distance(a.begin(), a.end()) >
                     std::distance(b.begin(), b.end());
            });
  for (const auto& directory : directories) {
    std::error_code empty_ec;
    if (!fs::is_empty(directory, empty_ec) || empty_ec) continue;
    std::error_code rm_ec;
    fs::remove(directory, rm_ec);
  }
}

// Reconcile the package's previous install with what this artifact ships:
// destinations the new mapping no longer covers are removed, and on a version
// change files inside still-covered directories that the new payload dropped
// are pruned too. Without it a layout change leaves inert leftovers behind -
// most visibly the retired shim launcher opt/<pkg>/<cmd>.exe after a move to
// layout:flat (unixwin/niu-git#8) or a stale DLL in a PATH directory from an
// older flat packaging. Only paths this package's own receipt recorded are
// considered, they must resolve inside the root, and the winuxcmd image and
// the running executable are never touched.
auto prune_superseded_install(const fs::path& root, const std::string& package,
                              const nlohmann::json& pkg,
                              const nlohmann::json& artifact,
                              const fs::path& extracted, bool dry_run,
                              bool verbose) -> void {
  if (package.empty()) return;
  auto text = read_text(receipt_path(root, package));
  if (!text) return;
  auto receipt = parse_json_text(*text);
  if (!receipt || !receipt->contains("destinations") ||
      !(*receipt)["destinations"].is_array())
    return;

  const fs::path core = canonical_winuxcmd_path(root);
  const fs::path current = current_exe_path();

  struct Covered {
    fs::path destination;
    fs::path source;
    bool directory = false;
  };
  std::vector<Covered> covered;
  if (artifact.contains("files") && artifact["files"].is_array()) {
    for (const auto& mapping : artifact["files"]) {
      const bool directory = mapping_is_directory(mapping);
      auto destination =
          artifact_destination_for_mapping(root, artifact, package, mapping);
      if (!destination) continue;
      const std::string from = mapping.value("from", "");
      const bool single_file_fallback = artifact.value("type", "exe") == "exe";
      auto source =
          find_artifact_path(extracted, from, directory, single_file_fallback);
      covered.push_back({*destination, source ? *source : fs::path{}, directory});
    }
  }
  // The entry links this artifact expects are covered destinations: without
  // this the reconcile would treat the previous receipt's `bin/<cmd>` entries
  // as "no longer mapped" and delete them.
  for (const auto& [payload, link] : package_entry_links(root, pkg, artifact)) {
    (void)payload;
    covered.push_back({link, fs::path{}, false});
  }

  const bool upgraded =
      receipt->value("version", "") != artifact.value("version", std::string{});
  for (const auto& entry : (*receipt)["destinations"]) {
    if (!entry.is_string()) continue;
    const fs::path previous(entry.get<std::string>());
    std::error_code exists_ec;
    if (!fs::exists(previous, exists_ec)) continue;
    if (!path_is_within(root, previous)) continue;
    if (same_file(core, previous) || same_path_name(current, previous))
      continue;

    const Covered* match = nullptr;
    for (const auto& candidate : covered) {
      if (normalized_path_key(candidate.destination) ==
          normalized_path_key(previous)) {
        match = &candidate;
        break;
      }
    }
    if (match != nullptr) {
      if (upgraded && match->directory && !match->source.empty())
        prune_stale_entries(previous, match->source, dry_run, verbose);
      continue;
    }

    // Not part of the artifact any more: drop the file or the whole directory.
    std::error_code type_ec;
    const bool directory = fs::is_directory(previous, type_ec);
    if (dry_run) {
      if (verbose)
        safePrintLn("wpm: would remove superseded path " + previous.string());
      continue;
    }
    std::error_code remove_ec;
    if (directory) {
      fs::remove_all(previous, remove_ec);
    } else {
      std::error_code direct_ec;
      fs::remove(previous, direct_ec);
      if (direct_ec) {
        // Held by a live process: park it instead of aborting the upgrade, and
        // let the cleanup take the bytes once the holder is gone.
        fs::path parked;
        if (move_aside(previous, &parked)) {
          std::error_code parked_ec;
          fs::remove(parked, parked_ec);
          if (verbose)
            safePrintLn("wpm: parked superseded path " + previous.string());
        } else {
          remove_ec = direct_ec;
        }
      }
    }
    if (remove_ec) {
      safeErrorPrintLn("wpm: failed to remove superseded path '" +
                       previous.string() + "': " + remove_ec.message());
    } else if (verbose) {
      safePrintLn("wpm: removed superseded path " + previous.string());
    }
  }
}

auto install_package(const Options& opts, std::string_view package_name,
                     nlohmann::json* json_result) -> int {
  // When json_result is non-null (--json mode) stdout stays pure JSON: human
  // progress moves to stderr and this call records one result object
  // (mirrors uninstall_packages, #1156).
  const bool json = json_result != nullptr;
  auto progress = [json](std::string_view line) {
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  };
  std::vector<std::string> json_errors;
  const std::string requested(package_name);
  auto index = load_index(opts.root);
  auto pkg = find_package(index, package_name);
  // finish() records the result object once; every exit path goes through it.
  auto finish = [&](bool ok, const std::string& status) -> int {
    if (json_result != nullptr) {
      *json_result = {{"name", requested},
                      {"status", status},
                      {"dry_run", opts.dry_run},
                      {"errors", json_errors}};
      if (ok && pkg) (*json_result)["version"] = pkg->value("version", "");
    }
    return ok ? 0 : 1;
  };

  bool refreshed = false;
  if (!pkg) {
    refreshed = refresh_index_once(opts, "package not found in local index");
    if (refreshed) {
      index = load_index(opts.root);
      pkg = find_package(index, package_name);
    }
  }
  if (!pkg) {
    auto line =
        wpm_text("command.wpm.error.install_not_found",
                 "wpm: package not found after index update: {}", package_name);
    safeErrorPrintLn(line);
    json_errors.push_back(std::move(line));
    return finish(false, "not_found");
  }

  // Follow `alias_of` before anything looks at artifacts: an alias entry has
  // none on purpose.
  if (const auto resolved = resolve_package_alias(index, requested);
      resolved.name != requested) {
    if (resolved.cycle) {
      auto line = wpm_text("command.wpm.error.alias_cycle",
                           "wpm: '{}' is part of an alias cycle: {}", requested,
                           format_package_alias_chain(resolved.chain));
      safeErrorPrintLn(line);
      json_errors.push_back(std::move(line));
      return finish(false, "alias_cycle");
    }
    pkg = find_package(index, resolved.name);
    if (!pkg && !refreshed) {
      refreshed = refresh_index_once(opts, "alias target is not in the index");
      if (refreshed) {
        index = load_index(opts.root);
        pkg = find_package(index, resolved.name);
      }
    }
    if (!pkg) {
      auto line = wpm_text("command.wpm.error.alias_target",
                           "wpm: '{}' is an alias for '{}', which is not in the "
                           "index",
                           requested, resolved.name);
      safeErrorPrintLn(line);
      json_errors.push_back(std::move(line));
      return finish(false, "alias_target_missing");
    }
    progress(wpm_text("command.wpm.status.package_alias",
                      "wpm: '{}' is provided by '{}'", requested,
                      resolved.name));
    if (json_result != nullptr) (*json_result)["alias_of"] = resolved.name;
  }

  auto state = artifact_install_state(*pkg);
  if (state != "ready" && !refreshed) {
    refreshed = refresh_index_once(opts, "package metadata is not installable");
    if (refreshed) {
      index = load_index(opts.root);
      pkg = find_package(index, package_name);
      if (pkg) state = artifact_install_state(*pkg);
    }
  }
  if (state != "ready") {
    auto line = wpm_text("command.wpm.error.not_installable",
                         "wpm: package is not installable for {}: {}",
                         detect_arch_key(), state);
    safeErrorPrintLn(line);
    json_errors.push_back(std::move(line));
    json_errors.push_back(
        wpm_text("command.wpm.error.fix_index_hint",
                 "wpm: update the source index artifact urls, sha256, and "
                 "files mapping"));
    return finish(false, "not_installable");
  }

  auto artifact = artifact_for_current_arch(*pkg);
  if (!artifact) return finish(false, "error");
  // Packages linked against the MSYS2 runtime need msys-2.0.dll and friends;
  // in a pure Win32 layout they only run where that runtime is reachable.
  // Surface the index's runtime annotation before the user downloads.
  const std::string runtime =
      artifact->value("runtime", pkg->value("runtime", std::string{}));
  if (runtime == "msys" || runtime == "msys2") {
    safeErrorPrintLn(wpm_text(
        "command.wpm.warn.msys_runtime",
        "wpm: note: {} is linked against the MSYS2 runtime (msys-2.0.dll); "
        "it only runs where that runtime is available",
        pkg->value("name", std::string(package_name))));
  }
  std::vector<std::string> preflight_messages;
  auto preflight = preflight_install_destinations(
      opts.root, *artifact, pkg->value("name", std::string(package_name)),
      opts.force, json, json ? &preflight_messages : nullptr);
  if (preflight) {
    if (*preflight == 0) return finish(true, "already_installed");
    for (auto& message : preflight_messages)
      json_errors.push_back(std::move(message));
    return finish(false, "preflight_failed");
  }

  auto downloaded =
      download_artifact(opts.root, pkg->value("name", ""),
                        pkg->value("version", ""), *artifact,
                        opts.verbose, user_forced_proxy(opts), json);
  if (!downloaded) {
    json_errors.push_back(
        wpm_text("command.wpm.error.download_failed_generic",
                 "wpm: failed to download '{}' from every configured URL",
                 pkg->value("name", std::string(package_name))));
    return finish(false, "download_failed");
  }

  fs::path extracted = staging_dir(opts.root) / pkg->value("name", "package");
  std::error_code ec;
  fs::remove_all(extracted, ec);
  fs::create_directories(extracted, ec);

  std::string type = artifact->value("type", "exe");
  if (archive_artifact_type(type)) {
    if (!extract_archive(opts, *downloaded, extracted, type,
                         pkg->value("name", std::string(package_name)),
                         json)) {
      return finish(false, "error");
    }
  } else if (type == "exe") {
    if (!materialize_file(*downloaded, extracted / downloaded->filename(), true,
                          ec)) {
      auto line = wpm_text("command.wpm.error.stage",
                           "wpm: failed to stage exe: {}", ec.message());
      safeErrorPrintLn(line);
      json_errors.push_back(std::move(line));
      return finish(false, "error");
    }
  } else {
    auto line = wpm_text("command.wpm.error.unsupported_type",
                         "wpm: unsupported artifact type: {}", type);
    safeErrorPrintLn(line);
    json_errors.push_back(std::move(line));
    return finish(false, "error");
  }

  // Park every destination before writing anything. A file held by a running
  // process cannot be deleted or overwritten - but it can be *renamed* aside,
  // which is how a package with a live fsmonitor daemon still upgrades - and a
  // destination that cannot even be renamed refuses the install up front, with
  // the culprit named, instead of failing halfway and leaving the package
  // half-updated.
  ReplacementStaging staging;
  if (!opts.dry_run) {
    staging = stage_replacements(
        extracted, opts.root, *artifact,
        pkg->value("name", std::string(package_name)), *pkg);
    if (!staging.blocked.empty()) {
      std::string detail;
      for (const auto& item : staging.blocked) {
        detail += "\n  " + item.target.string();
        if (item.holders.empty()) {
          detail += "\n      (held by a process that cannot be named)";
        }
        for (const auto& holder : item.holders)
          detail += "\n      running: " + holder;
      }
      auto line = wpm_text(
          "command.wpm.error.files_in_use",
          "wpm: {} file(s) are in use and cannot be replaced; close the listed "
          "programs (a running git, an editor's git integration, a fsmonitor "
          "daemon) and retry:{}",
          staging.blocked.size(), detail);
      safeErrorPrintLn(line);
      json_errors.push_back(line);
      return finish(false, "files_in_use");
    }
  }
  const bool shim_layout = artifact_layout(*artifact) == "shim";
  // Reconcile the previous install before laying the new payload down, so a
  // renamed/removed file cannot survive as an inert leftover.
  prune_superseded_install(opts.root, pkg->value("name", std::string(package_name)),
                           *pkg, *artifact, extracted, opts.dry_run, opts.verbose);
  progress(wpm_text("command.wpm.status.installing_files",
                    "wpm: installing files..."));
  if (!copy_artifact_files(
          extracted, opts.root, *artifact, opts.force, opts.dry_run,
          pkg->value("name", std::string(package_name)), json)) {
    json_errors.push_back(
        wpm_text("command.wpm.error.copy_failed",
                 "wpm: failed to install one or more files for '{}'",
                 pkg->value("name", std::string(package_name))));
    return finish(false, "error");
  }
  if (shim_layout && !opts.dry_run) {
    cleanup_legacy_flat_artifacts(opts.root, extracted, *artifact, *pkg, json);
  }
  if (shim_layout) {
    if (!create_package_shims(opts.root, *pkg, opts.force, opts.dry_run,
                              json)) {
      json_errors.push_back(
          wpm_text("command.wpm.error.shim_failed",
                   "wpm: failed to create command shims for '{}'",
                   pkg->value("name", std::string(package_name))));
      return finish(false, "error");
    }
  }
  if (!create_package_aliases(opts.root, *pkg, opts.force, opts.dry_run,
                              json)) {
    json_errors.push_back(
        wpm_text("command.wpm.error.alias_failed",
                 "wpm: failed to create command aliases for '{}'",
                 pkg->value("name", std::string(package_name))));
    return finish(false, "error");
  }
  if (opts.dry_run) {
    progress(wpm_text("command.wpm.status.install_dry_run",
                      "wpm: dry-run complete; would install {}",
                      pkg->value("name", std::string(package_name))));
    return finish(true, "would_install");
  }
  // The host PATH points at <root>/bin, not <root>/usr/bin (that directory
  // carries hundreds of tools and stays off PATH): give every command of this
  // package an entry link there, as a hardlink to the payload binary so the
  // cost is zero and no launcher process is involved (unixwin/niubash#376).
  if (!create_package_entry_links(opts.root, *pkg, *artifact, opts.force,
                                  opts.dry_run, json)) {
    json_errors.push_back(
        wpm_text("command.wpm.error.entry_link_failed",
                 "wpm: failed to create entry links for '{}'",
                 pkg->value("name", std::string(package_name))));
    return finish(false, "error");
  }
  write_install_receipt(opts.root, *pkg, *artifact);
  discard_parked(staging, opts.verbose);
  // The extraction directory has served its purpose and would otherwise keep a
  // second copy of the payload - and, historically, the inode the PATH entry
  // pointed at - alive under a directory that reads as transient.
  std::error_code prune_ec;
  fs::remove_all(extracted, prune_ec);
  if (prune_ec && opts.verbose)
    safeErrorPrintLn("wpm: note: could not prune " + extracted.string() + ": " +
                     prune_ec.message());
  // The success line is the only confirmation a plain install prints, so it
  // carries the name, the version and the primary destination (#1363: a
  // bare "installed <name>" left the user unable to tell what landed where).
  const std::string installed_name =
      pkg->value("name", std::string(package_name));
  std::string installed_dest = opts.root.string();
  if (auto destinations =
          artifact_destination_paths(opts.root, *artifact, installed_name);
      destinations && !destinations->empty()) {
    installed_dest = destinations->front().string();
  }
  progress(wpm_text("command.wpm.status.installed",
                    "wpm: installed {} {} -> {}", installed_name,
                    pkg->value("version", ""), installed_dest));
  return finish(true, "installed");
}

auto install_packages(const Options& opts,
                      std::span<const std::string_view> packages) -> int {
  int failed = 0;
  nlohmann::json results = nlohmann::json::array();
  // [bundle] expand `installs: [...]` entries once up front: the bundle name
  // itself never reaches install_package, members dedupe order-preserving,
  // and already-installed members take the benign already_installed path.
  // Expansion reads the index view install_package resolves through, so
  // when a requested name is missing from the local index, refresh once
  // first — the same first move install_package makes for a single name —
  // and a bundle (or package) only a fetched source carries still
  // resolves. Names still missing after the refresh pass through and fail
  // inside install_package with its canonical diagnostic.
  std::optional<std::vector<std::string>> expanded;
  {
    auto index = load_index(opts.root);
    for (const auto package : packages) {
      if (find_package(index, package)) continue;
      if (refresh_index_once(opts, "package not found in local index"))
        index = load_index(opts.root);
      break;
    }
    expanded = expand_package_bundles(index, packages);
  }
  if (!expanded) {
    // A bundle cycle / missing member / nesting overflow: report the named
    // bundle(s) as failed instead of half-installing.
    for (const auto package : packages) {
      if (opts.json) {
        nlohmann::json result = {{"name", std::string(package)},
                                 {"status", "error"},
                                 {"dry_run", opts.dry_run},
                                 {"errors", nlohmann::json::array()}};
        results.push_back(std::move(result));
      }
      ++failed;
    }
    if (opts.json) {
      nlohmann::json payload = {
          {"schema", 1}, {"results", std::move(results)}, {"failed", failed}};
      safePrintLn(payload.dump(2));
    }
    return 1;
  }
  std::vector<std::string_view> expanded_views(expanded->begin(),
                                               expanded->end());
  packages = expanded_views;
  for (const auto package : packages) {
    nlohmann::json result;
    if (install_package(opts, package, opts.json ? &result : nullptr) != 0) {
      ++failed;
    }
    if (opts.json) {
      if (!result.is_object()) {
        result = {{"name", std::string(package)},
                  {"status", "error"},
                  {"dry_run", opts.dry_run},
                  {"errors", nlohmann::json::array()}};
      }
      results.push_back(std::move(result));
    }
  }
  // The portable-install moment (#2013): the packages are on disk and
  // their entry links are in <root>/bin - make sure that directory is on
  // the user PATH, or the commands stay unreachable outside a niu session.
  // (install_from_manifest and restore funnel through here as well.)
  const bool any_installed = failed < static_cast<int>(packages.size());
  std::optional<UserPathOutcome> path_outcome;
  if (any_installed)
    path_outcome = ensure_user_path_entry(opts, !opts.no_path);
  if (opts.json) {
    nlohmann::json payload = {
        {"schema", 1}, {"results", std::move(results)}, {"failed", failed}};
    if (path_outcome) report_user_path(opts, *path_outcome, &payload);
    safePrintLn(payload.dump(2));
    return failed == 0 ? 0 : 1;
  }
  if (path_outcome) report_user_path(opts, *path_outcome, nullptr);
  if (packages.size() > 1) {
    safePrintLn(wpm_text("command.wpm.status.install_summary",
                         "wpm: install summary: requested={} failed={}",
                         packages.size(), failed));
  }
  return failed == 0 ? 0 : 1;
}

auto strip_manifest_comment(std::string_view line) -> std::string_view {
  bool in_string = false;
  for (size_t i = 0; i < line.size(); ++i) {
    if (line[i] == '"') in_string = !in_string;
    if (line[i] == '#' && !in_string) return line.substr(0, i);
  }
  return line;
}

auto parse_toml_string_array(std::string_view value)
    -> std::optional<std::vector<std::string>> {
  std::vector<std::string> items;
  size_t i = 0;
  while (i < value.size()) {
    if (value[i] == '"') {
      std::string out;
      size_t j = i + 1;
      bool closed = false;
      while (j < value.size()) {
        if (value[j] == '\\' && j + 1 < value.size() &&
            (value[j + 1] == '"' || value[j + 1] == '\\')) {
          out += value[j + 1];
          j += 2;
          continue;
        }
        if (value[j] == '"') {
          closed = true;
          ++j;
          break;
        }
        out += value[j++];
      }
      if (!closed) return std::nullopt;
      items.push_back(std::move(out));
      i = j;
      continue;
    }
    if (value[i] == ']') break;
    ++i;
  }
  return items;
}

auto unquote_toml_string(std::string_view token) -> std::optional<std::string> {
  token = trim_ascii(std::string(token));
  if (token.size() < 2 || token.front() != '"' || token.back() != '"') {
    return std::nullopt;
  }
  auto items = parse_toml_string_array(token);
  if (!items || items->size() != 1) return std::nullopt;
  return std::move((*items)[0]);
}

// Minimal manifest reader for `wpm install --from`. Accepts either JSON
// {"packages": {"wpm": ["a", "b"]}} or a TOML subset with a [packages]
// section declaring wpm = ["a", "b"] (single or multiline array).
auto parse_wpm_manifest(std::string_view text)
    -> std::optional<std::vector<std::string>> {
  auto trimmed_text = trim_ascii(std::string(text));
  if (!trimmed_text.empty() && trimmed_text.front() == '{') {
    auto parsed = parse_json_text(trimmed_text);
    if (!parsed) return std::nullopt;
    if (parsed->contains("packages") && (*parsed)["packages"].is_object() &&
        (*parsed)["packages"].contains("wpm") &&
        (*parsed)["packages"]["wpm"].is_array()) {
      std::vector<std::string> items;
      for (const auto& item : (*parsed)["packages"]["wpm"]) {
        if (item.is_string()) items.push_back(item.get<std::string>());
      }
      return items;
    }
    return std::nullopt;
  }

  std::vector<std::string> items;
  bool in_packages = false;
  bool found = false;
  bool saw_structure = false;
  std::string pending_key;
  std::string pending_value;

  auto finish_array = [&](std::string_view value) -> bool {
    auto parsed_items = parse_toml_string_array(value);
    if (!parsed_items) return false;
    if (pending_key == "wpm" && in_packages) {
      for (auto& item : *parsed_items) items.push_back(std::move(item));
      found = true;
    }
    pending_key.clear();
    pending_value.clear();
    return true;
  };

  std::istringstream in{std::string(text)};
  std::string line;
  while (std::getline(in, line)) {
    auto content = trim_ascii(std::string(strip_manifest_comment(line)));
    if (content.empty()) continue;

    if (content.front() == '[' && content.back() == ']' &&
        pending_key.empty()) {
      auto section = trim_ascii(content.substr(1, content.size() - 2));
      in_packages = section == "packages";
      saw_structure = true;
      continue;
    }

    auto eq = content.find('=');
    if (eq == std::string::npos) continue;
    saw_structure = true;

    if (!pending_key.empty()) {
      pending_value += " " + content;
      if (content.find(']') != std::string::npos) {
        if (!finish_array(pending_value)) return std::nullopt;
      }
      continue;
    }

    std::string key = trim_ascii(content.substr(0, eq));
    std::string value = trim_ascii(content.substr(eq + 1));
    if (value.find('[') == std::string::npos) {
      if (key == "wpm" && in_packages) {
        if (auto single = unquote_toml_string(value)) {
          items.push_back(std::move(*single));
          found = true;
        }
      }
      continue;
    }
    pending_key = key;
    pending_value = value.substr(value.find('[') + 1);
    if (pending_value.find(']') != std::string::npos) {
      if (!finish_array(pending_value)) return std::nullopt;
    }
  }
  if (found) return items;
  // Plain package list (one name per line, as written by `wpm export
  // --plain`) is accepted as a fallback when no TOML/JSON structure exists.
  if (saw_structure) return std::nullopt;
  for (const auto& raw_line : std::views::split(std::string(text), '\n')) {
    auto entry = trim_ascii(std::string(raw_line.begin(), raw_line.end()));
    if (entry.empty() || entry.starts_with('#')) continue;
    items.push_back(std::move(entry));
  }
  return items.empty() ? std::nullopt : std::optional{std::move(items)};
}

auto install_from_manifest(const Options& opts, const std::string& from)
    -> int {
  std::string text;
  if (starts_with_ci(from, "http://") || starts_with_ci(from, "https://") ||
      starts_with_ci(from, "file://")) {
    auto result = http_get(from,
                           wpm_text("command.wpm.status.fetching_manifest",
                                    "wpm: fetching manifest from {}", from),
                           5, user_forced_proxy(opts),
                           loopback_fallback_allowed(opts.root));
    if (!result.ok) {
      safeErrorPrintLn(wpm_text("command.wpm.error.manifest_fetch",
                                "wpm: failed to fetch manifest '{}': {}", from,
                                result.error));
      return 1;
    }
    text.assign(reinterpret_cast<const char*>(result.data.data()),
                result.data.size());
  } else {
    std::ifstream in{fs::path(from), std::ios::binary};
    if (!in.is_open()) {
      safeErrorPrintLn(wpm_text("command.wpm.error.manifest_open",
                                "wpm: cannot open manifest '{}'", from));
      return 1;
    }
    text.assign(std::istreambuf_iterator<char>(in),
                std::istreambuf_iterator<char>());
  }

  auto packages = parse_wpm_manifest(text);
  if (!packages || packages->empty()) {
    safeErrorPrintLn(wpm_text("command.wpm.error.manifest_empty",
                              "wpm: manifest '{}' has no [packages] wpm list",
                              from));
    return 1;
  }

  std::vector<std::string_view> views;
  views.reserve(packages->size());
  for (const auto& package : *packages) views.push_back(package);
  return install_packages(opts, views);
}

/// Where the detached update helper writes what it did. Its output used to be
/// discarded, which made every failure in the self-update path invisible -
/// including the one that leaves a command link on the previous image
/// (unixwin/WinuxCmd#1206).
auto update_log_path(const fs::path& root) -> fs::path {
  SYSTEMTIME now{};
  GetLocalTime(&now);
  char stamp[32];
  std::snprintf(stamp, sizeof(stamp), "%04u%02u%02u-%02u%02u%02u",
                now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute,
                now.wSecond);
  return state_dir(root) / "logs" /
         ("self-update-" + std::string(stamp) + "-" +
          std::to_string(GetCurrentProcessId()) + ".log");
}

/// Keep the newest few update logs; each one is small and they are only read
/// when something went wrong.
void prune_update_logs(const fs::path& root, size_t keep) {
  std::error_code ec;
  const fs::path dir = state_dir(root) / "logs";
  std::vector<fs::path> logs;
  for (const auto& entry : fs::directory_iterator(
           dir, fs::directory_options::skip_permission_denied, ec)) {
    const auto name = entry.path().filename().string();
    if (name.rfind("self-update-", 0) == 0 && entry.path().extension() == ".log")
      logs.push_back(entry.path());
  }
  if (logs.size() <= keep) return;
  std::sort(logs.begin(), logs.end());  // timestamped names sort chronologically
  for (size_t i = 0; i + keep < logs.size(); ++i) {
    std::error_code remove_ec;
    fs::remove(logs[i], remove_ec);
  }
}

auto launch_apply_update(const fs::path& staged_exe, const fs::path& root,
                         DWORD parent_pid,
                         const std::optional<fs::path>& staged_forwarder,
                         bool machine_lock)
    -> bool {
  std::wstring cmd = quote(staged_exe) + L" wpm -- __apply-update --root " +
                     quote(root) + L" --payload " + quote(staged_exe) +
                     L" --parent " + std::to_wstring(parent_pid);
  if (staged_forwarder)
    cmd += L" --forwarder " + quote(*staged_forwarder);
  // A machine-scope update tells the helper to take the §6.4 write
  // lock itself before it swaps anything (see apply_update).
  if (machine_lock) cmd += L" --machine-lock 1";

  // Give the detached helper somewhere to speak: everything it prints - and
  // anything it fails at - goes to this log instead of nowhere.
  std::error_code log_ec;
  const fs::path log = update_log_path(root);
  fs::create_directories(log.parent_path(), log_ec);
  SECURITY_ATTRIBUTES inherit{};
  inherit.nLength = sizeof(inherit);
  inherit.bInheritHandle = TRUE;
  HANDLE log_handle =
      CreateFileW(log.wstring().c_str(), FILE_APPEND_DATA,
                  FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, OPEN_ALWAYS,
                  FILE_ATTRIBUTE_NORMAL, nullptr);

  STARTUPINFOW si{};
  si.cb = sizeof(si);
  if (log_handle != INVALID_HANDLE_VALUE) {
    si.dwFlags |= STARTF_USESTDHANDLES;
    si.hStdOutput = log_handle;
    si.hStdError = log_handle;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
  }
  PROCESS_INFORMATION pi{};
  BOOL ok = CreateProcessW(staged_exe.wstring().c_str(), cmd.data(), nullptr,
                           nullptr, log_handle != INVALID_HANDLE_VALUE ? TRUE : FALSE,
                           CREATE_NO_WINDOW, nullptr, root.wstring().c_str(), &si,
                           &pi);
  if (log_handle != INVALID_HANDLE_VALUE) CloseHandle(log_handle);
  if (!ok) {
    safeErrorPrintLn("wpm: failed to launch update helper: " +
                     win32_error_text(GetLastError()));
    return false;
  }
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);
  prune_update_logs(root, 3);
  if (log_handle != INVALID_HANDLE_VALUE) {
    safePrintLn(wpm_text("command.wpm.status.update_log",
                         "wpm: update helper log: {}", log.string()));
  }
  return true;
}

/// Reclaim staging trees from core updates that finished long ago.
/// The operation that owns a tree removes what it can when it ends;
/// this sweep (by age, never by name alone) collects what an
/// interrupted run left behind without touching a live helper's tree.
auto prune_stale_update_staging(const fs::path& root) -> void {
  std::error_code ec;
  const auto dir = staging_dir(root);
  const auto now = fs::file_time_type::clock::now();
  for (const auto& entry : fs::directory_iterator(
           dir, fs::directory_options::skip_permission_denied, ec)) {
    const auto name = entry.path().filename().string();
    if (name.rfind("winuxcmd-update-", 0) != 0) continue;
    std::error_code time_ec;
    const auto written = fs::last_write_time(entry.path(), time_ec);
    if (time_ec || now - written < std::chrono::hours(24)) continue;
    std::error_code remove_ec;
    fs::remove_all(entry.path(), remove_ec);
  }
}

/// `wpm update winuxcmd`. Downloads and stages the new image under an
/// operation-specific staging directory, then hands the swap to the
/// detached __apply-update helper. For a machine-scope update the caller
/// passes the §6.4 write lock it holds; the lock is an OS lock, so it is
/// released when this process exits, and the helper takes its own lock
/// (see apply_update) before it touches the root. A payload too old to
/// know the handoff flag therefore cannot strand the lock — it simply
/// runs unlocked, exactly like a pre-§6.4 build — and every earlier
/// failure leaves the lock with the caller, whose destructor releases
/// it.
auto update_winuxcmd(const Options& opts, MachineWriteLock* lock) -> int {
  if (!refresh_index_once(opts,
                          "checking for latest winuxcmd package metadata")) {
    return 1;
  }

  auto index = load_index(opts.root);
  auto pkg = find_package(index, "winuxcmd");
  if (!pkg) {
    safeErrorPrintLn(wpm_text("command.wpm.error.core_missing",
                              "wpm: winuxcmd package missing after index "
                              "update"));
    return 1;
  }

  auto state = artifact_install_state(*pkg);
  if (state != "ready") {
    safeErrorPrintLn(wpm_text("command.wpm.error.not_installable",
                              "wpm: package is not installable for {}: {}",
                              detect_arch_key(), state));
    return 1;
  }

  auto artifact = artifact_for_current_arch(*pkg);
  if (!artifact) return 1;
  auto downloaded = download_artifact(
      opts.root, "winuxcmd", pkg->value("version", ""), *artifact,
      opts.verbose, user_forced_proxy(opts), opts.json);
  if (!downloaded) return 1;

  // Stage under an operation-specific directory (§6.4:
  // `<root>\.wpm\staging\<op-id\>`) so concurrent or interrupted
  // operations never share an extraction tree.
  const std::string op_id =
      "winuxcmd-update-" + std::to_string(GetCurrentProcessId()) + "-" +
      std::to_string(std::chrono::steady_clock::now()
                         .time_since_epoch()
                         .count());
  prune_stale_update_staging(opts.root);
  fs::path extracted = staging_dir(opts.root) / op_id;
  std::error_code ec;
  fs::remove_all(extracted, ec);
  fs::create_directories(extracted, ec);
  // Every failure before the helper launch reclaims this operation's
  // staging tree; after a successful launch the helper owns it.
  auto abandon_staging = [&]() {
    std::error_code remove_ec;
    fs::remove_all(extracted, remove_ec);
  };

  std::string type = artifact->value("type", "zip");
  if (archive_artifact_type(type)) {
    if (!extract_archive(opts, *downloaded, extracted, type, "winuxcmd",
                         opts.json)) {
      abandon_staging();
      return 1;
    }
  } else if (type == "exe") {
    fs::copy_file(*downloaded, extracted / "winuxcmd.exe",
                  fs::copy_options::overwrite_existing, ec);
    if (ec) {
      safeErrorPrintLn(wpm_text("command.wpm.error.stage_core",
                                "wpm: failed to stage winuxcmd.exe: {}",
                                ec.message()));
      abandon_staging();
      return 1;
    }
  } else {
    safeErrorPrintLn(wpm_text("command.wpm.error.unsupported_type",
                              "wpm: unsupported artifact type: {}", type));
    abandon_staging();
    return 1;
  }

  auto staged_exe = find_file_recursive(extracted, "winuxcmd.exe");
  if (!staged_exe) {
    safeErrorPrintLn(wpm_text("command.wpm.error.staged_missing",
                              "wpm: staged winuxcmd.exe not found"));
    abandon_staging();
    return 1;
  }

  // The release carries the package-shim forwarder next to the image (the
  // install rules put both into usr/bin). The index `files` mapping may not
  // list it yet, so self-update stages it explicitly: without this, an updated
  // installation keeps paying the old winuxcmd dispatcher for every
  // `layout: shim` command (unixwin/WinuxCmd#1207).
  const auto staged_forwarder =
      find_file_recursive(extracted, "winuxcmd-shim.exe");

  if (opts.dry_run) {
    safePrintLn(wpm_text("command.wpm.status.update_dry_run",
                         "wpm: dry-run: would apply update from {}",
                         staged_exe->string()));
    abandon_staging();
    return 0;
  }

  if (!launch_apply_update(*staged_exe, opts.root, GetCurrentProcessId(),
                           staged_forwarder, lock != nullptr)) {
    abandon_staging();
    return 1;
  }
  // The caller's lock (when any) stays held until this process exits;
  // the helper takes its own OS lock before it starts swapping, so the
  // two never write at once and no lock state outlives either process.

  safePrintLn(wpm_text("command.wpm.status.update_staged",
                       "wpm: update staged; helper will replace winuxcmd "
                       "after exit"));
  return 0;
}

auto parse_hidden_value(std::span<const std::string_view> args,
                        std::string_view name) -> std::string {
  for (size_t i = 0; i + 1 < args.size(); ++i) {
    if (args[i] == name) return std::string(args[i + 1]);
  }
  return {};
}

/// Keep the newest few rollback copies. Every update writes one and nothing
/// ever pruned them, so a machine that has taken a handful of updates carries
/// every image it ever ran (unixwin/WinuxCmd#1208). The names carry a pid, not
/// a timestamp, so order by write time.
void prune_update_backups(const fs::path& root, size_t keep) {
  // Both rollback copies an update writes: the image itself and the
  // package-shim forwarder. Each family is pruned to `keep` newest.
  for (const std::string_view prefix :
       {"winuxcmd-before-update-", "winuxcmd-shim-before-update-"}) {
    std::error_code ec;
    std::vector<std::pair<fs::file_time_type, fs::path>> backups;
    for (const auto& entry : fs::directory_iterator(
             backup_dir(root), fs::directory_options::skip_permission_denied,
             ec)) {
      const auto name = entry.path().filename().string();
      if (name.rfind(prefix, 0) != 0) continue;
      std::error_code time_ec;
      const auto written = fs::last_write_time(entry.path(), time_ec);
      if (time_ec) continue;
      backups.emplace_back(written, entry.path());
    }
    if (backups.size() <= keep) continue;
    std::sort(backups.begin(), backups.end());
    for (size_t i = 0; i + keep < backups.size(); ++i) {
      std::error_code remove_ec;
      fs::remove(backups[i].second,
                 remove_ec);  // best effort: a held image stays
    }
  }
}

auto unique_update_backup_path(const fs::path& root) -> fs::path {
  fs::path dir = backup_dir(root);
  std::string stem =
      "winuxcmd-before-update-" + std::to_string(GetCurrentProcessId());
  fs::path candidate = dir / (stem + ".exe");
  std::error_code ec;
  for (int suffix = 1; fs::exists(candidate, ec); ++suffix) {
    candidate = dir / (stem + "-" + std::to_string(suffix) + ".exe");
    ec.clear();
  }
  return candidate;
}

/// Rebuild every command link onto the image that is now in place, then check
/// that they all moved. A single name left behind runs the previous build
/// forever, so the second attempt is deliberate and the residual names are
/// reported (unixwin/WinuxCmd#1206). The output lands in the helper's log.
auto finish_update(const fs::path& root,
                   std::vector<std::string>* stale_out) -> int {
  int rc = rebuild_links(root, true, false, false);
  auto stale = stale_command_links(root);
  if (stale.empty()) {
    if (stale_out) stale_out->clear();
    return rc;
  }
  safeErrorPrintLn(wpm_text("command.wpm.status.links_retry",
                            "wpm: {} command link(s) still point at the "
                            "previous winuxcmd.exe; relinking once more",
                            stale.size()));
  rebuild_links(root, true, false, true);
  stale = stale_command_links(root);
  if (stale_out) *stale_out = stale;
  if (stale.empty()) return rc;
  safeErrorPrintLn(wpm_text("command.wpm.error.links_left_stale",
                            "wpm: update finished with {} command link(s) on "
                            "the previous winuxcmd.exe:",
                            stale.size()));
  for (const auto& name : stale)
    safeErrorPrintLn("  " + (canonical_bin_dir(root) / exe_suffix(name)).string());
  safeErrorPrintLn(
      "wpm: 'wpm links rebuild --force' retries them from the installed image");
  return 1;
}

auto apply_update(std::span<const std::string_view> args) -> int {
  fs::path root = parse_hidden_value(args, "--root");
  fs::path payload = parse_hidden_value(args, "--payload");
  std::string parent_text = parse_hidden_value(args, "--parent");
  fs::path forwarder = parse_hidden_value(args, "--forwarder");
  if (root.empty() || payload.empty() || parent_text.empty()) {
    safeErrorPrintLn("wpm: invalid apply-update invocation");
    return 1;
  }

  // A machine-scope update (§6.4/§6.5) is marked with --machine-lock:
  // this helper takes the §6.4 OS write lock itself before it touches
  // the root and holds it to the end. The parent held the same lock
  // while staging; it is released when the parent exits, which this
  // helper's acquisition outlasts, so the swap stays serialised. A
  // helper too old to take the lock simply runs unlocked — no lock
  // state can be stranded either way, because the lock is released by
  // the OS when its holder exits.
  const bool machine_op = !parse_hidden_value(args, "--machine-lock").empty();
  std::optional<MachineWriteLock> held_lock;
  if (machine_op) {
    held_lock =
        acquire_machine_write_lock(root, std::chrono::seconds(120));
    if (!held_lock) return 1;
  }

  // This helper runs out of the operation's private staging tree; on
  // the way out, reclaim it. The running image itself cannot be
  // deleted, so its file may survive until the next update's stale
  // sweep — everything else goes now.
  struct StagingCleanup {
    fs::path dir;
    ~StagingCleanup() {
      if (dir.empty()) return;
      std::error_code ec;
      fs::remove_all(dir, ec);
    }
  };
  StagingCleanup staging_cleanup;
  {
    fs::path dir = payload.parent_path();
    while (!dir.empty() &&
           dir.filename().string().rfind("winuxcmd-update-", 0) != 0 &&
           dir.has_parent_path() && dir.parent_path() != dir)
      dir = dir.parent_path();
    if (!dir.empty() &&
        dir.filename().string().rfind("winuxcmd-update-", 0) == 0)
      staging_cleanup.dir = dir;
  }

  DWORD parent_pid = static_cast<DWORD>(std::stoul(parent_text));
  HANDLE parent = OpenProcess(SYNCHRONIZE, FALSE, parent_pid);
  if (parent) {
    WaitForSingleObject(parent, 30000);
    CloseHandle(parent);
  }

  // Land the staged package-shim forwarder in usr\\bin before the links are
  // rebuilt: the rebuild is what points `layout: shim` commands at it, so the
  // image swap alone would leave every shim on the old dispatcher
  // (unixwin/WinuxCmd#1207). Best effort - a failure here is reported, but the
  // image update itself still stands. A replaced forwarder is backed up
  // first, so a §6.5 abort can put it back with the image it belongs to.
  bool forwarder_replaced = false;
  bool forwarder_had_previous = false;
  fs::path forwarder_backup;
  auto install_forwarder = [&]() {
    std::error_code forwarder_ec;
    if (forwarder.empty() ||
        !fs::is_regular_file(forwarder, forwarder_ec) || forwarder_ec)
      return;
    const fs::path destination = canonical_bin_dir(root) / "winuxcmd-shim.exe";
    if (fs::exists(destination, forwarder_ec) &&
        files_equal(forwarder, destination))
      return;
    // The shim may be mid-run somewhere; unlink the name first, like the image
    // swap does, instead of writing over it. The rollback copy is made
    // *before* the old name goes away: if the backup fails, the old
    // forwarder stays exactly where it was.
    if (fs::exists(destination, forwarder_ec)) {
      forwarder_had_previous = true;
      forwarder_backup =
          backup_dir(root) / ("winuxcmd-shim-before-update-" +
                              std::to_string(GetCurrentProcessId()) + ".exe");
      std::error_code backup_ec;
      fs::create_directories(backup_dir(root), backup_ec);
      fs::copy_file(destination, forwarder_backup,
                    fs::copy_options::overwrite_existing, backup_ec);
      if (backup_ec) {
        safeErrorPrintLn("wpm: failed to back up winuxcmd-shim.exe: " +
                         backup_ec.message());
        forwarder_had_previous = false;
        return;
      }
      delete_file_name(destination);
    }
    fs::create_directories(destination.parent_path(), forwarder_ec);
    fs::copy_file(forwarder, destination, fs::copy_options::overwrite_existing,
                  forwarder_ec);
    if (forwarder_ec) {
      safeErrorPrintLn("wpm: failed to install winuxcmd-shim.exe: " +
                       forwarder_ec.message());
      // The old name is already gone; put the previous forwarder back
      // rather than leaving the canonical name missing.
      if (forwarder_had_previous) {
        std::error_code restore_ec;
        fs::copy_file(forwarder_backup, destination,
                      fs::copy_options::overwrite_existing, restore_ec);
        if (restore_ec)
          safeErrorPrintLn("wpm: failed to restore winuxcmd-shim.exe: " +
                           restore_ec.message());
      }
      return;
    }
    forwarder_replaced = true;
    safePrintLn("wpm: installed the package-shim forwarder " +
                destination.string());
  };

  /// Put the previous forwarder back. Reports whether the canonical
  /// name now holds the previous forwarder (or correctly holds nothing
  /// when there was none). A missing rollback copy is *not* treated as
  /// licence to delete the new file: the working new forwarder stays.
  auto restore_forwarder = [&]() -> bool {
    if (!forwarder_replaced) return true;
    const fs::path destination = canonical_bin_dir(root) / "winuxcmd-shim.exe";
    std::error_code ec;
    if (forwarder_had_previous && !fs::exists(forwarder_backup, ec)) {
      safeErrorPrintLn("wpm: no usable backup of winuxcmd-shim.exe; "
                       "keeping the installed forwarder");
      return false;
    }
    if (fs::exists(destination, ec)) delete_file_name(destination);
    if (!forwarder_had_previous) return true;
    fs::copy_file(forwarder_backup, destination,
                  fs::copy_options::overwrite_existing, ec);
    if (ec) {
      safeErrorPrintLn("wpm: failed to restore winuxcmd-shim.exe: " +
                       ec.message());
      return false;
    }
    return true;
  };

  std::error_code ec;
  fs::create_directories(backup_dir(root), ec);
  // Keep one earlier rollback here, before this run writes its own: the fresh
  // copy below then leaves exactly two in the directory, which is the bound
  // #1208 accepts, and a swap that fails halfway still has a usable image to
  // restore from.
  prune_update_backups(root, 1);
  fs::path target = canonical_winuxcmd_path(root);
  fs::path backup = unique_update_backup_path(root);
  if (fs::exists(target, ec)) {
    fs::copy_file(target, backup, fs::copy_options::none, ec);
    if (ec) {
      safeErrorPrintLn("wpm: failed to backup winuxcmd.exe: " + ec.message());
      return 1;
    }
  }

  // Finish the update, with the §6.5 occupancy rule for machine-scope
  // updates: if a command link is still held by another session and
  // cannot be swapped, the update aborts and rolls back — the previous
  // image and forwarder go back and the links are rebuilt onto them —
  // leaving the old, consistent root in place (acceptance A8). Other
  // updates keep the report-and-continue behaviour of finish_update.
  auto complete_update = [&]() -> int {
    std::vector<std::string> stale;
    const int rc = finish_update(root, &stale);
    if (stale.empty() || !machine_op) return rc;
    // §6.5 abort. Nothing here has been restored yet, so say only what
    // is true so far; the restored claim is made after the rollback
    // below actually succeeds.
    safeErrorPrintLn(wpm_text(
        "command.wpm.error.update_aborted_in_use",
        "wpm: update aborted: {} command link(s) are still in use by "
        "other sessions and could not be replaced",
        stale.size()));
    for (const auto& name : stale)
      safeErrorPrintLn(
          "  " + (canonical_bin_dir(root) / exe_suffix(name)).string());
    safeErrorPrintLn(wpm_text(
        "command.wpm.error.update_aborted_retry",
        "wpm: close all niu sessions and retry 'wpm update winuxcmd "
        "--scope machine'"));
    bool restored = restore_forwarder();
    // Rename-swap the previous image back over the target name, the same
    // way the forward swap replaced it.
    const fs::path staged_restore =
        target.parent_path() /
        (target.stem().wstring() + L".rollback-" +
         std::to_wstring(GetCurrentProcessId()) + target.extension().wstring());
    std::error_code copy_ec;
    fs::copy_file(backup, staged_restore,
                  fs::copy_options::overwrite_existing, copy_ec);
    bool image_restored = false;
    if (!copy_ec && delete_file_name(target)) {
      std::error_code rename_ec;
      fs::rename(staged_restore, target, rename_ec);
      image_restored = !rename_ec;
    }
    if (!image_restored) {
      std::error_code restore_ec;
      fs::copy_file(backup, target, fs::copy_options::overwrite_existing,
                    restore_ec);
      image_restored = !restore_ec;
      if (restore_ec)
        safeErrorPrintLn("wpm: failed to restore backup winuxcmd.exe: " +
                         restore_ec.message());
      std::error_code cleanup_ec;
      fs::remove(staged_restore, cleanup_ec);
    }
    restored = restored && image_restored;
    std::vector<std::string> stale_after;
    finish_update(root, &stale_after);
    if (restored) {
      safeErrorPrintLn(wpm_text(
          "command.wpm.status.update_rollback_restored",
          "wpm: the previous installation has been restored"));
      // Links that still cannot move (their files are held open) do
      // not undo the restore; they are the same retry-later caveat the
      // abort message above already announced.
      if (!stale_after.empty())
        safeErrorPrintLn(wpm_text(
            "command.wpm.status.update_rollback_links_pending",
            "wpm: note: {} command link(s) could not be relinked yet; "
            "run 'wpm links rebuild --force' after closing all niu "
            "sessions",
            stale_after.size()));
    } else {
      safeErrorPrintLn(wpm_text(
          "command.wpm.error.update_rollback_failed",
          "wpm: rollback could not fully restore the previous "
          "installation; check the installation and run 'wpm links "
          "rebuild --force'"));
    }
    return 1;
  };

  // Swap the name instead of overwriting the image in place. usr\bin entries
  // are hardlinks of this one record, and a mapped executable refuses an
  // in-place write ("being used by another process" - the failure that left
  // wpm update winuxcmd stuck with the old version on a live install), while
  // a POSIX unlink of the name always works and keeps already-running
  // processes on the old record. The new image is then moved into place and
  // every command link is rebuilt onto it.
  const fs::path staged_target =
      target.parent_path() /
      (target.stem().wstring() + L".update-" +
       std::to_wstring(GetCurrentProcessId()) + target.extension().wstring());
  std::error_code staged_ec;
  fs::copy_file(payload, staged_target, fs::copy_options::overwrite_existing,
                staged_ec);
  if (staged_ec) {
    safeErrorPrintLn("wpm: failed to stage the updated winuxcmd.exe: " +
                     staged_ec.message());
  } else if (delete_file_name(target)) {
    std::error_code rename_ec;
    fs::rename(staged_target, target, rename_ec);
    if (!rename_ec) {
      install_forwarder();
      return complete_update();
    }
    safeErrorPrintLn("wpm: failed to move the updated winuxcmd.exe into place: " +
                     rename_ec.message());
    // The old name is gone; put a usable image back before giving up.
    std::error_code restore_ec;
    fs::copy_file(backup, target, fs::copy_options::overwrite_existing,
                  restore_ec);
    if (restore_ec)
      safeErrorPrintLn("wpm: failed to restore backup winuxcmd.exe: " +
                       restore_ec.message());
    std::error_code cleanup_ec;
    fs::remove(staged_target, cleanup_ec);
    finish_update(root, nullptr);
    return 1;
  } else {
    std::error_code cleanup_ec;
    fs::remove(staged_target, cleanup_ec);
    safeErrorPrintLn(
        "wpm: could not unlink the old winuxcmd.exe; falling back to an "
        "in-place replace");
  }

  ec.clear();
  fs::copy_file(payload, target, fs::copy_options::overwrite_existing, ec);
  if (ec) {
    safeErrorPrintLn("wpm: failed to replace winuxcmd.exe: " + ec.message());
    std::error_code restore_ec;
    if (fs::exists(backup, ec)) {
      fs::copy_file(backup, target, fs::copy_options::overwrite_existing,
                    restore_ec);
      if (restore_ec) {
        safeErrorPrintLn("wpm: failed to restore backup winuxcmd.exe: " +
                         restore_ec.message());
      }
    }
    finish_update(root, nullptr);
    return 1;
  }
  install_forwarder();
  return complete_update();
}

auto try_fetch_index(const Options& opts, std::string& used_source)
    -> std::optional<nlohmann::json> {
  auto sources = merged_sources(opts.root);
  auto config = load_config(opts.root);
  std::string wanted = opts.source.empty()
                           ? config.value("preferred_source", "auto")
                           : opts.source;

  // Source ordering only; every source is still tried on failure. An explicit
  // preferred_source goes first but the remaining sources stay as fallback —
  // a pinned source that dies (e.g. proxy turned off) must not strand the
  // client without any working index. region=cn always prefers regional
  // sources; region=auto probes the highest-priority source once and prefers
  // regional ones only when it is unreachable.
  if (wanted == "auto") {
    std::string region = config.value("region", "auto");
    bool prefer_cn = region == "cn";
    bool probed_unreachable = false;
    if (region == "auto") {
      bool has_cn = std::ranges::any_of(sources, [](const nlohmann::json& s) {
        return s.value("region", "") == "cn" && s.contains("index_urls") &&
               s["index_urls"].is_array() && !s["index_urls"].empty();
      });
      if (has_cn) {
        for (const auto& source : sources) {
          if (!source.contains("index_urls") ||
              !source["index_urls"].is_array() ||
              source["index_urls"].empty()) {
            continue;
          }
          if (source.value("region", "") == "cn") break;
          const auto& first = source["index_urls"].front();
          if (!first.is_string()) break;
          if (!probe_url(first.get<std::string>(), 3000,
                         user_forced_proxy(opts))) {
            prefer_cn = true;
            probed_unreachable = true;
          }
          break;
        }
      }
    }
    if (prefer_cn) {
      std::stable_partition(sources.begin(), sources.end(),
                            [](const nlohmann::json& s) {
                              return s.value("region", "") == "cn";
                            });
      if (probed_unreachable) {
        safePrintLn(wpm_text(
            "command.wpm.status.prefer_regional_sources",
            "wpm: global index source unreachable; trying regional mirrors "
            "first"));
      }
    }
  } else {
    std::stable_partition(
        sources.begin(), sources.end(),
        [&](const nlohmann::json& s) { return s.value("name", "") == wanted; });
  }

  bool preferred_seen = false;
  bool fallback_notified = false;
  for (const auto& source : sources) {
    std::string name = source.value("name", "");
    if (name.empty()) continue;
    if (wanted != "auto") {
      if (name == wanted) {
        preferred_seen = true;
      } else if (preferred_seen && !fallback_notified) {
        fallback_notified = true;
        safePrintLn(wpm_text(
            "command.wpm.status.preferred_fallback",
            "wpm: preferred source '{}' failed; trying other sources (run "
            "'wpm source use auto' to restore automatic selection)",
            wanted));
      }
    }
    if (!source.contains("index_urls") || !source["index_urls"].is_array())
      continue;
    for (const auto& url_json : source["index_urls"]) {
      if (!url_json.is_string()) continue;
      std::string url = url_json.get<std::string>();
      if (opts.verbose) safePrintLn("wpm: fetching index " + url);
      auto result = http_get(url,
                             wpm_text("command.wpm.status.fetching_index",
                                      "wpm: fetching index from {}", name),
                             5, user_forced_proxy(opts),
                             loopback_fallback_allowed(opts.root));
      if (!result.ok) {
        safeErrorPrintLn("wpm: index fetch failed from " + name + ": " +
                         result.error);
        continue;
      }
      std::string text(reinterpret_cast<const char*>(result.data.data()),
                       result.data.size());
      auto parsed = parse_json_text(text);
      if (!parsed || !parsed->contains("packages")) {
        safeErrorPrintLn("wpm: fetched index is missing packages");
        continue;
      }
      used_source = name;
      return parsed;
    }
  }
  return std::nullopt;
}

auto update_index(const Options& opts, bool json_payload) -> int {
  std::string used_source;
  auto fetched = try_fetch_index(opts, used_source);
  if (!fetched) {
    safeErrorPrintLn(wpm_text("command.wpm.error.no_source",
                              "wpm: no reachable index source"));
    return 1;
  }
  if (!write_text(local_index_path(opts.root), fetched->dump(2))) {
    safeErrorPrintLn(
        wpm_text("command.wpm.error.save_index", "wpm: failed to save index"));
    return 1;
  }
  auto config = load_config(opts.root);
  // Supply-chain ledger (#1176): remember which source produced the index
  // and the hash of the persisted content. The index carries the artifact
  // sha256 values, so a silent content change on a source other than the
  // preferred one is the signature of a poisoned mirror — surface it.
  auto index_hash = sha256_file(local_index_path(opts.root));
  const std::string previous_hash = config.value("last_index_sha256", "");
  const std::string previous_source = config.value("last_success_source", "");
  std::string preferred = opts.source.empty()
                              ? config.value("preferred_source", "auto")
                              : opts.source;
  if (preferred.empty() || preferred == "auto") preferred = previous_source;
  if (index_hash && !previous_hash.empty() && *index_hash != previous_hash &&
      !preferred.empty() && preferred != "auto" && used_source != preferred) {
    safeErrorPrintLn(wpm_text(
        "command.wpm.warn.index_changed_nonpreferred",
        "wpm: warning: index content changed and was fetched from "
        "non-preferred source '{}' (preferred: '{}'); verify this mirror or "
        "re-run 'wpm index update' against the preferred source",
        used_source, preferred));
  }
  config["last_success_source"] = used_source;
  if (index_hash) config["last_index_sha256"] = *index_hash;
  save_config(opts.root, config);
  auto line = wpm_text("command.wpm.status.index_updated",
                       "wpm: index updated from {}", used_source);
  if (json_payload) {
    // `wpm index update --json` prints one machine-readable payload on
    // stdout; the human line moves to stderr (#1156). Auto-refreshes inside
    // other commands pass json_payload=false so they never leak a second
    // JSON document into the caller's stdout stream, while opts.json still
    // routes their human progress to stderr.
    safeErrorPrintLn(line);
    nlohmann::json payload = {{"schema", 1},
                              {"status", "updated"},
                              {"source", used_source},
                              {"index_sha256", index_hash.value_or("")}};
    safePrintLn(payload.dump(2));
    return 0;
  }
  if (opts.json) {
    safeErrorPrintLn(line);
    return 0;
  }
  safePrintLn(line);
  return 0;
}

// Compares locally installed packages against the remote index so users can
// see which packages have newer versions available upstream. Installed
// versions are anchored on install receipts (what wpm actually placed on
// disk), falling back to the local index for pre-receipt installs; available
// versions come from the freshly fetched remote index. Comparing the local
// index copy instead made `outdated` flip to "all up to date" after every
// `index update` even while old files were still installed (#1156).
auto package_is_installed(const fs::path& root, const nlohmann::json& pkg)
    -> bool;

auto list_outdated(const Options& opts) -> int {
  if (opts.scope == "machine" && !scope_layers(opts.root).dual()) {
    print_no_machine_scope_error();
    return 1;
  }
  auto index = load_index(opts.root);
  const auto layers_pre = scope_layers(opts.root);
  std::string used_source;
  // The remote index is fetched with each layer's own source
  // configuration: sources are per-root state, so a package installed
  // from a source configured only in one layer must be checked against
  // that layer's index, not the primary root's.
  auto fetch_versions =
      [&](const fs::path& root,
          std::string& src) -> std::optional<std::map<std::string, std::string>> {
    Options scoped = opts;
    scoped.root = root;
    auto remote = try_fetch_index(scoped, src);
    if (!remote) return std::nullopt;
    std::map<std::string, std::string> versions;
    for (const auto& pkg : package_array(*remote)) {
      std::string name = pkg.value("name", "");
      if (!name.empty()) versions[name] = pkg.value("version", "");
    }
    return versions;
  };
  std::map<std::string, std::string> remote_versions;
  std::map<std::string, std::string> user_remote_versions;
  std::map<std::string, std::string> machine_remote_versions;
  if (!layers_pre.dual()) {
    auto versions = fetch_versions(opts.root, used_source);
    if (!versions) {
      safeErrorPrintLn(winux::i18n::translate(
          "command.wpm.error.outdated_unreachable",
          "wpm: unable to reach an index source; cannot check for updates"));
      return 1;
    }
    remote_versions = *versions;
  } else {
    std::string user_src, machine_src;
    std::optional<std::map<std::string, std::string>> user_v, machine_v;
    if (!layers_pre.user_unavailable && opts.scope != "machine")
      user_v = fetch_versions(layers_pre.user, user_src);
    if (opts.scope != "user")
      machine_v = fetch_versions(*layers_pre.machine, machine_src);
    if (!user_v && !machine_v) {
      safeErrorPrintLn(winux::i18n::translate(
          "command.wpm.error.outdated_unreachable",
          "wpm: unable to reach an index source; cannot check for updates"));
      return 1;
    }
    // A layer whose sources are unreachable borrows the other layer's
    // index rather than reporting its packages up to date by omission.
    user_remote_versions = user_v ? *user_v : *machine_v;
    machine_remote_versions = machine_v ? *machine_v : *user_v;
    used_source = opts.scope == "machine" ? machine_src : user_src;
    if (used_source.empty()) used_source = machine_src;
  }

  // Installed versions come from receipts first (what wpm actually placed on
  // disk), falling back to the local index for pre-receipt installs whose
  // destinations all exist. Comparing the local index copy against the remote
  // one made `outdated` agree with a just-updated index instead of the disk
  // and report "all up to date" while old files were still installed (#1156).
  const auto layers = scope_layers(opts.root);
  std::map<std::string, std::string> installed_versions =
      receipt_install_records(opts.root);
  for (const auto& pkg : package_array(index)) {
    const std::string name = pkg.value("name", "");
    if (name.empty() || name == "winuxcmd") continue;
    if (installed_versions.contains(name)) continue;
    if (!package_is_installed(opts.root, pkg)) continue;
    installed_versions.emplace(name, pkg.value("version", ""));
  }

  // Dual-layer installs (#2018): the effective installed version for
  // reporting is the user layer's whenever a user copy exists — the user
  // layer is what shadows. WPM_SCOPE_PRIORITY never changes this
  // reporting (design-1144-final.md §4.3: the variable's only effect is
  // command-resolution order inside the host session). A user copy that
  // lags the machine layer is reported even when the index agrees with
  // it, because the stale copy keeps shadowing the newer machine
  // payload.
  std::map<std::string, std::string> machine_versions;
  if (layers.dual()) {
    machine_versions = receipt_install_records(*layers.machine);
    auto machine_index = load_index(*layers.machine);
    for (const auto& pkg : package_array(machine_index)) {
      const std::string name = pkg.value("name", "");
      if (name.empty() || name == "winuxcmd") continue;
      if (machine_versions.contains(name)) continue;
      if (!package_is_installed(*layers.machine, pkg)) continue;
      machine_versions.emplace(name, pkg.value("version", ""));
    }
  }
  std::map<std::string, std::string> user_versions;
  if (layers.dual() && !layers.user_unavailable) {
    user_versions = receipt_install_records(layers.user);
    auto user_index = load_index(layers.user);
    for (const auto& pkg : package_array(user_index)) {
      const std::string name = pkg.value("name", "");
      if (name.empty() || name == "winuxcmd") continue;
      if (user_versions.contains(name)) continue;
      if (!package_is_installed(layers.user, pkg)) continue;
      user_versions.emplace(name, pkg.value("version", ""));
    }
  }
  // Which layer each reported package effectively belongs to, so the
  // loop below compares it against that layer's own fetched index.
  std::map<std::string, std::string> installed_layer;
  if (layers.dual()) {
    installed_versions.clear();
    if (opts.scope != "machine")
      for (const auto& [name, version] : user_versions) {
        installed_versions.emplace(name, version);
        installed_layer[name] = "user";
      }
    if (opts.scope != "user")
      for (const auto& [name, version] : machine_versions)
        if (!installed_versions.contains(name)) {
          installed_versions.emplace(name, version);
          installed_layer[name] = "machine";
        }
    if (opts.scope == "machine") installed_versions = machine_versions;
    if (opts.scope == "user") installed_versions = user_versions;
  }

  int checked = 0;
  nlohmann::json outdated = nlohmann::json::array();
  for (const auto& [name, local_version] : installed_versions) {
    ++checked;
    const auto& remote_for_layer =
        layers.dual() ? (installed_layer[name] == "machine"
                             ? machine_remote_versions
                             : user_remote_versions)
                      : remote_versions;
    auto it = remote_for_layer.find(name);
    if (it == remote_for_layer.end()) continue;
    if (it->second.empty() || it->second == local_version) continue;
    // A stale mirror can advertise an older version (or an older packaging
    // revision) than what is installed; only report an update when the remote
    // version actually orders higher. Vendor spellings keep the conservative
    // "difference means update" rule.
    if (auto order = compare_package_versions(name, it->second, local_version);
        order && *order <= 0)
      continue;
    outdated.push_back({{"name", name},
                        {"version", local_version},
                        {"available", it->second}});
    if (!opts.json)
      safePrintLn(wpm_text("command.wpm.status.outdated_available",
                           "wpm: update available: {} {} -> {}", name,
                           local_version, it->second));
  }

  // A user-layer copy behind the machine layer is outdated in place: the
  // fix is `wpm update <pkg>` (refresh the user copy) or removing it so
  // the machine version shows through.
  if (layers.dual() && opts.scope != "machine") {
    for (const auto& [name, user_version] : user_versions) {
      auto it = machine_versions.find(name);
      if (it == machine_versions.end() || it->second.empty() ||
          it->second == user_version)
        continue;
      if (auto order = compare_package_versions(name, it->second, user_version);
          order && *order <= 0)
        continue;
      bool already = false;
      for (const auto& entry : outdated)
        if (entry.value("name", "") == name) already = true;
      if (!already) {
        outdated.push_back({{"name", name},
                            {"version", user_version},
                            {"available", it->second},
                            {"scope", "user"},
                            {"machine_version", it->second}});
      }
      if (!opts.json)
        safePrintLn(wpm_text("command.wpm.status.outdated_shadowed",
                             "wpm: {} {} [user] (machine has {})", name,
                             user_version, it->second));
    }
  }

  if (opts.json) {
    nlohmann::json payload = {{"schema", 1},
                              {"source", used_source},
                              {"checked", checked},
                              {"outdated", std::move(outdated)}};
    safePrintLn(payload.dump(2));
    return 0;
  }
  if (outdated.empty())
    safePrintLn(
        winux::i18n::translate("command.wpm.status.outdated_none",
                               "wpm: all installed packages are up to date"));
  return 0;
}

auto list_links(const Options& opts) -> int {
  auto names = command_names();
  if (opts.json) {
    nlohmann::json commands = nlohmann::json::array();
    for (const auto& name : names) commands.push_back(name);
    nlohmann::json payload = {{"schema", 1},
                              {"bin", canonical_bin_dir(opts.root).string()},
                              {"count", names.size()},
                              {"commands", std::move(commands)}};
    safePrintLn(payload.dump(2));
    return 0;
  }
  for (const auto& name : names) safePrintLn(name);
  return 0;
}

auto print_index_status(const Options& opts) -> int {
  auto index = load_index(opts.root);
  auto packages = package_array(index);
  if (opts.json) {
    nlohmann::json payload = {
        {"schema", 1},
        {"root", opts.root.string()},
        {"local_index", local_index_path(opts.root).string()},
        {"fallback", "builtin"},
        {"version", index.value("version", "unknown")},
        {"updated", index.value("updated", "")},
        {"packages", packages.size()}};
    safePrintLn(payload.dump(2));
    return 0;
  }
  safePrintLn("WPM index");
  safePrintLn("  root: " + opts.root.string());
  safePrintLn("  local: " + local_index_path(opts.root).string());
  safePrintLn("  fallback: builtin");
  safePrintLn("  version: " + index.value("version", "unknown"));
  safePrintLn("  packages: " + std::to_string(packages.size()));
  return 0;
}

auto list_sources(const Options& opts) -> int {
  auto config = load_config(opts.root);
  auto preferred = config.value("preferred_source", "auto");
  auto sources = merged_sources(opts.root);

  if (opts.json) {
    nlohmann::json user_names = nlohmann::json::array();
    if (config.contains("user_sources") && config["user_sources"].is_array()) {
      for (const auto& item : config["user_sources"]) {
        if (item.is_object() && item.contains("name") &&
            item["name"].is_string())
          user_names.push_back(item["name"]);
      }
    }
    nlohmann::json payload = {{"schema", 1},
                              {"preferred", preferred},
                              {"region", config.value("region", "auto")},
                              {"sources", nlohmann::json::array()}};
    for (const auto& source : sources) {
      bool custom = false;
      for (const auto& name : user_names) {
        if (name == source.value("name", "")) custom = true;
      }
      payload["sources"].push_back(
          {{"name", source.value("name", "")},
           {"region", source.value("region", "")},
           {"priority", source.value("priority", 0)},
           {"description", source.value("description", "")},
           {"homepage", source.value("homepage", "")},
           {"index_urls",
            source.contains("index_urls") && source["index_urls"].is_array()
                ? source["index_urls"]
                : nlohmann::json::array()},
           {"custom", custom},
           {"preferred", preferred == source.value("name", "")}});
    }
    safePrintLn(payload.dump(2));
    return 0;
  }

  safePrintLn("WPM sources (preferred: " + preferred +
              ", region: " + config.value("region", "auto") + ")");
  for (const auto& source : sources) {
    std::string name = source.value("name", "");
    std::string region = source.value("region", "");
    size_t urls =
        source.contains("index_urls") && source["index_urls"].is_array()
            ? source["index_urls"].size()
            : 0;
    safePrintLn("  " + name + " region=" + region +
                " urls=" + std::to_string(urls));
    std::string description = source.value("description", "");
    if (!description.empty()) safePrintLn("    " + description);
    if (!opts.verbose) continue;
    std::string homepage = source.value("homepage", "");
    if (!homepage.empty()) safePrintLn("    homepage: " + homepage);
    if (source.contains("index_urls") && source["index_urls"].is_array()) {
      for (const auto& url : source["index_urls"]) {
        if (url.is_string()) safePrintLn("    url: " + url.get<std::string>());
      }
    }
  }
  return 0;
}

auto source_use(const Options& opts, std::string_view name) -> int {
  auto config = load_config(opts.root);
  config["preferred_source"] = std::string(name);
  if (!save_config(opts.root, config)) {
    safeErrorPrintLn("wpm: failed to save source preference");
    return 1;
  }
  safePrintLn("wpm: preferred source set to " + std::string(name));
  return 0;
}

auto source_region(const Options& opts, std::string_view region) -> int {
  if (region != "auto" && region != "global" && region != "cn") {
    safeErrorPrintLn(
        winux::i18n::translate("command.wpm.error.usage.region",
                               "wpm: usage: wpm source region auto|global|cn"));
    return 1;
  }
  auto config = load_config(opts.root);
  config["region"] = std::string(region);
  if (!save_config(opts.root, config)) {
    safeErrorPrintLn(winux::i18n::translate("command.wpm.error.save_region",
                                            "wpm: failed to save region"));
    return 1;
  }
  safePrintLn(wpm_text("command.wpm.status.region_set", "wpm: region set to {}",
                       std::string(region)));
  return 0;
}

auto source_add(const Options& opts, std::string_view name,
                std::string_view url) -> int {
  auto config = load_config(opts.root);
  if (!config.contains("user_sources") || !config["user_sources"].is_array()) {
    config["user_sources"] = nlohmann::json::array();
  }
  config["user_sources"].push_back(nlohmann::json{
      {"name", std::string(name)},
      {"region", "custom"},
      {"priority", 5},
      {"index_urls", nlohmann::json::array({std::string(url)})}});
  if (!save_config(opts.root, config)) {
    safeErrorPrintLn("wpm: failed to save source");
    return 1;
  }
  safePrintLn("wpm: source added: " + std::string(name));
  return 0;
}

// [wpm] remove a user-added source by name.  Built-in sources are
// protected: they are not stored in user_sources and cannot be removed.
auto source_remove(const Options& opts, std::string_view name) -> int {
  auto config = load_config(opts.root);
  if (!config.contains("user_sources") || !config["user_sources"].is_array()) {
    safeErrorPrintLn("wpm: source not found: " + std::string(name));
    return 1;
  }
  auto& sources = config["user_sources"];
  for (auto it = sources.begin(); it != sources.end(); ++it) {
    if (it->is_object() && it->value("name", "") == name) {
      sources.erase(it);
      if (!save_config(opts.root, config)) {
        safeErrorPrintLn("wpm: failed to save source");
        return 1;
      }
      // A removed source can no longer be the active one.
      if (config.contains("preferred_source") &&
          config["preferred_source"].is_string() &&
          config["preferred_source"].get<std::string>() == name) {
        config.erase("preferred_source");
        if (!save_config(opts.root, config)) {
          safeErrorPrintLn("wpm: failed to save source");
          return 1;
        }
      }
      safePrintLn("wpm: source removed: " + std::string(name));
      return 0;
    }
  }
  safeErrorPrintLn("wpm: source not found: " + std::string(name));
  return 1;
}

auto print_package_summary(const nlohmann::json& pkg) -> void {
  std::string version = pkg.value("version", "");
  if (!version.empty()) version = " " + version;
  std::string commands = join_json_string_array(pkg, "commands");
  if (!commands.empty()) commands = " [" + commands + "]";
  std::string category = pkg.value("category", "");
  if (!category.empty()) category = " {" + category + "}";
  safePrintLn("  [" + package_state_label(pkg) + "] " + pkg.value("name", "") +
              version + commands + category + " - " +
              pkg.value("description", ""));
}

auto package_is_installed(const fs::path& root, const nlohmann::json& pkg)
    -> bool {
  if (artifact_install_state(pkg) != "ready") return false;
  auto artifact = artifact_for_current_arch(pkg);
  if (!artifact) return false;
  auto destinations =
      artifact_destination_paths(root, *artifact, pkg.value("name", ""));
  if (!destinations || destinations->empty()) return false;

  for (const auto& dest : *destinations) {
    std::error_code ec;
    if (!fs::exists(dest, ec)) return false;
  }
  return true;
}

auto package_commands_json(const nlohmann::json& pkg) -> nlohmann::json {
  if (pkg.contains("commands") && pkg["commands"].is_array()) {
    return pkg["commands"];
  }
  return nlohmann::json::array();
}

auto package_summary_json(const fs::path& root, const nlohmann::json& pkg)
    -> nlohmann::json {
  nlohmann::json out = {{"name", pkg.value("name", "")},
                        {"version", pkg.value("version", "")},
                        {"kind", pkg.value("kind", "")},
                        {"category", pkg.value("category", "")},
                        {"license", pkg.value("license", "")},
                        {"commands", package_commands_json(pkg)},
                        {"description", pkg.value("description", "")},
                        {"state", package_state_label(pkg)},
                        {"install_state", artifact_install_state(pkg)},
                        {"installed", package_is_installed(root, pkg)}};

  if (auto artifact = artifact_for_current_arch(pkg)) {
    nlohmann::json artifact_json = {
        {"arch", detect_arch_key()},
        {"type", artifact->value("type", "")},
        {"layout", artifact_layout(*artifact)},
        {"runtime",
         artifact->value("runtime", pkg.value("runtime", std::string{}))},
        {"url_count", artifact_urls(*artifact).size()},
        {"sha256_present", !artifact->value("sha256", "").empty()},
        {"file_count",
         artifact->contains("files") && (*artifact)["files"].is_array()
             ? (*artifact)["files"].size()
             : 0}};
    if (auto size = artifact_size_bytes(*artifact))
      artifact_json["size"] = *size;
    out["artifact"] = std::move(artifact_json);
  } else {
    out["artifact"] = nullptr;
  }
  return out;
}

auto package_info_json(const fs::path& root, const nlohmann::json& pkg)
    -> nlohmann::json {
  auto out = pkg;
  out["wpm"] = package_summary_json(root, pkg);
  return out;
}

auto print_installed_package_summary(const nlohmann::json& pkg) -> void {
  std::string version = pkg.value("version", "");
  if (!version.empty()) version = " " + version;
  std::string commands = join_json_string_array(pkg, "commands");
  if (!commands.empty()) commands = " [" + commands + "]";
  std::string category = pkg.value("category", "");
  if (!category.empty()) category = " {" + category + "}";
  safePrintLn("  [installed] " + pkg.value("name", "") + version + commands +
              category + " - " + pkg.value("description", ""));
}

/// `installed` is a read-only listing of one root's local index. It honours
/// --root (which root to read), --scope (layer filter), --json (machine-readable
/// rows) and --dry-run (do not create the root layout while listing); every
/// other global wpm option would parse and leave the listing byte-identical. A
/// flag that is accepted and does nothing is worse than a rejected one here:
/// scripts read this command's answer as "is it really installed", and a flag
/// that looks like it refines the listing but does not makes that answer
/// untrustworthy (#219). The `-r` in the report is the --root spelling - a bare
/// `-r` is already a parser error, and no version of wpm gave it a listing
/// meaning. Returns the long spelling of the first inert option, or "" when none.
auto unusable_installed_option(const Options& opts) -> std::string {
  if (opts.all) return "--all";
  if (opts.plain) return "--plain";
  if (opts.source.size() != 0) return "--source";
  if (opts.category.size() != 0) return "--category";
  if (opts.force) return "--force";
  if (opts.verbose) return "--verbose";
  if (opts.yes) return "--yes";
  if (opts.proxy.size() != 0) return "--proxy";
  if (opts.from.size() != 0) return "--from";
  if (opts.path) return "--path";
  if (opts.no_path) return "--no-path";
  return {};
}

auto print_layered_package_summary(const nlohmann::json& pkg,
                                   std::string_view marker,
                                   const std::string& version_override,
                                   const std::string& suffix) -> void;

/// Merged `installed` for a dual-layer installation (#2018): preinstalled
/// machine payloads report as [system], packages wpm explicitly installed
/// into the machine layer as [shared], and user-layer packages carry no
/// tag at all (design-1144-final.md §6.3(d)/C4). A user copy that shadows
/// a machine copy is annotated `(shadows machine <ver>)` in place, and
/// --scope filters to one layer. The output never depends on
/// WPM_SCOPE_PRIORITY (§4.3: that variable affects command resolution
/// order only).
auto list_installed_packages_layered(const Options& opts,
                                     const ScopeLayers& layers) -> int {
  // Union of both layers' indexes — but each layer is tested and
  // described against its *own* index entry. Merging the entries first
  // (user wins) and testing both layers against the merged entry would
  // report a layer as installed when only the other layer's entry has
  // all its files in place.
  std::map<std::string, nlohmann::json> machine_by_name, user_by_name;
  for (const auto& pkg : package_array(load_index(*layers.machine)))
    machine_by_name[pkg.value("name", "")] = pkg;
  if (!layers.user_unavailable)
    for (const auto& pkg : package_array(load_index(layers.user)))
      user_by_name[pkg.value("name", "")] = pkg;
  std::set<std::string> names;
  for (const auto& [name, pkg] : machine_by_name) names.insert(name);
  for (const auto& [name, pkg] : user_by_name) names.insert(name);

  int matched = 0;
  nlohmann::json json_packages = nlohmann::json::array();
  auto emit = [&](const nlohmann::json& pkg, const fs::path& root,
                  std::string_view marker, std::string_view scope_name,
                  const std::string& suffix) {
    auto entry = package_summary_json(root, pkg);
    entry["scope"] = std::string(scope_name);
    const std::string version = layer_receipt_version(root, pkg.value("name", ""));
    if (!version.empty()) entry["version"] = version;
    if (opts.json) {
      json_packages.push_back(std::move(entry));
    } else {
      print_layered_package_summary(pkg, marker, version, suffix);
    }
    ++matched;
  };
  for (const auto& name : names) {
    if (name.empty() || name == "winuxcmd") continue;
    const auto user_it = user_by_name.find(name);
    const auto machine_it = machine_by_name.find(name);
    const bool in_user =
        opts.scope != "machine" && !layers.user_unavailable &&
        user_it != user_by_name.end() &&
        package_is_installed(layers.user, user_it->second);
    const bool in_machine = opts.scope != "user" &&
                            machine_it != machine_by_name.end() &&
                            package_is_installed(*layers.machine,
                                                 machine_it->second);
    std::string shadow_suffix;
    if (in_user && in_machine) {
      const std::string machine_version =
          layer_receipt_version(*layers.machine, name);
      const std::string user_version = layer_receipt_version(layers.user, name);
      const std::string effective_machine =
          machine_version.empty() ? machine_it->second.value("version", "")
                                  : machine_version;
      if (!effective_machine.empty() && effective_machine != user_version &&
          !user_version.empty())
        shadow_suffix = " (shadows machine " + effective_machine + ")";
    }
    // Fixed order — user layer first, then machine layer — so the merged
    // view is byte-identical whatever WPM_SCOPE_PRIORITY says.
    if (in_user) emit(user_it->second, layers.user, "", "user", shadow_suffix);
    if (in_machine)
      emit(machine_it->second, *layers.machine,
           package_has_receipt(*layers.machine, name) ? "shared" : "system",
           package_has_receipt(*layers.machine, name) ? "shared" : "system",
           "");
  }

  if (opts.json) {
    nlohmann::json payload = {{"schema", 1},
                              {"matched", matched},
                              {"packages", std::move(json_packages)}};
    safePrintLn(payload.dump(2));
    return 0;
  }
  if (matched == 0) {
    safePrintLn("wpm: no installed packages matched the local index");
    safePrintLn(
        "wpm: run 'wpm index update' if the index is missing packages you "
        "installed");
  }
  return 0;
}

auto print_layered_package_summary(const nlohmann::json& pkg,
                                   std::string_view marker,
                                   const std::string& version_override,
                                   const std::string& suffix) -> void {
  std::string version =
      version_override.empty() ? pkg.value("version", "") : version_override;
  if (!version.empty()) version = " " + version;
  std::string commands = join_json_string_array(pkg, "commands");
  if (!commands.empty()) commands = " [" + commands + "]";
  std::string category = pkg.value("category", "");
  if (!category.empty()) category = " {" + category + "}";
  // An empty marker prints no tag: user-layer entries are unmarked
  // (§6.3(d)); only [system] and [shared] exist.
  const std::string tag =
      marker.empty() ? "" : "[" + std::string(marker) + "] ";
  safePrintLn("  " + tag + pkg.value("name", "") + version + commands +
              category + " - " + pkg.value("description", "") + suffix);
}

auto list_installed_packages(const Options& opts) -> int {
  if (auto unusable = unusable_installed_option(opts); !unusable.empty()) {
    safeErrorPrintLn(winux::i18n::format(
        "core.error.invalid_option_context",
        "{}: option used in invalid context -- {}", "wpm", unusable));
    safeErrorPrintLn(winux::i18n::format(
        "common.try_help", "Try '{} --help' for more information.", "wpm"));
    return 1;
  }
  const auto layers = scope_layers(opts.root);
  if (opts.scope == "machine" && !layers.dual()) {
    print_no_machine_scope_error();
    return 1;
  }
  if (layers.dual()) return list_installed_packages_layered(opts, layers);
  auto index = load_index(opts.root);
  int matched = 0;
  nlohmann::json json_packages = nlohmann::json::array();
  for (const auto& pkg : package_array(index)) {
    if (!package_is_installed(opts.root, pkg)) continue;
    if (opts.json) {
      json_packages.push_back(package_summary_json(opts.root, pkg));
    } else {
      print_installed_package_summary(pkg);
    }
    ++matched;
  }

  if (opts.json) {
    nlohmann::json payload = {{"schema", 1},
                              {"matched", matched},
                              {"packages", std::move(json_packages)}};
    safePrintLn(payload.dump(2));
    return 0;
  }

  if (matched == 0) {
    safePrintLn("wpm: no installed packages matched the local index");
    safePrintLn(
        "wpm: run 'wpm index update' if the index is missing packages you "
        "installed");
  }
  return 0;
}

auto export_installed_packages_plain(const Options& opts) -> int {
  auto index = load_index(opts.root);
  for (const auto& pkg : package_array(index)) {
    const std::string name = pkg.value("name", "");
    if (name.empty() || name == "winuxcmd") continue;
    if (!package_is_installed(opts.root, pkg)) continue;
    safePrintLn(name);
  }
  return 0;
}

// Deferred removal (#218). POSIX unlink frees a link to the running image, but
// a name another process holds open without FILE_SHARE_DELETE cannot be
// unlinked from this process at all. Uninstall must not keep the install
// receipt in that case - a receipt whose destinations still exist makes
// "installed" answer yes while the package is logically gone - so the
// undeletable names are queued next to the receipts, and every later wpm
// invocation on the root retries them. The record is pruned as soon as its
// last path is gone, which is also what leaves a second uninstall a plain
// "not installed" no-op.
auto pending_removal_dir(const fs::path& root) -> fs::path {
  return root / ".wpm" / "pending-removal";
}

auto pending_removal_path(const fs::path& root, std::string_view package)
    -> fs::path {
  return pending_removal_dir(root) / (std::string(package) + ".json");
}

auto queue_pending_removal(const fs::path& root, const std::string& name,
                           const std::vector<fs::path>& paths) -> void {
  if (paths.empty()) return;
  nlohmann::json record = {
      {"schema", 1}, {"name", name}, {"paths", nlohmann::json::array()}};
  std::set<std::wstring> seen;
  if (auto text = read_text(pending_removal_path(root, name))) {
    if (auto parsed = parse_json_text(*text); parsed && parsed->is_object() &&
        parsed->contains("paths") && (*parsed)["paths"].is_array()) {
      for (const auto& item : (*parsed)["paths"]) {
        if (!item.is_string()) continue;
        const fs::path path(item.get<std::string>());
        if (seen.insert(normalized_path_key(path)).second)
          record["paths"].push_back(path.string());
      }
    }
  }
  for (const auto& path : paths) {
    if (seen.insert(normalized_path_key(path)).second)
      record["paths"].push_back(path.string());
  }
  std::error_code ec;
  fs::create_directories(pending_removal_dir(root), ec);
  if (ec) return;
  write_text(pending_removal_path(root, name), record.dump(2) + "\n");
}

/// Retry the queued removals of one root. Quiet by default; a path still held
/// by another process simply stays queued, and a record with no surviving
/// paths is deleted - that is the "pruned" half of deferred cleanup.
auto retry_pending_removals(const fs::path& root, bool verbose) -> void {
  std::error_code ec;
  const fs::path dir = pending_removal_dir(root);
  if (!fs::is_directory(dir, ec)) return;
  std::vector<fs::path> records;
  for (fs::directory_iterator it(dir, ec), end; !ec && it != end;
       it.increment(ec)) {
    std::error_code file_ec;
    if (it->is_regular_file(file_ec) && it->path().extension() == ".json")
      records.push_back(it->path());
  }
  const fs::path core = canonical_winuxcmd_path(root);
  const fs::path current = current_exe_path();
  for (const auto& record_path : records) {
    auto text = read_text(record_path);
    auto parsed = text ? parse_json_text(*text) : std::nullopt;
    if (!parsed || !parsed->contains("paths") ||
        !(*parsed)["paths"].is_array()) {
      fs::remove(record_path, ec);
      continue;
    }
    nlohmann::json remaining = nlohmann::json::array();
    for (const auto& item : (*parsed)["paths"]) {
      if (!item.is_string()) continue;
      const fs::path path(item.get<std::string>());
      // A tampered or foreign-root record must not delete anything else, and
      // the two names that must survive are never queued to begin with.
      if (!path_is_within(root, path) || same_path_name(core, path) ||
          (!current.empty() && same_path_name(current, path)))
        continue;
      std::error_code exists_ec;
      if (!fs::exists(path, exists_ec)) continue;  // already gone
      if (!delete_file_name(path)) {
        remaining.push_back(path.string());
        continue;
      }
      if (verbose)
        safePrintLn(wpm_text("command.wpm.status.deferred_removed",
                             "wpm: removed deferred path {}", path.string()));
    }
    if (remaining.empty()) {
      std::error_code rm_ec;
      fs::remove(record_path, rm_ec);
    } else {
      (*parsed)["paths"] = remaining;
      write_text(record_path, parsed->dump(2) + "\n");
    }
  }
}

// Uninstall removes the files a package's artifact mapping placed on disk.
// Installation state is derived (no manifest), so removal targets are exactly
// the destinations `package_is_installed` checks. Protected files — the
// canonical winuxcmd.exe and the running executable — are never deleted.
auto uninstall_remove_destination(const Options& opts, const fs::path& dest,
                                  bool directory,
                                  std::vector<std::string>& removed,
                                  std::vector<std::string>& errors,
                                  std::vector<fs::path>* deferred = nullptr)
    -> bool {
  // A hardlink shares the core image's file id but not its name. Every usr\bin
  // shim and every bin\ entry link is such a link, so inode identity with the
  // core image cannot mean "protected": treating it so skipped all 15 links of
  // a shim package and left them behind on uninstall (#218). Only the two
  // names that must survive - the canonical image and the running executable -
  // are protected, and that is a name comparison, not a file identity one.
  const fs::path core = canonical_winuxcmd_path(opts.root);
  const fs::path current = current_exe_path();
  std::error_code ec;
  if (same_path_name(core, dest) || same_path_name(current, dest)) {
    errors.push_back(wpm_text("command.wpm.error.uninstall_protected",
                              "wpm: skipping protected file '{}'",
                              dest.string()));
    return false;
  }
  if (!fs::exists(dest, ec)) return true;
  if (directory) {
    // Trailing separators make filename() empty; fall back to the last
    // non-empty component so the progress label names the package folder.
    std::string kind = dest.filename().string();
    if (kind.empty()) kind = dest.parent_path().filename().string();
    if (kind.empty()) kind = "package files";
    const auto stats = remove_tree(dest, kind, opts.verbose, !opts.json,
                                   "command.wpm.status.uninstall_progress");
    if (stats.ec) {
      errors.push_back(wpm_text("command.wpm.error.uninstall_failed",
                                "wpm: failed to remove '{}': {}", dest.string(),
                                stats.ec.message()));
      return false;
    }
  } else {
    // POSIX unlink: a command link is a hardlink of the running image and
    // DeleteFileW refuses that name while the image is mapped (self-lock), so
    // fs::remove cannot be used here (#218).
    if (!delete_file_name(dest)) {
      // A link another process holds open cannot be unlinked from here. The
      // package is still logically gone: queue the name for the next wpm run
      // instead of keeping the install receipt alive (#218).
      if (deferred != nullptr) {
        deferred->push_back(dest);
        return true;
      }
      errors.push_back(wpm_text("command.wpm.error.uninstall_failed",
                                "wpm: failed to remove '{}': {}", dest.string(),
                                win32_error_text(GetLastError())));
      return false;
    }
  }
  removed.push_back(dest.string());
  // Prune now-empty parent directories up to usr/bin (never above root).
  fs::path parent = dest.parent_path();
  const fs::path bin_dir = canonical_bin_dir(opts.root);
  while (parent != bin_dir && parent != opts.root && !parent.empty()) {
    std::error_code empty_ec;
    if (!fs::is_empty(parent, empty_ec) || empty_ec) break;
    std::error_code rm_ec;
    fs::remove(parent, rm_ec);
    if (rm_ec) break;
    parent = parent.parent_path();
  }
  return true;
}

auto uninstall_package(const Options& opts, const nlohmann::json& pkg)
    -> nlohmann::json {
  const std::string name = pkg.value("name", "");
  std::vector<std::string> removed;
  std::vector<std::string> errors;
  std::vector<fs::path> deferred;
  bool ok = true;

  if (name == "winuxcmd") {
    errors.push_back(
        wpm_text("command.wpm.error.uninstall_core",
                 "wpm: refusing to uninstall '{}': use 'wpm update winuxcmd' "
                 "to manage the core instead",
                 name));
    return {{"name", name},
            {"status", "refused"},
            {"removed", removed},
            {"errors", errors},
            {"dry_run", opts.dry_run}};
  }

  auto artifact = artifact_for_current_arch(pkg);
  if (!artifact || artifact_install_state(pkg) != "ready") {
    return {{"name", name},
            {"status", "not_installed"},
            {"removed", removed},
            {"errors", errors},
            {"dry_run", opts.dry_run}};
  }
  auto destinations = artifact_destination_paths(opts.root, *artifact, name);
  if (!destinations || destinations->empty()) {
    return {{"name", name},
            {"status", "not_installed"},
            {"removed", removed},
            {"errors", errors},
            {"dry_run", opts.dry_run}};
  }

  // The install receipt records exactly what install placed on disk: payload
  // destinations, entry links and (new receipts) the usr\bin shims and
  // aliases. Removal is driven from that record, so a package whose index
  // command list or file mapping changed after the install still loses every
  // name it created (#218). A receipt written before the shim record existed
  // has destinations but no shims; the derived set below still covers it.
  nlohmann::json receipt;
  bool has_receipt = false;
  if (auto text = read_text(receipt_path(opts.root, name))) {
    if (auto parsed = parse_json_text(*text); parsed && parsed->is_object()) {
      receipt = std::move(*parsed);
      has_receipt = true;
    }
  }
  std::set<std::wstring> recorded_shim_keys;
  if (has_receipt && receipt.contains("shims") && receipt["shims"].is_array()) {
    for (const auto& shim : receipt["shims"]) {
      if (shim.is_string())
        recorded_shim_keys.insert(
            normalized_path_key(fs::path(shim.get<std::string>())));
    }
  }
  std::vector<fs::path> recorded_destinations;
  if (has_receipt && receipt.contains("destinations") &&
      receipt["destinations"].is_array()) {
    for (const auto& dest : receipt["destinations"]) {
      if (!dest.is_string()) continue;
      const fs::path path(dest.get<std::string>());
      // A receipt written for a different root must not delete outside it.
      if (!path_is_within(opts.root, path)) continue;
      // Shims are removed below behind the identity check that keeps a file
      // the user replaced on the same name.
      if (recorded_shim_keys.contains(normalized_path_key(path))) continue;
      recorded_destinations.push_back(path);
    }
  }

  // Nothing recorded and nothing on disk is a package that is not installed;
  // reporting it as removed would claim work that never happened.
  bool present = has_receipt;
  auto note_present = [&](const fs::path& path) {
    std::error_code exists_ec;
    if (fs::exists(path, exists_ec)) present = true;
  };

  if (!recorded_destinations.empty()) {
    for (const auto& dest : recorded_destinations) {
      note_present(dest);
      if (opts.dry_run) {
        std::error_code exists_ec;
        if (fs::exists(dest, exists_ec)) removed.push_back(dest.string());
        continue;
      }
      std::error_code dir_ec;
      // Entry links in bin\ are link names: a locked one is deferred rather
      // than reported as a failed removal. Payload files keep the loud
      // failure contract (#1156).
      const bool is_entry_link =
          normalized_path_key(dest.parent_path()) ==
          normalized_path_key(entry_dir(opts.root));
      if (!uninstall_remove_destination(opts, dest,
                                        fs::is_directory(dest, dir_ec), removed,
                                        errors,
                                        is_entry_link ? &deferred : nullptr)) {
        ok = false;
      }
    }
  } else {
    for (const auto& mapping : (*artifact)["files"]) {
      bool directory = mapping_is_directory(mapping);
      auto dest =
          artifact_destination_for_mapping(opts.root, *artifact, name, mapping);
      if (!dest) continue;
      note_present(*dest);
      if (opts.dry_run) {
        std::error_code ec;
        if (fs::exists(*dest, ec)) removed.push_back(dest->string());
        continue;
      }
      if (!uninstall_remove_destination(opts, *dest, directory, removed,
                                        errors)) {
        ok = false;
      }
    }
    // Entry links live in <root>/bin on the host PATH, not under the payload,
    // so they are derived from the package's commands rather than the file
    // mapping (a receipt-driven removal already covers them).
    for (const auto& [payload, link] : package_entry_links(opts.root, pkg,
                                                           *artifact)) {
      (void)payload;
      note_present(link);
      if (opts.dry_run) {
        std::error_code ec;
        if (fs::exists(link, ec)) removed.push_back(link.string());
        continue;
      }
      if (!uninstall_remove_destination(opts, link, false, removed, errors,
                                        &deferred)) {
        ok = false;
      }
    }
  }

  // Shim-layout packages keep their payload under opt\<pkg> and forwarders in
  // usr\bin; drop the forwarders only when they are ours. "Ours" is either a
  // link to the small forwarder (`winuxcmd-shim.exe`, the current model) or a
  // link/copy of winuxcmd.exe itself (an installation that predates the
  // forwarder) - anything else is a user file and stays. The names come from
  // the receipt when it recorded them, so a package installed before an index
  // command-list change still loses its old shims.
  if (artifact_layout(*artifact) == "shim" && !opts.dry_run) {
    const fs::path self_exe = canonical_winuxcmd_path(opts.root);
    const fs::path forwarder = package_shim_source(opts.root);
    auto is_our_shim = [&](const fs::path& candidate) {
      if (!forwarder.empty() && same_file(forwarder, candidate)) return true;
      return same_file(self_exe, candidate) || files_equal(self_exe, candidate);
    };
    std::vector<std::string> shim_commands;
    if (has_receipt && receipt.contains("commands") &&
        receipt["commands"].is_array()) {
      for (const auto& item : receipt["commands"]) {
        if (item.is_string()) shim_commands.push_back(item.get<std::string>());
      }
    } else {
      for (const auto& item : package_commands_json(pkg)) {
        if (item.is_string()) shim_commands.push_back(item.get<std::string>());
      }
    }
    std::vector<nlohmann::json> alias_entries;
    if (has_receipt && receipt.contains("aliases") &&
        receipt["aliases"].is_array()) {
      for (const auto& alias : receipt["aliases"]) alias_entries.push_back(alias);
    } else if (pkg.contains("aliases") && pkg["aliases"].is_array()) {
      for (const auto& alias : pkg["aliases"]) alias_entries.push_back(alias);
    }
    // Aliases first: an alias is a link of its command's shim, so the identity
    // check has to run while that shim is still in place.
    for (const auto& alias : alias_entries) {
      const auto alias_name = alias.is_string() ? alias.get<std::string>()
                                                : alias.value("name", "");
      auto target_name =
          alias.is_string() ? std::string{} : alias.value("target", "");
      if (target_name.empty() && !shim_commands.empty())
        target_name = shim_commands[0];
      if (alias_name.empty() || target_name.empty()) continue;
      const auto command_shim =
          canonical_bin_dir(opts.root) / exe_suffix(target_name);
      const auto alias_path =
          canonical_bin_dir(opts.root) / exe_suffix(alias_name);
      std::error_code ec;
      if (!fs::exists(alias_path, ec)) continue;
      note_present(alias_path);
      if (same_file(command_shim, alias_path)) {
        if (!uninstall_remove_destination(opts, alias_path, false, removed,
                                          errors, &deferred))
          ok = false;
      } else {
        errors.push_back(wpm_text("command.wpm.error.uninstall_protected",
                                  "wpm: skipping protected file '{}'",
                                  alias_path.string()));
      }
    }
    for (const auto& command : shim_commands) {
      fs::path shim = canonical_bin_dir(opts.root) / exe_suffix(command);
      std::error_code ec;
      if (!fs::exists(shim, ec)) continue;
      note_present(shim);
      if (is_our_shim(shim)) {
        if (!uninstall_remove_destination(opts, shim, false, removed, errors,
                                          &deferred)) {
          ok = false;
        }
      } else {
        errors.push_back(wpm_text("command.wpm.error.uninstall_protected",
                                  "wpm: skipping protected file '{}'",
                                  shim.string()));
      }
    }
    // A map entry that names a payload this uninstall just removed would keep
    // `links rebuild` looking for a command that no longer exists.
    remove_shim_map_entries(opts.root, shim_commands);
    fs::path payload = package_payload_dir(opts.root, name);
    std::error_code payload_ec;
    if (fs::exists(payload, payload_ec)) {
      present = true;
      fs::remove_all(payload, payload_ec);
      if (payload_ec) {
        errors.push_back(wpm_text("command.wpm.error.uninstall_failed",
                                  "wpm: failed to remove '{}': {}",
                                  payload.string(), payload_ec.message()));
        ok = false;
      } else {
        removed.push_back(payload.string());
      }
    }
  }

  const std::string status =
      !ok ? "error"
          : !present ? "not_installed"
          : (opts.dry_run ? "would_remove" : "removed");
  if (ok && !opts.dry_run) {
    // A locked link does not keep the package installed: queue it for the next
    // wpm run and drop the receipt, so "installed" cannot answer yes for a
    // package that is logically gone (#218).
    if (!deferred.empty()) queue_pending_removal(opts.root, name, deferred);
    remove_install_receipt(opts.root, name);
  }
  nlohmann::json deferred_paths = nlohmann::json::array();
  for (const auto& path : deferred) deferred_paths.push_back(path.string());
  return {{"name", name},
          {"status", status},
          {"removed", removed},
          {"deferred", deferred_paths},
          {"errors", errors},
          {"dry_run", opts.dry_run}};
}

/// A per-name refusal produced by a caller wrapper (e.g. the scoped
/// uninstall's machine-only refusal) before the inner uninstall ever
/// sees the name. Merged into the results so --json consumers learn the
/// refusal from the payload, not by scraping stderr.
struct UninstallExtraResult {
  std::string name;
  std::string status;
  std::string error;
};

auto uninstall_packages(const Options& opts,
                        std::span<const std::string_view> names,
                        const std::vector<UninstallExtraResult>& extra = {})
    -> int {
  auto index = load_index(opts.root);
  nlohmann::json results = nlohmann::json::array();
  int failed = 0;
  int removed_count = 0;
  for (const auto& refusal : extra) {
    nlohmann::json errors = nlohmann::json::array();
    if (!refusal.error.empty()) errors.push_back(refusal.error);
    results.push_back({{"name", refusal.name},
                       {"status", refusal.status},
                       {"removed", nlohmann::json::array()},
                       {"errors", std::move(errors)},
                       {"dry_run", opts.dry_run}});
    ++failed;
  }

  // Interactive confirmation. Skipped for --yes, --dry-run, and --json
  // (non-interactive consumers). Only packages that are actually installed
  // and removable are listed.
  if (!opts.yes && !opts.dry_run && !opts.json) {
    std::vector<std::string> targets;
    for (const auto& name_view : names) {
      const std::string name(name_view);
      auto pkg = find_package(index, name);
      if (!pkg || name == "winuxcmd") continue;
      auto artifact = artifact_for_current_arch(*pkg);
      if (!artifact || artifact_install_state(*pkg) != "ready") continue;
      auto destinations =
          artifact_destination_paths(opts.root, *artifact, name);
      if (!destinations || destinations->empty()) continue;
      targets.push_back(name);
    }
    if (!targets.empty()) {
      std::string joined;
      for (size_t i = 0; i < targets.size(); ++i) {
        if (i > 0) joined += ", ";
        joined += targets[i];
      }
      safePrintLn(wpm_text("command.wpm.status.uninstall_confirm",
                           "wpm: the following packages will be removed: {}",
                           joined));
      safePrint(wpm_text("command.wpm.status.uninstall_prompt",
                         "wpm: continue? [y/N] "));
      std::string line;
      std::getline(std::cin, line);
      line = lower_ascii(trim_ascii(std::move(line)));
      if (line != "y" && line != "yes") {
        safePrintLn(wpm_text("command.wpm.status.uninstall_aborted",
                             "wpm: aborted; nothing was removed"));
        return 0;
      }
    }
  }

  for (const auto& name_view : names) {
    const std::string name(name_view);
    auto pkg = find_package(index, name);
    if (!pkg) {
      results.push_back({{"name", name},
                         {"status", "not_found"},
                         {"removed", nlohmann::json::array()},
                         {"errors", nlohmann::json::array()},
                         {"dry_run", opts.dry_run}});
      safeErrorPrintLn(wpm_text("command.wpm.error.uninstall_not_found",
                                "wpm: package not found in index: {}", name));
      ++failed;
      continue;
    }

    nlohmann::json result = uninstall_package(opts, *pkg);
    const std::string& status = result["status"].get_ref<const std::string&>();
    if (status == "not_installed") {
      safeErrorPrintLn(wpm_text("command.wpm.error.uninstall_not_installed",
                                "wpm: package '{}' is not installed", name));
    } else if (status == "refused" || status == "error") {
      ++failed;
      for (const auto& err : result["errors"])
        safeErrorPrintLn(err.get<std::string>());
    } else {
      ++removed_count;
      // Keep stdout pure JSON in --json mode; human progress goes to stderr.
      auto line = status == "would_remove"
                      ? wpm_text("command.wpm.status.uninstall_dry_run",
                                 "wpm: dry-run: would remove {}", name)
                      : wpm_text("command.wpm.status.uninstall_removed",
                                 "wpm: uninstalled {}", name);
      if (opts.json) {
        safeErrorPrintLn(line);
      } else {
        safePrintLn(line);
        if (opts.verbose) {
          for (const auto& path : result["removed"])
            safePrintLn("  - " + path.get<std::string>());
        }
      }
      // Deferred cleanup is documented, not silent: the package is gone, but
      // a name another process held open is removed by the next wpm run.
      if (result.contains("deferred") && !result["deferred"].empty()) {
        auto deferred_line = wpm_text(
            "command.wpm.status.uninstall_deferred",
            "wpm: {} locked path(s) queued for removal on the next wpm run",
            result["deferred"].size());
        if (opts.json) {
          safeErrorPrintLn(deferred_line);
        } else {
          safePrintLn(deferred_line);
          if (opts.verbose)
            for (const auto& path : result["deferred"])
              safePrintLn("  - " + path.get<std::string>());
        }
      }
    }
    results.push_back(std::move(result));
  }

  if (opts.json) {
    nlohmann::json payload = {
        {"schema", 1}, {"results", std::move(results)}, {"failed", failed}};
    safePrintLn(payload.dump(2));
    return failed == 0 ? 0 : 1;
  }

  safePrintLn(wpm_text("command.wpm.status.uninstall_summary",
                       "wpm: uninstall complete removed={} failed={}",
                       removed_count, failed));
  return failed == 0 ? 0 : 1;
}

/// The normalized destination keys one package's install receipt records.
/// Unexpose accepts a bin path the receipt recorded as this package's entry
/// link when the payload it pointed at has gone missing and identity can no
/// longer be checked against it, so the link can still be revoked
/// (unixwin/WinuxCmd#1835). A bundled package carries no receipt and yields
/// an empty set - only the payload-identity prong applies there.
auto receipt_destination_keys(const fs::path& root, std::string_view package)
    -> std::set<std::wstring> {
  std::set<std::wstring> keys;
  auto text = read_text(receipt_path(root, package));
  if (!text) return keys;
  auto receipt = parse_json_text(*text);
  if (!receipt || !receipt->contains("destinations") ||
      !(*receipt)["destinations"].is_array())
    return keys;
  for (const auto& dest : (*receipt)["destinations"]) {
    if (dest.is_string())
      keys.insert(normalized_path_key(fs::path(dest.get<std::string>())));
  }
  return keys;
}

/// Keep an install receipt's `destinations` in step with the exposure change
/// an expose/unexpose switch made: entry links that exist are recorded, entry
/// links that were revoked are dropped. Without the drop, the
/// receipt-records check ("every recorded destination still exists") would
/// read a revoked package as uninstalled (unixwin/WinuxCmd#1835). A bundled
/// package carries no receipt at all and is left that way - only wpm-managed
/// state is touched. For unexpose, only destinations whose links the pass
/// actually removed (or found already gone) are dropped: a link skipped as
/// not-this-package's keeps its record, so the receipt never reports a
/// removal that did not happen.
auto sync_receipt_entry_links(const fs::path& root, const nlohmann::json& pkg,
                              const nlohmann::json& artifact, bool exposed,
                              const std::set<std::wstring>& removed_link_keys =
                                  {}) -> void {
  const std::string name = pkg.value("name", "");
  if (name.empty()) return;
  auto text = read_text(receipt_path(root, name));
  if (!text) return;
  auto receipt = parse_json_text(*text);
  if (!receipt || !receipt->contains("destinations") ||
      !(*receipt)["destinations"].is_array())
    return;

  std::set<std::wstring> link_keys;
  for (const auto& [payload, link] :
       package_entry_links(root, pkg, artifact)) {
    (void)payload;
    link_keys.insert(normalized_path_key(link));
  }

  auto& destinations = (*receipt)["destinations"];
  bool changed = false;
  if (!exposed) {
    nlohmann::json kept = nlohmann::json::array();
    for (const auto& dest : destinations) {
      if (!dest.is_string()) {
        kept.push_back(dest);
        continue;
      }
      const std::wstring key =
          normalized_path_key(fs::path(dest.get<std::string>()));
      if (link_keys.contains(key) && removed_link_keys.contains(key)) {
        changed = true;
        continue;
      }
      kept.push_back(dest);
    }
    if (changed) destinations = std::move(kept);
  } else {
    std::set<std::wstring> recorded;
    for (const auto& dest : destinations) {
      if (dest.is_string())
        recorded.insert(
            normalized_path_key(fs::path(dest.get<std::string>())));
    }
    for (const auto& [payload, link] :
         package_entry_links(root, pkg, artifact)) {
      (void)payload;
      std::error_code exists_ec;
      // Only links that actually materialized are recorded, or the receipt
      // existence check would read the package as uninstalled.
      if (!fs::exists(link, exists_ec)) continue;
      if (recorded.contains(normalized_path_key(link))) continue;
      destinations.push_back(link.string());
      changed = true;
    }
  }
  if (!changed) return;
  write_text(receipt_path(root, name), receipt->dump(2) + "\n");
}

/// The post-install expose/revoke switch (unixwin/WinuxCmd#1835): `wpm
/// expose` materializes an installed package's declared commands as entry
/// links in <root>/bin - the same hardlink-or-copy materialization install
/// uses, idempotent like `links rebuild`. `wpm unexpose` removes those
/// entry links, but only ones verifiably this package's (payload identity,
/// or - when the payload itself is gone - the install receipt's destination
/// record); a same-named foreign file is skipped and reported, never
/// deleted. The payload, the shims and the rest of .wpm stay, so the
/// package remains installed.
auto expose_package(const Options& opts, const nlohmann::json& index,
                    std::string_view requested, bool expose,
                    nlohmann::json* json_result) -> int {
  const bool json = json_result != nullptr;
  std::vector<std::string> errors;
  const std::string name(requested);
  auto finish = [&](bool ok, const std::string& status,
                    nlohmann::json extra = nlohmann::json::object()) -> int {
    if (json_result != nullptr) {
      nlohmann::json result = {{"name", name},
                               {"status", status},
                               {"errors", errors},
                               {"dry_run", opts.dry_run}};
      result.update(extra);
      *json_result = std::move(result);
    }
    return ok ? 0 : 1;
  };

  auto pkg = find_package(index, name);
  if (!pkg) return finish(false, "not_found");

  // Alias entries (git -> niugit) expose the provider's commands.
  if (const auto resolved = resolve_package_alias(index, name);
      resolved.name != name) {
    if (resolved.cycle) {
      errors.push_back(
          wpm_text("command.wpm.error.alias_cycle",
                   "wpm: '{}' is part of an alias cycle: {}", name,
                   format_package_alias_chain(resolved.chain)));
      safeErrorPrintLn(errors.back());
      return finish(false, "alias_cycle");
    }
    pkg = find_package(index, resolved.name);
    if (!pkg) {
      errors.push_back(
          wpm_text("command.wpm.error.alias_target",
                   "wpm: '{}' is an alias for '{}', which is not in the index",
                   name, resolved.name));
      safeErrorPrintLn(errors.back());
      return finish(false, "alias_target_missing");
    }
  }

  const std::string package = pkg->value("name", "");
  auto artifact = artifact_for_current_arch(*pkg);
  if (!artifact) {
    errors.push_back(wpm_text("command.wpm.error.expose_not_installable",
                              "wpm: package '{}' has no {} artifact", package,
                              detect_arch_key()));
    safeErrorPrintLn(errors.back());
    return finish(false, "not_installable");
  }

  // Expose only works on packages already on disk - including bundled ones,
  // which have payload destinations but no receipt (.wpm is not shipped with
  // the bundle, niubash#1052).
  if (!package_has_receipt(opts.root, package) &&
      !package_is_installed(opts.root, *pkg)) {
    errors.push_back(
        wpm_text("command.wpm.error.expose_not_installed",
                 "wpm: package '{}' is not installed", package));
    safeErrorPrintLn(errors.back());
    return finish(false, "not_installed");
  }

  nlohmann::json paths = nlohmann::json::array();
  nlohmann::json skipped = nlohmann::json::array();
  bool ok = true;
  const fs::path current = current_exe_path();
  if (expose) {
    for (const auto& [payload, link] :
         package_entry_links(opts.root, *pkg, *artifact)) {
      std::error_code ec;
      if (!fs::exists(payload, ec)) {
        errors.push_back(
            wpm_text("command.wpm.error.expose_payload_missing",
                     "wpm: cannot expose '{}': payload not found: {}", link
                         .filename()
                         .string(),
                     payload.string()));
        safeErrorPrintLn(errors.back());
        ok = false;
        continue;
      }
      if (same_path_name(current, link)) continue;
      if ((fs::exists(link, ec) &&
           (same_file(payload, link) || files_equal(payload, link)))) {
        paths.push_back(link.string());
        continue;
      }
      if (fs::exists(link, ec) && !opts.force) {
        errors.push_back(
            wpm_text("command.wpm.error.destination_exists",
                     "wpm: destination exists; use --force: {}",
                     link.string()));
        safeErrorPrintLn(errors.back());
        ok = false;
        continue;
      }
      if (opts.dry_run) {
        safePrintLn(wpm_text("command.wpm.status.link", "link {} -> {}",
                             link.string(), payload.string()));
        paths.push_back(link.string());
        continue;
      }
      if (!materialize_file(payload, link, true, ec)) {
        errors.push_back(wpm_text("command.wpm.error.create_link",
                                  "wpm: failed to create hard link '{}': {}",
                                  link.string(), ec.message()));
        safeErrorPrintLn(errors.back());
        ok = false;
        continue;
      }
      paths.push_back(link.string());
      if (opts.verbose)
        safePrintLn(wpm_text("command.wpm.status.linked", "linked {}",
                             link.string()));
    }
    if (!opts.dry_run)
      sync_receipt_entry_links(opts.root, *pkg, *artifact, true);
  } else {
    // Unexpose removes this package's entry links from <root>/bin, but a
    // name is deleted only when it is verifiably this package's link. When
    // the payload package_entry_links resolves for the command is present,
    // file identity with it decides (same_file for a hardlink, files_equal
    // for a physical copy; a forwarder-routed command resolves to the shim
    // source). When the payload itself is gone, identity cannot be checked
    // and the install receipt's destination record is the proof instead. A
    // same-named file that meets neither test belongs to someone else: it
    // is skipped and reported, never deleted.
    std::map<std::wstring, fs::path> payload_by_link;
    for (const auto& [payload, link] :
         package_entry_links(opts.root, *pkg, *artifact)) {
      payload_by_link[normalized_path_key(link)] = payload;
    }
    const auto recorded = receipt_destination_keys(opts.root, package);
    std::set<std::wstring> removed_link_keys;
    for (const auto& item : package_commands_json(*pkg)) {
      if (!item.is_string()) continue;
      const std::string command = item.get<std::string>();
      const fs::path link = entry_dir(opts.root) / exe_suffix(command);
      const std::wstring link_key = normalized_path_key(link);
      std::error_code ec;
      if (!fs::exists(link, ec)) {
        // Already gone: the receipt sync below drops its destination
        // record, so the package still reads as installed.
        removed_link_keys.insert(link_key);
        continue;
      }
      if (same_path_name(current, link)) continue;
      if (fs::is_directory(link, ec)) {
        errors.push_back(
            wpm_text("command.wpm.error.refuse_directory",
                     "wpm: refusing to replace directory: {}",
                     link.string()));
        safeErrorPrintLn(errors.back());
        ok = false;
        continue;
      }
      const auto payload_it = payload_by_link.find(link_key);
      const bool payload_missing =
          payload_it == payload_by_link.end() ||
          !fs::exists(payload_it->second, ec);
      bool ours;
      if (!payload_missing) {
        ours = same_file(payload_it->second, link) ||
               files_equal(payload_it->second, link);
      } else {
        ours = recorded.contains(link_key);
      }
      if (!ours) {
        skipped.push_back({{"command", command},
                           {"path", link.string()},
                           {"status", "skipped_not_package_link"}});
        safeErrorPrintLn(wpm_text(
            "command.wpm.warn.unexpose_foreign_link",
            "wpm: skipping '{}': not this package's entry link",
            link.string()));
        continue;
      }
      paths.push_back(link.string());
      if (opts.dry_run) {
        safePrintLn(wpm_text("command.wpm.status.remove", "remove {}",
                             link.string()));
        continue;
      }
      if (!delete_file_name(link)) {
        errors.push_back(
            wpm_text("command.wpm.error.remove",
                     "wpm: failed to remove '{}': {}", link.string(),
                     win32_error_text(GetLastError())));
        safeErrorPrintLn(errors.back());
        ok = false;
        continue;
      }
      removed_link_keys.insert(link_key);
    }
    if (!opts.dry_run)
      sync_receipt_entry_links(opts.root, *pkg, *artifact, false,
                               removed_link_keys);
  }

  if (!opts.dry_run) {
    auto line = wpm_text(
        expose ? "command.wpm.status.exposed" : "command.wpm.status.unexposed",
        expose ? "wpm: exposed {}" : "wpm: unexposed {}", package);
    if (json) {
      safeErrorPrintLn(line);
    } else {
      safePrintLn(line);
    }
  }
  return finish(ok,
                !ok                              ? "error"
                : opts.dry_run                   ? (expose ? "would_expose"
                                                         : "would_unexpose")
                : (expose ? "exposed" : "unexposed"),
                {{"links", std::move(paths)},
                 {"skipped", std::move(skipped)}});
}

auto expose_packages(const Options& opts,
                     std::span<const std::string_view> names, bool expose)
    -> int {
  auto index = load_index(opts.root);
  nlohmann::json results = nlohmann::json::array();
  int failed = 0;
  int changed = 0;
  bool refreshed = false;

  for (const auto& name_view : names) {
    const std::string name(name_view);
    if (!find_package(index, name) && !refreshed) {
      // The package list can be newer than the local index (a bundled root
      // carries no .wpm at all until something fetches one).
      refreshed = refresh_index_once(opts,
                                     "package not found in local index");
      if (refreshed) index = load_index(opts.root);
    }
    nlohmann::json result;
    const int rc =
        expose_package(opts, index, name, expose,
                       opts.json ? &result : nullptr);
    if (!opts.json) result = {{"name", name}};
    if (rc != 0) {
      ++failed;
    } else {
      ++changed;
    }
    if (opts.json) results.push_back(std::move(result));
    if (!find_package(index, name)) {
      safeErrorPrintLn(
          wpm_text("command.wpm.error.uninstall_not_found",
                   "wpm: package not found in index: {}", name));
    }
  }

  // Expose is the other direct user moment that puts commands into
  // <root>/bin (#2013); unexpose never adds PATH.
  std::optional<UserPathOutcome> path_outcome;
  if (expose && changed > 0)
    path_outcome = ensure_user_path_entry(opts, !opts.no_path);
  if (opts.json) {
    nlohmann::json payload = {
        {"schema", 1}, {"results", std::move(results)}, {"failed", failed}};
    if (path_outcome) report_user_path(opts, *path_outcome, &payload);
    safePrintLn(payload.dump(2));
    return failed == 0 ? 0 : 1;
  }
  if (path_outcome) report_user_path(opts, *path_outcome, nullptr);
  safePrintLn(wpm_text(
      expose ? "command.wpm.status.expose_summary"
             : "command.wpm.status.unexpose_summary",
      expose ? "wpm: expose complete changed={} failed={}"
             : "wpm: unexpose complete changed={} failed={}",
      changed, failed));
  return failed == 0 ? 0 : 1;
}

auto package_list_entry(std::string line) -> std::optional<std::string> {
  line = trim_ascii(std::move(line));
  if (line.empty() || line.starts_with('#')) return std::nullopt;
  return line;
}

auto restore_packages(const Options& opts, const fs::path& package_list)
    -> int {
  auto text = read_text(package_list);
  if (!text) {
    safeErrorPrintLn(wpm_text("command.wpm.error.read_package_list",
                              "wpm: failed to read package list: {}",
                              package_list.string()));
    return 1;
  }

  std::vector<std::string> packages;
  std::istringstream input(*text);
  std::string line;
  while (std::getline(input, line)) {
    if (auto entry = package_list_entry(std::move(line))) {
      packages.push_back(std::move(*entry));
    }
  }

  if (packages.empty()) {
    safePrintLn(wpm_text("command.wpm.status.restore_empty",
                         "wpm: package list is empty: {}",
                         package_list.string()));
    return 0;
  }

  std::vector<std::string_view> package_views;
  package_views.reserve(packages.size());
  for (const auto& package : packages) package_views.push_back(package);
  return install_packages(opts, package_views);
}

auto list_packages(const Options& opts, std::string_view query = {}) -> int {
  auto index = load_index(opts.root);
  int matched = 0;
  int hidden = 0;
  bool ready_only = query.empty() && !opts.all;
  nlohmann::json json_packages = nlohmann::json::array();

  for (const auto& pkg : package_array(index)) {
    if (!package_matches_query(pkg, query)) continue;
    if (!package_matches_category(pkg, opts.category)) continue;
    if (ready_only && package_state_label(pkg) != "ready") {
      ++hidden;
      continue;
    }
    if (opts.json) {
      json_packages.push_back(package_summary_json(opts.root, pkg));
    } else {
      print_package_summary(pkg);
    }
    ++matched;
  }

  if (opts.json) {
    nlohmann::json payload = {{"schema", 1},
                              {"query", std::string(query)},
                              {"category", opts.category},
                              {"all", opts.all},
                              {"matched", matched},
                              {"hidden", hidden},
                              {"packages", std::move(json_packages)}};
    safePrintLn(payload.dump(2));
    return 0;
  }

  if (!query.empty() && matched == 0) {
    safePrintLn("wpm: no packages matched '" + std::string(query) + "'");
    safePrintLn(
        "wpm: run 'wpm index update' to refresh the independent "
        "wpm-source index");
  } else if (!opts.category.empty() && matched == 0) {
    safePrintLn("wpm: no packages matched category '" + opts.category + "'");
  } else if (query.empty() && matched == 0) {
    safePrintLn("wpm: no packages in the local index");
    safePrintLn(
        "wpm: run 'wpm index update' to fetch the independent "
        "wpm-source index");
  } else if (ready_only && hidden > 0) {
    safePrintLn("wpm: hidden " + std::to_string(hidden) +
                " index-only packages; use --all to show placeholders");
  }
  return 0;
}

auto list_categories(const Options& opts) -> int {
  auto index = load_index(opts.root);
  struct Counts {
    int packages = 0;
    int ready = 0;
    int index_only = 0;
    int installed = 0;
  };
  std::map<std::string, Counts> categories;

  for (const auto& pkg : package_array(index)) {
    std::string category = pkg.value("category", "");
    if (category.empty()) category = "uncategorized";
    auto& counts = categories[category];
    ++counts.packages;
    if (package_state_label(pkg) == "ready") {
      ++counts.ready;
    } else {
      ++counts.index_only;
    }
    if (package_is_installed(opts.root, pkg)) ++counts.installed;
  }

  if (opts.json) {
    nlohmann::json payload = {{"schema", 1},
                              {"categories", nlohmann::json::array()},
                              {"total", categories.size()}};
    for (const auto& [name, counts] : categories) {
      payload["categories"].push_back({{"name", name},
                                       {"packages", counts.packages},
                                       {"ready", counts.ready},
                                       {"index_only", counts.index_only},
                                       {"installed", counts.installed}});
    }
    safePrintLn(payload.dump(2));
    return 0;
  }

  for (const auto& [name, counts] : categories) {
    safePrintLn("  " + name + " packages=" + std::to_string(counts.packages) +
                " ready=" + std::to_string(counts.ready) +
                " index-only=" + std::to_string(counts.index_only) +
                " installed=" + std::to_string(counts.installed));
  }
  return 0;
}

auto show_info(const Options& opts, std::string_view name) -> int {
  auto index = load_index(opts.root);
  auto pkg = find_package(index, name);
  if (!pkg && !opts.json) {
    if (refresh_index_once(opts, "package not found in local index")) {
      index = load_index(opts.root);
      pkg = find_package(index, name);
    }
  }
  if (!pkg) {
    if (opts.json) {
      nlohmann::json payload = {{"schema", 1},
                                {"error", "package_not_found"},
                                {"package", std::string(name)}};
      safePrintLn(payload.dump(2));
    } else {
      safeErrorPrintLn("wpm: package not found after index update: " +
                       std::string(name));
    }
    return 1;
  }
  if (opts.json) {
    auto payload = package_info_json(opts.root, *pkg);
    payload["schema"] = 1;
    if (const auto target = package_alias_target(*pkg); !target.empty())
      payload["alias_of"] = target;
    if (package_is_bundle(*pkg))
      payload["installs"] = *package_bundle_members(*pkg);
    safePrintLn(payload.dump(2));
    return 0;
  }
  safePrintLn("Name: " + pkg->value("name", ""));
  safePrintLn("Version: " + pkg->value("version", ""));
  if (const auto target = package_alias_target(*pkg); !target.empty())
    safePrintLn("Alias of: " + target);
  if (const auto bundle_members = package_bundle_members(*pkg);
      package_is_bundle(*pkg) && bundle_members) {
    std::string list;
    for (const auto& member : *bundle_members) {
      if (!list.empty()) list += ", ";
      list += member;
    }
    safePrintLn("Bundle of: " + list);
  }
  safePrintLn("Kind: " + pkg->value("kind", ""));
  safePrintLn("Category: " + pkg->value("category", ""));
  safePrintLn("License: " + pkg->value("license", ""));
  safePrintLn("Commands: " + join_json_string_array(*pkg, "commands"));
  safePrintLn("Description: " + pkg->value("description", ""));
  safePrintLn("Install state: " + artifact_install_state(*pkg));
  auto artifact = artifact_for_current_arch(*pkg);
  safePrintLn("Artifact: " +
              std::string(artifact ? detect_arch_key() : "none"));
  if (artifact) {
    safePrintLn("Type: " + artifact->value("type", ""));
    const std::string runtime =
        artifact->value("runtime", pkg->value("runtime", std::string{}));
    if (!runtime.empty()) {
      safePrintLn("Runtime: " + runtime);
    }
    safePrintLn("URLs: " + std::to_string(artifact_urls(*artifact).size()));
    if (auto size = artifact_size_bytes(*artifact)) {
      safePrintLn("Size: " + human_size(*size));
    }
    std::string sha256 = artifact->value("sha256", "");
    safePrintLn("SHA256: " +
                std::string(sha256.empty() ? "missing" : "present"));
    size_t file_count =
        artifact->contains("files") && (*artifact)["files"].is_array()
            ? (*artifact)["files"].size()
            : 0;
    safePrintLn("Files: " + std::to_string(file_count));
  }
  return 0;
}

/// Whether one layer holds this package: a wpm receipt, or (pre-receipt
/// installs) every artifact destination present in that layer.
auto layer_has_package(const fs::path& root, const nlohmann::json& index,
                       std::string_view name) -> bool {
  if (package_has_receipt(root, name)) return true;
  auto pkg = find_package(index, name);
  return pkg && package_is_installed(root, *pkg);
}

/// Uninstall with scope semantics (#2018). In a dual-layer installation a
/// default (user-scope) uninstall removes only the user copy — the command
/// then falls back to the machine-layer version, which the output states —
/// and refuses a machine-only package with the elevated command to run.
auto uninstall_packages_scoped(const Options& opts,
                               std::span<const std::string_view> names)
    -> int {
  const auto layers = scope_layers(opts.root);
  if (opts.scope == "machine") {
    auto machine = require_writable_machine_layer(layers);
    if (!machine) return 1;
    auto lock = acquire_machine_write_lock(*machine, std::chrono::seconds(10));
    if (!lock) return 1;
    Options scoped = opts;
    scoped.root = *machine;
    return uninstall_packages(scoped, names);
  }
  if (!layers.dual()) return uninstall_packages(opts, names);

  if (layers.user_unavailable) {
    // Every non-machine name is a user-scope request; without a user
    // root there is nothing to route.
    print_user_root_unavailable_error();
    return 1;
  }
  auto user_index = load_index(layers.user);
  auto machine_index = load_index(*layers.machine);
  Options user_opts = opts;
  user_opts.root = layers.user;
  std::vector<std::string_view> user_names;
  std::vector<std::string> fallback_names;
  std::vector<UninstallExtraResult> refusals;
  for (const auto name : names) {
    // Presence is per layer: a package known only to the user layer's
    // index must not be misread as machine-only because the user index
    // happened to be empty and the machine one was loaded instead.
    const bool in_user = layer_has_package(layers.user, user_index, name);
    const bool in_machine =
        layer_has_package(*layers.machine, machine_index, name);
    if (!in_user && in_machine) {
      const std::string message = wpm_text(
          "command.wpm.error.uninstall_machine_only",
          "wpm: '{}' is provided by the machine-wide installation; use "
          "'wpm uninstall {} --scope machine' in an elevated shell",
          std::string(name), std::string(name));
      safeErrorPrintLn(message);
      refusals.push_back({std::string(name), "scope_machine_only", message});
      continue;
    }
    user_names.push_back(name);
    if (in_user && in_machine) fallback_names.push_back(std::string(name));
  }
  int rc = refusals.empty() ? 0 : 1;
  if (opts.json && user_names.empty() && !refusals.empty()) {
    // Nothing for the inner uninstall to do, but the refusals are still
    // owed to the JSON consumer as a payload.
    return uninstall_packages(user_opts, {}, refusals);
  }
  if (!user_names.empty() &&
      uninstall_packages(user_opts, user_names, refusals) != 0)
    rc = 1;
  if (!opts.json) {
    for (const auto& name : fallback_names) {
      // Only claim the fallback when the user copy actually went away.
      if (layer_has_package(layers.user, user_index, name)) continue;
      safePrintLn(wpm_text(
          "command.wpm.status.uninstall_fallback",
          "wpm: note: '{}' now falls back to the machine scope version",
          name));
    }
  }
  return rc;
}

/// `wpm update <package>...`: refresh a package in the selected layer.
/// Default (user scope) writes the user layer, shadowing any machine-layer
/// copy; --scope machine updates the shared layer for every user.
auto update_packages_scoped(const Options& opts,
                            std::span<const std::string_view> names) -> int {
  for (const auto name : names) {
    // The core image never goes through the package path, wherever it
    // sits in the batch.
    if (name == "winuxcmd" || name == "coreutils") {
      safeErrorPrintLn(wpm_text(
          "command.wpm.error.core_update_not_in_batch",
          "wpm: 'winuxcmd' cannot be updated as part of a package batch; "
          "run 'wpm update winuxcmd' on its own (add --scope machine on "
          "a per-machine installation)"));
      return 1;
    }
  }
  const auto layers = scope_layers(opts.root);
  Options scoped = opts;
  std::optional<MachineWriteLock> lock;
  if (opts.scope == "machine") {
    auto machine = require_writable_machine_layer(layers);
    if (!machine) return 1;
    lock = acquire_machine_write_lock(*machine, std::chrono::seconds(10));
    if (!lock) return 1;
    scoped.root = *machine;
  } else {
    if (layers.user_unavailable) {
      print_user_root_unavailable_error();
      return 1;
    }
    scoped.root = layers.user;
  }
  scoped.force = true;
  if (!scoped.dry_run) (void)ensure_install_layout(scoped.root);
  return install_packages(scoped, names);
}

auto print_usage() -> int {
  const std::string help =
      "Winux Package Manager {}\n"
      "Usage: wpm <command> [args] [options]\n"
      "\n"
      "Commands:\n"
      "  links list|rebuild|remove             manage WinuxCmd hardlinks\n"
      "  clean [cache|staging|all]             remove transient downloads and "
      "staging\n"
      "  cache clean [cache|staging|all]       alias for clean\n"
      "  index status|update                   inspect or refresh local index\n"
      "  update-index                          alias for index update\n"
      "  source list|use|add|region|test       manage and test index sources\n"
      "  list                                  list indexed packages and "
      "install state\n"
      "  categories                            list package categories and "
      "counts\n"
      "  search <query>                        search names, commands, "
      "categories, licenses\n"
      "  info <package>                        show package metadata\n"
      "  install <package>...                  install one or more packages; "
      "use\n"
      "                                        --force to reinstall or "
      "overwrite;\n"
      "                                        installs go to the user scope "
      "by\n"
      "                                        default, --scope machine "
      "writes the\n"
      "                                        shared machine layer "
      "(elevated)\n"
      "  installed [--scope user|machine]      list installed packages; "
      "merged\n"
      "                                        across scopes by default: "
      "[system]\n"
      "                                        preinstalled, [shared] "
      "machine scope,\n"
      "                                        user scope entries "
      "unmarked\n"
      "  export [--plain]                      print installed package names "
      "for profiles\n"
      "  restore <file>                        install packages from a plain "
      "list\n"
      "  outdated                              list installed packages with "
      "updates\n"
      "  uninstall|remove|erase <package>...   uninstall one or more packages; "
      "with both\n"
      "                                        scopes present only the user "
      "copy is\n"
      "                                        removed and the command falls "
      "back to the\n"
      "                                        machine scope version\n"
      "  expose <package>...                   create bin\\ command links for "
      "an\n"
      "                                        installed package\n"
      "  unexpose <package>...                 revoke a package's bin\\ "
      "command\n"
      "                                        links without uninstalling\n"
      "  update|upgrade winuxcmd               update WinuxCmd from local "
      "index\n"
      "  update|upgrade <package>...           update packages in the "
      "selected scope\n"
      "\n"
      "Options:\n"
      "  -r, --root <dir>                      manage a specific WinuxCmd "
      "root\n"
      "      --scope user|machine              install scope (default user); "
      "machine\n"
      "                                        writes the shared layer and "
      "needs an\n"
      "                                        elevated shell; wpm never "
      "elevates itself\n"
      "  -s, --source <name>                   use a specific index source\n"
      "  -a, --all                             show index-only packages in "
      "list "
      "output\n"
      "  -f, --force                           overwrite existing files when "
      "safe\n"
      "  -n, --dry-run                         show planned changes without "
      "writing\n"
      "  -v, --verbose                         print detailed progress\n"
      "  -y, --yes                             assume yes for interactive "
      "prompts\n"
      "      --category <name>                 filter list/search output by "
      "category\n"
      "      --json                            print machine-readable JSON\n"
      "      --plain                           print only package names for "
      "export\n"
      "      --proxy <url>                     use the given HTTP proxy for "
      "downloads (env: HTTP_PROXY,\n"
      "                                        HTTPS_PROXY, WPM_HTTP_PROXY, "
      "WPM_HTTPS_PROXY, NO_PROXY)\n"
      "      --from <manifest>                 install packages from a "
      "manifest "
      "file or URL\n"
      "                                        (TOML, JSON, or plain list)\n"
      "      --path                            (links rebuild) add the "
      "root's bin\n"
      "                                        directory to the user PATH\n"
      "      --no-path                         do not add the root's bin "
      "directory\n"
      "                                        to the user PATH\n"
      "      --help                            display this help and exit\n"
      "  -V, --version                         output version information and "
      "exit\n";
  safePrint(cmd::meta::format_custom_help(
      "wpm", wpm_text("command.wpm.custom_help", help, kVersion)));
  return 0;
}

auto build_options(const CommandContext<WPM_OPTIONS.size()>& ctx) -> Options {
  Options opts;
  std::string root = ctx.get<std::string>("--root", "");
  if (root.empty()) root = ctx.get<std::string>("-r", "");
  // `--root` is folded through the same bin-directory rule as the exe-path
  // inference: a caller that passes `usr\bin` gets the owning root instead of
  // a nested `usr\bin\usr\bin` link farm (see fold_bin_dir).
  opts.root = root.empty() ? default_root() : fold_bin_dir(fs::path(root));
  opts.scope = lower_ascii(ctx.get<std::string>("--scope", ""));
  opts.source = ctx.get<std::string>("--source", "");
  if (opts.source.empty()) opts.source = ctx.get<std::string>("-s", "");
  opts.all = ctx.get<bool>("--all", false) || ctx.get<bool>("-a", false);
  opts.force = ctx.get<bool>("--force", false) || ctx.get<bool>("-f", false);
  opts.dry_run =
      ctx.get<bool>("--dry-run", false) || ctx.get<bool>("-n", false);
  opts.verbose =
      ctx.get<bool>("--verbose", false) || ctx.get<bool>("-v", false);
  opts.yes = ctx.get<bool>("--yes", false) || ctx.get<bool>("-y", false);
  opts.path = ctx.get<bool>("--path", false);
  opts.no_path = ctx.get<bool>("--no-path", false);
  opts.category = ctx.get<std::string>("--category", "");
  opts.proxy = ctx.get<std::string>("--proxy", "");
  opts.from = ctx.get<std::string>("--from", "");
  opts.json = ctx.get<bool>("--json", false);
  opts.plain = ctx.has("--plain");
  if (!opts.dry_run) (void)ensure_install_layout(opts.root);
  return opts;
}

/// `wpm clean` with a backup selection also deletes rollback images
/// (clean_state prunes the backup directory for its root). On a
/// dual-layer installation whose primary root is the machine layer,
/// that deletion is a machine write: it takes the §6.4 lock so it
/// cannot remove the rollback image of an update still in flight. The
/// returned lock lives for the clean; std::nullopt means "not acquired"
/// and the caller must not proceed.
auto clean_with_backup_lock(const Options& opts, std::string_view selection)
    -> int {
  const auto layers = scope_layers(opts.root);
  std::optional<MachineWriteLock> lock;
  if (layers.dual() &&
      (selection.empty() || selection == "all" || selection == "backup")) {
    lock = acquire_machine_write_lock(*layers.machine,
                                      std::chrono::seconds(10));
    if (!lock) return 1;
  }
  return clean_state(opts, selection);
}

auto dispatch(const Options& opts, std::span<const std::string_view> args)
    -> int {
  if (args.empty()) return print_usage();

  if (!opts.scope.empty() && opts.scope != "user" && opts.scope != "machine") {
    safeErrorPrintLn(wpm_text("command.wpm.error.invalid_scope",
                              "wpm: invalid --scope '{}': expected user or "
                              "machine",
                              opts.scope));
    return 1;
  }

  if (!opts.proxy.empty() && !user_forced_proxy(opts)) {
    safeErrorPrintLn(wpm_text("command.wpm.error.invalid_proxy",
                              "wpm: invalid proxy '{}': use http://host:port",
                              opts.proxy));
    return 1;
  }

  // Finish removals a previous uninstall had to defer (a link another process
  // held open without FILE_SHARE_DELETE). This process usually does not map
  // those names, so retrying here is what empties usr\bin after the fact
  // (#218).
  if (!opts.dry_run) retry_pending_removals(opts.root, opts.verbose);

  if (args[0] == "__apply-update") {
    return apply_update(args.subspan(1));
  }

  if (args[0] == "links") {
    if (args.size() == 1 || args[1] == "list") return list_links(opts);
    if (args[1] == "rebuild") {
      // Links are rebuilt per root (#2018): the user layer into its own
      // bin, the machine layer into its own (which needs elevation; a
      // non-elevated run rebuilds the user layer and says so).
      const auto layers = scope_layers(opts.root);
      std::vector<fs::path> targets;
      std::optional<MachineWriteLock> lock;
      if (opts.scope == "machine") {
        auto machine = require_writable_machine_layer(layers);
        if (!machine) return 1;
        lock = acquire_machine_write_lock(*machine, std::chrono::seconds(10));
        if (!lock) return 1;
        targets.push_back(*machine);
      } else if (layers.dual()) {
        if (!layers.user_unavailable) {
          targets.push_back(layers.user);
        } else if (!opts.json) {
          safePrintLn(wpm_text(
              "command.wpm.status.links_user_skipped",
              "wpm: note: user scope links not rebuilt (LOCALAPPDATA is "
              "not set)"));
        }
        // An explicit --scope user rebuilds the user layer only. The
        // machine layer is rebuilt opportunistically, and only for an
        // unscoped rebuild, when this shell may write it; the lock
        // attempt does not wait, so an unprivileged or busy machine
        // layer is skipped with a note instead.
        if (opts.scope.empty()) {
          const bool machine_writable = scope_root_writable(*layers.machine);
          if (machine_writable)
            lock = acquire_machine_write_lock(*layers.machine,
                                              std::chrono::milliseconds(0),
                                              /*quiet=*/true);
          if (lock) {
            targets.push_back(*layers.machine);
          } else if (!opts.json && !machine_writable) {
            safePrintLn(wpm_text(
                "command.wpm.status.links_machine_skipped",
                "wpm: note: machine scope links not rebuilt (requires an "
                "elevated shell)"));
          }
        }
      } else {
        targets.push_back(opts.root);
      }
      int rc = 0;
      for (const auto& target : targets) {
        Options scoped = opts;
        scoped.root = target;
        if (rebuild_links(scoped.root, scoped.force, scoped.dry_run,
                          scoped.verbose) != 0)
          rc = 1;
      }
      if (rc == 0) {
        // #2013 consent gate: the niubash installer's [Run] step invokes
        // exactly this command line, and a user who declined the
        // installer's `path` task must not have PATH written behind that
        // decision - so the rebuild ensure is opt-in via --path, a flag
        // the installer's shipped command line does not pass. An
        // installer that wants wpm to own the write adds --path to its
        // [Run] line for users who did consent; the installer's own PATH
        // code covers the rest. __apply-update reaches rebuild_links
        // directly, never through here, so updates stay PATH-free too.
        Options path_opts = opts;
        if (layers.dual() && opts.scope != "machine" &&
            !layers.user_unavailable)
          path_opts.root = layers.user;
        auto outcome =
            ensure_user_path_entry(path_opts, opts.path && !opts.no_path);
        outcome.hint = !opts.path && !opts.no_path;
        if (opts.json) {
          nlohmann::json payload = {{"schema", 1}};
          report_user_path(path_opts, outcome, &payload);
          safePrintLn(payload.dump(2));
        } else {
          report_user_path(path_opts, outcome, nullptr);
        }
      }
      return rc;
    }
    if (args[1] == "remove") {
      return remove_links(opts.root, opts.dry_run);
    }
    if (args[1] == "verify") return verify_links(opts);
    safeErrorPrintLn(
        winux::i18n::translate("command.wpm.error.usage.links",
                               "wpm: usage: wpm links list|rebuild|remove|verify"));
    return 1;
  }

  if (args[0] == "clean") {
    return clean_with_backup_lock(
        opts, args.size() >= 2 ? args[1] : std::string_view{});
  }
  if (args[0] == "cache") {
    if (args.size() >= 2 && args[1] == "clean")
      return clean_with_backup_lock(
          opts, args.size() >= 3 ? args[2] : std::string_view{});
    safeErrorPrintLn(winux::i18n::translate(
        "command.wpm.error.usage.cache",
        "wpm: usage: wpm cache clean [cache|staging|all]"));
    return 1;
  }

  if (args[0] == "index" || args[0] == "update-index") {
    if (args[0] == "update-index" || (args.size() >= 2 && args[1] == "update"))
      return update_index(opts, opts.json);
    if (args.size() == 1 || args[1] == "status")
      return print_index_status(opts);
    safeErrorPrintLn(
        winux::i18n::translate("command.wpm.error.usage.index",
                               "wpm: usage: wpm index status|update"));
    return 1;
  }

  if (args[0] == "source") {
    if (args.size() == 1 || args[1] == "list") return list_sources(opts);
    if (args[1] == "use" && args.size() >= 3) return source_use(opts, args[2]);
    if (args[1] == "add" && args.size() >= 4)
      return source_add(opts, args[2], args[3]);
    if ((args[1] == "remove" || args[1] == "delete") && args.size() >= 3)
      return source_remove(opts, args[2]);
    if (args[1] == "region" && args.size() >= 3)
      return source_region(opts, args[2]);
    if (args[1] == "test") return update_index(opts, opts.json);
    safeErrorPrintLn(winux::i18n::translate(
        "command.wpm.error.usage.source",
        "wpm: usage: wpm source list|use <name>|add <name> <url>|"
        "remove <name>|region <auto|global|cn>|test"));
    return 1;
  }

  if (args[0] == "list") return list_packages(opts);
  if (args[0] == "categories") return list_categories(opts);
  if (args[0] == "installed") return list_installed_packages(opts);
  if (args[0] == "outdated") return list_outdated(opts);
  if (args[0] == "uninstall" || args[0] == "remove" || args[0] == "erase") {
    if (args.size() >= 2) {
      std::vector<std::string_view> packages;
      packages.reserve(args.size() - 1);
      for (size_t i = 1; i < args.size(); ++i) packages.push_back(args[i]);
      return uninstall_packages_scoped(opts, packages);
    }
    safeErrorPrintLn(winux::i18n::translate(
        "command.wpm.error.usage.uninstall",
        "wpm: usage: wpm uninstall <package>... [--dry-run]"));
    return 1;
  }
  if (args[0] == "export") {
    if (args.size() == 1 || opts.plain ||
        (args.size() == 2 && args[1] == "--plain")) {
      return export_installed_packages_plain(opts);
    }
    safeErrorPrintLn(winux::i18n::translate(
        "command.wpm.error.usage.export", "wpm: usage: wpm export [--plain]"));
    return 1;
  }
  if (args[0] == "restore") {
    if (args.size() == 2) {
      // Restore installs a profile's packages, so it selects its layer
      // exactly like install (#2018): the user layer by default — never
      // silently into the shared machine root — and the machine layer
      // only with --scope machine, elevation and the §6.4 lock.
      const auto layers = scope_layers(opts.root);
      Options scoped = opts;
      std::optional<MachineWriteLock> lock;
      if (opts.scope == "machine") {
        auto machine = require_writable_machine_layer(layers);
        if (!machine) return 1;
        lock = acquire_machine_write_lock(*machine, std::chrono::seconds(10));
        if (!lock) return 1;
        scoped.root = *machine;
      } else {
        if (layers.user_unavailable) {
          print_user_root_unavailable_error();
          return 1;
        }
        scoped.root = layers.user;
      }
      if (!scoped.dry_run) (void)ensure_install_layout(scoped.root);
      return restore_packages(scoped, fs::path(std::string(args[1])));
    }
    safeErrorPrintLn(winux::i18n::translate("command.wpm.error.usage.restore",
                                            "wpm: usage: wpm restore <file>"));
    return 1;
  }
  if (args[0] == "search")
    return list_packages(opts, args.size() >= 2 ? args[1] : std::string_view{});
  if (args[0] == "info") {
    if (args.size() >= 2) return show_info(opts, args[1]);
    safeErrorPrintLn(winux::i18n::translate("command.wpm.error.usage.info",
                                            "wpm: usage: wpm info <package>"));
    return 1;
  }
  if (args[0] == "install") {
    std::vector<std::string_view> packages;
    packages.reserve(args.size() - 1);
    for (size_t i = 1; i < args.size(); ++i) packages.push_back(args[i]);
    // Default installs land in the user layer (#2018); --scope machine
    // writes the shared layer and requires an elevated, writable root,
    // serialised against other elevated writers by the §6.4 lock.
    const auto layers = scope_layers(opts.root);
    Options scoped = opts;
    std::optional<MachineWriteLock> lock;
    if (opts.scope == "machine") {
      auto machine = require_writable_machine_layer(layers);
      if (!machine) return 1;
      lock = acquire_machine_write_lock(*machine, std::chrono::seconds(10));
      if (!lock) return 1;
      scoped.root = *machine;
    } else {
      if (layers.user_unavailable) {
        print_user_root_unavailable_error();
        return 1;
      }
      scoped.root = layers.user;
    }
    if (!scoped.dry_run) (void)ensure_install_layout(scoped.root);
    if (!opts.from.empty()) {
      if (!packages.empty()) {
        safeErrorPrintLn(winux::i18n::translate(
            "command.wpm.error.manifest_conflict",
            "wpm: --from cannot be combined with package arguments"));
        return 1;
      }
      return install_from_manifest(scoped, opts.from);
    }
    if (!packages.empty()) return install_packages(scoped, packages);
    safeErrorPrintLn(
        winux::i18n::translate("command.wpm.error.usage.install",
                               "wpm: usage: wpm install <package>... "
                               "[--from <manifest>]"));
    return 1;
  }
  if (args[0] == "expose" || args[0] == "unexpose") {
    const bool expose = args[0] == "expose";
    if (args.size() >= 2) {
      std::vector<std::string_view> packages;
      packages.reserve(args.size() - 1);
      for (size_t i = 1; i < args.size(); ++i) packages.push_back(args[i]);
      return expose_packages(opts, packages, expose);
    }
    safeErrorPrintLn(wpm_text(
        expose ? "command.wpm.error.usage.expose"
               : "command.wpm.error.usage.unexpose",
        expose ? "wpm: usage: wpm expose <package>... [--force] [--dry-run]"
               : "wpm: usage: wpm unexpose <package>... [--dry-run]"));
    return 1;
  }
  if (args[0] == "update" || args[0] == "upgrade") {
    // The dedicated core path is only for updating the core alone. A
    // batch that merely *contains* the core name falls through to
    // update_packages_scoped, which refuses it before anything is
    // written (previously `wpm update winuxcmd jq` silently ignored
    // jq, and `wpm update jq winuxcmd` treated the core as a package).
    if (args.size() == 2 && (args[1] == "winuxcmd" || args[1] == "coreutils")) {
      // Updating the core under a per-machine installation is a
      // machine-scope write (#2018, design-1144-final.md §9.2): without
      // an explicit --scope machine it is refused — for every user,
      // elevated or not — so the core image is never copied into the
      // user layer and never half-applied. With --scope machine it
      // follows the §6.4/§6.5 path: lock, staging, occupancy check.
      const auto layers = scope_layers(opts.root);
      if (layers.dual()) {
        if (opts.scope != "machine") {
          safeErrorPrintLn(wpm_text(
              "command.wpm.error.core_machine_scope_required",
              "wpm: winuxcmd is part of the machine-wide installation "
              "({}); run 'wpm update winuxcmd --scope machine' from an "
              "elevated shell, or update the whole installation with "
              "'niu --self-update'",
              layers.machine->string()));
          return 1;
        }
        auto machine = require_writable_machine_layer(layers);
        if (!machine) return 1;
        auto lock =
            acquire_machine_write_lock(*machine, std::chrono::seconds(10));
        if (!lock) return 1;
        Options scoped = opts;
        scoped.root = *machine;
        return update_winuxcmd(scoped, &*lock);
      }
      if (opts.scope == "machine") {
        print_no_machine_scope_error();
        return 1;
      }
      return update_winuxcmd(opts, nullptr);
    }
    if (args.size() >= 2) {
      std::vector<std::string_view> packages;
      packages.reserve(args.size() - 1);
      for (size_t i = 1; i < args.size(); ++i) packages.push_back(args[i]);
      return update_packages_scoped(opts, packages);
    }
    safeErrorPrintLn(
        winux::i18n::translate("command.wpm.error.usage.update",
                               "wpm: usage: wpm update|upgrade winuxcmd"));
    return 1;
  }
  if (args[0] == "version") {
    safePrintLn(wpm_text("command.wpm.version", "wpm {}", kVersion));
    return 0;
  }

  safeErrorPrintLn(wpm_text("command.wpm.error.unknown_command",
                            "wpm: unknown command: {}", args[0]));
  return 1;
}

}  // namespace wpm

REGISTER_COMMAND(
    wpm, "wpm", "manage WinuxCmd packages and command links",
    "WPM is WinuxCmd's internal package and link manager. It keeps a local "
    "package index, downloads artifacts with WinHTTP, updates WinuxCmd, cleans "
    "transient state, and rebuilds command hardlinks without external scripts.",
    "  wpm links rebuild\n"
    "  wpm clean\n"
    "  wpm index update\n"
    "  wpm source list\n"
    "  wpm source region auto|global|cn\n"
    "  wpm outdated\n"
    "  wpm uninstall <package>\n"
    "  wpm install <package> --scope machine\n"
    "  wpm expose <package>\n"
    "  wpm unexpose <package>\n"
    "  wpm update winuxcmd",
    "winuxcmd(1), ln(1)", "WinuxCmd Project", "Copyright (c) 2026 WinuxCmd",
    WPM_OPTIONS) {
  try {
    auto opts = wpm::build_options(ctx);
    return wpm::dispatch(
        opts, std::span<const std::string_view>(ctx.positionals.data(),
                                                ctx.positionals.size()));
  } catch (const std::exception& e) {
    safeErrorPrintLn(winux::i18n::format("command.wpm.error.exception",
                                         "wpm: {}", e.what()));
    return 1;
  }
}
