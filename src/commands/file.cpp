// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @contributors:
///   - @contributor1 caomengxuan666 2507560089@qq.com
/// @Description: Implementation for file - determine file type
/// @Version: 0.1.0
/// @License: MIT
/// @Copyright: Copyright © 2026 WinuxCmd

#include "pch/pch.h"
// include other header after pch.h
#include <bzlib.h>
#include <lzma.h>
#include <magic.h>
#include <zlib.h>

#include "core/command_macros.h"

import std;
import core;
import utils;
import rust2_bridge;
using cmd::meta::OptionMeta;
using cmd::meta::OptionType;
using namespace std::string_view_literals;

/**
 * @brief FILE command options definition
 *
 * This array defines all the options supported by the file command.
 * Each option is described with its short form, long form, and description.
 * The implementation status is also indicated for each option.
 *
 * @par Options:
 * - @a -b, @a --brief: do not append filename [IMPLEMENTED]
 * - @a -h, @a --no-dereference: don't follow symlinks [IMPLEMENTED]
 * - @a -i, @a --mime: output MIME type strings [IMPLEMENTED]
 * - @a -L, @a --dereference: follow symlinks [IMPLEMENTED]
 */
auto constexpr FILE_OPTIONS = std::array{
    // [GNU]
    OPTION("-p", "--preserve-date", "preserve access times on files"),
    OPTION("-P", "--parameter", "set file engine parameter limits",
           STRING_TYPE),
    OPTION("-r", "--raw", "do not escape unprintable characters"),
    OPTION("-s", "--special-files", "read special files as ordinary files"),
    // No syscall sandbox is installed by this Windows command.
    OPTION("-S", "--no-sandbox", "disable system call sandboxing"),
    OPTION("-v", "--version", "show version information"),
    OPTION("-F", "--separator", "use STRING as the filename separator",
           STRING_TYPE),
    OPTION("-0", "--print0", "terminate filenames with a NUL byte"),
    OPTION("", "--mime-type", "output only the MIME type"),
    OPTION("-b", "--brief", "do not prepend filenames to output lines"),
    // [DIFFERS] checking format not meaningful on Windows; prints stub
    OPTION("-c", "--checking-printout", "print the checking format"),
    // [GNU]
    OPTION("-f", "--files-from", "read the filenames from FILE", STRING_TYPE),
    // [GNU]
    OPTION("-k", "--keep-going", "don't stop at first match"),
    OPTION("-m", "--magic-file", "use FILE as magic file", STRING_TYPE),
    // [GNU]
    OPTION("-h", "--no-dereference", "don't follow symlinks"),
    // [GNU]
    OPTION("-i", "--mime", "output MIME type strings"),
    // [GNU]
    OPTION("-L", "--dereference", "follow symlinks"),
    // [GNU]
    OPTION("-n", "--no-buffer", "do not buffer output"),
    // [GNU]
    OPTION("-N", "--no-pad", "do not pad output"),
    // [GNU]
    OPTION("-Z", "--uncompress-noreport",
           "report only the contents of compressed files"),
    OPTION("-z", "--uncompress", "try to decompress compressed files"),
    // [GNU] -e, --exclude TEST: exclude a test stage (may be repeated)
    OPTION("-e", "--exclude", "exclude the named test from classification",
           STRING_TYPE),
    // [GNU] --exclude-quiet TEST: like --exclude, ignoring unknown tests
    OPTION("", "--exclude-quiet", "exclude a test, ignoring unknown tests",
           STRING_TYPE),
    // [GNU] --mime-encoding: output only the character encoding
    OPTION("", "--mime-encoding", "output the MIME encoding"),
    OPTION("", "--extension", "output a slash-separated list of extensions"),
    OPTION("", "--apple", "output the Apple CREATOR/TYPE"),
    // [GNU] -l, --list: list the built-in magic table
    OPTION("-l", "--list", "list the built-in magic table"),
    // [DIFFERS] -C, --compile: the magic database is built in
    OPTION("-C", "--compile",
           "compile a magic file [DIFFERS: not available on Windows]"),
    // [GNU] -d, --debug: print debugging messages
    OPTION("-d", "--debug", "print debugging messages")};

