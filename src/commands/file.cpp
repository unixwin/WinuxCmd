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
#include <zlib.h>

#include "core/command_macros.h"

import std;
import core;
import utils;
import container;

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
    // [DIFFERS] magic file not supported on Windows; prints stub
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
    // [DIFFERS] --extension: extensions come from the built-in signature
    // table, not from a full magic database
    OPTION("", "--extension", "output a slash-separated list of extensions"),
    // [DIFFERS] --apple: CREATOR/TYPE pairs follow the built-in table
    OPTION("", "--apple", "output the Apple CREATOR/TYPE"),
    // [GNU] -l, --list: list the built-in magic table
    OPTION("-l", "--list", "list the built-in magic table"),
    // [DIFFERS] -C, --compile: the magic database is built in
    OPTION("-C", "--compile",
           "compile a magic file [DIFFERS: not available on Windows]"),
    // [GNU] -d, --debug: print debugging messages
    OPTION("-d", "--debug", "print debugging messages")};

// ======================================================
// Pipeline components
// ======================================================
namespace file_pipeline {
namespace cp = core::pipeline;

struct FileClassification {
  std::string description;
  std::string mime;
};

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
  size_t encoding_limit = 65536;

  bool set_limit(const std::string& value) {
    const auto eq = value.find('=');
    if (eq == std::string::npos) return false;
    const auto key = value.substr(0, eq);
    const auto n = static_cast<size_t>(std::min<unsigned long long>(
        64ULL * 1024 * 1024,
        std::strtoull(value.c_str() + eq + 1, nullptr, 10)));
    if ("bytes"sv.starts_with(key))
      limit = n;
    else if (key.size() >= 2 && "encoding"sv.starts_with(key))
      encoding_limit = n;
    else
      return false;
    return true;
  }
  bool preserve = false;
  bool raw = false;
  bool special = false;
  bool keep = false;
};

