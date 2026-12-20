// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#ifndef WINUXCMD_BIN_DIR
#define WINUXCMD_BIN_DIR L"."
#endif

#include "pipeline.h"

#include <windows.h>

#include <stdexcept>
#include <thread>
#include <vector>

#include "framework/framework_pch.h"
#include "process_win32.h"

/**
 * @brief Default binary directory when not specified at compile time
 */

// ---------------- Pipeline API Implementation ----------------

/**
 * @brief Add a command to the pipeline sequence
 *
 * Appends a new command with its executable and arguments to
 * the pipeline. Commands are executed in the order they are added.
 *
 * @param exe Path to the executable
 * @param args Vector of command arguments
 */
void Pipeline::add(const std::wstring &exe,
                   const std::vector<std::wstring> &args) {
  cmds_.push_back({exe, args});
}

/**
 * @brief Set stdin input data for the pipeline
 *
 * Moves the provided string data to be used as stdin input
 * for the first command in the pipeline.
 *
 * @param data String containing stdin data
 */
void Pipeline::set_stdin(std::string data) { stdin_data_ = std::move(data); }

/**
 * @brief Enable leftover-stdin probing for the next run
 *
 * See the declaration in pipeline.h for the contract.
 */
void Pipeline::probe_stdin_leftover(bool enable) {
  probe_stdin_leftover_ = enable;
}

/**
 * @brief Set working directory for pipeline execution
 *
 * Configures the working directory where all commands
 * in the pipeline will be executed.
 *
 * @param dir Working directory path
 */
void Pipeline::set_cwd(const std::wstring &dir) { cwd_ = dir; }

/**
 * @brief Set environment variable for pipeline commands
 *
 * Adds or updates an environment variable that will be
 * available to all commands in the pipeline.
 *
 * @param k Environment variable name
 * @param v Environment variable value
 */
void Pipeline::set_env(const std::wstring &k, const std::wstring &v) {
  env_[k] = v;
}

/**
 * @brief Set executable search directory
 *
 * Specifies the directory where relative executable paths
 * should be resolved from during pipeline execution.
 *
 * @param dir Executable directory path
 */
void Pipeline::set_exe_dir(const std::wstring &dir) { exe_dir_ = dir; }

// ---------------- Windows command line quoting ----------------

static std::wstring quote_arg(const std::wstring &arg) {
  if (arg.empty()) return L"\"\"";

  bool need_quote = arg.find_first_of(L" \t\"") != std::wstring::npos;

  if (!need_quote) return arg;

  std::wstring out = L"\"";
  size_t backslashes = 0;

  for (wchar_t c : arg) {
    if (c == L'\\') {
      backslashes++;
    } else if (c == L'"') {
      out.append(backslashes * 2 + 1, L'\\');
      out.push_back(L'"');
      backslashes = 0;
    } else {
      out.append(backslashes, L'\\');
      backslashes = 0;
      out.push_back(c);
    }
  }

  out.append(backslashes * 2, L'\\');
  out.push_back(L'"');
  return out;
}

static std::wstring build_cmd(const std::wstring &exe,
                              const std::vector<std::wstring> &args) {
  std::wstring cmd = quote_arg(exe);
  for (auto &a : args) {
    cmd += L" ";
    cmd += quote_arg(a);
  }
  return cmd;
}

// ---------------- User PATH serialization (#2013) ----------------

UserPathLock::UserPathLock() {
  HANDLE handle = CreateMutexW(nullptr, FALSE, L"WinuxCmdTestUserPath");
  if (handle != nullptr) {
    // Same-thread re-acquire is counted, so a test holding the lock
    // through its fixture can still run a PATH-writing pipeline; a
    // killed holder leaves the mutex abandoned, which still grants
    // ownership here (WAIT_ABANDONED_0).
    WaitForSingleObject(handle, INFINITE);
  }
  handle_ = handle;
}

UserPathLock::~UserPathLock() {
  HANDLE handle = static_cast<HANDLE>(handle_);
  if (handle != nullptr) {
    ReleaseMutex(handle);
    CloseHandle(handle);
  }
}

// ---------------- User PATH write opt-in (#2187) ----------------

static int g_user_path_write_scopes = 0;

UserPathWriteScope::UserPathWriteScope() { ++g_user_path_write_scopes; }

UserPathWriteScope::~UserPathWriteScope() { --g_user_path_write_scopes; }