auto has_prefix(const std::vector<unsigned char>& data,
                std::initializer_list<unsigned char> prefix) -> bool {
  return data.size() >= prefix.size() &&
         std::equal(prefix.begin(), prefix.end(), data.begin());
}

// [GNU] Issue #1383: classification is by CONTENT only — filesystem tests,
// then magic numbers, then shebang / JSON / text analysis. The file name
// extension is never consulted: file(1) reports a text file named .jpg as
// "ASCII text" and a PDF named .txt as "PDF document".
struct ProbeOptions {
  size_t limit = 7340032;
  std::vector<std::pair<int, size_t>> params;
  magic_t engine = nullptr;
  bool set_limit(const std::string& value) {
    const auto eq = value.find('=');
    if (eq == std::string::npos) return false;
    const auto key = value.substr(0, eq);
    const auto n = static_cast<size_t>(std::min<unsigned long long>(
        64ULL * 1024 * 1024,
        std::strtoull(value.c_str() + eq + 1, nullptr, 10)));
    // Ordered prefixes are significant (file 5.45 file.c:setparam).
    static constexpr std::pair<std::string_view, int> keys[] = {
        {"bytes", MAGIC_PARAM_BYTES_MAX},
        {"elf_notes", MAGIC_PARAM_ELF_NOTES_MAX},
        {"elf_phnum", MAGIC_PARAM_ELF_PHNUM_MAX},
        {"elf_shnum", MAGIC_PARAM_ELF_SHNUM_MAX},
        {"elf_shsize", MAGIC_PARAM_ELF_SHSIZE_MAX},
        {"encoding", MAGIC_PARAM_ENCODING_MAX},
        {"indir", MAGIC_PARAM_INDIR_MAX},
        {"name", MAGIC_PARAM_NAME_MAX},
        {"regex", MAGIC_PARAM_REGEX_MAX}};
    for (const auto& [name, id] : keys) {
      if (!name.starts_with(key)) continue;
      if (id == MAGIC_PARAM_BYTES_MAX) limit = n;
      params.emplace_back(id, n);
      return true;
    }
    return false;
  }
  bool raw = false;
  bool keep = false;
};

struct Exclusions {
  int flags = 0;
  bool compress = false;
};

bool exclude_test(Exclusions& excl, std::string_view name) {
  static constexpr std::pair<std::string_view, int> tests[] = {
      {"compress", MAGIC_NO_CHECK_COMPRESS}, {"soft", MAGIC_NO_CHECK_SOFT},
      {"ascii", MAGIC_NO_CHECK_ASCII},       {"json", MAGIC_NO_CHECK_JSON},
      {"encoding", MAGIC_NO_CHECK_ENCODING}, {"text", MAGIC_NO_CHECK_TEXT},
      {"apptype", MAGIC_NO_CHECK_APPTYPE},   {"csv", MAGIC_NO_CHECK_CSV},
      {"elf", MAGIC_NO_CHECK_ELF},           {"tar", MAGIC_NO_CHECK_TAR}};
  if (name == "ascmagic") name = "soft";
  for (const auto& [test, flag] : tests) {
    if (name != test) continue;
    excl.flags |= flag;
    if (name == "compress") excl.compress = true;
    return true;
  }
  return false;
}

enum class OutputMode {
  Description,
  Mime,
  MimeType,
  MimeEncoding,
  Extension,
  Apple
};

extern "C" {
extern const unsigned long winux_magic_size, winux_magic_packed_size;
extern const unsigned char winux_magic_data[];
}

// magic_load_buffers borrows its input until magic_close. Keep each
// invocation independent and reuse the database across all its operands.
struct MagicEngine {
  std::vector<unsigned char> database;
  std::unique_ptr<magic_set, decltype(&magic_close)> cookie{nullptr,
                                                            magic_close};

