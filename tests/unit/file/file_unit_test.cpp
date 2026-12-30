// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

TEST(file, file_basic) {
  TempDir tmp;
  tmp.write("test.txt", "Hello, World!");
  tmp.write("script.py", "print('hello')");

  TEST_LOG_FILE_CONTENT("test.txt", "Hello, World!");
  TEST_LOG_FILE_CONTENT("script.py", "print('hello')");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"test.txt", L"script.py"});

  TEST_LOG_CMD_LIST("file.exe", L"test.txt", L"script.py");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("file.exe output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  // [GNU] Issue #1383: classification is by content only — a .py file
  // without a shebang is plain ASCII text, never "Python script".
  EXPECT_TRUE(r.stdout_text.find("ASCII text") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Python script") == std::string::npos);
}

TEST(file, file_brief) {
  TempDir tmp;
  tmp.write("document.pdf", "%PDF-1.4");

  TEST_LOG_FILE_CONTENT("document.pdf", "%PDF-1.4");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"-b", L"document.pdf"});

  TEST_LOG_CMD_LIST("file.exe", L"-b", L"document.pdf");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("file.exe -b output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  // In brief mode, should only show type without filename
  EXPECT_TRUE(r.stdout_text.find("PDF") != std::string::npos);
}

TEST(file, file_mime) {
  TempDir tmp;
  tmp.write("notes.txt", "Hello, World!");
  tmp.write("payload.bin", "%PDF-1.4");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"--mime", L"notes.txt", L"payload.bin"});

  TEST_LOG_CMD_LIST("file.exe", L"--mime", L"notes.txt", L"payload.bin");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("file.exe --mime output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("notes.txt:   text/plain; charset=us-ascii") !=
              std::string::npos);
  EXPECT_TRUE(
      r.stdout_text.find("payload.bin: application/pdf; charset=us-ascii") !=
      std::string::npos);
}

TEST(file, file_directory) {
  TempDir tmp;
  std::filesystem::create_directory(tmp.path / "subdir");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"subdir"});

  TEST_LOG_CMD_LIST("file.exe", L"subdir");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("file.exe directory output", r.stdout_text);

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("directory") != std::string::npos);
}

TEST(file, file_nonexistent) {
  TempDir tmp;

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"nonexistent.txt"});

  TEST_LOG_CMD_LIST("file.exe", L"nonexistent.txt");

  auto r = p.run();

  TEST_LOG_EXIT_CODE(r);
  TEST_LOG("file.exe nonexistent output", r.stdout_text);

  // [GNU] Issue #1383: a missing operand is a stdout "cannot open" line
  // and the exit status stays 0.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("cannot open `nonexistent.txt'") !=
              std::string::npos);
}

TEST(file, file_content_beats_extension) {
  TempDir tmp;
  tmp.write("photo.jpg", "just some plain text\n");
  tmp.write("notes.txt", "%PDF-1.4 fake\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"photo.jpg", L"notes.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("photo.jpg: ASCII text") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("notes.txt: PDF document") !=
              std::string::npos);
}

TEST(file, file_empty_and_shebang) {
  TempDir tmp;
  tmp.write("empty.bin", "");
  tmp.write("tool", "#!/usr/bin/env python3\nprint('hi')\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"empty.bin", L"tool"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("empty.bin: empty") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Python script") != std::string::npos);
}

TEST(file, file_no_operands_usage) {
  Pipeline p;
  p.add(L"file.exe", {});

  auto r = p.run();

  // [GNU] Issue #1383: no operands -> usage on stderr, exit 1.
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("Usage: file") != std::string::npos);
}

// [refs #1127] --mime-encoding prints only the charset part.
TEST(file, mime_encoding_reports_charset) {
  TempDir tmp;
  tmp.write("ascii.txt", "plain ascii\n");
  tmp.write("utf8.txt", "\xD0\xBF\xD1\x80\xD0\xB8\xD0\xB2\xD0\xB5\xD1\x82\n");

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"--mime-encoding", L"ascii.txt", L"utf8.txt"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("ascii.txt: us-ascii") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("utf8.txt:  utf-8") != std::string::npos);
}

// [refs #1127] --extension and --apple derive from the signature table.
TEST(file, extension_and_apple_from_signatures) {
  TempDir tmp;
  tmp.write("doc.pdf", "%PDF-1.7\n");
  tmp.write("pic.gif", "GIF89a");

  Pipeline ext;
  ext.set_cwd(tmp.wpath());
  ext.add(L"file.exe", {L"--extension", L"doc.pdf", L"pic.gif"});
  auto r_ext = ext.run();
  EXPECT_EQ(r_ext.exit_code, 0);
  EXPECT_TRUE(r_ext.stdout_text.find("doc.pdf: pdf") != std::string::npos);
  EXPECT_TRUE(r_ext.stdout_text.find("pic.gif: gif") != std::string::npos);

  Pipeline apple;
  apple.set_cwd(tmp.wpath());
  apple.add(L"file.exe", {L"--apple", L"pic.gif"});
  auto r_apple = apple.run();
  EXPECT_EQ(r_apple.exit_code, 0);
  EXPECT_TRUE(r_apple.stdout_text.find("pic.gif: 8BIMGIFf") !=
              std::string::npos);
}

