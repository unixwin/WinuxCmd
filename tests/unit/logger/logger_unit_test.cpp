#include "framework/winuxtest.h"

TEST(logger, stderr_option_prints_tagged_message) {
  Pipeline p;
  p.add(L"logger.exe", {L"-s", L"-t", L"unit", L"hello", L"world"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.empty());
  EXPECT_CONTAINS(r.stderr_text, "unit: hello world");
}

TEST(logger, accepts_priority_and_empty_stdin) {
  Pipeline p;
  p.add(L"logger.exe", {L"-p", L"user.warning"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
}

// [refs #1127] logger previously concatenated all of stdin into one
// message; GNU logs each input line as its own message (logger.c
// logger_stdin).
TEST(logger, stdin_lines_are_separate_messages) {
  Pipeline p;
  p.add(L"logger.exe", {L"-s", L"-t", L"unit"});
  p.set_stdin("line one\nline two\n");

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "line one");
  EXPECT_CONTAINS(r.stderr_text, "line two");
  EXPECT_TRUE(r.stderr_text.find("line oneline two") == std::string::npos);
}

// [refs #1127] -f logs the file's lines (previously declared but dead).
TEST(logger, file_option_logs_each_line) {
  TempDir tmp;
  tmp.write("messages.txt", "alpha line\nbeta line\n");

  Pipeline p;
  p.add(L"logger.exe",
        {L"-s", L"-t", L"unit", L"-f", (tmp.path / "messages.txt").wstring()});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "alpha line");
  EXPECT_CONTAINS(r.stderr_text, "beta line");
}

// [refs #1127] --prio-prefix strips a leading <NNN> from stdin lines.
// [#1960] -s echoes the whole syslog line (logger.c write_output: the
// "<PRI>timestamp TAG: " header plus the message), so the prefix shows
// up as the line's PRI, never inside the message text.
TEST(logger, prio_prefix_is_stripped) {
  Pipeline p;
  p.add(L"logger.exe", {L"-s", L"-t", L"unit", L"--prio-prefix"});
  p.set_stdin("<14>prefixed hello\nplain line\n");

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "unit: prefixed hello");
  EXPECT_TRUE(r.stderr_text.starts_with("<14>"));
  EXPECT_TRUE(r.stderr_text.find("unit: <14>") == std::string::npos);
  EXPECT_CONTAINS(r.stderr_text, "unit: plain line");
}

// [#1960] logger owns its argv (all_args_are_positionals): util-linux's
// optstring has -h, also inside a cluster (`logger -sh`), and both print
// the usage on stdout with rc 0.
TEST(logger, short_h_prints_usage_even_in_a_cluster) {
  for (const wchar_t* flag : {L"-h", L"-sh"}) {
    Pipeline p;
    p.add(L"logger.exe", {flag});

    auto r = p.run();

    EXPECT_EQ(r.exit_code, 0);
    EXPECT_CONTAINS(r.stdout_text, "Enter messages into the system log.");
    EXPECT_TRUE(r.stderr_text.empty());
  }
}

// [#1960] --octet-count is the util-linux spelling (logger.c:1148); the
// invented --octet-counting is an unrecognized option.
TEST(logger, octet_count_spelling) {
  Pipeline ok;
  ok.add(L"logger.exe",
         {L"--no-act", L"-s", L"-t", L"unit", L"--octet-count", L"msg"});
  auto r_ok = ok.run();
  EXPECT_EQ(r_ok.exit_code, 0);
  EXPECT_CONTAINS(r_ok.stderr_text, "unit: msg");

  Pipeline bad;
  bad.add(L"logger.exe", {L"--octet-counting", L"msg"});
  auto r_bad = bad.run();
  EXPECT_EQ(r_bad.exit_code, 1);
  EXPECT_CONTAINS(r_bad.stderr_text, "unrecognized option '--octet-counting'");
}

// [#1960] --id[=<id>] takes an optional value; -p follows pencode()
// (a bare 13 is not a priority name, a bare 3 is user.err).
TEST(logger, id_value_and_pencode) {
  Pipeline id;
  id.add(L"logger.exe",
         {L"--no-act", L"-s", L"-t", L"unit", L"--id=77", L"hi"});
  auto r_id = id.run();
  EXPECT_EQ(r_id.exit_code, 0);
  EXPECT_CONTAINS(r_id.stderr_text, "unit[77]: hi");

  Pipeline pri;
  pri.add(L"logger.exe",
          {L"--no-act", L"-s", L"-t", L"unit", L"-p", L"3", L"hi"});
  auto r_pri = pri.run();
  EXPECT_EQ(r_pri.exit_code, 0);
  EXPECT_TRUE(r_pri.stderr_text.starts_with("<11>"));

  Pipeline bad;
  bad.add(L"logger.exe", {L"-p", L"13", L"hi"});
  auto r_bad = bad.run();
  EXPECT_EQ(r_bad.exit_code, 1);
  EXPECT_CONTAINS(r_bad.stderr_text, "unknown priority name: 13");
}

// [refs #1127] -S truncates a message to the given size.
TEST(logger, size_truncates_message) {
  Pipeline p;
  p.add(L"logger.exe", {L"-s", L"-t", L"unit", L"-S", L"5", L"abcdefghij"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "unit: abcde");
  EXPECT_TRUE(r.stderr_text.find("abcdef") == std::string::npos);
}

// [refs #1127] -i adds the [pid] bracket to the rendered message.
TEST(logger, id_adds_pid_bracket) {
  Pipeline p;
  p.add(L"logger.exe", {L"-s", L"-t", L"unit", L"-i", L"with", L"pid"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "unit[");
  EXPECT_CONTAINS(r.stderr_text, "]: with pid");
}

// [refs #1127] --no-act still prints with -s but performs no write.
TEST(logger, no_act_prints_without_writing) {
  Pipeline p;
  p.add(L"logger.exe", {L"-s", L"-t", L"unit", L"--no-act", L"dry", L"run"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "unit: dry run");
}

// [refs #1127] An invalid --socket-errors value warns and falls back
// to auto (logger.c:897).
TEST(logger, invalid_socket_errors_value_warns) {
  Pipeline p;
  p.add(L"logger.exe",
        {L"--socket-errors", L"bogus", L"-s", L"-t", L"unit", L"hi"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "invalid argument");
}

// [refs #1127] --journald exists in the oracle only under
// HAVE_LIBSYSTEMD: journald_entry (logger.c:337-338), the longopts
// entry (logger.c:1157-1159) and its dispatch (logger.c:1281-1290)
// are all ifdef-gated, so on a platform without libsystemd the
// option is not part of logger's surface at all.  WinuxCmd declares
// it and refuses it explicitly, the same treatment as -u/--socket.
TEST(logger, journald_is_refused) {
  Pipeline p;
  p.add(L"logger.exe", {L"--journald", L"-s", L"-t", L"unit"});
  p.set_stdin("MESSAGE=hello journal\nPRIORITY=5\nSYSLOG_IDENTIFIER=svc\n\n");

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_CONTAINS(r.stderr_text, "--journald is not supported");
}

// [refs #1127] --msgid/--sd-id/--sd-param are accepted (they shape the
// RFC 5424 wire format for remote destinations).
TEST(logger, structured_data_options_accepted) {
  Pipeline p;
  p.add(L"logger.exe",
        {L"--msgid", L"ID47", L"--sd-id", L"exampleSDID@32473", L"--sd-param",
         L"iut=\"3\"", L"-s", L"-t", L"unit", L"sd", L"test"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_CONTAINS(r.stderr_text, "unit: sd test");
}
