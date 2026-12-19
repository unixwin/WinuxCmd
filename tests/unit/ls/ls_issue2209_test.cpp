// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
//
// Issue #2209: when stdout and stderr are merged (2>&1), GNU coreutils 9.4
// `ls` writes operand diagnostics before listing entries because stderr is
// unbuffered while stdout is buffered:
//
//   ls zz.txt missing_xyz zz.txt 2>&1
//   -> ls: cannot access 'missing_xyz': No such file or directory
//      zz.txt
//      zz.txt
//   rc=2
//
// Previously rust2_bridge::drain_result() always drained stdout before stderr,
// reversing that order on merged streams.
#include <string>

#include "framework/paths.h"
#include "framework/winuxtest.h"

TEST(ls, merged_stream_emits_diagnostic_before_entries_issue2209) {
  TempDir tmp;
  tmp.write("zz.txt", "");

  const auto ls_exe = ProjectPaths::exe(L"ls.exe");
  const std::wstring inner =
      L"\"" + ls_exe.wstring() + L"\" zz.txt missing_xyz zz.txt 2>&1";

  Pipeline p;
  p.set_cwd(tmp.wpath());
  p.add(L"cmd.exe", {L"/d", L"/s", L"/c", L"\"" + inner + L"\""});

  auto r = p.run();
  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(
      r.stdout_text,
      "ls: cannot access 'missing_xyz': No such file or directory\n"
      "zz.txt\n"
      "zz.txt\n");
  EXPECT_EQ_TEXT(r.stderr_text, "");
}