// [refs #1127] -e soft removes the magic tests, so a PDF falls through
// to the text analysis; an unknown test errors for --exclude but is
// ignored by --exclude-quiet.
TEST(file, exclude_soft_and_unknown_test_handling) {
  TempDir tmp;
  tmp.write("doc.pdf", "%PDF-1.7 binary-ish\n");

  Pipeline excluded;
  excluded.set_cwd(tmp.wpath());
  excluded.add(L"file.exe", {L"--exclude", L"soft", L"doc.pdf"});
  auto r_ex = excluded.run();
  EXPECT_EQ(r_ex.exit_code, 0);
  EXPECT_TRUE(r_ex.stdout_text.find("PDF document") == std::string::npos);

  Pipeline bogus;
  bogus.set_cwd(tmp.wpath());
  bogus.add(L"file.exe", {L"--exclude", L"nosuchtest", L"doc.pdf"});
  auto r_bogus = bogus.run();
  EXPECT_EQ(r_bogus.exit_code, 1);
  EXPECT_TRUE(r_bogus.stderr_text.find("Usage: file") != std::string::npos);

  Pipeline quiet;
  quiet.set_cwd(tmp.wpath());
  quiet.add(L"file.exe", {L"--exclude-quiet", L"nosuchtest", L"doc.pdf"});
  auto r_quiet = quiet.run();
  EXPECT_EQ(r_quiet.exit_code, 0);
  EXPECT_TRUE(r_quiet.stdout_text.find("PDF document") != std::string::npos);
}

// [refs #1127] --list dumps the built-in table without operands, and
// --compile reports the platform difference.
TEST(file, list_and_compile_modes) {
  Pipeline list;
  list.add(L"file.exe", {L"--list"});
  auto r_list = list.run();
  EXPECT_EQ(r_list.exit_code, 0);
  EXPECT_TRUE(r_list.stdout_text.find("PDF document") != std::string::npos);

  Pipeline compile;
  compile.add(L"file.exe", {L"--compile"});
  auto r_compile = compile.run();
  EXPECT_EQ(r_compile.exit_code, 1);
  EXPECT_TRUE(r_compile.stderr_text.find("--compile is not available") !=
              std::string::npos);
}