  bool load(const ProbeOptions& opt, const Exclusions& excl, OutputMode mode,
            const std::string& path) {
    int flags = excl.flags | (opt.raw ? MAGIC_RAW : 0) |
                (opt.keep ? MAGIC_CONTINUE : 0);
    switch (mode) {
      case OutputMode::Mime:
        flags |= MAGIC_MIME;
        break;
      case OutputMode::MimeType:
        flags |= MAGIC_MIME_TYPE;
        break;
      case OutputMode::MimeEncoding:
        flags |= MAGIC_MIME_ENCODING;
        break;
      case OutputMode::Extension:
        flags |= MAGIC_EXTENSION;
        break;
      case OutputMode::Apple:
        flags |= MAGIC_APPLE;
        break;
      default:
        break;
    }
    cookie.reset(magic_open(flags));
    if (!cookie) return false;
    for (const auto& [key, value] : opt.params)
      if (magic_setparam(cookie.get(), key, &value) != 0) return false;
    if (!path.empty()) return magic_load(cookie.get(), path.c_str()) == 0;
    auto length = winux_magic_size;
    database.resize(length);
    if (uncompress(database.data(), &length, winux_magic_data,
                   winux_magic_packed_size) != Z_OK ||
        length != winux_magic_size)
      return false;
    void* data = database.data();
    size_t size = database.size();
    return magic_load_buffers(cookie.get(), &data, &size, 1) == 0;
  }
};

enum class Compression { Off, Describe, Contents };

// Bound both sides of the probe. Never unpack to disk or execute a helper.
auto inspect_prefix(const std::vector<unsigned char>& bytes,
                    const Exclusions& excl, OutputMode mode,
                    Compression compression, const ProbeOptions& opt)
    -> std::string {
  const auto plain = [&]() -> std::string {
    const char* answer = magic_buffer(opt.engine, bytes.data(), bytes.size());
    if (answer) return answer;
    const char* error = magic_error(opt.engine);
    return error ? error : "data";
  };
  if (compression == Compression::Off || excl.compress || bytes.empty())
    return plain();
  if (!has_prefix(bytes, {0xfd, '7', 'z', 'X', 'Z', 0}) &&
      !has_prefix(bytes, {'B', 'Z', 'h'}) &&
      !has_prefix(bytes, {0x1f, 0x8b, 8}))
    return plain();
  std::vector<unsigned char> decoded(opt.limit);
  if (decoded.empty()) return plain();
  size_t count = 0;
  if (has_prefix(bytes, {0xfd, '7', 'z', 'X', 'Z', 0})) {
    lzma_stream stream = LZMA_STREAM_INIT;
    if (lzma_stream_decoder(&stream, 64ULL * 1024 * 1024, 0) != LZMA_OK)
      return plain();
    stream.next_in = bytes.data();
    stream.avail_in = bytes.size();
    stream.next_out = decoded.data();
    stream.avail_out = decoded.size();
    const auto status = lzma_code(&stream, LZMA_FINISH);
    count = decoded.size() - stream.avail_out;
    lzma_end(&stream);
    if (status != LZMA_STREAM_END &&
        !(status == LZMA_OK && count == decoded.size()))
      return plain();
  } else if (has_prefix(bytes, {'B', 'Z', 'h'})) {
    bz_stream stream{};
    if (BZ2_bzDecompressInit(&stream, 0, 0) != BZ_OK) return plain();
    stream.next_in =
        reinterpret_cast<char*>(const_cast<unsigned char*>(bytes.data()));
    stream.avail_in = static_cast<unsigned>(bytes.size());
    stream.next_out = reinterpret_cast<char*>(decoded.data());
    stream.avail_out = static_cast<unsigned>(decoded.size());
    const auto status = BZ2_bzDecompress(&stream);
    count = decoded.size() - stream.avail_out;
    BZ2_bzDecompressEnd(&stream);
    if (status != BZ_STREAM_END &&
        !(status == BZ_OK && count == decoded.size()))
      return plain();
  } else if (has_prefix(bytes, {0x1f, 0x8b, 8})) {
    z_stream stream{};
    stream.next_in = const_cast<Bytef*>(bytes.data());
    stream.avail_in = static_cast<uInt>(bytes.size());
    stream.next_out = decoded.data();
    stream.avail_out = static_cast<uInt>(decoded.size());
    if (inflateInit2(&stream, MAX_WBITS + 16) != Z_OK) return plain();
    const int status = inflate(&stream, Z_FINISH);
    count = stream.total_out;
    inflateEnd(&stream);
    if (status != Z_STREAM_END &&
        !(status == Z_BUF_ERROR && count == decoded.size()))
      return plain();
  } else
    return plain();
  decoded.resize(count);
  // Apply -k/-r to both classifications. Disable further expansion to
  // keep nested archives within the same input and output budgets.
  auto result = inspect_prefix(decoded, excl, mode, Compression::Off, opt);
  if (compression == Compression::Describe) {
    if (mode == OutputMode::Description) {
      result += " (" + plain() + ")";
    } else if (mode == OutputMode::Mime) {
      result += " compressed-encoding=" + plain();
    }
  }
  return result;
}

