// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - @contributor1 caomengxuan666 2507560089@qq.com
///   - @contributor2 <email2@example.com>
///   - @contributor3 <email3@example.com>
/// @Description: Implemention for cp.
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h

#include <winioctl.h>  // For FSCTL_GET_REPARSE_POINT (junction targets)
#pragma comment(lib, "shlwapi.lib")
#include "core/command_macros.h"

import std;
import core;
import utils;
/**
 * @brief CP command options definition
 *
 * This array defines all the options supported by the cp command.
 * Each option is described with its short form, long form, and description.
 * The implementation status is also indicated for each option.
 *
 * @par Options:
 *
 * - @a -a, @a --archive: Same as -dR --preserve=all [IMPLEMENTED]
 * - @a -b: Like --backup but does not accept an argument [IMPLEMENTED]
 * - @a -d: Same as --no-dereference --preserve=links [IMPLEMENTED]
 * - @a -f, @a --force: If an existing destination file cannot be opened, remove
 * it and try again [TODO]
 * - @a -i, @a --interactive: Prompt before overwrite [IMPLEMENTED]
 * - @a -H: Follow command-line symbolic links in SOURCE [TODO]
 * - @a -l, @a --link: Hard link files instead of copying [TODO]
 * - @a -L, @a --dereference: Always follow symbolic links in SOURCE [TODO]
 * - @a -n, @a --no-clobber: Do not overwrite an existing file and do not fail
 * [TODO]
 * - @a -P, @a --no-dereference: Never follow symbolic links in SOURCE
 * [IMPLEMENTED]
 * - @a -p: Same as --preserve=mode,ownership,timestamps [TODO]
 * - @a -R, @a --recursive: Copy directories recursively [IMPLEMENTED]
 * - @a -r, @a --recursive: Copy directories recursively [IMPLEMENTED]
 * - @a -s, @a --symbolic-link: Make symbolic links instead of copying [TODO]
 * - @a -S, @a --suffix: Override the usual backup suffix [IMPLEMENTED]
 * - @a -t, @a --target-directory: Copy all SOURCE arguments into DIRECTORY
 * [IMPLEMENTED]
 * - @a -T, @a --no-target-directory: Treat DEST as a normal file [IMPLEMENTED]
 * - @a -u: Equivalent to --update[=older] [IMPLEMENTED]
 * - @a -v, @a --verbose: Explain what is being done [IMPLEMENTED]
 * - @a -x, @a --one-file-system: Stay on this file system [TODO]
 * - @a -Z: Set SELinux security context of destination file to default type
 * [TODO]
 * - @a --parent, @a --parents: Use full source file name under DIRECTORY
 * [IMPLEMENTED]
 * - @a --debug: Explain how a file is copied [IMPLEMENTED AS VERBOSE]
 */

using cmd::meta::OptionMeta;
using cmd::meta::OptionType;

// ======================================================
// Constants
// ======================================================
namespace cp_constants {
constexpr char DEFAULT_BACKUP_SUFFIX[] = "~";
}

// ======================================================
// Options (constexpr)
// ======================================================

// [GNU] -a, --archive: same as -dR --preserve=all
// [GNU] -b: like --backup but does not accept an argument
// [GNU] --backup: make a backup of each existing destination file
// [GNU] -d: same as --no-dereference --preserve=links
// [GNU] -f, --force: remove existing destination and try again
// [GNU] -i, --interactive: prompt before overwrite
// [GNU] -H: follow command-line symbolic links in SOURCE
// [GNU] -l, --link: hard link files instead of copying
// [GNU] -L, --dereference: always follow symbolic links in SOURCE
// [GNU] -n, --no-clobber: do not overwrite an existing file
// [GNU] -P, --no-dereference: never follow symbolic links in SOURCE
// [GNU] -p: same as --preserve=mode,ownership,timestamps
// [GNU] -R, --recursive: copy directories recursively
// [GNU] -r, --recursive: copy directories recursively (alias for -R)
// [GNU] -s, --symbolic-link: make symbolic links instead of copying
// [GNU] -S, --suffix: override the usual backup suffix
// [GNU] -t, --target-directory: copy all SOURCE arguments into DIRECTORY
// [GNU] -T, --no-target-directory: treat DEST as a normal file
// [GNU] --strip-trailing-slashes: remove trailing slashes from SOURCE
// [GNU] -u, --update: equivalent to --update[=older]
// [GNU] -v, --verbose: explain what is being done
// [GNU] --debug: explain how a file is copied; implies --verbose
// [GNU] -x, --one-file-system: stay on this file system
// [DIFFERS] -Z: SELinux contexts are unavailable on Windows
// [IMPLEMENTED] --remove-destination: remove each existing destination file
// before open [GNU] --attributes-only: don't copy the file data, just the
// attributes [GNU] --parents: use full source file name under DIRECTORY [GNU]
// --parent: alias for --parents [GNU] --sparse: control creation of sparse
// files [GNU] --reflink: control clone/CoW copies [GNU] --preserve: preserve
// the specified attributes [GNU] --no-preserve: don't preserve the specified
// attributes [GNU] --copy-contents: copy contents of special files when
// recursive [IMPLEMENTED] --keep-directory-symlink: follow existing symlink to
// directory Windows directory operations follow an existing destination
// directory symlink.
auto constexpr CP_OPTIONS = std::array{
    OPTION("", "--keep-directory-symlink",
           "follow existing symlink to directory"),
    OPTION("-a", "--archive", "same as -dR --preserve=all"),
    OPTION("-b", "", "like --backup but does not accept an argument"),
    OPTION("", "--backup", "make a backup of each existing destination file",
           OPTIONAL_STRING_TYPE),
    OPTION("-d", "", "same as --no-dereference --preserve=links"),
    OPTION("-f", "--force",
           "if an existing destination file cannot be opened, remove it and "
           "try again"),
    OPTION("-i", "--interactive", "prompt before overwrite"),
    OPTION("-H", "", "follow command-line symbolic links in SOURCE"),
    OPTION("-l", "--link", "hard link files instead of copying"),
    OPTION("-L", "--dereference", "always follow symbolic links in SOURCE"),
    OPTION("-n", "--no-clobber",
           "do not overwrite an existing file and do not fail"),
    OPTION("-P", "--no-dereference", "never follow symbolic links in SOURCE"),
    OPTION("-p", "", "same as --preserve=mode,ownership,timestamps"),
    OPTION("-R", "--recursive", "copy directories recursively"),
    OPTION("-r", "--recursive", "copy directories recursively"),
    OPTION("-s", "--symbolic-link", "make symbolic links instead of copying"),
    OPTION("-S", "--suffix", "override the usual backup suffix", STRING_TYPE),
    OPTION("-t", "--target-directory",
           "copy all SOURCE arguments into DIRECTORY", STRING_TYPE),
    OPTION("-T", "--no-target-directory", "treat DEST as a normal file"),
    OPTION("", "--strip-trailing-slashes",
           "remove any trailing slashes from each SOURCE argument"),
    OPTION("-u", "--update", "equivalent to --update[=older]",
           OPTIONAL_STRING_TYPE),
    OPTION("-v", "--verbose", "explain what is being done"),
    OPTION("", "--debug", "explain how a file is copied; implies --verbose"),
    // [GNU] cp has no -g/--progress-bar; that is a WinuxCmd extension
    // dropped in #1411.
    OPTION("-x", "--one-file-system", "stay on this file system"),
    // [DIFFERS] SELinux security contexts are unavailable on Windows.
    OPTION("-Z", "",
           "set SELinux security context of destination file to default type"),
    OPTION(
        "", "--remove-destination",
        "remove each existing destination file before attempting to open it"),
    OPTION("", "--attributes-only",
           "don't copy the file data, just the attributes"),
    OPTION("", "--parents", "use full source file name under DIRECTORY"),
    OPTION("", "--parent", "use full source file name under DIRECTORY"),
    // [GNU] --path: deprecated compatibility alias for --parents (kept in
    // the GNU option table since the fileutils era) (#1066).
    OPTION("", "--path", "use full source file name under DIRECTORY"),
    OPTION("", "--sparse", "control creation of sparse files", STRING_TYPE),
    OPTION("", "--reflink", "control clone/CoW copies", OPTIONAL_STRING_TYPE),
    OPTION("", "--preserve", "preserve the specified attributes", STRING_TYPE),
    OPTION("", "--no-preserve", "don't preserve the specified attributes",
           STRING_TYPE),
    OPTION("", "--copy-contents",
           "copy contents of special files when recursive"),
    // [GNU] cp has no -c short option; the SELinux context option is
    // spelled -Z or --context only (#1355).
    OPTION("", "--context",
           "set SELinux security context of destination file to default type")};