auto read_file_prefix(const std::wstring& path, const ProbeOptions& opt,
                      bool fifo = false)
    -> std::expected<std::vector<unsigned char>, DWORD> {
  std::vector<unsigned char> buffer(opt.limit);
  const auto open = [&](DWORD access) {
    return CreateFileW(path.c_str(), access,
                       FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                       nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  };
  const bool preserve = opt.preserve && !fifo;
  HANDLE h = fifo ? file_io::open_fifo_read_handle(path)
                  : open(GENERIC_READ | (preserve ? FILE_WRITE_ATTRIBUTES : 0));
  if (h == INVALID_HANDLE_VALUE) return std::unexpected(GetLastError());
  const auto fail = [h](DWORD error) {
    CloseHandle(h);
    return std::unexpected(error);
  };
  if (preserve && GetFileType(h) == FILE_TYPE_DISK) {
    // No fallback read if we cannot suppress the access-time update.
    const FILETIME unchanged{MAXDWORD, MAXDWORD};
    if (!SetFileTime(h, nullptr, &unchanged, nullptr))
      return fail(GetLastError());
  }
  DWORD used = 0;
  while (used < buffer.size()) {
    DWORD n = 0;
    if (!ReadFile(h, buffer.data() + used,
                  static_cast<DWORD>(buffer.size() - used), &n, nullptr)) {
      const DWORD error = GetLastError();
      if (error == ERROR_BROKEN_PIPE || error == ERROR_HANDLE_EOF) break;
      return fail(error);
    }
    used += n;
    if (!fifo || !n) break;
  }
  CloseHandle(h);
  buffer.resize(used);
  return buffer;
}

auto classify_by_magic(const std::vector<unsigned char>& header)
    -> std::optional<FileClassification> {
  if (has_prefix(header, {0xfd, '7', 'z', 'X', 'Z', 0}) &&
      header.size() >= 12) {
    std::string desc =
        winux::i18n::translate("command.file.xz", "XZ compressed data");
    const char* check = nullptr;
    switch (header[7]) {
      case 1:
        check = "CRC32";
        break;
      case 4:
        check = "CRC64";
        break;
      case 10:
        check = "SHA-256";
        break;
    }
    if (check)
      desc += winux::i18n::format("command.file.checksum", ", checksum {}",
                                  std::string(check));
    return FileClassification{desc, "application/x-xz; charset=binary"};
  }
  if (has_prefix(header, {'B', 'Z', 'h'}) && header.size() >= 4 &&
      header[3] >= '1' && header[3] <= '9') {
    return FileClassification{
        winux::i18n::format("command.file.bzip2",
                            "bzip2 compressed data, block size = {}00k",
                            std::string(1, static_cast<char>(header[3]))),
        "application/x-bzip2; charset=binary"};
  }
  if (has_prefix(header, {'f', 'L', 'a', 'C'})) {
    auto desc = winux::i18n::translate("command.file.flac",
                                       "FLAC audio bitstream data");
    if (header.size() >= 26 && (header[4] & 127) == 0) {
      const unsigned channels = 1 + ((header[20] >> 1) & 7);
      if (channels == 1)
        desc += winux::i18n::translate("command.file.mono", ", mono");
      if (channels == 2)
        desc += winux::i18n::translate("command.file.stereo", ", stereo");
      if ((header[21] & 15) == 0 &&
          std::all_of(header.begin() + 22, header.begin() + 26,
                      [](auto c) { return c == 0; }))
        desc += winux::i18n::translate("command.file.length_unknown",
                                       ", length unknown");
    }
    return FileClassification{desc, "audio/flac; charset=binary"};
  }
  if (has_prefix(header, {'%', 'P', 'D', 'F', '-'})) {
    std::string description = "PDF document";
    if (header.size() >= 8 && header[5] >= '0' && header[5] <= '9' &&
        header[6] == '.' && header[7] >= '0' && header[7] <= '9') {
      description = winux::i18n::format(
          "command.file.pdf_version", "PDF document, version {}",
          std::string(header.begin() + 5, header.begin() + 8));
    }
    const bool ascii =
        std::all_of(header.begin(), header.end(),
                    [](unsigned char c) { return c && c < 128; });
    return FileClassification{description,
                              ascii ? "application/pdf; charset=us-ascii"
                                    : "application/pdf; charset=binary"};
  }
  if (has_prefix(header, {static_cast<unsigned char>(0x89), 'P', 'N', 'G', '\r',
                          '\n', static_cast<unsigned char>(0x1A), '\n'})) {
    return FileClassification{"PNG image data", "image/png; charset=binary"};
  }
  if (has_prefix(header, {static_cast<unsigned char>(0xFF),
                          static_cast<unsigned char>(0xD8),
                          static_cast<unsigned char>(0xFF)})) {
    return FileClassification{"JPEG image data", "image/jpeg; charset=binary"};
  }
  if (has_prefix(header, {'G', 'I', 'F', '8', '7', 'a'}) ||
      has_prefix(header, {'G', 'I', 'F', '8', '9', 'a'})) {
    return FileClassification{"GIF image data", "image/gif; charset=binary"};
  }
  if (header.size() >= 4 && header[0] == 'P' && header[1] == 'K' &&
      ((header[2] == 3 && header[3] == 4) ||
       (header[2] == 5 && header[3] == 6) ||
       (header[2] == 7 && header[3] == 8))) {
    return FileClassification{"Zip archive data",
                              "application/zip; charset=binary"};
  }
  if (has_prefix(header, {static_cast<unsigned char>(0x1F),
                          static_cast<unsigned char>(0x8B)})) {
    return FileClassification{"gzip compressed data",
                              "application/gzip; charset=binary"};
  }
  if (has_prefix(header, {'B', 'M'})) {
    return FileClassification{"PC bitmap image data",
                              "image/bmp; charset=binary"};
  }
  if (has_prefix(header, {static_cast<unsigned char>(0x7F), 'E', 'L', 'F'})) {
    return FileClassification{"ELF executable",
                              "application/x-executable; charset=binary"};
  }
  if (has_prefix(header, {'M', 'Z'})) {
    return FileClassification{"MS-DOS executable",
                              "application/x-dosexec; charset=binary"};
  }

  return std::nullopt;
}

// [GNU] Shebang (language) tests, file-5.45 wordings. An unknown
// interpreter falls through to the generic text analysis.
auto classify_by_shebang(const std::vector<unsigned char>& data)
    -> std::optional<FileClassification> {
  if (data.size() < 2 || data[0] != '#' || data[1] != '!') {
    return std::nullopt;
  }
  size_t line_end = 2;
  while (line_end < data.size() && data[line_end] != '\n' &&
         data[line_end] != '\r') {
    ++line_end;
  }
  std::string line(data.begin() + 2, data.begin() + line_end);

  // Split the #! line into whitespace-separated tokens.
  std::vector<std::string> tokens;
  size_t pos = 0;
  while (pos < line.size()) {
    while (pos < line.size() && (line[pos] == ' ' || line[pos] == '\t')) {
      ++pos;
    }
    size_t start = pos;
    while (pos < line.size() && line[pos] != ' ' && line[pos] != '\t') {
      ++pos;
    }
    if (pos > start) tokens.push_back(line.substr(start, pos - start));
  }
  if (tokens.empty()) return std::nullopt;

  auto basename_of = [](const std::string& p) {
    size_t sep = p.find_last_of("/\\");
    return sep == std::string::npos ? p : p.substr(sep + 1);
  };

  std::string program = basename_of(tokens[0]);
  if (program == "env") {
    // #!/usr/bin/env [-flags] PROGRAM ...
    size_t t = 1;
    while (t < tokens.size() && !tokens[t].empty() && tokens[t][0] == '-') {
      ++t;
    }
    if (t >= tokens.size()) return std::nullopt;
    program = basename_of(tokens[t]);
  }

  if (program == "sh") {
    return FileClassification{"POSIX shell script, ASCII text executable",
                              "text/x-shellscript; charset=us-ascii"};
  }
  if (program == "bash") {
    return FileClassification{
        "Bourne-Again shell script, ASCII text executable",
        "text/x-shellscript; charset=us-ascii"};
  }
  if (program == "zsh") {
    return FileClassification{
        "Paul Falstad's zsh script, ASCII text executable",
        "text/x-shellscript; charset=us-ascii"};
  }
  if (program.starts_with("python")) {
    return FileClassification{"Python script, ASCII text executable",
                              "text/x-script.python; charset=us-ascii"};
  }
  if (program.starts_with("perl")) {
    return FileClassification{"Perl script text executable",
                              "text/x-perl; charset=us-ascii"};
  }
  if (program.starts_with("ruby")) {
    return FileClassification{"Ruby script, ASCII text executable",
                              "text/x-ruby; charset=us-ascii"};
  }
  if (program == "node" || program == "nodejs") {
    return FileClassification{"Node.js script executable, ASCII text",
                              "text/javascript; charset=us-ascii"};
  }
  return std::nullopt;
}

// [GNU] JSON test: first non-whitespace byte is '{' or '[' and the buffer
// scans as balanced JSON (strings and escapes honored). A buffer that
// ends mid-structure without an error still counts (prefix reads).
auto looks_like_json(const std::vector<unsigned char>& data) -> bool {
  size_t i = 0;
  while (i < data.size() && (data[i] == ' ' || data[i] == '\t' ||
                             data[i] == '\n' || data[i] == '\r')) {
    ++i;
  }
  if (i >= data.size() || (data[i] != '{' && data[i] != '[')) {
    return false;
  }
  std::vector<unsigned char> stack;
  bool in_string = false;
  bool escaped = false;
  for (; i < data.size(); ++i) {
    unsigned char c = data[i];
    if (in_string) {
      if (escaped) {
        escaped = false;
      } else if (c == '\\') {
        escaped = true;
      } else if (c == '"') {
        in_string = false;
      } else if (c < 0x20) {
        return false;  // raw control byte inside a JSON string
      }
      continue;
    }
    switch (c) {
      case '"':
        in_string = true;
        break;
      case '{':
        stack.push_back('}');
        break;
      case '[':
        stack.push_back(']');
        break;
      case '}':
      case ']':
        if (stack.empty() || stack.back() != c) return false;
        stack.pop_back();
        break;
      default:
        break;
    }
  }
  return stack.empty() || !in_string;
}

auto line_terminator_suffix(const std::vector<unsigned char>& data)
    -> std::string {
  size_t crlf = 0;
  size_t lf_only = 0;
  for (size_t i = 0; i < data.size(); ++i) {
    if (data[i] == '\n') {
      if (i > 0 && data[i - 1] == '\r') {
        ++crlf;
      } else {
        ++lf_only;
      }
    }
  }
  if (crlf == 0 && lf_only == 0)
    return winux::i18n::translate("command.file.no_lines",
                                  ", with no line terminators");
  if (crlf > 0 && lf_only == 0) return ", with CRLF line terminators";
  if (crlf > 0 && lf_only > 0) return ", with CRLF, LF line terminators";
  return "";
}

// [GNU] Text analysis: ASCII / UTF-8 / ISO-8859 / data, file(1) wordings.
auto classify_text(const std::vector<unsigned char>& data)
    -> FileClassification {
  bool has_nul = false;
  bool has_multibyte = false;
  bool utf8_valid = true;
  size_t printable = 0;

  auto ascii_control_ok = [](unsigned char c) {
    return c == '\t' || c == '\n' || c == '\r' || c == '\f' || c == '\v' ||
           c == '\b';
  };

  for (size_t i = 0; i < data.size();) {
    unsigned char c = data[i];
    if (c == 0) {
      has_nul = true;
      ++i;
      continue;
    }
    if (c < 0x80) {
      if ((c >= 0x20 && c <= 0x7E) || ascii_control_ok(c)) {
        ++printable;
      }
      ++i;
      continue;
    }
    if (c >= 0xA0) ++printable;
    // UTF-8 multibyte sequence validation.
    size_t len = 0;
    if (c >= 0xC2 && c <= 0xDF) {
      len = 2;
    } else if (c >= 0xE0 && c <= 0xEF) {
      len = 3;
    } else if (c >= 0xF0 && c <= 0xF4) {
      len = 4;
    }
    bool seq_ok = len > 0 && i + len <= data.size();
    if (seq_ok) {
      for (size_t k = 1; k < len; ++k) {
        if ((data[i + k] & 0xC0) != 0x80) {
          seq_ok = false;
          break;
        }
      }
    }
    if (seq_ok) {
      has_multibyte = true;
      i += len;
    } else {
      utf8_valid = false;
      ++i;
    }
  }

  const std::string suffix = line_terminator_suffix(data);
  if (!has_nul && utf8_valid) {
    if (has_multibyte) {
      return {"Unicode text, UTF-8 text" + suffix, "text/plain; charset=utf-8"};
    }
    if (printable == data.size()) {
      return {"ASCII text" + suffix, "text/plain; charset=us-ascii"};
    }
  }
  // Mostly-printable high-byte content with no NUL: ISO-8859 family.
  if (!has_nul && data.size() > 0 && printable * 10 >= data.size() * 9) {
    return {"ISO-8859 text" + suffix, "text/plain; charset=iso-8859-1"};
  }
  return {"data", "application/octet-stream; charset=binary"};
}

// [GNU] --exclude test names (file(1)): the stages of file's test
// pipeline that can be switched off. The port's pipeline has soft
// (magic), ascmagic (shebang/language) and text stages; the encoding
// stage lives inside the text analysis. apptype/compress/elf/tar name
// stages this port does not run and are accepted as no-ops.
struct Exclusions {
  bool soft = false;
  bool ascmagic = false;
  bool encoding = false;
  bool text = false;
  bool json = false;
  bool compress = false;
};

auto known_test_name(std::string_view name) -> bool {
  static constexpr std::string_view kNames[] = {
      "apptype", "ascii",    "csv",  "json", "compress",
      "elf",     "encoding", "soft", "tar",  "text"};
  return std::ranges::find(kNames, name) != std::end(kNames);
}

auto apply_test_name(Exclusions& excl, std::string_view name) -> void {
  if (name == "compress") excl.compress = true;
  if (name == "soft") excl.soft = true;
  if (name == "ascii") excl.ascmagic = true;
  if (name == "json") excl.json = true;
  if (name == "encoding") excl.encoding = true;
  if (name == "text") excl.text = true;
}

// The full per-file answer set: the classic description/MIME pair plus
// the --extension and --apple values (DOC-BASED: GNU derives both from
// its magic database entries; the port derives them from its built-in
// signature table, mirroring file-5.45's answers for the formats it
// knows: JPEG 8BIMJPEG, GIF 8BIMGIFf, BMP ????BMPp, UNKNUNKN elsewhere).
struct FullClassification {
  FileClassification classification;
  std::string extension;
  std::string apple = "UNKNUNKN";
};

auto classify_bytes(const std::vector<unsigned char>& data,
                    const Exclusions& excl, size_t encoding_limit)
    -> FullClassification {
  if (data.empty()) {
    return {{"empty", "inode/x-empty; charset=binary"}, ""};
  }
  if (!excl.soft) {
    if (auto magic = classify_by_magic(data)) {
      FullClassification full{*magic, ""};
      if (magic->mime.starts_with("application/x-xz"))
        full.extension = "xz";
      else if (magic->mime.starts_with("application/x-bzip2"))
        full.extension = "bz2";
      else if (magic->mime.starts_with("application/pdf")) {
        full.extension = "pdf";
      } else if (magic->mime.starts_with("image/png")) {
        full.extension = "png";
      } else if (magic->mime.starts_with("image/jpeg")) {
        full.extension = "jpeg/jpg/jpe/jfif";
        full.apple = "8BIMJPEG";
      } else if (magic->mime.starts_with("image/gif")) {
        full.extension = "gif";
        full.apple = "8BIMGIFf";
      } else if (magic->mime.starts_with("application/zip")) {
        full.extension = "zip";
      } else if (magic->mime.starts_with("application/gzip")) {
        full.extension = "gz";
      } else if (magic->mime.starts_with("image/bmp")) {
        full.extension = "bmp";
        full.apple = "????BMPp";
      } else if (magic->mime.starts_with("application/x-dosexec")) {
        full.extension = "exe";
      }
      return full;
    }
  }
  // The encoding budget bounds text analysis independently of the
  // binary signature search (file's MAGIC_PARAM_ENCODING_MAX).
  std::vector<unsigned char> prefix;
  if (data.size() > encoding_limit)
    prefix.assign(data.begin(), data.begin() + encoding_limit);
  const auto& sample = data.size() > encoding_limit ? prefix : data;
  if (!excl.ascmagic) {
    if (auto script = classify_by_shebang(sample)) {
      return {*script, ""};
    }
  }
  if (!excl.text) {
    if (!excl.json && looks_like_json(data)) {
      return {{"JSON text data", "application/json; charset=us-ascii"}, ""};
    }
    FileClassification text = classify_text(sample);
    if (excl.encoding &&
        text.mime.find("charset=binary") == std::string::npos &&
        text.mime.find("charset=us-ascii") == std::string::npos) {
      // [GNU] With the encoding tests excluded, non-ASCII content can
      // no longer be proven text and falls back to "data".
      text = {"data", "application/octet-stream; charset=binary"};
    }
    return {text, ""};
  }
  return {{"data", "application/octet-stream; charset=binary"}, ""};
}

auto mime_encoding_of(const std::string& mime) -> std::string {
  const std::string marker = "charset=";
  if (auto pos = mime.find(marker); pos != std::string::npos) {
    return mime.substr(pos + marker.size());
  }
  return "binary";
}

enum class OutputMode {
  Description,
  Mime,
  MimeType,
  MimeEncoding,
  Extension,
  Apple
};

auto render_result(const FullClassification& full, OutputMode mode)
    -> std::string {
  const auto& mime = full.classification.mime;
  switch (mode) {
    case OutputMode::Mime:
      return mime;
    case OutputMode::MimeType:
      return mime.substr(0, mime.find(';'));
    case OutputMode::MimeEncoding:
      return mime_encoding_of(mime);
    case OutputMode::Extension:
      return full.extension.empty() ? "???" : full.extension;
    case OutputMode::Apple:
      return full.apple;
    default:
      return full.classification.description;
  }
}

enum class Compression { Off, Describe, Contents };

// Bound both sides of the probe. Never unpack to disk or execute a helper.
auto inspect_prefix(const std::vector<unsigned char>& bytes,
                    const Exclusions& excl, OutputMode mode,
                    Compression compression, const ProbeOptions& opt = {})
    -> std::string {
  const auto outer = classify_bytes(bytes, excl, opt.encoding_limit);
  const auto plain = [&]() {
    auto result = render_result(outer, mode);
    if (opt.keep &&
        (mode == OutputMode::Description || mode == OutputMode::Mime ||
         mode == OutputMode::MimeType) &&
        !excl.soft && !excl.text && classify_by_magic(bytes)) {
      auto end = bytes.end();
      while (end != bytes.begin() && end[-1] == 0) --end;
      end = std::min(
          end, bytes.begin() + std::min(bytes.size(), opt.encoding_limit));
      const auto text =
          classify_text(std::vector<unsigned char>(bytes.begin(), end));
      if (mode != OutputMode::Description) {
        const auto primary = render_result(outer, OutputMode::MimeType);
        const auto separator = opt.raw ? "\n- " : "\\012- ";
        result = primary + separator;
        if (primary == "application/pdf") result += primary + separator;
        result += text.mime.substr(0, text.mime.find(';'));
        if (mode == OutputMode::Mime)
          result += "; charset=" + mime_encoding_of(outer.classification.mime);
        return result;
      }
      result += opt.raw ? "\n- " : "\\012- ";
      if (text.mime.starts_with("text/")) {
        if (outer.classification.mime.starts_with("application/pdf"))
          result += outer.classification.description;
        result += ", ";
      }
      result += text.description;
    }
    return result;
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

// Escape control bytes in descriptive text, never in the operand label.
auto display_target(const std::string& target, bool raw) -> std::string {
  if (raw) return target;
  std::string result;
  for (unsigned char c : target) {
    if (c < 32 || c == 127) {
      result += '\\';
      result += static_cast<char>('0' + (c >> 6));
      result += static_cast<char>('0' + ((c >> 3) & 7));
      result += static_cast<char>('0' + (c & 7));
    } else {
      result += static_cast<char>(c);
    }
  }
  return result;
}

auto process_file(const std::string& path, bool follow, OutputMode mode,
                  const Exclusions& excl, Compression compression,
                  const ProbeOptions& opt) -> std::string {
  const size_t limit = opt.limit;
  if (path == "-") {
    std::vector<unsigned char> bytes(limit);
    size_t used = 0;
    DWORD count = 0;
    while (used < limit &&
           ReadFile(GetStdHandle(STD_INPUT_HANDLE), bytes.data() + used,
                    static_cast<DWORD>(limit - used), &count, nullptr) &&
           count) {
      used += count;
    }
    bytes.resize(used);
    return inspect_prefix(bytes, excl, mode, compression, opt);
  }
  auto wpath = utf8_to_wstring(native_path::normalize_api_operand(path));
  const auto cannot_open = [&](DWORD error) {
    return winux::i18n::format("command.file.cannot_open",
                               "cannot open `{}' ({})", path,
                               win32_posix_error_text(error));
  };
  const auto inspect_path = [&](bool fifo = false) {
    auto bytes = read_file_prefix(wpath, opt, fifo);
    if (!bytes) return cannot_open(bytes.error());
    return inspect_prefix(*bytes, excl, mode, compression, opt);
  };
  if (opt.special &&
      (wpath.starts_with(L"\\\\.\\") || _wcsicmp(wpath.c_str(), L"NUL") == 0))
    return inspect_path();
  auto attrs = GetFileAttributesW(wpath.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) return cannot_open(GetLastError());
  if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) {
    std::error_code ec;
    const std::filesystem::path link(wpath);
    if (!follow) {
      const auto target = std::filesystem::read_symlink(link, ec);
      const auto desc =
          ec ? std::string("symbolic link")
             : winux::i18n::format(
                   "command.file.symlink_target", "symbolic link to {}",
                   display_target(wstring_to_utf8(target.wstring()), opt.raw));
      return render_result({{desc, "inode/symlink; charset=binary"}, ""}, mode);
    }
    const auto resolved = std::filesystem::canonical(link, ec);
    if (ec) return cannot_open(static_cast<DWORD>(ec.value()));
    wpath = resolved.wstring();
    attrs = GetFileAttributesW(wpath.c_str());
    if (attrs == INVALID_FILE_ATTRIBUTES) return cannot_open(GetLastError());
  }
  if (attrs & FILE_ATTRIBUTE_DIRECTORY) {
    return render_result({{"directory", "inode/directory; charset=binary"}, ""},
                         mode);
  }
  if ((attrs & FILE_ATTRIBUTE_SYSTEM) && native_path::is_winux_fifo_w(wpath)) {
    if (opt.special) return inspect_path(true);
    return render_result(
        {{"fifo (named pipe)", "inode/fifo; charset=binary"}, ""}, mode);
  }
  return inspect_path();
}

auto print_usage() -> void {
  safeErrorPrint(winux::i18n::translate(
      "command.file.error.usage",
      "Usage: file [-bcCdEhikLlNnprsSvzZ0] [--apple] [--extension] "
      "[--mime-encoding]\n"
      "            [--mime-type] [-e <testname>] [-F <separator>]  [-f "
      "<namefile>]\n"
      "            [-m <magicfiles>] [-P <parameter=value>] [--exclude-quiet]\n"
      "            <file> ...\n"
      "       file -C [-m <magicfiles>]\n"
      "       file [--help]\n"));
}

/**
 * @brief Process all files
 * @param ctx Command context
 * @return Result with success status
 */
auto process_files(const CommandContext<FILE_OPTIONS.size()>& ctx)
    -> cp::Result<bool> {
  if (ctx.has("--version") || ctx.has("-v")) {
    constexpr std::string_view version = "file-5.45";
    safePrintLn(version);
    safePrintLn(winux::i18n::translate("command.file.magic_source",
                                       "magic file from built-in signatures"));
    return true;
  }
  ProbeOptions opt;
  opt.raw = ctx.has("--raw") || ctx.has("-r");
  opt.special = ctx.has("--special-files") || ctx.has("-s");
  opt.preserve = ctx.has("--preserve-date") || ctx.has("-p");
  for (const auto& value : ctx.get_all<std::string>("--parameter")) {
    if (!opt.set_limit(value)) {
      safeErrorPrintLn(winux::i18n::format("command.file.error.param",
                                           "file: Unknown param {}", value));
      return false;
    }
  }
  // [DIFFERS] -C/--compile: there is no external magic file to compile.
  // Like GNU, this mode needs no file operands.
  if (ctx.get<bool>("--compile", false) || ctx.get<bool>("-C", false)) {
    safeErrorPrint(
        "file: [DIFFERS] --compile is not available on Windows: "
        "the magic database is built in\n");
    return false;
  }

  // -l/--list: dump the built-in signature table (a simplified form of
  // GNU's compiled-magic listing) and exit; no operands are needed.
  if (ctx.get<bool>("--list", false) || ctx.get<bool>("-l", false)) {
    safePrintLn(
        "file: built-in magic table [DIFFERS: no external magic "
        "file on Windows]");
    safePrintLn("0\tstring\t%PDF-\tPDF document");
    safePrintLn("0\tstring\t\\x89PNG\tPNG image data");
    safePrintLn("0\tstring\t\\xff\\xd8\\xff\tJPEG image data");
    safePrintLn("0\tstring\tGIF8\tGIF image data");
    safePrintLn("0\tstring\tPK\\x03\\x04\tZip archive data");
    safePrintLn("0\tstring\t\\x1f\\x8b\tgzip compressed data");
    safePrintLn("0\tstring\tBM\tPC bitmap image data");
    safePrintLn("0\tstring\t\\x7fELF\tELF executable");
    safePrintLn("0\tstring\tMZ\tMS-DOS executable");
    return true;
  }

  // Use SmallVector for file paths (max 64 files) - all stack-allocated
  SmallVector<std::string, 64> paths{};

  // -f/--files-from: read filenames from a file instead of arguments
  std::string files_from = ctx.get<std::string>("--files-from", "");
  if (files_from.empty()) files_from = ctx.get<std::string>("-f", "");

  if (!files_from.empty()) {
    // Read paths from the specified file, one per line
    std::ifstream fin(
        utf8_to_wstring(native_path::normalize_api_operand(files_from)));
    if (!fin) {
      safeErrorPrint("file: cannot open '");
      safeErrorPrint(files_from);
      safeErrorPrint("': No such file or directory\n");
      return false;
    }
    std::string line;
    while (std::getline(fin, line)) {
      if (!line.empty()) {
        paths.push_back(std::move(line));
      }
    }
  } else if (ctx.positionals.empty()) {
    // [GNU] No operands: usage to stderr, exit 1 (issue #1383).
    if (ctx.has("--checking-printout") || ctx.has("-c")) return true;
    print_usage();
    return false;
  } else {
    for (const auto& arg : ctx.positionals) {
      std::string file_arg(arg);
      if (contains_wildcard(file_arg)) {
        auto glob_result = glob_expand(file_arg);
        if (glob_result.expanded) {
          for (const auto& file : glob_result.files) {
            paths.push_back(wstring_to_utf8(file));
          }
          continue;
        }
      }
      paths.push_back(file_arg);
    }
  }

  bool brief = ctx.get<bool>("--brief", false) || ctx.get<bool>("-b", false);
  bool follow = false;
  unsigned print0 = 0;
  const auto separator =
      ctx.get<std::string>("--separator", ctx.get<std::string>("-F", ":"));
  bool debug = ctx.get<bool>("--debug", false) || ctx.get<bool>("-d", false);
  bool checking_format =
      ctx.get<bool>("--checking-printout", false) || ctx.get<bool>("-c", false);
  bool keep_going =
      ctx.get<bool>("--keep-going", false) || ctx.get<bool>("-k", false);
  bool no_buffer =
      ctx.get<bool>("--no-buffer", false) || ctx.get<bool>("-n", false);
  bool no_pad = ctx.get<bool>("--no-pad", false) || ctx.get<bool>("-N", false);
  Compression compression = Compression::Off;
  bool has_magic_file = ctx.has("--magic-file") || ctx.has("-m");

  // Each occurrence selects exactly one test, including --exclude-quiet.
  Exclusions excl;
  auto apply_exclude_value = [&](const std::string& name, bool quiet) -> bool {
    if (known_test_name(name)) {
      apply_test_name(excl, name);
    } else if (!quiet) {
      print_usage();
      return false;
    }
    return true;
  };
  for (const auto& value : ctx.get_all<std::string>("--exclude")) {
    if (!apply_exclude_value(value, false)) return false;
  }
  for (const auto& value : ctx.get_all<std::string>("--exclude-quiet")) {
    if (!apply_exclude_value(value, true)) return false;
  }

  // Output mode: the last of -i/--mime, --mime-encoding, --extension
  // and --apple on the command line wins.
  OutputMode mode = OutputMode::Description;
  for (const auto& occurrence : ctx.options.occurrences()) {
    if (!ctx.metas || occurrence.index >= FILE_OPTIONS.size()) continue;
    const auto& meta = (*ctx.metas)[occurrence.index];
    if (meta.long_name == "--uncompress") compression = Compression::Describe;
    if (meta.long_name == "--uncompress-noreport")
      compression = Compression::Contents;
    if (meta.long_name == "--dereference") follow = true;
    if (meta.long_name == "--no-dereference") follow = false;
    if (meta.long_name == "--print0") ++print0;
    if (meta.long_name == "--mime-type") mode = OutputMode::MimeType;
    if (meta.long_name == "--mime") mode = OutputMode::Mime;
    if (meta.long_name == "--mime-encoding") mode = OutputMode::MimeEncoding;
    if (meta.long_name == "--extension") mode = OutputMode::Extension;
    if (meta.long_name == "--apple") mode = OutputMode::Apple;
  }

  // [DIFFERS] -c/--checking-printout: print checking format then exit
  if (checking_format) {
    // On Windows, file magic database is not available; print stub format
    safePrintLn(
        L"file: compiled with magic number detection based on file contents");
    safePrintLn(L"file: no magic file format on Windows");
    return true;
  }

  // [DIFFERS] -m/--magic-file: magic file not supported on Windows
  if (has_magic_file) {
    safeErrorPrint("file: --magic-file is not supported on Windows\n");
    safeErrorPrint(
        "file: file type detection uses built-in content tests on Windows\n");
    return false;
  }

  opt.keep = keep_going;

  if (debug) {
    safeErrorPrintLn("file: [debug] using built-in magic tests");
  }
  const auto display_name = [](const std::string& path) {
    return path == "-" ? std::string("/dev/stdin") : path;
  };
  size_t width = 0;
  if (!brief && !no_pad) {
    for (const auto& path : paths)
      width = std::max(width, display_name(path).size());
  }
  for (const auto& path : paths) {
    if (debug) safeErrorPrintLn("file: [debug] classifying '" + path + "'");
    const auto detail =
        process_file(path, follow, mode, excl, compression, opt);
    if (!brief) {
      const auto name = display_name(path);
      safePrintRaw(name);
      if (print0) safePrint(char{'\0'});
      if (print0 < 2) {
        safePrintRaw(separator);
        safePrint(std::string(
            1 + (width > name.size() ? width - name.size() : 0), ' '));
      }
    }
    safePrint(detail);
    safePrint(print0 > 1 ? '\0' : '\n');
    if (no_buffer) std::fflush(stdout);
  }

  return true;
}

}  // namespace file_pipeline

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
    "and --apple print values derived from the built-in signature\n"
    "table, and -e/--exclude TEST removes a test stage (soft, ascmagic,\n"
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
  using namespace file_pipeline;

  auto result = process_files(ctx);
  if (!result) {
    cp::report_error(result, L"file");
    return 1;
  }

  return *result ? 0 : 1;
}
