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
  // [file 5.45] names pad to the widest operand, and the charset comes
  // from the encoding test over the bytes: an all-ASCII PDF is us-ascii.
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
  // and the exit status stays 0; #1984: file 5.45 quotes it `name'.
  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(r.stdout_text,
            "nonexistent.txt: cannot open `nonexistent.txt' (No such file or "
            "directory)\n");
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
  EXPECT_EQ(r.stdout_text, "ascii.txt: us-ascii\nutf8.txt:  utf-8\n");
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
// to the text analysis; an unknown test is a usage error for --exclude
// (#1984: file 5.45 prints only its usage) but is ignored by
// --exclude-quiet.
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
  EXPECT_TRUE(r_bogus.stdout_text.empty());
  EXPECT_TRUE(r_bogus.stderr_text.find("Usage: file [-bcCdEhikLlNnprsSvzZ0]") !=
              std::string::npos);

  Pipeline quiet;
  quiet.set_cwd(tmp.wpath());
  quiet.add(L"file.exe", {L"--exclude-quiet", L"nosuchtest", L"doc.pdf"});
  auto r_quiet = quiet.run();
  EXPECT_EQ(r_quiet.exit_code, 0);
  EXPECT_TRUE(r_quiet.stdout_text.find("PDF document") != std::string::npos);
}

// [refs #1127] --list dumps the built-in table without operands, and
// #1984: --compile writes libmagic's empty compiled database (magic.mgc
// in the cwd, as file 5.45 does for a source without rules).
TEST(file, list_and_compile_modes) {
  Pipeline list;
  list.add(L"file.exe", {L"--list"});
  auto r_list = list.run();
  EXPECT_EQ(r_list.exit_code, 0);
  EXPECT_TRUE(r_list.stdout_text.find("Set 0:\nBinary patterns:\n") !=
              std::string::npos);
  EXPECT_TRUE(r_list.stdout_text.find("PDF document") != std::string::npos);

  TempDir tmp;
  Pipeline compile;
  compile.set_cwd(tmp.wpath());
  compile.add(L"file.exe", {L"--compile"});
  auto r_compile = compile.run();
  EXPECT_EQ(r_compile.exit_code, 0);
  EXPECT_TRUE(r_compile.stderr_text.empty());
  std::error_code ec;
  EXPECT_EQ(std::filesystem::file_size(tmp.path / "magic.mgc", ec), 376u);
}

// #1984: names pad to the widest operand; -N, -F and -0 shape the
// separator exactly like file 5.45.
TEST(file, names_pad_and_separators_issue1984) {
  TempDir tmp;
  tmp.write("t.txt", "hello\n");
  tmp.write("empty.txt", "");

  Pipeline pad;
  pad.set_cwd(tmp.wpath());
  pad.add(L"file.exe", {L"t.txt", L"empty.txt"});
  auto r_pad = pad.run();
  EXPECT_EQ(r_pad.exit_code, 0);
  EXPECT_EQ(r_pad.stdout_text, "t.txt:     ASCII text\nempty.txt: empty\n");

  Pipeline sep;
  sep.set_cwd(tmp.wpath());
  sep.add(L"file.exe", {L"-F", L"|", L"-N", L"t.txt", L"empty.txt"});
  auto r_sep = sep.run();
  EXPECT_EQ(r_sep.exit_code, 0);
  EXPECT_EQ(r_sep.stdout_text, "t.txt| ASCII text\nempty.txt| empty\n");

  Pipeline nul;
  nul.set_cwd(tmp.wpath());
  nul.add(L"file.exe", {L"-0", L"t.txt"});
  auto r_nul = nul.run();
  EXPECT_EQ(r_nul.exit_code, 0);
  EXPECT_EQ(r_nul.stdout_text, std::string("t.txt\0: ASCII text\n", 19));
}

// #1984: "-" reads standard input as /dev/stdin, and -z/-Z look inside a
// gzip member.
TEST(file, stdin_and_uncompress_issue1984) {
  TempDir tmp;
  // printf 'hello\n' | gzip -n
  const char gz[] =
      "\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03\xcb\x48\xcd"
      "\xc9\xc9\xe7\x02\x00\x20\x30\x3a\x36\x06\x00\x00\x00";
  tmp.write_bytes("h.gz", std::vector<char>(gz, gz + sizeof(gz) - 1));

  Pipeline in;
  in.set_cwd(tmp.wpath());
  in.set_stdin("hello\n");
  in.add(L"file.exe", {L"-"});
  auto r_in = in.run();
  EXPECT_EQ(r_in.exit_code, 0);
  EXPECT_EQ(r_in.stdout_text, "/dev/stdin: ASCII text\n");

  Pipeline z;
  z.set_cwd(tmp.wpath());
  z.add(L"file.exe", {L"-z", L"h.gz"});
  auto r_z = z.run();
  EXPECT_EQ(r_z.exit_code, 0);
  EXPECT_EQ(r_z.stdout_text,
            "h.gz: ASCII text (gzip compressed data, from Unix)\n");

  Pipeline big_z;
  big_z.set_cwd(tmp.wpath());
  big_z.add(L"file.exe", {L"-Z", L"h.gz"});
  auto r_big_z = big_z.run();
  EXPECT_EQ(r_big_z.exit_code, 0);
  EXPECT_EQ(r_big_z.stdout_text, "h.gz: ASCII text\n");
}

// #1984: -e takes one exact test name (a comma list is a usage error),
// unknown -P parameters exit 1, and -v prints file's version.
TEST(file, option_contract_issue1984) {
  TempDir tmp;
  tmp.write("t.txt", "hello\n");

  Pipeline comma;
  comma.set_cwd(tmp.wpath());
  comma.add(L"file.exe", {L"-e", L"soft,text", L"t.txt"});
  auto r_comma = comma.run();
  EXPECT_EQ(r_comma.exit_code, 1);
  EXPECT_TRUE(r_comma.stdout_text.empty());
  EXPECT_TRUE(r_comma.stderr_text.find("       file -C [-m <magicfiles>]\n") !=
              std::string::npos);

  Pipeline param;
  param.set_cwd(tmp.wpath());
  param.add(L"file.exe", {L"-P", L"bogus=1", L"t.txt"});
  auto r_param = param.run();
  EXPECT_EQ(r_param.exit_code, 1);
  EXPECT_EQ(r_param.stderr_text, "file: Unknown param bogus=1\n");

  Pipeline version;
  version.add(L"file.exe", {L"-v"});
  auto r_version = version.run();
  EXPECT_EQ(r_version.exit_code, 0);
  EXPECT_EQ(r_version.stdout_text,
            "file-5.45\nmagic file from /etc/magic:/usr/share/misc/magic\n");

  Pipeline pdf;
  pdf.set_cwd(tmp.wpath());
  tmp.write("v.pdf", "%PDF-1.4\n");
  pdf.add(L"file.exe", {L"-b", L"v.pdf"});
  auto r_pdf = pdf.run();
  EXPECT_EQ(r_pdf.stdout_text, "PDF document, version 1.4\n");
}