// ======================================================
// Pipeline components
// ======================================================
namespace cp_pipeline {
namespace cp = core::pipeline;

auto normalize_path_separators(std::string path) -> std::string {
  std::ranges::replace(path, '/', '\\');
  return path;
}

// [GNU] #1366: the path --parents grafts under the destination: the
// source's full path with its root stripped, computed from the operand
// text (never from the folded native path — a "/"-rooted shell spelling
// grafts as spelled, not as its payload-tree resolution).  An absolute
// source (drive letter, rooted, or UNC) contributes every component below
// its root; splicing the raw operand text after the destination used to
// embed a literal "Z:" component (dest\Z:\...) and corrupt the graft.
// The MSYS drive spellings fold textually (/x/... and /cygdrive/x/...
// name X:\...).  Relative sources keep their components unchanged.
auto parents_graft_path(const std::string& srcPath) -> std::string {
  std::string graft = normalize_path_separators(srcPath);
  const std::string cygdrive = "\\cygdrive\\";
  if (graft.size() > cygdrive.size() + 1 &&
      graft.compare(0, cygdrive.size(), cygdrive) == 0 &&
      std::isalpha(static_cast<unsigned char>(graft[cygdrive.size()])) &&
      graft[cygdrive.size() + 1] == '\\') {
    graft = graft.substr(cygdrive.size(), 1) + ":\\" +
            graft.substr(cygdrive.size() + 2);
  } else if (graft.size() >= 3 && graft[0] == '\\' &&
             std::isalpha(static_cast<unsigned char>(graft[1])) &&
             graft[2] == '\\') {
    graft = std::string(1, graft[1]) + ":\\" + graft.substr(3);
  }
  if (graft.size() >= 2 && graft[1] == ':' &&
      std::isalpha(static_cast<unsigned char>(graft[0]))) {
    graft.erase(0, 2);
  }
  while (!graft.empty() && graft.front() == '\\') {
    graft.erase(0, 1);
  }
  return graft;
}

auto strip_trailing_slashes(std::string path) -> std::string {
  while (path.size() > 1 && (path.back() == '\\' || path.back() == '/')) {
    if (path.size() == 3 && path[1] == ':') break;
    path.pop_back();
  }
  return path;
}

// [GNU] cp operands are pathnames: on this platform they arrive either in
// Windows drive form (D:/x) or MSYS drive form (/d/x, /cygdrive/d/x), and
// both denote the same file — GNU coreutils under MSYS accepts either in
// any combination. Route every Win32/filesystem call through the shared
// API-path boundary (the same invariant mv/install use; #1140) so a
// POSIX-form operand is not mistaken for a current-drive root-relative
// path (\d\x) and fails ENOENT at the stat/open gates (#1145).
// Diagnostics keep quoting the operand as typed.
auto api_operand_w(std::string_view path) -> std::wstring {
  return native_path::make_api_path_operand(path).extended;
}

// ----------------------------------------------
// 1. Validate arguments
// ----------------------------------------------
auto validate_arguments(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<std::pair<std::vector<std::string>, std::string>> {
  std::vector<std::string> sourcePaths;
  std::string destPath;

  // Get target directory if specified
  std::string target_dir = ctx.get<std::string>("--target-directory", "");
  if (target_dir.empty()) {
    target_dir = ctx.get<std::string>("-t", "");
  }
  if (!target_dir.empty()) {
    bool no_target_directory = ctx.get<bool>("-T", false) ||
                               ctx.get<bool>("--no-target-directory", false);
    if (no_target_directory) {
      return std::unexpected(
          "cannot combine --target-directory (-t) and --no-target-directory "
          "(-T)\nTry 'cp --help' for more information.");
    }

    DWORD attr = native_path::attributes_w(api_operand_w(target_dir));
    if (attr == INVALID_FILE_ATTRIBUTES) {
      return std::unexpected("target directory '" + target_dir +
                             "': No such file or directory");
    }
    if (!(attr & FILE_ATTRIBUTE_DIRECTORY)) {
      return std::unexpected("target directory '" + target_dir +
                             "': Not a directory");
    }

    destPath = target_dir;
    for (auto arg : ctx.positionals) {
      sourcePaths.emplace_back(arg);
    }
    if (sourcePaths.empty()) {
      return std::unexpected(
          "missing file operand\nTry 'cp --help' for more information.");
    }
  } else {
    // Regular case: last argument is destination
    if (ctx.positionals.empty()) {
      return std::unexpected(
          "missing file operand\nTry 'cp --help' for more information.");
    }
    if (ctx.positionals.size() < 2) {
      return std::unexpected("missing destination file operand after '" +
                             std::string(ctx.positionals[0]) +
                             "'\nTry 'cp --help' for more information.");
    }

    for (size_t i = 0; i < ctx.positionals.size() - 1; ++i) {
      sourcePaths.emplace_back(ctx.positionals[i]);
    }
    destPath = std::string(ctx.positionals.back());
  }

  if (sourcePaths.empty()) {
    return std::unexpected(
        "missing file operand\nTry 'cp --help' for more information.");
  }

  return std::pair{sourcePaths, destPath};
}

// ----------------------------------------------
// 2. Check if destination is directory
// ----------------------------------------------
auto check_destination(
    const std::pair<std::vector<std::string>, std::string>& paths,
    bool no_target_directory, bool parents, bool strip_slashes)
    -> cp::Result<std::tuple<std::vector<std::string>, std::string, bool>> {
  auto [sourcePaths, destPath] = paths;

  DWORD attr = native_path::attributes_w(api_operand_w(destPath));
  bool destIsDir = !no_target_directory && (attr != INVALID_FILE_ATTRIBUTES) &&
                   (attr & FILE_ATTRIBUTE_DIRECTORY);

  // [GNU] --parents requires an existing directory destination (#1066).
  if (parents && !destIsDir) {
    return std::unexpected(
        "with --parents, the destination must be a directory");
  }

  if (sourcePaths.size() > 1 && !destIsDir) {
    // GNU 9.4: errno-style diagnostics naming the target operand.
    if (attr == INVALID_FILE_ATTRIBUTES) {
      return std::unexpected("target '" + destPath +
                             "': No such file or directory");
    }
    return std::unexpected("target '" + destPath + "': Not a directory");
  }

  // [GNU] coreutils cp.c: remove_trailing_slashes only strips trailing
  // slashes from source file names when copying into a target directory.
  if (destIsDir && strip_slashes) {
    for (auto& src : sourcePaths) {
      src = strip_trailing_slashes(std::move(src));
    }
  }

  return std::tuple{sourcePaths, destPath, destIsDir};
}

// ----------------------------------------------
// 3. Create directory recursively
// ----------------------------------------------
auto create_directory_recursive(const std::string& path) -> cp::Result<bool> {
  auto operand = native_path::make_api_path_operand(path);
  if (CreateDirectoryW(operand.extended.c_str(), NULL) ||
      GetLastError() == ERROR_ALREADY_EXISTS) {
    return true;
  }

  // If parent directory doesn't exist, create it first
  size_t lastSlash = path.find_last_of("\\/");
  if (lastSlash == std::string::npos) {
    return std::unexpected("cannot create directory");
  }

  std::string parentPath = path.substr(0, lastSlash);
  auto parentResult = create_directory_recursive(parentPath);
  if (!parentResult) {
    return parentResult;
  }

  // Now create the current directory
  if (CreateDirectoryW(operand.extended.c_str(), NULL) == 0) {
    return std::unexpected("cannot create directory");
  }

  return true;
}

// [GNU] stat(2) resolves the whole source link chain (#1647, #1693).  Win32
// does not: a WSL DrvFs LX symlink (tag 0xA000001D) cannot be opened or
// traversed at all, and a symlink whose reparse point is file-flagged but
// whose target is a directory is reported as a non-directory entry.  These
// helpers read the stored target and resolve it in user space; defined below
// next to the reparse readers.
auto resolved_link_target_w(const std::string& path)
    -> std::optional<std::wstring>;
auto dereferenced_source_path(const std::string& path)
    -> std::optional<std::string>;

// ----------------------------------------------
// 4. Check if path exists
// ----------------------------------------------
auto path_exists(const std::string& path) -> cp::Result<bool> {
  // Pseudo-device operands (NUL, /dev/null, /dev/std*, /proc/*/fd/N) carry
  // no file attributes but are valid copy sources like under GNU
  // (#1055/#1056).
  if (native_path::resolve_pseudo_device_w(native_path::from_utf8(path))) {
    if (native_path::pseudo_device_std_fd(path) == std::optional<int>(0)) {
      // /dev/stdin dangles (ENOENT) when fd 0 is closed — GNU reports
      // "cannot stat ... No such file or directory".
      return !file_io::stdin_is_bad();
    }
    return true;
  }
  // [GNU] cp's source probe is stat(2) — it FOLLOWS a symbolic link
  // (copy.c:2247-2256: follow_fstatat() with AT_SYMLINK_NOFOLLOW only under
  // --no-dereference, then `cannot stat %s` on failure).  A dangling link
  // must therefore be a stat failure ("cannot stat 'x': No such file or
  // directory"), not an open failure.  GetFileAttributesW
  // answers a dangling reparse point with the link's own attributes, so it
  // reported the operand as existing and the copy died later in
  // open_binary_file ("cannot open 'x' for reading", a different diagnostic
  // and a different errno path).  std::filesystem::status is the stat-shaped
  // probe; the link chain is resolved first so Win32's blind spots (DrvFs LX
  // symlinks, file-flagged directory symlinks) behave like the kernel stat.
  const std::string probe = dereferenced_source_path(path).value_or(path);
  std::error_code ec;
  const auto status =
      std::filesystem::status(std::filesystem::path(api_operand_w(probe)), ec);
  return !ec && status.type() != std::filesystem::file_type::not_found;
}

// ----------------------------------------------
// 5. Check if path exists and is directory
// ----------------------------------------------
auto path_exists_and_is_directory(const std::string& path) -> cp::Result<bool> {
  // [GNU] -H and -L stat the source through the link, so a command-line
  // link to a directory is a directory regardless of the link's own
  // DIRECTORY attribute (#1693).
  const std::string probe = dereferenced_source_path(path).value_or(path);
  DWORD attr = native_path::attributes_w(api_operand_w(probe));
  return (attr != INVALID_FILE_ATTRIBUTES) && (attr & FILE_ATTRIBUTE_DIRECTORY);
}

auto archive_enabled(const CommandContext<CP_OPTIONS.size()>& ctx) -> bool {
  return ctx.get<bool>("--archive", false) || ctx.get<bool>("-a", false);
}

// [GNU] The --preserve/--no-preserve attribute set (coreutils-9.4
// cp.c:872-935 decode_preserve_arg): each option takes a comma list of
// mode, timestamps, ownership, links, context, xattr, all; a bare
// --preserve means 'all'.  -p contributes mode+ownership+timestamps and
// -a/--archive contributes all.  Attribute names match exactly or by
// unique prefix (argmatch); every name has a distinct first letter, so
// prefixes are never ambiguous here.  Of the six attributes only mode
// (the Windows file attributes) and timestamps have a Windows effect;
// ownership, links, context and xattr are accepted and tracked so the
// list arithmetic and validation match GNU.
struct PreserveAttrs {
  bool mode = false;
  bool timestamps = false;
  bool ownership = false;
  bool links = false;
  bool context = false;
  bool xattr = false;

  auto any() const -> bool {
    return mode || timestamps || ownership || links || context || xattr;
  }
  auto set_all(bool on) -> void {
    mode = timestamps = ownership = links = context = xattr = on;
  }
};

auto apply_preserve_list(std::string_view list, bool on, const char* option,
                         PreserveAttrs& attrs) -> cp::Result<void> {
  static constexpr std::array<std::string_view, 7> kNames = {
      "mode", "timestamps", "ownership", "links", "context", "xattr", "all"};
  size_t begin = 0;
  while (true) {
    const size_t comma = list.find(',', begin);
    const std::string_view token =
        list.substr(begin, comma == std::string_view::npos
                               ? std::string_view::npos
                               : comma - begin);
    std::string_view matched;
    for (const std::string_view name : kNames) {
      if (name == token || (!token.empty() && name.starts_with(token))) {
        matched = name;
        break;
      }
    }
    if (matched.empty()) {
      return std::unexpected("invalid argument '" + std::string(token) +
                             "' for '" + option +
                             "'\n"
                             "Valid arguments are:\n"
                             "  - 'mode'\n"
                             "  - 'timestamps'\n"
                             "  - 'ownership'\n"
                             "  - 'links'\n"
                             "  - 'context'\n"
                             "  - 'xattr'\n"
                             "  - 'all'\n"
                             "Try 'cp --help' for more information.");
    }
    if (matched == "all") {
      attrs.set_all(on);
    } else if (matched == "mode") {
      attrs.mode = on;
    } else if (matched == "timestamps") {
      attrs.timestamps = on;
    } else if (matched == "ownership") {
      attrs.ownership = on;
    } else if (matched == "links") {
      attrs.links = on;
    } else if (matched == "context") {
      attrs.context = on;
    } else {
      attrs.xattr = on;
    }
    if (comma == std::string_view::npos) break;
    begin = comma + 1;
  }
  return {};
}

auto parse_preserve_attrs(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<PreserveAttrs> {
  PreserveAttrs attrs;
  if (archive_enabled(ctx)) attrs.set_all(true);
  if (ctx.get<bool>("-p", false)) {
    attrs.mode = true;
    attrs.ownership = true;
    attrs.timestamps = true;
  }
  // GNU applies the options in argv order; the context records presence
  // and value only, so --preserve is applied before --no-preserve here.
  if (ctx.has("--preserve")) {
    const std::string value = ctx.get<std::string>("--preserve", "");
    if (value.empty()) {
      attrs.set_all(true);
    } else if (auto r = apply_preserve_list(value, true, "--preserve", attrs);
               !r) {
      return std::unexpected(r.error());
    }
  }
  if (ctx.has("--no-preserve")) {
    const std::string value = ctx.get<std::string>("--no-preserve", "");
    if (value.empty()) {
      attrs.set_all(false);
    } else if (auto r =
                   apply_preserve_list(value, false, "--no-preserve", attrs);
               !r) {
      return std::unexpected(r.error());
    }
  }
  return attrs;
}

// Parse variant for copy paths: run_cp_pipeline has already validated
// the lists, so an error here is unreachable and degrades to no
// preservation rather than failing a copy midway.
auto preserve_attrs(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> PreserveAttrs {
  auto parsed = parse_preserve_attrs(ctx);
  return parsed ? *parsed : PreserveAttrs{};
}

auto preserve_metadata(const std::string& srcPath, const std::string& destPath,
                       PreserveAttrs attrs) -> cp::Result<bool> {
  auto src_operand = native_path::make_api_path_operand(srcPath);
  auto dest_operand = native_path::make_api_path_operand(destPath);

  WIN32_FILE_ATTRIBUTE_DATA src_data{};
  if (!GetFileAttributesExW(src_operand.extended.c_str(), GetFileExInfoStandard,
                            &src_data)) {
    return std::unexpected("cannot read source metadata");
  }

  if (attrs.timestamps) {
    const DWORD flags = (src_data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)
                            ? FILE_FLAG_BACKUP_SEMANTICS
                            : 0;
    HANDLE handle =
        CreateFileW(dest_operand.extended.c_str(), FILE_WRITE_ATTRIBUTES,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    nullptr, OPEN_EXISTING, flags, nullptr);
    if (handle == INVALID_HANDLE_VALUE &&
        GetLastError() == ERROR_FILE_NOT_FOUND &&
        !(src_data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) {
      handle = CreateFileW(dest_operand.extended.c_str(),
                           FILE_WRITE_ATTRIBUTES,
                           FILE_SHARE_READ | FILE_SHARE_WRITE |
                               FILE_SHARE_DELETE,
                           nullptr, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    }
    if (handle == INVALID_HANDLE_VALUE) {
      return std::unexpected("cannot write destination metadata");
    }

    BOOL time_ok = SetFileTime(handle, &src_data.ftCreationTime,
                               &src_data.ftLastAccessTime,
                               &src_data.ftLastWriteTime);
    CloseHandle(handle);
    if (!time_ok) {
      return std::unexpected("cannot preserve timestamps");
    }
  }

  if (attrs.mode &&
      !SetFileAttributesW(dest_operand.extended.c_str(),
                          src_data.dwFileAttributes)) {
    return std::unexpected("cannot preserve attributes");
  }
  return true;
}

enum class BackupControl { none, simple, numbered, existing };

auto backup_control_name(std::string control) -> std::string {
  std::ranges::transform(control, control.begin(), [](unsigned char ch) {
    return static_cast<char>(std::tolower(ch));
  });
  return control;
}

auto parse_backup_control(std::string control) -> cp::Result<BackupControl> {
  control = backup_control_name(std::move(control));
  if (control.empty() || control == "existing" || control == "nil") {
    return BackupControl::existing;
  }
  if (control == "none" || control == "off") {
    return BackupControl::none;
  }
  if (control == "simple" || control == "never") {
    return BackupControl::simple;
  }
  if (control == "numbered" || control == "t") {
    return BackupControl::numbered;
  }
  return std::unexpected("invalid backup type");
}

auto requested_backup_control(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<BackupControl> {
  if (ctx.get<bool>("-b", false)) {
    return BackupControl::existing;
  }
  if (ctx.has("--backup")) {
    // [GNU] xget_version (cp.c:1233-1236): a bare --backup takes the
    // default control; an attached value goes through argmatch, so
    // "--backup=" fails as ambiguous instead of selecting the default
    // (#1513).
    auto occurrences = ctx.string_occurrences({"--backup"});
    if (!occurrences.empty() && occurrences.back().has_value &&
        occurrences.back().value.empty()) {
      return std::unexpected(
          "ambiguous argument '' for 'backup type'\n"
          "Valid arguments are:\n"
          "  - 'none', 'off'\n"
          "  - 'simple', 'never'\n"
          "  - 'existing', 'nil'\n"
          "  - 'numbered', 't'\n"
          "Try 'cp --help' for more information.");
    }
    return parse_backup_control(ctx.get<std::string>("--backup", ""));
  }
  return BackupControl::none;
}

auto backup_enabled(const CommandContext<CP_OPTIONS.size()>& ctx) -> bool {
  auto control = requested_backup_control(ctx);
  return control && *control != BackupControl::none;
}

auto backup_suffix(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> std::string {
  auto suffix = ctx.get<std::string>("--suffix", "");
  if (suffix.empty()) {
    suffix = ctx.get<std::string>("-S", "");
  }
  if (suffix.empty()) {
    if (const char* env_suffix = std::getenv("SIMPLE_BACKUP_SUFFIX");
        env_suffix != nullptr && *env_suffix != '\0') {
      suffix = env_suffix;
    } else {
      suffix = cp_constants::DEFAULT_BACKUP_SUFFIX;
    }
  }
  return suffix;
}

auto numbered_backup_path(const std::wstring& dest_path) -> std::wstring {
  for (int version = 1;; ++version) {
    std::wstring candidate =
        dest_path + L".~" + std::to_wstring(version) + L"~";
    if (!native_path::valid_attributes(native_path::attributes_w(candidate))) {
      return candidate;
    }
  }
}

auto simple_backup_path(const std::wstring& dest_path,
                        const CommandContext<CP_OPTIONS.size()>& ctx)
    -> std::wstring {
  return dest_path + utf8_to_wstring(backup_suffix(ctx));
}

auto select_backup_path(const std::wstring& dest_path,
                        const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<std::optional<std::wstring>> {
  auto control = requested_backup_control(ctx);
  if (!control) return std::unexpected(control.error());

  switch (*control) {
    case BackupControl::none:
      return std::optional<std::wstring>{};
    case BackupControl::simple:
      return std::optional<std::wstring>{simple_backup_path(dest_path, ctx)};
    case BackupControl::numbered:
      return std::optional<std::wstring>{numbered_backup_path(dest_path)};
    case BackupControl::existing: {
      std::wstring first_numbered = dest_path + L".~1~";
      if (native_path::valid_attributes(
              native_path::attributes_w(first_numbered))) {
        return std::optional<std::wstring>{numbered_backup_path(dest_path)};
      }
      return std::optional<std::wstring>{simple_backup_path(dest_path, ctx)};
    }
  }
  return std::unexpected("invalid backup type");
}

auto verbose_enabled(const CommandContext<CP_OPTIONS.size()>& ctx) -> bool {
  return ctx.get<bool>("--verbose", false) || ctx.get<bool>("-v", false) ||
         ctx.get<bool>("--debug", false);
}

auto backup_existing_destination(const std::string& destPath,
                                 const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<bool> {
  if (!backup_enabled(ctx)) {
    return true;
  }

  auto dest_operand = native_path::make_api_path_operand(destPath);
  if (!native_path::valid_attributes(
          native_path::operand_target_attributes_w(dest_operand))) {
    return true;
  }

  auto backup_path = select_backup_path(dest_operand.extended, ctx);
  if (!backup_path) {
    return std::unexpected(backup_path.error());
  }
  if (!*backup_path) {
    return true;
  }
  if (!MoveFileExW(dest_operand.extended.c_str(), (*backup_path)->c_str(),
                   MOVEFILE_REPLACE_EXISTING)) {
    return std::unexpected("cannot create backup for destination");
  }
  return true;
}

auto copy_self_with_backup(const std::string& path, const std::string& destPath,
                           const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<bool> {
  bool force = ctx.get<bool>("--force", false) || ctx.get<bool>("-f", false);
  if (!force || !backup_enabled(ctx)) {
    // GNU: cp: 'a' and 'b' are the same file
    return std::unexpected("'" + path + "' and '" + destPath +
                           "' are the same file");
  }

  std::wstring wpath = api_operand_w(path);
  auto backup_path = select_backup_path(wpath, ctx);
  if (!backup_path) {
    return std::unexpected(backup_path.error());
  }
  if (!*backup_path) {
    return true;
  }
  if (!CopyFileW(wpath.c_str(), (*backup_path)->c_str(), FALSE)) {
    return std::unexpected("cannot create backup for destination");
  }
  return true;
}

// lstat-style existence probe: a (possibly dangling) symlink itself counts.
auto lexists(const std::string& path) -> bool {
  std::error_code ec;
  auto status = std::filesystem::symlink_status(api_operand_w(path), ec);
  return !ec && status.type() != std::filesystem::file_type::not_found;
}

auto is_symlink_path(const std::string& path) -> bool {
  std::error_code ec;
  return std::filesystem::is_symlink(
      std::filesystem::symlink_status(api_operand_w(path), ec));
}

// [GNU] POSIX symlinks correspond to three Windows reparse tags:
// IO_REPARSE_TAG_SYMLINK, directory junctions (IO_REPARSE_TAG_MOUNT_POINT)
// and WSL DrvFs POSIX symlinks (IO_REPARSE_TAG_LX_SYMLINK, ntifs.h).  The
// first two are traversed by the kernel; the LX tag is opaque to Win32 and
// must be resolved from its reparse payload (#1647).  is_symlink() misses
// junctions, which made `cp -r` follow — and explode on — a cyclic junction
// instead of recreating the link (#1064).
constexpr DWORD kIoReparseTagLxSymlink = 0xA000001Du;

auto link_reparse_tag(const std::string& path) -> std::optional<DWORD> {
  WIN32_FIND_DATAW fd{};
  const auto operand =
      native_path::make_api_path_operand_w(utf8_to_wstring(path));
  HANDLE hFind = FindFirstFileW(operand.extended.c_str(), &fd);
  if (hFind == INVALID_HANDLE_VALUE) return std::nullopt;
  FindClose(hFind);
  if ((fd.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) == 0) {
    return std::nullopt;
  }
  if (fd.dwReserved0 == IO_REPARSE_TAG_SYMLINK ||
      fd.dwReserved0 == IO_REPARSE_TAG_MOUNT_POINT ||
      fd.dwReserved0 == kIoReparseTagLxSymlink) {
    return fd.dwReserved0;
  }
  return std::nullopt;
}

auto is_link_path(const std::string& path) -> bool {
  return link_reparse_tag(path).has_value();
}

namespace cp_win32_compat {
// Same layout as REPARSE_DATA_BUFFER, spelled out so the mount-point fields
// stay readable (mirrors readlink.cpp's reader).
struct ReparseDataBuffer {
  DWORD ReparseTag;
  WORD ReparseDataLength;
  WORD Reserved;
  union {
    struct {
      WORD SubstituteNameOffset;
      WORD SubstituteNameLength;
      WORD PrintNameOffset;
      WORD PrintNameLength;
      DWORD Flags;
      wchar_t PathBuffer[1];
    } SymbolicLinkReparseBuffer;
    struct {
      WORD SubstituteNameOffset;
      WORD SubstituteNameLength;
      WORD PrintNameOffset;
      WORD PrintNameLength;
      wchar_t PathBuffer[1];
    } MountPointReparseBuffer;
  };
};
}  // namespace cp_win32_compat

auto strip_nt_prefix(std::wstring_view path) -> std::wstring {
  for (std::wstring_view prefix :
       {std::wstring_view(L"\\??\\"), std::wstring_view(L"\\\\?\\")}) {
    if (path.starts_with(prefix)) {
      return std::wstring(path.substr(prefix.size()));
    }
  }
  return std::wstring(path);
}

// Read a junction's (IO_REPARSE_TAG_MOUNT_POINT) target, which
// std::filesystem::read_symlink does not decode (#1064).
auto read_mount_point_target(const std::string& path)
    -> std::optional<std::wstring> {
  const auto operand =
      native_path::make_api_path_operand_w(utf8_to_wstring(path));
  UniqueHandle h(CreateFileW(
      operand.extended.c_str(), FILE_READ_ATTRIBUTES,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
      OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
      nullptr));
  if (!h) return std::nullopt;

  std::array<std::byte, MAXIMUM_REPARSE_DATA_BUFFER_SIZE> buffer{};
  DWORD returned = 0;
  if (!DeviceIoControl(h.get(), FSCTL_GET_REPARSE_POINT, nullptr, 0,
                       buffer.data(), static_cast<DWORD>(buffer.size()),
                       &returned, nullptr)) {
    return std::nullopt;
  }
  const auto* reparse =
      reinterpret_cast<const cp_win32_compat::ReparseDataBuffer*>(
          buffer.data());
  if (reparse->ReparseTag != IO_REPARSE_TAG_MOUNT_POINT) {
    return std::nullopt;
  }
  const auto& mp = reparse->MountPointReparseBuffer;
  // A volume-GUID target has no printable name and stores
  // "\??\Volume{GUID}\...".  strip_nt_prefix removes the namespace marker
  // that the GUID form requires, so restore it.
  auto clean = [](std::wstring_view name) {
    std::wstring value = strip_nt_prefix(name);
    if (value.starts_with(L"Volume{")) value = L"\\\\?\\" + value;
    return value;
  };
  std::wstring_view print_name(
      mp.PathBuffer + mp.PrintNameOffset / sizeof(wchar_t),
      mp.PrintNameLength / sizeof(wchar_t));
  if (print_name.empty()) {
    std::wstring_view substitute_name(
        mp.PathBuffer + mp.SubstituteNameOffset / sizeof(wchar_t),
        mp.SubstituteNameLength / sizeof(wchar_t));
    return clean(substitute_name);
  }
  return clean(print_name);
}

// Read a WSL DrvFs POSIX symlink's target.  The payload is a little-endian
// u32 version followed by the UTF-8 target, without a terminator; Windows
// has no reader for the tag, so every dereference has to start here
// (#1647/#1656).
auto read_lx_symlink_target(const std::string& path)
    -> std::optional<std::wstring> {
  const auto operand = native_path::make_api_path_operand(path);
  UniqueHandle h(CreateFileW(
      operand.extended.c_str(), 0,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
      OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
      nullptr));
  if (!h) return std::nullopt;

  alignas(8) std::array<std::byte, MAXIMUM_REPARSE_DATA_BUFFER_SIZE> buffer{};
  DWORD returned = 0;
  if (!DeviceIoControl(h.get(), FSCTL_GET_REPARSE_POINT, nullptr, 0,
                       buffer.data(), static_cast<DWORD>(buffer.size()),
                       &returned, nullptr)) {
    return std::nullopt;
  }
  if (returned < 12) return std::nullopt;
  const auto* raw = reinterpret_cast<const unsigned char*>(buffer.data());
  const auto read_u16 = [&](size_t off) {
    return static_cast<unsigned>(raw[off]) |
           (static_cast<unsigned>(raw[off + 1]) << 8);
  };
  const auto read_u32 = [&](size_t off) {
    return static_cast<DWORD>(read_u16(off)) |
           (static_cast<DWORD>(read_u16(off + 2)) << 16);
  };
  const DWORD tag = read_u32(0);
  const size_t data_len = read_u16(4);
  if (tag != kIoReparseTagLxSymlink || data_len < 4 ||
      8 + data_len > returned) {
    return std::nullopt;
  }
  std::string utf8(reinterpret_cast<const char*>(raw + 12), data_len - 4);
  while (!utf8.empty() && utf8.back() == '\0') {
    utf8.pop_back();
  }
  if (utf8.empty()) return std::nullopt;
  return utf8_to_wstring(utf8);
}

// A stored link target is absolute when it starts at a root (POSIX "/...",
// Windows "\..." or a UNC "\\server") or carries a drive designator.
auto target_is_absolute_w(std::wstring_view target) -> bool {
  if (target.empty()) return false;
  if (target.front() == L'\\' || target.front() == L'/') return true;
  return target.size() >= 2 && target[1] == L':';
}

// Resolve a link's stored target to a native absolute path.  Relative text
// resolves against the link's own directory (POSIX readlink semantics);
// absolute POSIX spellings such as /mnt/d/x fold through the shared operand
// boundary onto D:\x (#1647).
auto resolved_link_target_w(const std::string& path)
    -> std::optional<std::wstring> {
  const auto tag = link_reparse_tag(path);
  if (!tag) return std::nullopt;

  std::optional<std::wstring> stored;
  if (*tag == kIoReparseTagLxSymlink) {
    stored = read_lx_symlink_target(path);
  } else if (*tag == IO_REPARSE_TAG_MOUNT_POINT) {
    stored = read_mount_point_target(path);
  } else {
    std::error_code ec;
    auto target = std::filesystem::read_symlink(
        std::filesystem::path(api_operand_w(path)), ec);
    if (!ec) stored = target.wstring();
  }
  if (!stored || stored->empty()) return std::nullopt;

  std::wstring target = strip_nt_prefix(*stored);
  if (target_is_absolute_w(target)) {
    return native_path::make_api_path_operand_w(target).normalized;
  }
  const std::wstring parent =
      std::filesystem::path(api_operand_w(path)).parent_path().wstring();
  if (parent.empty()) return std::nullopt;
  std::wstring combined = parent;
  if (combined.back() != L'\\' && combined.back() != L'/') combined += L'\\';
  combined += target;
  return std::filesystem::path(combined).lexically_normal().wstring();
}

// Follow the source link chain the way stat(2) would.  Non-links come back
// unchanged; std::nullopt means a reparse point exists but its payload could
// not be read.
auto dereferenced_source_path(const std::string& path)
    -> std::optional<std::string> {
  std::string current = path;
  for (int hops = 0; hops < 16; ++hops) {
    if (!link_reparse_tag(current)) return current;
    auto target = resolved_link_target_w(current);
    if (!target) return std::nullopt;
    current = wstring_to_utf8(*target);
  }
  return std::nullopt;
}

// [GNU] dereference resolution (cp.c DEREF_*): the last of -H/-L/-P/-d/-a
// wins.  Under plain -r/-R (DEREF_UNDEFINED) links are recreated, not
// followed — including command-line sources.
enum class DerefMode { Default, CommandLine, Always, Never };

auto resolve_deref_mode(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> DerefMode {
  DerefMode mode = DerefMode::Default;
  for (const auto& occurrence : ctx.options.occurrences()) {
    if (occurrence.index >= CP_OPTIONS.size()) continue;
    const auto& meta = CP_OPTIONS[occurrence.index];
    if (meta.short_name == "-L" || meta.long_name == "--dereference") {
      mode = DerefMode::Always;
    } else if (meta.short_name == "-H") {
      mode = DerefMode::CommandLine;
    } else if (meta.short_name == "-P" ||
               meta.long_name == "--no-dereference" ||
               meta.short_name == "-d" || meta.short_name == "-a" ||
               meta.long_name == "--archive") {
      mode = DerefMode::Never;
    }
  }
  return mode;
}

auto recursive_enabled(const CommandContext<CP_OPTIONS.size()>& ctx) -> bool {
  return ctx.get<bool>("--recursive", false) || ctx.get<bool>("-r", false) ||
         ctx.get<bool>("-R", false) || archive_enabled(ctx);
}

// [GNU] --sparse=WHEN: 'always' writes only non-zero extents, 'auto' does
// so only when the source occupies fewer clusters than its length, 'never'
// performs an ordinary copy (#1066).
enum class SparseMode { Never, Auto, Always };

auto parse_sparse_mode(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<SparseMode> {
  if (!ctx.has("--sparse")) {
    return SparseMode::Never;
  }
  const std::string value = ctx.get<std::string>("--sparse", "");
  if (value == "always") return SparseMode::Always;
  if (value == "auto") return SparseMode::Auto;
  if (value == "never") return SparseMode::Never;
  return std::unexpected("invalid argument '" + value +
                         "' for '--sparse'\n"
                         "Valid arguments are:\n  - 'never'\n  - 'auto'\n  "
                         "- 'always'\n"
                         "Try 'cp --help' for more information.");
}

// [GNU] --reflink[=WHEN]: bare --reflink means 'always' (cp.c:1003-
// 1008: optarg == nullptr -> REFLINK_ALWAYS); 'always' reports the
// clone failure while 'auto' silently falls back to a plain copy
// (#1066). An attached value goes through argmatch, so "--reflink="
// fails instead of collapsing into the bare case (#1513).
enum class ReflinkMode { Never, Auto, Always };

auto parse_reflink_mode(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<ReflinkMode> {
  if (!ctx.has("--reflink")) {
    return ReflinkMode::Never;
  }
  auto occurrences = ctx.string_occurrences({"--reflink"});
  if (!occurrences.empty() && !occurrences.back().has_value) {
    return ReflinkMode::Always;
  }
  const std::string value = ctx.get<std::string>("--reflink", "");
  if (value == "auto") return ReflinkMode::Auto;
  if (value == "always") return ReflinkMode::Always;
  if (value == "never") return ReflinkMode::Never;
  return std::unexpected("invalid argument '" + value +
                         "' for '--reflink'\n"
                         "Valid arguments are:\n  - 'always'\n  - 'auto'\n  "
                         "- 'never'\n"
                         "Try 'cp --help' for more information.");
}

// The (volume, file-index) pair is the Windows analogue of GNU's (dev, ino)
// cyclic-link detection key: CreateFileW follows a junction/symlink, so a
// link to an ancestor reports the ancestor's own identity.
using DirectoryId = std::pair<DWORD, unsigned long long>;

auto directory_file_id(const std::string& path) -> std::optional<DirectoryId> {
  const auto operand = native_path::make_api_path_operand(path);
  UniqueHandle h(
      CreateFileW(operand.extended.c_str(), 0,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr));
  if (!h) return std::nullopt;
  BY_HANDLE_FILE_INFORMATION info{};
  if (!GetFileInformationByHandle(h.get(), &info)) return std::nullopt;
  return DirectoryId{
      info.dwVolumeSerialNumber,
      (static_cast<unsigned long long>(info.nFileIndexHigh) << 32) |
          info.nFileIndexLow};
}

// [GNU] The lexical key above cannot see through a directory link in the
// DESTINATION: "cp -r dir dirlink" (dirlink -> dir) spells the target
// "dirlink\dir", which is lexically outside "dir" but physically inside it.
// GNU detects the same relation through stat(2) identities while it walks
// ("cannot copy a directory, %s, into itself, %s", copy.c:2694-2702) and
// stops.  Without this the guard missed and the copy recursed into its own
// output until the depth cap, growing the source tree by 100 levels (#1647
// family: symlink/junction destinations).  The deepest EXISTING ancestor of
// the destination decides:
// if its (volume, file-index) is one of the source directories on the active
// chain, the destination is inside the source.
auto destination_inside_ancestors(const std::string& destPath,
                                  const std::vector<DirectoryId>& ancestors)
    -> bool {
  std::wstring current = api_operand_w(destPath);
  for (int depth = 0; depth < 128; ++depth) {
    if (native_path::valid_attributes(native_path::attributes_w(current))) {
      auto id = directory_file_id(wstring_to_utf8(current));
      return id && std::ranges::find(ancestors, *id) != ancestors.end();
    }
    // Walk the operand up to the nearest existing directory.  parent_path()
    // keeps ".." lexically; the attribute probe of the next round resolves
    // it through the OS like GNU's stat walk.
    const std::filesystem::path parent =
        std::filesystem::path(current).parent_path();
    if (parent.empty() || parent.wstring() == current) {
      return false;
    }
    current = parent.wstring();
  }
  return false;
}

// [GNU] An existing destination is removed before a link is created.
// Directories (real ones) are not silently removed: GNU reports
// "cannot overwrite directory ... with non-directory" instead.
auto remove_destination_entry(const std::string& destPath) -> cp::Result<bool> {
  auto dest_operand = native_path::make_api_path_operand(destPath);
  DWORD attrs = native_path::operand_target_attributes_w(dest_operand);
  if (attrs == INVALID_FILE_ATTRIBUTES) {
    return true;
  }
  if (attrs & FILE_ATTRIBUTE_DIRECTORY) {
    // A directory symlink is removed like a directory; a real directory is
    // left alone so the caller can report the GNU diagnostic.
    if ((attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0) {
      return std::unexpected("cannot overwrite directory '" + destPath +
                             "' with non-directory");
    }
    if (!RemoveDirectoryW(dest_operand.extended.c_str())) {
      return std::unexpected("cannot remove '" + destPath +
                             "': " + win32_posix_error_text(GetLastError()));
    }
    return true;
  }
  SetFileAttributesW(dest_operand.extended.c_str(), FILE_ATTRIBUTE_NORMAL);
  if (!DeleteFileW(dest_operand.extended.c_str())) {
    return std::unexpected("cannot remove '" + destPath +
                           "': " + win32_posix_error_text(GetLastError()));
  }
  return true;
}

// [GNU] -s: a relative SOURCE may only be linked into the current
// directory; anything else would produce a broken link (#218, #274).
auto dest_in_current_directory(const std::string& destPath) -> bool {
  // The parent directory must be computed on the dialect-resolved form: a
  // POSIX operand folded by std::filesystem::absolute against the current
  // drive names the wrong directory (#1145).
  std::filesystem::path parent = std::filesystem::path(
      native_path::make_api_path_operand(destPath).normalized)
                                     .parent_path();
  if (parent.empty()) {
    return true;
  }
  std::error_code ec;
  auto cwd = std::filesystem::current_path(ec);
  if (ec) return true;
  auto parent_abs = std::filesystem::absolute(parent, ec);
  if (ec) return true;
  // GNU: failure to stat the destination parent is ignored here; the
  // subsequent link creation reports its own error.
  if (!native_path::valid_attributes(
          native_path::attributes_w(parent_abs.wstring()))) {
    return true;
  }
  std::error_code eq_ec;
  return std::filesystem::equivalent(cwd, parent_abs, eq_ec) && !eq_ec;
}

auto create_symlink_copy(const std::string& srcPath,
                         const std::string& destPath,
                         const std::wstring& link_target, bool src_is_dir,
                         bool verbose) -> cp::Result<bool> {
  std::wstring wdest = api_operand_w(destPath);
  DWORD flags = SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
  if (src_is_dir) flags |= SYMBOLIC_LINK_FLAG_DIRECTORY;
  // [DIFFERS] #1101: reparse-point targets must use backslash separators
  // or native resolution fails with ERROR_INVALID_NAME.
  if (!CreateSymbolicLinkW(wdest.c_str(),
                           win32_normalize_symlink_target(link_target).c_str(),
                           flags)) {
    return std::unexpected("cannot create symbolic link '" + destPath +
                           "' to '" + srcPath +
                           "': " + win32_posix_error_text(GetLastError()));
  }
  if (verbose) {
    safePrint("'");
    safePrint(srcPath);
    safePrint("' -> '");
    safePrint(destPath);
    safePrint("'\n");
  }
  return true;
}

// Shared tail of a completed copy: attribute preservation then verbose
// output, identical for every copy mechanism.  metadataSrc differs from
// srcPath only when a dereferenced link was opened through its target: the
// metadata comes from the target, the printed name stays the operand.
auto finish_copy(const std::string& srcPath, const std::string& destPath,
                 const CommandContext<CP_OPTIONS.size()>& ctx, bool verbose,
                 const std::string& metadataSrc = {}) -> cp::Result<bool> {
  const PreserveAttrs attrs = preserve_attrs(ctx);
  if (attrs.any()) {
    auto preserveResult = preserve_metadata(
        metadataSrc.empty() ? srcPath : metadataSrc, destPath, attrs);
    if (!preserveResult) return preserveResult;
  }
  if (verbose) {
    // OPTIMIZED: Avoid wstring concatenation
    safePrint("'");
    safePrint(srcPath);
    safePrint("' -> '");
    safePrint(destPath);
    safePrint("'\n");
  }
  return true;
}

// The clone ioctl fails with these codes on every filesystem that cannot do
// copy-on-write; GNU reports the clone errno, whose POSIX spelling for this
// situation is ENOTSUP ("Not supported") (#1066).
auto clone_error_text(DWORD error) -> std::string {
  switch (error) {
    case ERROR_NOT_SUPPORTED:
    case ERROR_INVALID_FUNCTION:
    case ERROR_INVALID_PARAMETER:
      return "Not supported";
    default:
      return win32_posix_error_text(error);
  }
}

// [GNU] --update[={all,none,none-fail,older}]: bare -u/--update means
// 'older' (cp.c update_type_string).
enum class UpdateMode { All, None, NoneFail, Older };

auto parse_update_mode(const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<std::optional<UpdateMode>> {
  if (!ctx.has("--update")) {
    return std::nullopt;
  }
  const std::string value = ctx.get<std::string>("--update", "");
  if (value.empty()) {
    // [GNU] a bare --update means 'older'; "--update=" is an argmatch
    // failure (ambiguous), not the bare case (#1513).
    auto occurrences = ctx.string_occurrences({"--update"});
    if (!occurrences.empty() && occurrences.back().has_value) {
      return std::unexpected(
          "ambiguous argument '' for '--update'\n"
          "Valid arguments are:\n"
          "  - 'all'\n"
          "  - 'none'\n"
          "  - 'older'\n"
          "Try 'cp --help' for more information.");
    }
    return UpdateMode::Older;
  }
  if (value == "all") return UpdateMode::All;
  if (value == "none") return UpdateMode::None;
  if (value == "none-fail") return UpdateMode::NoneFail;
  if (value == "older") return UpdateMode::Older;
  return std::unexpected("invalid argument '" + value +
                         "' for '--update'\n"
                         "Valid arguments are:\n"
                         "  - 'all'\n"
                         "  - 'none'\n"
                         "  - 'older'\n"
                         "Try 'cp --help' for more information.");
}

// [GNU] --reflink: attempt a copy-on-write clone through
// FSCTL_DUPLICATE_EXTENTS_TO_FILE (ReFS).  The destination must be sized to
// the source length first: the clone region must already exist there.
auto clone_file(const std::string& srcPath, const std::string& destPath)
    -> cp::Result<bool> {
  const auto src_operand = native_path::make_api_path_operand(srcPath);
  UniqueHandle src(
      CreateFileW(src_operand.extended.c_str(), GENERIC_READ,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr));
  if (!src) {
    return std::unexpected(win32_posix_error_text(GetLastError()));
  }
  LARGE_INTEGER size{};
  if (!GetFileSizeEx(src.get(), &size)) {
    return std::unexpected(win32_posix_error_text(GetLastError()));
  }

  const auto dest_operand = native_path::make_api_path_operand(destPath);
  UniqueHandle dest(
      CreateFileW(dest_operand.extended.c_str(), GENERIC_READ | GENERIC_WRITE,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr));
  if (!dest) {
    return std::unexpected(win32_posix_error_text(GetLastError()));
  }

  // [GNU] #1369: --reflink=always is clone-or-fail.  The destination has
  // been created (and is about to be sized to the source length), so any
  // failure from here on must remove the half-written file: GNU leaves no
  // destination behind when the clone is refused.  ('auto' is unaffected:
  // its fallback copy recreates the destination anyway.)
  auto fail_and_remove_dest = [&]() -> cp::Result<bool> {
    const std::string message = win32_posix_error_text(GetLastError());
    dest.reset();
    (void)DeleteFileW(dest_operand.extended.c_str());
    return std::unexpected(message);
  };

  if (size.QuadPart > 0) {
    if (!SetFilePointerEx(dest.get(), size, nullptr, FILE_BEGIN) ||
        !SetEndOfFile(dest.get())) {
      return fail_and_remove_dest();
    }
    DUPLICATE_EXTENTS_DATA request{};
    request.FileHandle = src.get();
    request.SourceFileOffset.QuadPart = 0;
    request.TargetFileOffset.QuadPart = 0;
    request.ByteCount.QuadPart = size.QuadPart;
    DWORD returned = 0;
    if (!DeviceIoControl(dest.get(), FSCTL_DUPLICATE_EXTENTS_TO_FILE, &request,
                         sizeof(request), nullptr, 0, &returned, nullptr)) {
      const std::string message = clone_error_text(GetLastError());
      dest.reset();
      (void)DeleteFileW(dest_operand.extended.c_str());
      return std::unexpected(message);
    }
  }
  return true;
}

// [GNU] --sparse=auto copies sparsely only when the source has holes (the
// st_blocks < st_size test).  On Windows holes require the sparse attribute,
// and FSCTL_QUERY_ALLOCATED_RANGES reports the actually allocated extents;
// a gap in their coverage is a hole (#1066).
auto source_may_have_holes(const std::string& srcPath) -> bool {
  const auto operand = native_path::make_api_path_operand(srcPath);
  DWORD attrs = GetFileAttributesW(operand.extended.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES ||
      (attrs & FILE_ATTRIBUTE_SPARSE_FILE) == 0) {
    return false;
  }
  UniqueHandle src(
      CreateFileW(operand.extended.c_str(), FILE_READ_DATA,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr));
  if (!src) {
    // The sparse attribute was set; give the sparse path a chance to report
    // its own error rather than silently downgrading to a plain copy.
    return true;
  }
  LARGE_INTEGER size{};
  if (!GetFileSizeEx(src.get(), &size) || size.QuadPart <= 0) {
    return false;
  }
  FILE_ALLOCATED_RANGE_BUFFER query{};
  query.FileOffset.QuadPart = 0;
  query.Length.QuadPart = size.QuadPart;
  std::array<FILE_ALLOCATED_RANGE_BUFFER, 64> ranges{};
  DWORD returned = 0;
  if (!DeviceIoControl(src.get(), FSCTL_QUERY_ALLOCATED_RANGES, &query,
                       sizeof(query), ranges.data(),
                       static_cast<DWORD>(ranges.size() * sizeof(ranges[0])),
                       &returned, nullptr)) {
    // The filesystem declined the query; trust the sparse attribute.
    return true;
  }
  LONGLONG covered_until = 0;
  const DWORD count = returned / sizeof(FILE_ALLOCATED_RANGE_BUFFER);
  for (DWORD i = 0; i < count; ++i) {
    if (ranges[i].FileOffset.QuadPart > covered_until) {
      return true;  // gap between allocated extents
    }
    covered_until = (std::max)(covered_until, ranges[i].FileOffset.QuadPart +
                                                  ranges[i].Length.QuadPart);
  }
  return covered_until < size.QuadPart;
}

// [GNU] --sparse=always: mark the destination sparse and write only the
// non-zero runs, seeking over zero regions.  FSCTL_SET_SPARSE is
// best-effort: on filesystems without sparse support the copy still
// succeeds, it just saves no space (same as GNU on any filesystem) (#1066).
auto copy_sparse_file(const std::string& srcPath, const std::string& destPath,
                      bool force) -> cp::Result<bool> {
  const auto src_operand = native_path::make_api_path_operand(srcPath);
  UniqueHandle src(
      CreateFileW(src_operand.extended.c_str(), GENERIC_READ,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr));
  if (!src) {
    return std::unexpected("cannot open '" + srcPath + "' for reading: " +
                           win32_posix_error_text(GetLastError()));
  }

  const auto dest_operand = native_path::make_api_path_operand(destPath);
  UniqueHandle dest(
      CreateFileW(dest_operand.extended.c_str(), GENERIC_READ | GENERIC_WRITE,
                  FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                  nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr));
  if (!dest) {
    DWORD open_err = GetLastError();
    if (force) {
      SetFileAttributesW(dest_operand.extended.c_str(), FILE_ATTRIBUTE_NORMAL);
      DeleteFileW(dest_operand.extended.c_str());
      dest.reset(CreateFileW(
          dest_operand.extended.c_str(), GENERIC_READ | GENERIC_WRITE,
          FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
          CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr));
      if (dest) open_err = 0;
    }
    if (open_err != 0) {
      return std::unexpected("cannot create regular file '" + destPath +
                             "': " + win32_posix_error_text(open_err));
    }
  }

  DWORD ioctl_returned = 0;
  DeviceIoControl(dest.get(), FSCTL_SET_SPARSE, nullptr, 0, nullptr, 0,
                  &ioctl_returned, nullptr);

  constexpr DWORD kChunkSize = 1u << 20;
  std::vector<char> buffer(kChunkSize);
  unsigned long long position = 0;
  for (;;) {
    DWORD got = 0;
    if (!ReadFile(src.get(), buffer.data(), kChunkSize, &got, nullptr)) {
      return std::unexpected("error reading '" + srcPath +
                             "': " + win32_posix_error_text(GetLastError()));
    }
    if (got == 0) break;
    DWORD i = 0;
    while (i < got) {
      while (i < got && buffer[i] == 0) ++i;
      const DWORD run_begin = i;
      while (i < got && buffer[i] != 0) ++i;
      if (i > run_begin) {
        LARGE_INTEGER offset;
        offset.QuadPart = static_cast<LONGLONG>(position + run_begin);
        if (!SetFilePointerEx(dest.get(), offset, nullptr, FILE_BEGIN)) {
          return std::unexpected("error writing '" + destPath + "'");
        }
        DWORD written = 0;
        if (!WriteFile(dest.get(), buffer.data() + run_begin, i - run_begin,
                       &written, nullptr) ||
            written != i - run_begin) {
          return std::unexpected("error writing '" + destPath + "'");
        }
      }
    }
    position += got;
  }
  // A trailing run of zeros is never written: extend the file size so the
  // sparse tail is part of the destination.
  LARGE_INTEGER end;
  end.QuadPart = static_cast<LONGLONG>(position);
  if (!SetFilePointerEx(dest.get(), end, nullptr, FILE_BEGIN) ||
      !SetEndOfFile(dest.get())) {
    return std::unexpected("error writing '" + destPath + "'");
  }
  return true;
}

// ----------------------------------------------
// 6. Copy a single file
// ----------------------------------------------
auto copy_file(const std::string& srcPath, const std::string& destPath,
               const CommandContext<CP_OPTIONS.size()>& ctx,
               bool command_line_arg = false,
               const std::string& open_path_override = {}) -> cp::Result<bool> {
  // [GNU] -i and -n are last-wins: whichever overwrite mode was given
  // later on the command line takes effect (cp.c: "override a previous -n"
  // and vice versa).  Occurrence order in the parsed options is argv order.
  auto last_occurrence_of =
      [&](std::initializer_list<std::string_view> names) -> ptrdiff_t {
    ptrdiff_t best = -1;
    if (!ctx.metas) return best;
    const auto& occs = ctx.options.occurrences();
    for (size_t i = 0; i < CP_OPTIONS.size(); ++i) {
      const auto& meta = (*ctx.metas)[i];
      bool wanted = false;
      for (auto name : names) {
        if (meta.long_name == name || meta.short_name == name) {
          wanted = true;
          break;
        }
      }
      if (!wanted) continue;
      for (size_t k = 0; k < occs.size(); ++k) {
        if (occs[k].index == i) best = static_cast<ptrdiff_t>(k);
      }
    }
    return best;
  };
  const ptrdiff_t interactive_pos = last_occurrence_of({"-i", "--interactive"});
  const ptrdiff_t no_clobber_pos = last_occurrence_of({"-n", "--no-clobber"});
  bool interactive = interactive_pos >= 0 && interactive_pos >= no_clobber_pos;
  bool no_clobber = no_clobber_pos >= 0 && no_clobber_pos > interactive_pos;
  bool verbose = verbose_enabled(ctx);
  const std::optional<UpdateMode> update_mode =
      parse_update_mode(ctx).value_or(std::nullopt);
  bool update = update_mode.has_value() && *update_mode == UpdateMode::Older;
  bool update_none =
      update_mode.has_value() && (*update_mode == UpdateMode::None ||
                                  *update_mode == UpdateMode::NoneFail);
  bool update_none_fail =
      update_mode.has_value() && *update_mode == UpdateMode::NoneFail;
  bool remove_dest = ctx.has("--remove-destination");
  bool attrs_only = ctx.has("--attributes-only");
  bool hard_link = ctx.get<bool>("--link", false) || ctx.get<bool>("-l", false);
  bool symbolic_link =
      ctx.get<bool>("--symbolic-link", false) || ctx.get<bool>("-s", false);
  bool force = ctx.get<bool>("--force", false) || ctx.get<bool>("-f", false);
  // -d and -a imply --no-dereference: symlink sources are recreated as
  // links.  Plain -r/-R recreates links too (GNU DEREF_UNDEFINED under
  // recursion), while -L follows everything and -H only command-line
  // sources (#1064).
  const DerefMode deref_mode = resolve_deref_mode(ctx);
  bool no_deref =
      deref_mode == DerefMode::Never ||
      (deref_mode == DerefMode::Default && recursive_enabled(ctx)) ||
      (deref_mode == DerefMode::CommandLine && !command_line_arg);
  // Both were validated in process_command; failures here are impossible.
  const SparseMode sparse = parse_sparse_mode(ctx).value_or(SparseMode::Never);
  const ReflinkMode reflink =
      parse_reflink_mode(ctx).value_or(ReflinkMode::Never);

  // [GNU] Dereference the source chain before opening it (copy.c:2294
  // should_dereference).  Win32 cannot open an LX symlink at all and cannot
  // reliably traverse a file-flagged symlink to a directory, so the resolved
  // path is what GNU's stat/open would have operated on (#1647, #1693).
  // Diagnostics and -v keep the operand spelling.
  const std::string& real_src =
      open_path_override.empty() ? srcPath : open_path_override;
  const std::optional<DWORD> src_reparse_tag = link_reparse_tag(real_src);
  const bool src_is_symlink = src_reparse_tag.has_value();
  std::string open_src = real_src;
  if (src_is_symlink && !no_deref) {
    auto deref = dereferenced_source_path(real_src);
    if (!deref) {
      return std::unexpected("cannot read symbolic link '" + srcPath +
                             "': Invalid argument");
    }
    open_src = *deref;
    // A dangling link is cp's stat failure, never an open failure
    // (copy.c:2250-2253).
    std::error_code link_ec;
    const auto link_status = std::filesystem::status(
        std::filesystem::path(api_operand_w(open_src)), link_ec);
    if (link_ec ||
        link_status.type() == std::filesystem::file_type::not_found) {
      return std::unexpected("cannot stat '" + srcPath +
                             "': No such file or directory");
    }
  }

  std::error_code equivalent_ec;
  // Use the error_code overload: pseudo-device operands such as "NUL" make
  // GetFileAttributesExW report ERROR_INVALID_PARAMETER, which the throwing
  // overload turns into an uncaught filesystem_error.  Both sides go through
  // the API-path boundary so a POSIX drive-form operand compares against the
  // file it names, not a current-drive root-relative misreading (#1145).
  const std::wstring src_api = api_operand_w(open_src);
  if (!hard_link && !symbolic_link &&
      std::filesystem::exists(std::filesystem::path(src_api), equivalent_ec) &&
      !equivalent_ec && lexists(destPath) &&
      std::filesystem::equivalent(
          std::filesystem::path(src_api),
          std::filesystem::path(api_operand_w(destPath)), equivalent_ec) &&
      !equivalent_ec) {
    return copy_self_with_backup(srcPath, destPath, ctx);
  }

  bool dest_exists = lexists(destPath);

  if ((no_clobber || update_none) && dest_exists) {
    // [GNU] --update=none-fail skips like none but reports
    // "not replacing 'dest'" and fails (copy.c:2448).
    if (update_none_fail) {
      return std::unexpected("not replacing '" + destPath + "'");
    }
    return true;
  }

  if (update && dest_exists) {
    WIN32_FILE_ATTRIBUTE_DATA src_data{};
    WIN32_FILE_ATTRIBUTE_DATA dest_data{};
    auto src_operand = native_path::make_api_path_operand(open_src);
    auto dst_operand = native_path::make_api_path_operand(destPath);
    if (GetFileAttributesExW(src_operand.extended.c_str(),
                             GetFileExInfoStandard, &src_data) &&
        GetFileAttributesExW(dst_operand.extended.c_str(),
                             GetFileExInfoStandard, &dest_data)) {
      if (CompareFileTime(&src_data.ftLastWriteTime,
                          &dest_data.ftLastWriteTime) <= 0) {
        return true;
      }
    }
  }

  if (interactive && dest_exists) {
    safeErrorPrint("cp: overwrite '");
    safeErrorPrint(destPath);
    safeErrorPrint("'? ");
    // [GNU] Read a whole line: a char-wise read leaves the first answer's
    // newline in the stream, which then auto-answers the next prompt as
    // "no" (#1324).
    // [GNU] A declined prompt is a failed copy, not a success: copy.c:
    // 2420-2432 (9.4) sets `skipped = true; return_val = x->interactive ==
    // I_ALWAYS_SKIP;` for the I_ASK_USER arm, and a negative reply (yesno()
    // is also false on EOF) therefore reports failure.  That return value is
    // what cp.c turns into exit status 1 (#1648).  9.7 keeps the same rule
    // through `return_val = x->update == UPDATE_NONE`; --update=none never
    // reaches this prompt in either version.
    std::string line;
    if (!std::getline(std::cin, line)) {
      return false;
    }
    if (line.empty() || (line[0] != 'y' && line[0] != 'Y')) {
      return false;
    }
  }

  // --remove-destination: remove existing dest before opening
  if (remove_dest && dest_exists) {
    auto dest_operand = native_path::make_api_path_operand(destPath);
    DWORD dest_attrs = native_path::operand_target_attributes_w(dest_operand);
    if (dest_attrs != INVALID_FILE_ATTRIBUTES) {
      if (dest_attrs & FILE_ATTRIBUTE_DIRECTORY) {
        RemoveDirectoryW(dest_operand.extended.c_str());
      } else {
        SetFileAttributesW(dest_operand.extended.c_str(),
                           FILE_ATTRIBUTE_NORMAL);
        DeleteFileW(dest_operand.extended.c_str());
      }
    }
  }

  auto backupResult = backup_existing_destination(destPath, ctx);
  if (!backupResult) {
    return backupResult;
  }

  dest_exists = lexists(destPath);

  if (hard_link) {
    std::wstring dest = api_operand_w(destPath);
    std::wstring link_source = api_operand_w(open_src);
    // GNU -l dereferences the source by default; only -P/-d/-a link the
    // symlink itself.  CreateHardLinkW on a symlink operand links the
    // reparse point, which is exactly the no-dereference behaviour.
    if (!no_deref && src_is_symlink) {
      std::error_code res_ec;
      auto resolved =
          std::filesystem::canonical(std::filesystem::path(link_source),
                                     res_ec);
      if (!res_ec) link_source = resolved.wstring();
    }
    if (CreateHardLinkW(dest.c_str(), link_source.c_str(), nullptr)) {
      if (verbose) {
        safePrint("'");
        safePrint(srcPath);
        safePrint("' -> '");
        safePrint(destPath);
        safePrint("'\n");
      }
      return true;
    }
    DWORD link_err = GetLastError();
    if (dest_exists && (force || (no_deref && src_is_symlink))) {
      // -f, or a technically-different symlink destination being replaced
      // by a hardlink-copy of a symlink source (uutils#6531).
      auto rm = remove_destination_entry(destPath);
      if (!rm) return rm;
      if (CreateHardLinkW(dest.c_str(), link_source.c_str(), nullptr)) {
        if (verbose) {
          safePrint("'");
          safePrint(srcPath);
          safePrint("' -> '");
          safePrint(destPath);
          safePrint("'\n");
        }
        return true;
      }
      link_err = GetLastError();
    }
    return std::unexpected("cannot create hard link '" + destPath + "' to '" +
                           srcPath + "': " + win32_posix_error_text(link_err));
  }

  if (symbolic_link) {
    // [GNU] cp -s (coreutils copy.c) symlinks to the SOURCE *name*: under
    // MSYS the runtime has already resolved the operand to its native form,
    // so the equivalent link text here is the dialect-resolved spelling —
    // the typed POSIX form would create a permanently dangling link on
    // native Windows (#1145).
    const auto src_operand = native_path::make_api_path_operand(srcPath);
    std::wstring source = src_operand.normalized;
    // [GNU] refuse a relative SOURCE unless DEST lands in the current
    // directory; otherwise the link text would resolve to the wrong place.
    bool src_absolute = std::filesystem::path(source).is_absolute() ||
                        source[0] == L'/' || source[0] == L'\\';
    if (!src_absolute && !dest_in_current_directory(destPath)) {
      return std::unexpected(
          destPath +
          ": can make relative symbolic links only in current directory");
    }
    if (dest_exists) {
      if (!force) {
        return std::unexpected("cannot create symbolic link '" + destPath +
                               "' to '" + srcPath + "': File exists");
      }
      auto rm = remove_destination_entry(destPath);
      if (!rm) return rm;
    }
    DWORD attrs = SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
    if (path_exists_and_is_directory(srcPath).value_or(false)) {
      attrs |= SYMBOLIC_LINK_FLAG_DIRECTORY;
    }
    // [DIFFERS] #1101: reparse-point targets must use backslash separators
    // or native resolution fails with ERROR_INVALID_NAME.
    if (CreateSymbolicLinkW(api_operand_w(destPath).c_str(),
                            win32_normalize_symlink_target(source).c_str(),
                            attrs)) {
      if (verbose) {
        safePrint("'");
        safePrint(srcPath);
        safePrint("' -> '");
        safePrint(destPath);
        safePrint("'\n");
      }
      return true;
    }
    return std::unexpected("cannot create symbolic link '" + destPath +
                           "' to '" + srcPath +
                           "': " + win32_posix_error_text(GetLastError()));
  }

  // [GNU] -P/-d/-a and plain -r/-R: a symlink/junction source is recreated
  // as a link (the link text is copied verbatim), not followed (#1064).
  // A WSL LX symlink has no Win32 reader, so its UTF-8 target comes from the
  // reparse payload; an absolute POSIX spelling is folded onto the drive the
  // operand boundary names (#1647).
  if (no_deref && src_is_symlink) {
    std::optional<std::wstring> target;
    if (*src_reparse_tag == kIoReparseTagLxSymlink) {
      target = read_lx_symlink_target(real_src);
    } else if (*src_reparse_tag == IO_REPARSE_TAG_MOUNT_POINT) {
      target = read_mount_point_target(real_src);
    } else {
      std::error_code rl_ec;
      auto link = std::filesystem::read_symlink(api_operand_w(real_src), rl_ec);
      if (!rl_ec) target = link.wstring();
    }
    if (!target) {
      return std::unexpected("cannot read symbolic link '" + srcPath +
                             "': Invalid argument");
    }
    std::wstring link_target = *target;
    if (*src_reparse_tag == kIoReparseTagLxSymlink &&
        target_is_absolute_w(link_target)) {
      link_target =
          native_path::make_api_path_operand_w(link_target).normalized;
    }
    if (dest_exists) {
      auto rm = remove_destination_entry(destPath);
      if (!rm) return rm;
    }
    // A junction is always a directory link even when its target is
    // dangling; otherwise the resolved target decides (a file-flagged
    // symlink to a directory must be recreated with the DIRECTORY flag to be
    // traversable on Windows), falling back to the link's own attributes
    // when the target is missing.
    bool src_is_dir = *src_reparse_tag == IO_REPARSE_TAG_MOUNT_POINT;
    if (!src_is_dir) {
      if (auto resolved = resolved_link_target_w(real_src)) {
        DWORD tattrs = native_path::attributes_w(*resolved);
        src_is_dir = tattrs != INVALID_FILE_ATTRIBUTES &&
                     (tattrs & FILE_ATTRIBUTE_DIRECTORY);
      }
    }
    if (!src_is_dir) {
      DWORD sattrs = GetFileAttributesW(api_operand_w(real_src).c_str());
      src_is_dir = sattrs != INVALID_FILE_ATTRIBUTES &&
                   (sattrs & FILE_ATTRIBUTE_DIRECTORY);
    }
    return create_symlink_copy(srcPath, destPath, link_target, src_is_dir,
                               verbose);
  }

  if (attrs_only) {
    // --attributes-only: copy only metadata, not file data.  With no
    // preserve-family option the copied set is mode + timestamps (the
    // historical behavior here); an explicit --preserve/--no-preserve
    // list (or -p/-a) selects the set instead.
    PreserveAttrs attrs = preserve_attrs(ctx);
    if (!ctx.has("--preserve") && !ctx.has("--no-preserve") &&
        !ctx.get<bool>("-p", false) && !archive_enabled(ctx)) {
      attrs.mode = true;
      attrs.timestamps = true;
    }
    {
      auto preserveResult = preserve_metadata(open_src, destPath, attrs);
      if (!preserveResult) return preserveResult;
    }
    if (verbose) {
      safePrint("'");
      safePrint(srcPath);
      safePrint("' -> '");
      safePrint(destPath);
      safePrint("' (attributes only)\n");
    }
    return true;
  }

  // [GNU] --reflink: try a CoW clone first.  'auto' falls back to a plain
  // copy when the clone is unavailable; 'always' reports the failure
  // (#1066).
  if (reflink != ReflinkMode::Never) {
    auto clone = clone_file(open_src, destPath);
    if (clone) {
      return finish_copy(srcPath, destPath, ctx, verbose, open_src);
    }
    if (reflink == ReflinkMode::Always) {
      return std::unexpected("failed to clone '" + destPath + "' from '" +
                             srcPath + "': " + clone.error());
    }
  }

  // [GNU] --sparse: 'always' writes only non-zero extents; 'auto' does so
  // only when the source actually has unallocated regions (#1066).
  if (sparse != SparseMode::Never &&
      (sparse == SparseMode::Always || source_may_have_holes(open_src))) {
    auto sparseResult = copy_sparse_file(open_src, destPath, force);
    if (!sparseResult) return sparseResult;
    return finish_copy(srcPath, destPath, ctx, verbose, open_src);
  }

  // Check if source file exists and is readable
  errno = 0;
  std::ifstream src = file_io::open_binary_file(open_src);
  if (!src) {
    return std::unexpected("cannot open '" + srcPath +
                           "' for reading: " + strerror(errno));
  }

  // Open destination file
  std::ofstream dest = file_io::create_binary_file(destPath);
  if (!dest) {
    const int open_err = errno;
    if (!force) {
      return std::unexpected("cannot create regular file '" + destPath +
                             "': " + strerror(open_err));
    }

    auto dest_operand = native_path::make_api_path_operand(destPath);
    SetFileAttributesW(dest_operand.extended.c_str(), FILE_ATTRIBUTE_NORMAL);
    DeleteFileW(dest_operand.extended.c_str());
    dest = file_io::create_binary_file(destPath);
    if (!dest) {
      return std::unexpected("cannot create regular file '" + destPath +
                             "': " + strerror(errno));
    }
  }

  // Copy file content. All three error segments of the copy are
  // accounted for (#1434): the transfer runs as an explicit sgetn loop
  // that counts the bytes itself, because a mid-stream source read
  // failure surfaces at the streambuf layer as EOF — a
  // `dest << src.rdbuf()` insertion stops short without setting any
  // state on src (and sets a benign failbit on dest when it inserts
  // zero characters, which also poisons tellp). The copied count is
  // reconciled against the source size captured up front; every write
  // is state-checked; and the flush and close states are checked (the
  // close is where a buffered write failure, classically ENOSPC,
  // lands). A source that grows while copying is not an error (only a
  // short copy is), and a non-seekable source skips the reconciliation.
  // The sparse path checks every Win32 call the same way.
  src.seekg(0, std::ios::end);
  const std::streamoff src_size = src.tellg();
  src.seekg(0, std::ios::beg);

  std::vector<char> buffer(64 * 1024);
  std::streamoff copied = 0;
  for (;;) {
    const std::streamsize got = src.rdbuf()->sgetn(
        buffer.data(), static_cast<std::streamsize>(buffer.size()));
    if (got <= 0) {
      break;
    }
    dest.write(buffer.data(), got);
    if (!dest) {
      return std::unexpected("error writing '" + destPath + "'");
    }
    copied += got;
  }
  if (src_size >= 0 && copied < src_size) {
    return std::unexpected("error reading '" + srcPath + "'");
  }

  // Flush and close the files
  dest.flush();
  if (!dest) {
    return std::unexpected("error writing '" + destPath + "'");
  }
  dest.close();
  if (dest.fail()) {
    return std::unexpected("error writing '" + destPath + "'");
  }
  src.close();

  return finish_copy(srcPath, destPath, ctx, verbose, open_src);
}

// ----------------------------------------------
// 7. Copy directory recursively
// ----------------------------------------------
// Identity key for the into-itself check (#1435): the operand folded by
// the shared API-path boundary (the form the opens below will use), made
// absolute and lexically normalized, with ASCII case folded — NTFS names
// compare case-insensitively, and the boundary's own ci helpers fold the
// same range. An empty key means the fold failed; containment then
// reports false and the copy proceeds as before.
auto directory_identity_key(const std::string& path) -> std::wstring {
  const auto operand = native_path::make_api_path_operand(path);
  std::error_code ec;
  const std::filesystem::path absolute = std::filesystem::absolute(
      std::filesystem::path(operand.normalized), ec);
  if (ec) {
    return {};
  }
  std::wstring key = absolute.lexically_normal().wstring();
  for (auto& ch : key) {
    if (ch >= L'a' && ch <= L'z') {
      ch = static_cast<wchar_t>(ch - L'a' + L'A');
    }
  }
  return key;
}

// True when dest_key names src_key itself or a path inside it, on a
// component boundary (a drive-root key already ends at its boundary).
auto directory_key_contains(const std::wstring& src_key,
                            const std::wstring& dest_key) -> bool {
  if (src_key.empty() || dest_key.empty()) {
    return false;
  }
  if (dest_key == src_key) {
    return true;
  }
  if (dest_key.size() <= src_key.size() ||
      dest_key.compare(0, src_key.size(), src_key) != 0) {
    return false;
  }
  return src_key.back() == L'\\' || dest_key[src_key.size()] == L'\\';
}

// Helper function with depth limit.  srcPath is the path Win32 must open;
// displaySrcPath is the operand spelling used in diagnostics and -v (they
// differ once a command-line link is dereferenced: GNU copies the target but
// prints the link's name).
auto copy_directory_helper(const std::string& srcPath,
                           const std::string& destPath,
                           const CommandContext<CP_OPTIONS.size()>& ctx,
                           int depth, std::vector<DirectoryId>& ancestors,
                           const std::string& displaySrcPath = {})
    -> cp::Result<bool> {
  // Prevent deep recursion
  if (depth > 100) {
    return std::unexpected("maximum recursion depth exceeded");
  }

  const std::string display_src =
      displaySrcPath.empty() ? srcPath : displaySrcPath;
  // [GNU] inside a recursive copy a link child is recreated unless -L
  // dereferences everything; -H dereferences only command-line sources
  // (copy.c:2151 should_dereference).
  const DerefMode deref_mode = resolve_deref_mode(ctx);
  const bool deref_here = deref_mode == DerefMode::Always ||
                          (deref_mode == DerefMode::CommandLine && depth == 0);
  // Win32 cannot traverse an LX symlink or a file-flagged symlink to a
  // directory; walk the resolved target instead while keeping the operand
  // spelling for output (#1647, #1693).
  std::string traversal_src = srcPath;
  if (deref_here) {
    auto resolved = dereferenced_source_path(srcPath);
    if (!resolved) {
      safeErrorPrintLn("cp: cannot stat '" + display_src +
                       "': No such file or directory");
      return false;
    }
    traversal_src = *resolved;
  }

  // [GNU] cyclic-link detection by (volume, file-index): a followed link
  // (junction or symlink under -L, a command-line link under -H) whose
  // target is an ancestor directory reports "cannot copy cyclic symbolic
  // link" instead of recursing without bound (#1064).
  bool pushed_ancestor = false;
  if (auto self_id = directory_file_id(traversal_src)) {
    if (std::ranges::find(ancestors, *self_id) != ancestors.end()) {
      safeErrorPrintLn("cp: cannot copy cyclic symbolic link '" + display_src +
                       "'");
      return false;
    }
    ancestors.push_back(*self_id);
    pushed_ancestor = true;
  }
  struct AncestorGuard {
    std::vector<DirectoryId>& v;
    bool active;
    ~AncestorGuard() {
      if (active) v.pop_back();
    }
  } ancestor_guard{ancestors, pushed_ancestor};

  // Prevent copying directory into itself
  if (traversal_src == destPath) {
    return true;
  }

  // Prevent copying a directory into itself or into its own subtree.
  // The comparison runs on identity keys — each operand folded by the
  // same path layer that will open it (dialect spellings resolved,
  // absolute, lexically normalized) and compared case-insensitively —
  // because the raw operand strings let equivalent spellings ("./a",
  // "A" for "a", a drive form) walk straight past a prefix test and
  // self-nest to the depth cap (#1435). GNU detects the same relation
  // by (dev,ino) identity before copying anything.
  if (directory_key_contains(directory_identity_key(traversal_src),
                             directory_identity_key(destPath))) {
    // OPTIMIZED: Avoid wstring concatenation
    safeErrorPrint("cp: cannot copy directory '");
    safeErrorPrint(display_src);
    safeErrorPrint("' into itself '");
    safeErrorPrint(destPath);
    safeErrorPrint("'\n");
    return std::unexpected("cannot copy directory into itself");
  }
  // The lexical keys see ".", "A"/"a" and drive spellings, but not a link in
  // the destination that resolves into the source ("cp -r dir dirlink").
  if (destination_inside_ancestors(destPath, ancestors)) {
    safeErrorPrint("cp: cannot copy directory '");
    safeErrorPrint(display_src);
    safeErrorPrint("' into itself '");
    safeErrorPrint(destPath);
    safeErrorPrint("'\n");
    return std::unexpected("cannot copy directory into itself");
  }

  // Create destination directory if it doesn't exist
  auto createResult = create_directory_recursive(destPath);
  if (!createResult) {
    return createResult;
  }

  // Open source directory
  std::wstring searchPath = utf8_to_wstring(traversal_src) + L"\\*";
  searchPath = native_path::make_api_path_operand_w(searchPath).extended;
  WIN32_FIND_DATAW findData;
  HANDLE hFind = FindFirstFileW(searchPath.c_str(), &findData);
  if (hFind == INVALID_HANDLE_VALUE) {
    return std::unexpected("cannot open directory");
  }

  bool success = true;
  bool verbose = verbose_enabled(ctx);

  // Process each item in the directory
  do {
    // Skip . and ..
    if (wcscmp(findData.cFileName, L".") == 0 ||
        wcscmp(findData.cFileName, L"..") == 0) {
      continue;
    }

    // Get the full path of the source file/directory
    int fileNameLength = WideCharToMultiByte(CP_UTF8, 0, findData.cFileName, -1,
                                             NULL, 0, NULL, NULL);
    if (fileNameLength <= 0) {
      continue;
    }
    // Subtract 1 to exclude the null terminator
    int actualLength = fileNameLength - 1;
    std::string fileName(actualLength, 0);
    WideCharToMultiByte(CP_UTF8, 0, findData.cFileName, -1, &fileName[0],
                        fileNameLength, NULL, NULL);
    // Remove the null terminator if present
    fileName.resize(actualLength);

    std::string srcItemPath = traversal_src + "\\" + fileName;
    std::string displayItemPath = display_src + "\\" + fileName;
    std::string destItemPath = destPath + "\\" + fileName;

    bool is_dir_child =
        (findData.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
    // [GNU] a symlink/junction child is recreated as a link, not followed,
    // unless -L dereferences everything (#1064).  Junctions use
    // IO_REPARSE_TAG_MOUNT_POINT and WSL links IO_REPARSE_TAG_LX_SYMLINK
    // rather than IO_REPARSE_TAG_SYMLINK.
    bool link_child_any =
        (findData.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) &&
        (findData.dwReserved0 == IO_REPARSE_TAG_SYMLINK ||
         findData.dwReserved0 == IO_REPARSE_TAG_MOUNT_POINT ||
         findData.dwReserved0 == kIoReparseTagLxSymlink);
    bool link_child = deref_mode != DerefMode::Always && link_child_any;
    // A file-flagged symlink to a directory looks like a file in the find
    // data; -L must still recurse into its target (#1693).
    if (deref_mode == DerefMode::Always && link_child_any && !is_dir_child) {
      if (auto resolved = resolved_link_target_w(srcItemPath)) {
        DWORD tattrs = native_path::attributes_w(*resolved);
        if (tattrs != INVALID_FILE_ATTRIBUTES &&
            (tattrs & FILE_ATTRIBUTE_DIRECTORY)) {
          is_dir_child = true;
        }
      }
    }

    // Check if it's a directory
    if (is_dir_child && !link_child) {
      // Verify it's actually a directory (through a followed link's target
      // under -L, so a file-flagged directory link is not taken for a file).
      DWORD attr = native_path::attributes_w(api_operand_w(srcItemPath));
      if (deref_mode == DerefMode::Always && link_child_any) {
        if (auto resolved = resolved_link_target_w(srcItemPath)) {
          attr = native_path::attributes_w(*resolved);
        }
      }
      if (attr != INVALID_FILE_ATTRIBUTES &&
          (attr & FILE_ATTRIBUTE_DIRECTORY)) {
        // Recursively copy subdirectory with increased depth
        auto subDirResult =
            copy_directory_helper(srcItemPath, destItemPath, ctx, depth + 1,
                                  ancestors, displayItemPath);
        if (!subDirResult) {
          success = false;
        }
      } else if (attr != INVALID_FILE_ATTRIBUTES) {
        // [GNU] -L: a directory link whose target is a plain file is
        // copied as a file.
        auto fileResult =
            copy_file(displayItemPath, destItemPath, ctx, false, srcItemPath);
        if (!fileResult) {
          safeErrorPrint("cp: ");
          safeErrorPrint(fileResult.error());
          safeErrorPrint("\n");
          success = false;
        } else if (!*fileResult) {
          success = false;  // -i decline fails the copy (#1648)
        }
      } else if (findData.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) {
        // [GNU] -L on a dangling directory link is a stat failure, not a
        // silent skip (#1064).
        safeErrorPrintLn("cp: cannot stat '" + displayItemPath +
                         "': No such file or directory");
        success = false;
      }
    } else {
      // Copy file (or recreate the symlink under -P/-d/-a)
      auto fileResult =
          copy_file(displayItemPath, destItemPath, ctx, false, srcItemPath);
      if (!fileResult) {
        safeErrorPrint("cp: ");
        safeErrorPrint(fileResult.error());
        safeErrorPrint("\n");
        success = false;
      } else if (!*fileResult) {
        success = false;  // -i decline fails the copy (#1648)
      }
    }
  } while (FindNextFileW(hFind, &findData));

  FindClose(hFind);

  if (success) {
    const PreserveAttrs attrs = preserve_attrs(ctx);
    if (attrs.any()) {
      auto preserveResult = preserve_metadata(traversal_src, destPath, attrs);
      if (!preserveResult) return preserveResult;
    }
  }

  return success;
}

// Public copy_directory function
auto copy_directory(const std::string& srcPath, const std::string& destPath,
                    const CommandContext<CP_OPTIONS.size()>& ctx)
    -> cp::Result<bool> {
  std::vector<DirectoryId> ancestors;
  return copy_directory_helper(srcPath, destPath, ctx, 0, ancestors);
}

// ----------------------------------------------
// 8. Process each source path
// ----------------------------------------------
auto process_source_paths(
    const std::tuple<std::vector<std::string>, std::string, bool>& pathsAndDir,
    const CommandContext<CP_OPTIONS.size()>& ctx) -> cp::Result<bool> {
  const auto& [sourcePaths, destPath, destIsDir] = pathsAndDir;
  bool recursive = recursive_enabled(ctx);
  // [GNU] a command-line link source is recreated (never followed) under
  // -P/-d/-a or plain -r/-R; -H and -L dereference it (#1064).
  const DerefMode deref_mode = resolve_deref_mode(ctx);
  const bool cmdline_no_deref = deref_mode == DerefMode::Never ||
                                (deref_mode == DerefMode::Default && recursive);
  bool success = true;

  for (const auto& srcPath : sourcePaths) {
    // Check if source path exists; when the link itself is copied a
    // dangling symlink/junction still counts.
    bool src_exists = cmdline_no_deref ? lexists(srcPath)
                                       : path_exists(srcPath).value_or(false);
    if (!src_exists) {
      // OPTIMIZED: Avoid wstring concatenation
      safeErrorPrint("cp: cannot stat '");
      safeErrorPrint(srcPath);
      safeErrorPrint("': No such file or directory\n");
      success = false;
      continue;
    }

    // Check if source is directory
    auto isDirResult = path_exists_and_is_directory(srcPath);
    if (!isDirResult) {
      success = false;
      continue;
    }

    bool srcIsDir = *isDirResult;
    std::string finalDestPath = destPath;

    bool parents =
        ctx.has("--parents") || ctx.has("--parent") || ctx.has("--path");
    if (destIsDir) {
      if (parents) {
        // --parents: use the source's full path under the destination
        // e.g., cp --parents a/b/c dest/ -> dest/a/b/c, and an absolute
        // source is grafted below its root (#1366).
        finalDestPath = destPath + "\\" + parents_graft_path(srcPath);
        // Create intermediate directories strictly below the destination
        // (GNU make_dir_parents_private creates only below the
        // destination).  Scanning from the start of the path also walks
        // the destination's own prefixes: for a backslash drive-absolute
        // destination the first prefix is the bare drive designator
        // ("C:"), which #1874 folds to a relative "C<U+F03A>" name and
        // creates as a stray directory in the cwd (#1980).  The
        // destination itself is required to exist (--parents, #1066), so
        // none of its prefixes ever needs creating here.
        size_t pos = destPath.size();
        while ((pos = finalDestPath.find('\\', pos)) != std::string::npos) {
          std::string partial = finalDestPath.substr(0, pos);
          if (!partial.empty() && partial != destPath) {
            (void)create_directory_recursive(partial);
          }
          pos++;
        }
      } else {
        // If destination is a directory, append source filename
        std::wstring wsrcPath = utf8_to_wstring(srcPath);
        LPWSTR fileName = PathFindFileNameW(wsrcPath.c_str());

        finalDestPath += "\\" + wstring_to_utf8(fileName);
      }
    }

    // [GNU] a symlink/junction source that is not being dereferenced is
    // recreated as a link at the destination, even when it points at a
    // directory — this is also the plain -r/-R behaviour (#1064).
    if (srcIsDir && cmdline_no_deref && is_link_path(srcPath)) {
      srcIsDir = false;
    }

    if (srcIsDir) {
      if (recursive) {
        auto dirResult = copy_directory(srcPath, finalDestPath, ctx);
        if (!dirResult || !*dirResult) {
          // OPTIMIZED: Avoid wstring concatenation
          safeErrorPrint("cp: error copying directory '");
          safeErrorPrint(srcPath);
          safeErrorPrint("'\n");
          success = false;
        }
      } else {
        // OPTIMIZED: Avoid wstring concatenation
        safeErrorPrint("cp: -r not specified; omitting directory '");
        safeErrorPrint(srcPath);
        safeErrorPrint("'\n");
        success = false;
      }
    } else {
      auto fileResult =
          copy_file(srcPath, finalDestPath, ctx, /*command_line_arg=*/true);
      if (!fileResult) {
        // copy_file errors are already complete GNU-style diagnostics.
        safeErrorPrint("cp: ");
        safeErrorPrint(fileResult.error());
        safeErrorPrint("\n");
        success = false;
      } else if (!*fileResult) {
        // A false success payload is copy_file's "skipped without copying"
        // (the -i decline); GNU fails the command while printing nothing
        // extra, so only the exit status changes (#1648).
        success = false;
      }
    }
  }

  return success;
}

// ----------------------------------------------
// 9. Main pipeline
// ----------------------------------------------
template <size_t N>
auto process_command(const CommandContext<N>& ctx) -> cp::Result<bool> {
  // [DIFFERS] -Z/--context: SELinux does not exist on Windows.  GNU cp on a
  // non-SELinux system accepts -Z as a silent no-op, so scripts passing it
  // must not fail (#995).
  (void)ctx.get<bool>("-Z", false);
  (void)ctx.get<bool>("--context", false);

  // [DIFFERS] --keep-directory-symlink: on Windows directory symlinks are
  // followed by default, so this flag is silently accepted as a no-op.
  (void)ctx.get<bool>("--keep-directory-symlink", false);

  // -H/--dereference-args and -L/--dereference are resolved to a DerefMode
  // by resolve_deref_mode(): -H follows only command-line sources,
  // -L follows every link, including forms Win32 cannot traverse itself
  // (WSL DrvFs LX symlinks, file-flagged directory symlinks).
  (void)ctx.get<bool>("-H", false);

  (void)ctx.get<bool>("-L", false);
  (void)ctx.get<bool>("--dereference", false);

  // -P/--no-dereference and -d are handled inside copy_file: a symbolic-link
  // source is recreated as a link at the destination instead of being
  // followed (GNU -d = --no-dereference --preserve=links; -a implies -d).
  // The hardlink-preservation half of --preserve=links has no Windows
  // equivalent worth emulating here.

  // [GNU] -s and -l are mutually exclusive.
  if ((ctx.get<bool>("-s", false) || ctx.get<bool>("--symbolic-link", false)) &&
      (ctx.get<bool>("-l", false) || ctx.get<bool>("--link", false))) {
    return std::unexpected(
        "cannot make both hard and symbolic links\n"
        "Try 'cp --help' for more information.");
  }

  // [GNU] --sparse=WHEN / --reflink[=WHEN]: validate the mode argument up
  // front so a bad value is diagnosed before any operand checks (#1066).
  if (auto sparse = parse_sparse_mode(ctx); !sparse) {
    return std::unexpected(sparse.error());
  }
  if (auto reflink = parse_reflink_mode(ctx); !reflink) {
    return std::unexpected(reflink.error());
  }

  // [GNU] --copy-contents: copy contents of special files when recursive.
  // Pseudo-device sources (/dev/null, NUL, /dev/std*) are already read as
  // streams here, so accepting the flag is a compatible no-op (#1066).
  (void)ctx.get<bool>("--copy-contents", false);

  bool no_clobber =
      ctx.get<bool>("--no-clobber", false) || ctx.get<bool>("-n", false);
  if (no_clobber) {
    // [GNU 9.4] -n is deprecated in favour of --update=none.
    safeErrorPrintLn(
        "cp: warning: behavior of -n is non-portable and may change in "
        "future; use --update=none instead");
  }
  if (no_clobber && backup_enabled(ctx)) {
    // GNU >=9.10 rephrased this diagnostic; the 8.32 wording is kept.
    return std::unexpected(
        "options --backup and --no-clobber are mutually exclusive\n"
        "Try 'cp --help' for more information.");
  }
  {
    // [GNU] cp.c:1212-1216: --backup is mutually exclusive with
    // --update=none and --update=none-fail.
    auto update_mode = parse_update_mode(ctx);
    if (update_mode &&
        (*update_mode == UpdateMode::None ||
         *update_mode == UpdateMode::NoneFail) &&
        backup_enabled(ctx)) {
      return std::unexpected(
          "--backup is mutually exclusive with -n or --update=none-fail");
    }
  }

  bool no_target_directory = ctx.get<bool>("-T", false) ||
                             ctx.get<bool>("--no-target-directory", false);
  const bool parents =
      ctx.has("--parents") || ctx.has("--parent") || ctx.has("--path");
  // [GNU] validate --update[=WHEN] once, before any copying starts.
  auto update_mode = parse_update_mode(ctx);
  if (!update_mode) {
    return std::unexpected(update_mode.error());
  }
  // [GNU] validate the --preserve/--no-preserve attribute lists once,
  // before any copying starts (cp.c decode_preserve_arg).
  if (auto attrs = parse_preserve_attrs(ctx); !attrs) {
    return std::unexpected(attrs.error());
  }
  const bool strip_slashes = ctx.get<bool>("--strip-trailing-slashes", false);
  return validate_arguments(ctx)
      .and_then([&](std::pair<std::vector<std::string>, std::string> paths) {
        return check_destination(paths, no_target_directory, parents,
                                 strip_slashes);
      })
      .and_then([&](std::tuple<std::vector<std::string>, std::string, bool>
                        pathsAndDir) {
        return process_source_paths(pathsAndDir, ctx);
      });
}

}  // namespace cp_pipeline

// ======================================================
// Command registration
// ======================================================

REGISTER_COMMAND(
    cp,
    /* name */
    "cp",

    /* synopsis */
    "copy files and directories",

    /* description */
    "Copy SOURCE to DEST, or multiple SOURCE(s) to DIRECTORY.\n"
    "\n"
    "In the first form, copy SOURCE to DEST.\n"
    "In the second form, copy each SOURCE to DIRECTORY.",

    /* examples */
    "  cp file1.txt file2.txt       Copy file1.txt to file2.txt\n"
    "  cp -r dir1 dir2              Recursively copy dir1 to dir2\n"
    "  cp -v file.txt dir/           Verbose copy file.txt to dir/\n"
    "  cp -i file.txt file.txt       Interactive copy (prompt before "
    "overwrite)",

    /* see also */
    "mv(1), rm(1), ln(1)",

    /* author */
    "WinuxCmd",

    /* copyright */
    "Copyright © 2026 WinuxCmd",

    /* options */
    CP_OPTIONS) {
  using namespace cp_pipeline;
  using namespace core::pipeline;

  auto result = process_command(ctx);
  if (!result) {
    report_error(result, L"cp");
    return 1;
  }

  return *result ? 0 : 1;
}