// Does this command invoke a wpm verb that can write the user PATH
// through the #2013 ensure? install/expose/restore (also reached via
// install --from), and links rebuild only with the --path opt-in.
// --dry-run plans instead of writing and --no-path declines, so neither
// writes; every other verb leaves PATH alone.
static bool command_writes_user_path(const PipelineCommand &cmd) {
  if (cmd.args.size() < 2 || cmd.args[0] != L"wpm") return false;
  bool dry_run = false;
  bool no_path = false;
  bool path = false;
  for (size_t i = 2; i < cmd.args.size(); ++i) {
    if (cmd.args[i] == L"--dry-run") dry_run = true;
    if (cmd.args[i] == L"--no-path") no_path = true;
    if (cmd.args[i] == L"--path") path = true;
  }
  if (dry_run || no_path) return false;
  const std::wstring &verb = cmd.args[1];
  if (verb == L"install" || verb == L"expose" || verb == L"restore")
    return true;
  return verb == L"links" && cmd.args.size() >= 3 &&
         cmd.args[2] == L"rebuild" && path;
}

static bool pipeline_writes_user_path(
    const std::vector<PipelineCommand> &cmds) {
  for (const auto &cmd : cmds) {
    if (command_writes_user_path(cmd)) return true;
  }
  return false;
}

// ---------------- Pipeline Execution Implementation ----------------

/**
 * @brief Execute the complete pipeline and return results
 *
 * Orchestrates the execution of all commands in the pipeline by:
 * 1. Creating necessary pipes for inter-process communication
 * 2. Setting up stdin/stdout/stderr redirection
 * 3. Spawning child processes with proper handles
 * 4. Managing data flow between pipeline stages
 * 5. Collecting output and exit codes
 *
 * @return CommandResult Results including exit code and captured output
 * @throws std::runtime_error on setup or execution failures
 */