// Rust owns argument parsing and I/O. This handle keeps libmagic's borrowed
// database and result buffer alive for one command invocation.
struct FileProbe {
  MagicEngine engine;
  ProbeOptions options;
  Exclusions exclusions;
  OutputMode mode;
  Compression compression;
  std::string result;
};

extern "C" FileProbe* winux_file_open(unsigned mode, unsigned compression,
                                      bool raw, bool keep, const char* database,
                                      const char* const* params, size_t nparams,
                                      const char* const* excludes,
                                      size_t nexcludes) noexcept {
  try {
    auto p = std::make_unique<FileProbe>();
    p->mode = static_cast<OutputMode>(mode);
    p->compression = static_cast<Compression>(compression);
    p->options.raw = raw;
    p->options.keep = keep;
    for (size_t i = 0; i < nparams; ++i)
      if (!p->options.set_limit(params[i])) return nullptr;
    for (size_t i = 0; i < nexcludes; ++i)
      exclude_test(p->exclusions, excludes[i]);
    if (!p->engine.load(p->options, p->exclusions, p->mode, database))
      return nullptr;
    p->options.engine = p->engine.cookie.get();
    return p.release();
  } catch (...) {
    return nullptr;
  }
}

extern "C" const char* winux_file_inspect(FileProbe* p,
                                          const unsigned char* data,
                                          size_t size) noexcept {
  try {
    std::vector<unsigned char> bytes;
    if (size) bytes.assign(data, data + size);
    p->result = inspect_prefix(bytes, p->exclusions, p->mode, p->compression,
                               p->options);
    return p->result.c_str();
  } catch (...) {
    return nullptr;
  }
}

extern "C" void winux_file_close(FileProbe* p) noexcept { delete p; }

REGISTER_COMMAND(
    file,
    /* name */
    "file",

    /* synopsis */
    "determine file type",

    /* description */
    "The file command tests each argument in an attempt to classify it.\n"
    "There are three sets of tests, performed in this order:\n"
    "filesystem tests, magic number tests, and language tests.\n\n"
    "The first test that succeeds causes the file type to be printed.\n"
    "On Windows, file type detection is likewise based on the file's\n"
    "contents and attributes (directory, symlink, regular file) — the\n"
    "file name extension is never used to guess the type.\n\n"
    "--mime-encoding prints only the character encoding, --extension\n"
    "and --apple print values derived from the embedded libmagic\n"
    "database, and -e/--exclude TEST removes a test stage (soft, ascmagic,\n"
    "encoding or text) from the pipeline.  -l/--list prints the\n"
    "built-in magic table; -C/--compile is not available because the\n"
    "magic database is built in.",

    /* examples */
    "  file document.txt\n"
    "  file image.jpg\n"
    "  file -b script.py",

    /* see_also */
    "stat(1), ls(1)",

    /* author */
    "caomengxuan666",

    /* copyright */
    "Copyright © 2026 WinuxCmd",

    /* options */
    FILE_OPTIONS) {
  // stdin mode (ABI v2 streaming): GNU file reads fd 0 for the "-"
  // operand and the /dev/stdin alias family. The bridge's plain
  // run_command hands the command an empty stdin buffer — the
  // kRust2StdinCommands forwarding list was emptied when every stdin
  // reader moved to picking its entry in its own shim (tac, cat,
  // strings, basenc did; this shim had not) — so route exactly those
  // shapes through the streaming entry. The v2 pull is lazy: fd 0 is
  // read only when the command actually consumes a stdin operand, so
  // naming an alias without -s does not slurp stdin spuriously.
  const bool reads_stdin = std::ranges::any_of(
      ctx.positionals, [](std::string_view a) {
        return a == "-" || a == "/dev/stdin" || a == "/dev/fd/0" ||
               a == "/proc/self/fd/0";
      });
  if (reads_stdin) {
    return winux::rust2::run_command_with_stdin_streaming("file",
                                                          ctx.raw_args);
  }
  return winux::rust2::run_command("file", ctx.raw_args);
}