TEST(file, stdin_mime_separator_and_padding) {
  TempDir tmp;
  tmp.write("a", "plain\n");
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.set_stdin("%PDF-1.4\n");
  p.add(L"file.exe", {L"--mime-type", L"-F", L"|", L"a", L"-"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text,
                 "a|          text/plain\n/dev/stdin| application/pdf\n");
}

TEST(file, exclude_is_one_test_per_occurrence) {
  Pipeline p;
  p.add(L"file.exe", {L"-e", L"soft,text", L"-"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("Usage: file") != std::string::npos);
}

TEST(file, gzip_contents_are_classified_without_unpacking_to_disk) {
  TempDir tmp;
  const unsigned char gz[] = {31, 139, 8,  0,   0,   0,   0,   0, 0,
                              3,  203, 72, 205, 201, 201, 231, 2, 0,
                              32, 48,  58, 54,  6,   0,   0,   0};
  tmp.write("sample.gz",
            std::string(reinterpret_cast<const char*>(gz), sizeof(gz)));
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"-Z", L"-b", L"sample.gz"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "ASCII text\n");
}

TEST(file, double_print0_separates_name_and_type_without_padding) {
  Pipeline p;
  p.set_stdin("hello\n");
  p.add(L"file.exe", {L"-0", L"-0", L"--mime-type", L"-"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  constexpr char expected[] = "/dev/stdin\0text/plain\0";
  EXPECT_EQ(r.stdout_text, std::string(expected, sizeof(expected) - 1));
}

TEST(file, last_dereference_option_wins) {
  TempDir tmp;
  tmp.write("target", "%PDF-1.4\n");
  std::error_code ec;
  std::filesystem::create_symlink("target", tmp.path / "alias", ec);
  if (ec == std::errc::permission_denied ||
      ec.value() == ERROR_PRIVILEGE_NOT_HELD) {
    std::cout << "  SKIPPED (requires symbolic link privileges)\n";
    return;
  }
  EXPECT_FALSE(ec);
  Pipeline follow;
  follow.set_cwd(tmp.wpath());
  follow.add(L"file.exe",
             {L"--no-dereference", L"-L", L"-b", L"--mime-type", L"alias"});
  const auto target = follow.run();
  EXPECT_EQ(target.exit_code, 0);
  EXPECT_EQ_TEXT(target.stdout_text, "application/pdf\n");

  Pipeline link;
  link.set_cwd(tmp.wpath());
  link.add(L"file.exe",
           {L"-L", L"--no-dereference", L"-b", L"--mime-type", L"alias"});
  const auto result = link.run();
  EXPECT_EQ(result.exit_code, 0);
  EXPECT_EQ_TEXT(result.stdout_text, "inode/symlink\n");
}

TEST(file, bounded_compressed_streams) {
  TempDir tmp;
  tmp.write(
      "sample.xz",
      std::string("\xfd\x37\x7a\x58\x5a\x00\x00\x04\xe6\xd6\xb4\x46\x04\xc0\x0a"
                  "\x06\x21\x01\x16\x00\x00\x00\x00\x00\x00\x00\x00\x00\xaa\x30"
                  "\x8e\xa6\x01\x00\x05\x68\x65\x6c\x6c\x6f\x0a\x00\x00\x00\xa5"
                  "\x60\x97\xf1\x94\xf6\xfd\xe0\x00\x01\x26\x06\x3a\x93\x3b\x0a"
                  "\x1f\xb6\xf3\x7d\x01\x00\x00\x00\x00\x04\x59\x5a",
                  72));
  tmp.write(
      "hello.bz2",
      std::string("\x42\x5a\x68\x39\x31\x41\x59\x26\x53\x59\xc1\xc0\x80\xe2\x00"
                  "\x00\x01\x41\x00\x00\x10\x02\x44\xa0\x00\x30\xcd\x00\xc3\x46"
                  "\x29\x97\x17\x72\x45\x38\x50\x90\xc1\xc0\x80\xe2",
                  42));

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"-bZ", L"sample.xz", L"hello.bz2"});
  auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ_TEXT(r.stdout_text, "ASCII text\nASCII text\n");
}

TEST(file, keep_raw_and_byte_limit) {
  TempDir tmp;
  tmp.write("pdf", "%PDF-1.4\n");
  tmp.write("flac", std::string("fLaC") + std::string(60, '\0'));
  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"file.exe", {L"-bkr", L"pdf", L"flac"});
  auto r = p.run();
  EXPECT_EQ_TEXT(
      r.stdout_text,
      "PDF document, version 1.4\n- PDF document, version 1.4, ASCII "
      "text\nFLAC audio bitstream data, mono, length unknown\n- , ASCII "
      "text, with no line terminators\n");
  Pipeline limited;
  limited.set_cwd(tmp.wpath());
  limited.add(L"file.exe", {L"-b", L"-P", L"bytes=3", L"pdf"});
  EXPECT_EQ_TEXT(limited.run().stdout_text,
                 "ASCII text, with no line terminators\n");
}

TEST(file, short_version_names_the_magic_source) {
  Pipeline p;
  p.add(L"file.exe", {L"-v"});
  const auto r = p.run();
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("file-5.45\nmagic file from ") == 0);
}

TEST(file, encoding_limit_and_keep_mime) {
  TempDir tmp;
  tmp.write("text", "hello\n");
  tmp.write("pdf", "%PDF-1.4\n");
  Pipeline limited;
  limited.set_cwd(tmp.wpath());
  limited.add(L"file.exe", {L"-b", L"-P", L"encoding=2", L"text", L"pdf"});
  auto result = limited.run();
  EXPECT_EQ(result.exit_code, 0);
  EXPECT_EQ_TEXT(
      result.stdout_text,
      "ASCII text, with no line terminators\nPDF document, version 1.4\n");
  Pipeline keep;
  keep.set_cwd(tmp.wpath());
  keep.add(L"file.exe", {L"-bki", L"pdf"});
  auto mime = keep.run();
  EXPECT_EQ(mime.exit_code, 0);
  EXPECT_EQ_TEXT(mime.stdout_text,
                 "application/pdf\\012- application/pdf\\012- text/plain; "
                 "charset=us-ascii\n");
}

TEST(file, embedded_magic_and_parameter_limits) {
  TempDir tmp;
  tmp.write("unknown", std::string("\0asm\1\0\0\0", 8));
  Pipeline probe;
  probe.set_cwd(tmp.wpath());
  probe.add(L"file.exe", {L"-b", L"--mime-type", L"-P", L"regex=4096", L"-P",
                          L"elf_notes=32", L"-P", L"indir=20", L"-P",
                          L"name=40", L"unknown"});
  auto r = probe.run();
  EXPECT_EQ(r.exit_code, 0);
  // [upstream libmagic 5.48] Magdir/webassembly 1.5 (2025-06-08)
  // reordered the entry so three continuation lines precede the
  // `!:mime application/wasm` annotation; the MIME type no longer
  // attaches to the top-level match and upstream file 5.48 itself
  // answers application/octet-stream for this input (verified against
  // the official 5.45/5.48 builds: 5.45 says application/wasm, 5.48
  // says application/octet-stream, in both description and MIME
  // modes). The expectation pins the pinned libmagic's behavior;
  // flip it back to application/wasm when upstream libmagic fixes
  // the entry ordering.
  EXPECT_EQ_TEXT(r.stdout_text, "application/octet-stream\n");
}