CommandResult Pipeline::run() {
  // Validate pipeline has commands
  if (cmds_.empty()) throw std::runtime_error("Pipeline: no commands");

  // #2187: a test's --root is a TempDir, so the entry the ensure would
  // persist (<TempDir>\bin) is dead as soon as the test ends. Outside a
  // UserPathWriteScope (held only by the restoring UserPathFixture),
  // decline the write; the child's own behaviour is otherwise unchanged.
  // Idempotent: a re-run sees --no-path and no longer matches.
  if (g_user_path_write_scopes == 0) {
    for (auto &cmd : cmds_) {
      if (command_writes_user_path(cmd)) cmd.args.emplace_back(L"--no-path");
    }
  }

  // Serialize PATH-writing wpm invocations against the wpm_user_path
  // pins (whose fixtures hold the same mutex for the whole test body)
  // and against each other: the user PATH is one machine-global value
  // shared by every CTest worker process. Held only for this run();
  // a pin's fixture-held lock re-acquires cleanly on this thread.
  std::optional<UserPathLock> user_path_lock;
  if (pipeline_writes_user_path(cmds_)) user_path_lock.emplace();

  // Set default executable directory if not specified
  if (!exe_dir_) {
    exe_dir_ = WINUXCMD_BIN_DIR;
  }

  // Security attributes for inheritable handles
  SECURITY_ATTRIBUTES sa{sizeof(sa), nullptr, TRUE};

  // ----- Setup stdin pipe (if data provided) -----
  HANDLE stdin_r = nullptr;  // Read end for child processes
  HANDLE stdin_w = nullptr;  // Write end for parent process

  if (stdin_data_) {
    // Create pipe for stdin data
    if (!CreatePipe(&stdin_r, &stdin_w, &sa, 0))
      throw std::runtime_error("CreatePipe(stdin) failed");

    // Parent controls inheritance per child process.
    SetHandleInformation(stdin_r, HANDLE_FLAG_INHERIT, 0);
    SetHandleInformation(stdin_w, HANDLE_FLAG_INHERIT, 0);
  }

  const size_t n = cmds_.size();

  std::vector<HANDLE> read_pipes(n > 1 ? n - 1 : 0);
  std::vector<HANDLE> write_pipes(n > 1 ? n - 1 : 0);
  std::vector<PROCESS_INFORMATION> procs(n);

  for (auto &p : procs) ZeroMemory(&p, sizeof(p));

  // ----- middle pipes -----
  for (size_t i = 0; i + 1 < n; ++i) {
    if (!CreatePipe(&read_pipes[i], &write_pipes[i], &sa, 0))
      throw std::runtime_error("CreatePipe(mid) failed");

    SetHandleInformation(read_pipes[i], HANDLE_FLAG_INHERIT, 0);
    SetHandleInformation(write_pipes[i], HANDLE_FLAG_INHERIT, 0);
  }

  // ----- final stdout / stderr -----
  HANDLE final_out_r, final_out_w;
  HANDLE final_err_r, final_err_w;

  if (!CreatePipe(&final_out_r, &final_out_w, &sa, 0))
    throw std::runtime_error("CreatePipe(stdout) failed");

  if (!CreatePipe(&final_err_r, &final_err_w, &sa, 0))
    throw std::runtime_error("CreatePipe(stderr) failed");

  SetHandleInformation(final_out_r, HANDLE_FLAG_INHERIT, 0);
  SetHandleInformation(final_out_w, HANDLE_FLAG_INHERIT, 0);
  SetHandleInformation(final_err_r, HANDLE_FLAG_INHERIT, 0);
  SetHandleInformation(final_err_w, HANDLE_FLAG_INHERIT, 0);

  // ----- spawn processes -----
  for (size_t i = 0; i < n; ++i) {
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;

    // stdin
    if (i == 0) {
      si.hStdInput = stdin_r ? stdin_r : GetStdHandle(STD_INPUT_HANDLE);
    } else {
      si.hStdInput = read_pipes[i - 1];
    }

    // stdout
    if (i + 1 < n) {
      si.hStdOutput = write_pipes[i];
    } else {
      si.hStdOutput = final_out_w;
    }

    // stderr: all go to same pipe
    si.hStdError = final_err_w;
    std::wstring exe = cmds_[i].exe;
    std::vector<std::wstring> args = cmds_[i].args;

    if (exe_dir_ && exe.find(L'\\') == std::wstring::npos &&
        exe.find(L'/') == std::wstring::npos) {
      std::wstring candidate = *exe_dir_ + L"\\" + exe;
      // #1438: the default edition materializes no entry for the six
      // host-semantics names (kill test [ true false time); the applet
      // stays reachable through the multicall verb. A missing entry is
      // routed as `winuxcmd.exe <verb>` instead of failing CreateProcessW,
      // so the unit suite runs against the shipped default tree.
      if (exe.ends_with(L".exe") &&
          GetFileAttributesW(candidate.c_str()) == INVALID_FILE_ATTRIBUTES) {
        const std::wstring multicall = *exe_dir_ + L"\\winuxcmd.exe";
        if (GetFileAttributesW(multicall.c_str()) != INVALID_FILE_ATTRIBUTES) {
          args.insert(args.begin(), exe.substr(0, exe.size() - 4));
          candidate = multicall;
        }
      }
      exe = candidate;
    }
    auto cmdline = build_cmd(exe, args);
    const wchar_t *cwd = cwd_ ? cwd_->c_str() : nullptr;
    auto build_env_block = [this]() -> std::vector<wchar_t> {
      struct ci_less {
        bool operator()(const std::wstring &a, const std::wstring &b) const {
          return _wcsicmp(a.c_str(), b.c_str()) < 0;
        }
      };

      // Start from current environment to ensure required variables stay
      // present.
      std::map<std::wstring, std::wstring, ci_less> vars;
      if (LPWCH raw = GetEnvironmentStringsW()) {
        const wchar_t *p = raw;
        while (*p != L'\0') {
          std::wstring entry = p;
          p += entry.size() + 1;
          if (entry.empty() || entry[0] == L'=') continue;
          auto pos = entry.find(L'=');
          if (pos == std::wstring::npos) continue;
          vars[entry.substr(0, pos)] = entry.substr(pos + 1);
        }
        FreeEnvironmentStringsW(raw);
      }

      // Apply overrides from test pipeline.
      vars[L"WINUX_SHELL_GLOB"] = L"native";
      for (auto &[k, v] : this->env_) {
        vars[k] = v;
      }

      std::vector<wchar_t> block;
      for (auto &[k, v] : vars) {
        std::wstring entry = k + L"=" + v;
        block.insert(block.end(), entry.begin(), entry.end());
        block.push_back(L'\0');
      }
      // Double-NUL terminate the block.
      block.push_back(L'\0');
      return block;
    };
    std::vector<wchar_t> env_block;
    LPVOID env_ptr = nullptr;
    DWORD creation_flags = 0;

    env_block = build_env_block();
    env_ptr = env_block.data();
    creation_flags |= CREATE_UNICODE_ENVIRONMENT;

    auto set_child_inherit = [](HANDLE h, bool inherit) {
      if (h && h != INVALID_HANDLE_VALUE) {
        SetHandleInformation(h, HANDLE_FLAG_INHERIT,
                             inherit ? HANDLE_FLAG_INHERIT : 0);
      }
    };

    HANDLE std_input = GetStdHandle(STD_INPUT_HANDLE);
    if (si.hStdInput != std_input) set_child_inherit(si.hStdInput, true);
    set_child_inherit(si.hStdOutput, true);
    set_child_inherit(si.hStdError, true);

    BOOL created =
        CreateProcessW(nullptr, cmdline.data(), nullptr, nullptr, TRUE,
                       creation_flags, env_ptr, cwd, &si, &procs[i]);

    if (si.hStdInput != std_input) set_child_inherit(si.hStdInput, false);
    set_child_inherit(si.hStdOutput, false);
    set_child_inherit(si.hStdError, false);

    if (!created) {
      DWORD err = GetLastError();
      throw std::runtime_error("CreateProcessW failed: " + std::to_string(err));
    }

    if (i > 0) CloseHandle(read_pipes[i - 1]);

    if (i + 1 < n) CloseHandle(write_pipes[i]);
  }

  // parent no longer needs these
  CloseHandle(final_out_w);
  CloseHandle(final_err_w);

  // ----- write stdin on a thread -----
  // A synchronous WriteFile here blocks when the first child never reads
  // stdin, which used to prevent the output-reader threads below from
  // starting and deadlocked the run until the ctest timeout fired (#1260).
  std::thread t_in;
  if (stdin_w) {
    HANDLE w = stdin_w;
    const std::string *data = &*stdin_data_;
    bool close_after = !probe_stdin_leftover_;
    t_in = std::thread([w, data, close_after] {
      DWORD written = 0;
      WriteFile(w, data->data(), (DWORD)data->size(), &written, nullptr);
      if (close_after) CloseHandle(w);  // EOF
    });
  }

  if (stdin_r && !probe_stdin_leftover_) CloseHandle(stdin_r);

  // ----- read stdout / stderr concurrently -----
  auto read_all = [](HANDLE h) {
    std::string out;
    char buf[4096];
    DWORD r;
    while (ReadFile(h, buf, sizeof(buf), &r, nullptr) && r > 0)
      out.append(buf, buf + r);
    return out;
  };

  std::string out, err;
  std::thread t_out([&] { out = read_all(final_out_r); });
  std::thread t_err([&] { err = read_all(final_err_r); });

  // ----- Wait for processes to complete -----
  // Match shell-like pipeline behavior for infinite producers such as yes.
  WaitForSingleObject(procs.back().hProcess, INFINITE);
  for (size_t i = 0; i + 1 < procs.size(); ++i) {
    DWORD wait = WaitForSingleObject(procs[i].hProcess, 1000);
    if (wait == WAIT_TIMEOUT) {
      TerminateProcess(procs[i].hProcess, 1);
      WaitForSingleObject(procs[i].hProcess, INFINITE);
    }
  }

  // Get exit code from the last process in pipeline
  DWORD exit_code = 0;
  GetExitCodeProcess(procs.back().hProcess, &exit_code);

  // Wait for output reading and stdin writer threads to complete; the
  // child's exit breaks its pipe ends so all of them are guaranteed
  // to finish.
  t_out.join();
  t_err.join();
  if (t_in.joinable()) t_in.join();

  // ----- collect unconsumed stdin (probe mode) -----
  std::string stdin_leftover;
  if (probe_stdin_leftover_ && stdin_r != nullptr) {
    DWORD available = 0;
    if (PeekNamedPipe(stdin_r, nullptr, 0, nullptr, &available, nullptr) &&
        available > 0) {
      stdin_leftover.resize(available);
      DWORD got = 0;
      if (ReadFile(stdin_r, stdin_leftover.data(), available, &got, nullptr)) {
        stdin_leftover.resize(got);
      } else {
        stdin_leftover.clear();
      }
    }
    CloseHandle(stdin_w);
    CloseHandle(stdin_r);
  }

  // ----- Cleanup process handles -----
  for (auto &p : procs) {
    CloseHandle(p.hProcess);
    CloseHandle(p.hThread);
  }

  // Close final output pipe handles
  CloseHandle(final_out_r);
  CloseHandle(final_err_r);

  // Return results with exit code and captured output
  CommandResult result{(int)exit_code, out, err};
  result.stdin_leftover = std::move(stdin_leftover);
  return result;
}
