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
#include <windows.h>

#include <string>

#include "framework/paths.h"
#include "framework/winuxtest.h"

namespace {

struct MergedRunResult {
  int exit_code = -1;
  std::string output;
};

MergedRunResult run_with_merged_stdout_stderr(const std::wstring& exe_path,
                                              const std::wstring& args,
                                              const std::wstring& cwd) {
  SECURITY_ATTRIBUTES sa{};
  sa.nLength = sizeof(sa);
  sa.bInheritHandle = TRUE;

  HANDLE read_pipe = nullptr;
  HANDLE write_pipe = nullptr;
  if (!CreatePipe(&read_pipe, &write_pipe, &sa, 0)) {
    return {-1, ""};
  }
  SetHandleInformation(read_pipe, HANDLE_FLAG_INHERIT, 0);

  STARTUPINFOW si{};
  si.cb = sizeof(si);
  si.dwFlags = STARTF_USESTDHANDLES;
  si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
  si.hStdOutput = write_pipe;
  si.hStdError = write_pipe;

  PROCESS_INFORMATION pi{};
  std::wstring cmdline = L"\"" + exe_path + L"\" " + args;
  BOOL ok = CreateProcessW(nullptr, cmdline.data(), nullptr, nullptr, TRUE, 0,
                           nullptr, cwd.c_str(), &si, &pi);
  CloseHandle(write_pipe);

  MergedRunResult res;
  if (!ok) {
    CloseHandle(read_pipe);
    return res;
  }

  char buf[4096];
  DWORD bytes_read = 0;
  while (ReadFile(read_pipe, buf, sizeof(buf), &bytes_read, nullptr) &&
         bytes_read > 0) {
    res.output.append(buf, bytes_read);
  }
  CloseHandle(read_pipe);

  WaitForSingleObject(pi.hProcess, INFINITE);
  DWORD code = 0;
  if (GetExitCodeProcess(pi.hProcess, &code)) {
    res.exit_code = static_cast<int>(code);
  }
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);
  return res;
}

}  // namespace

TEST(ls, merged_stream_emits_diagnostic_before_entries_issue2209) {
  TempDir tmp;
  tmp.write("zz.txt", "");

  const auto ls_exe = ProjectPaths::exe(L"ls.exe");
  auto r = run_with_merged_stdout_stderr(
      ls_exe.wstring(), L"zz.txt missing_xyz zz.txt", tmp.wpath());

  EXPECT_EQ(r.exit_code, 2);
  EXPECT_EQ_TEXT(
      r.output,
      "ls: cannot access 'missing_xyz': No such file or directory\n"
      "zz.txt\n"
      "zz.txt\n");
}
