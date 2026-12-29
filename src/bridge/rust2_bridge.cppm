// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
/// @Description: In-process bridge from the C++ dispatcher to the rust2
///   command library (WinuxCmd 2.0 mechanical replacement, #1488).
///
/// A replaced command keeps its REGISTER_COMMAND registration (metadata for
/// help/man/completion, and the dispatcher's shared --help/--version
/// interception), but its handler body is a single call to
/// winux::rust2::run_command(). This unit is the only C++ that talks to the
/// Rust ABI (src/shared/rust2_abi.h): it turns the dispatcher's operands,
/// the process environment and the cwd into explicit UTF-8 C strings, runs
/// the command, and drains the returned stdout/stderr bytes through the
/// console layer (safePrint / safeErrorPrint) so redirected and captured
/// output keeps going through the same exit as every C++ applet.
///
/// ABI surface: v1 whole-buffer stdin (winuxcmd_run) and, since the
/// #1556 adoption, the additive v2 streaming stdin (winuxcmd_run_stream,
/// host pull callback) 闂?run_command_with_stdin_streaming reads fd 0 in
/// chunks through the same file_io read path as the v1 slurp. First
/// wired commands (#1488 stream adoption): the digest family b2sum /
/// sha224sum / sha384sum and tac; the stream-ABI driver remains the
/// bridge-level regression net for the entry itself.
///
/// Compiled only when CMake option WINUXCMD_ENABLE_RUST2 is ON (the source
/// is filtered out otherwise, together with the replaced commands).
module;

#define WIN32_LEAN_AND_MEAN
// Same pre-include order as utils:console (#1412): <cstddef> must be seen
// before pch.h's windows.h chain so c++config.h's std declarations get C++
// linkage.
#include <cstddef>
// _fileno and friends: keep <stdio.h> in its own block so clang-format does
// not sort it ahead of <cstddef>.
#include <stdio.h>
#undef NOMINMAX

#include "pch/pch.h"
#include "shared/rust2_abi.h"

export module rust2_bridge;

import std;
import utils;

namespace {

// Process environment as owned "name=value" UTF-8 strings. Entries whose
// name starts with '=' are the cmd.exe per-drive cwd pseudo-variables
// ("=C:=C:\\work"); they are not environment variables in the POSIX sense
// (GNU never sees them), so they are not forwarded.
auto snapshot_environment() -> std::vector<std::string> {
  std::vector<std::string> out;
  wchar_t* block = GetEnvironmentStringsW();
  if (block == nullptr) return out;
  for (const wchar_t* p = block; *p != L'\0';) {
    const std::wstring_view entry(p);
    if (entry.front() != L'=') {
      out.push_back(wstring_to_utf8(entry));
    }
    p += entry.size() + 1;
  }
  FreeEnvironmentStringsW(block);
  return out;
}

auto current_directory_utf8() -> std::string {
  const DWORD needed = GetCurrentDirectoryW(0, nullptr);
  if (needed == 0) return {};
  std::wstring buf(needed, L'\0');
  const DWORD written = GetCurrentDirectoryW(needed, buf.data());
  if (written == 0 || written >= needed) return {};
  buf.resize(written);
  return wstring_to_utf8(buf);
}

// Status the ABI uses for "the boundary could not run the command"
// (winux_core::ABI_FAILURE_STATUS).
constexpr int kAbiFailureStatus = 125;

// rust2 commands whose library implementation reads fd 0 (winux_core::Io's
// stdin) in EVERY invocation shape. For exactly these names run_command
// forwards stdin through the v1 whole-buffer ABI (winuxcmd_run's
// stdin_buf), slurped with file_io::read_all_stdin. Every other rust2
// command keeps the pass-nothing contract 闂?their fd 0 stays untouched, so
// later consumers in the same pipeline stage keep unread bytes and spawned
// children (timeout's wrapped command) inherit the live handle. The set is
// declared here, not probed, because the v1 entry cannot ask the library;
// the streaming v2 ABI (winuxcmd_run_stream) is the long-term replacement
// (rust2/REPLACEMENT-RECIPE.md 闂?). Wave3b (#1488): numfmt reads stdin
// only in its no-operand form; the slurp happens before that is known,
// which is the accepted whole-buffer cost.
//
// #1488 strings lane: binutils strings reads stdin exactly when it has no
// file operand (a "-" operand does NOT read stdin; probed), so that
// condition lives in strings.cpp; the name is listed here only so the
// bridge may hand the command its fd 0 bytes when it does ask for them.
// S2: empty on purpose. Each stdin reader now picks its own entry in its
// shim (streaming = pulled only when the command reads). Delete this seam
// and rust2_reads_stdin once the comment block above is re-encoded.
constexpr std::array<std::string_view, 0> kRust2StdinCommands{};

auto rust2_reads_stdin(const char* name) -> bool {
  const std::string_view view(name);
  return std::find(kRust2StdinCommands.begin(), kRust2StdinCommands.end(),
                   view) != kRust2StdinCommands.end();
}

// Standard input as one ABI v1 whole buffer, slurped through the ONE
// Windows stdin read path (file_io::read_all_stdin: console VEOF (^Z/^D)
// observation, binary mode, broken-pipe EOF). A closed or otherwise
// unreadable stdin yields an empty buffer: ABI v1 has no stdin error
// channel, so the GNU read-error diagnostics for a closed stdin (#973
// family) stay a streaming-v2 item.
auto slurp_stdin_binary() -> std::string {
  if (auto content = file_io::read_all_stdin()) {
    return std::move(*content);
  }
  return {};
}

// Shared ABI-call setup: owned copies of everything the explicit-handle
// ABI needs (#1488 "ABI 闂傚倸鍊搁崐鎼佸磹閹间礁纾归柟闂寸绾惧綊鏌熼梻瀵稿妽闁稿顑夐弻娑㈠即閵娿儳浠╅梺鎼炲妼閸婂鎯€椤忓牜鏁囬柣鎰綑濞呪剝绻涚€涙鐭婃繝鈧柆宥呯疅闁告稑锕ラ崕鐔兼煥濠靛棗鈧憡绂嶆ィ鍐┾拻闁割偆鍠撻埣銈夋煕鐎ｃ劌鐏查柡宀€鍠栭、娆戞喆閸曨剛褰嬮梻浣告贡閸樠呯礊婵犲洢鈧線寮撮姀鈥充簻闂佸憡绺块崕鎵姳閻戣姤鈷掑ù锝囩摂閸ゆ瑩鎮楀☉鎺撴珚妞ゃ垺鐟╁浠嬵敇閻愮數宕堕梻浣告惈缁嬩線宕戦崨顓犳殾闁哄被鍎查悡娆撴⒑椤撱劎鐣遍柣蹇旂☉闇夋繝濠傚暟缁夋椽鏌″畝瀣М妤犵偛娲、妤佹媴閻熸澘澹嶉梻?缂傚倸鍊搁崐鎼佸磹閹间礁纾归柟闂寸绾惧綊鏌熼梻瀵割槮缁炬儳婀遍幉鎼佹偋閸繄鐟ㄧ紓浣哄С閸楁娊寮婚悢鍏尖拻閻庨潧澹婂Σ顕€姊哄Ч鍥р偓銈夊闯閿濆钃熸繛鎴炵矤濡茬厧顪冮妶鍐ㄥ婵☆偅绻傞锝夊蓟閵夘喗鏅㈤梺鍛婃处閸撴瑩鍩€椤掆偓閻栧ジ寮婚敐澶婄疀妞ゆ牗绋撻妴鎰箾鐎涙鐭婄紓宥咃躬瀵鏁愭径瀣簻闂佸憡绺块崕鎶芥偩閻㈠憡鈷掗柛銉戝本鈻堥梺鍝勮閸婃洟婀侀柣搴秵閸嬪懘鎮甸弮鍫熺厱闁绘柧璀﹂悞楣冩懚閺嶎厽鐓熸慨妞诲亾婵炰匠鍕浄婵犲﹤瀚换鍡樸亜閹板墎鎮奸柟鍐叉川閳ь剚顔栭崰妤呮偂閳ュ磭鏆﹀┑鍌滎焾閸楁娊鏌ｉ幇顓у晱婵¤尙澧楁穱濠囨倷椤忓嫧鍋撻弴鐘冲床闁归偊鍠掗崑鎾愁潩椤掍礁娈楅梺杞扮閸熸潙鐣烽幒鎴旀婵﹩鍓欑粻?) 闂?argv as
// NUL-terminated UTF-8 copies (string_view is not terminated), the env
// snapshot as a NULL-terminated `name=value` array, and the cwd. Lives for
// the duration of one bridge call; both ABI entries share it.
struct HostCall {
  std::vector<std::string> arg_storage;
  std::vector<const char*> argv;
  std::vector<std::string> env_storage;
  std::vector<const char*> envp;
  std::string cwd;

  explicit HostCall(std::span<std::string_view> args) {
    arg_storage.assign(args.begin(), args.end());
    argv.reserve(arg_storage.size());
    for (const auto& a : arg_storage) argv.push_back(a.c_str());

    env_storage = snapshot_environment();
    envp.reserve(env_storage.size() + 1);
    for (const auto& kv : env_storage) envp.push_back(kv.c_str());
    envp.push_back(nullptr);

    cwd = current_directory_utf8();
  }
};

// The bridge refuses to run on an ABI surface mismatch (the header and
// lib.rs bump together; see WINUXCMD_RUST2_ABI_VERSION).
auto abi_version_ok(const char* name) -> bool {
  if (winuxcmd_abi_version() != WINUXCMD_RUST2_ABI_VERSION) {
    safeErrorPrintLn(std::string(name) +
                     ": rust2 command library ABI version mismatch");
    return false;
  }
  return true;
}

// Write-error status for the closed-fd shape, per command. GNU grep
// treats every write failure as EXIT_TROUBLE (2): the 1.x body surfaced
// it as report_stdout_write_error("grep", 2) (#1368), and grep.c's
// prwrite-failure path dies with EXIT_TROUBLE 闂?so the grep family keeps
// 2 where the generic drain used 1. Both ABIs buffer stdout, so the
// failure can only be observed here, at the host drain, per command name.
constexpr int kSigpipeStatus = 128 + 13;

auto write_error_status(const char* name) -> int {
  const std::string_view view(name);
  if (view == "grep" || view == "egrep" || view == "fgrep") return 2;
  // GNU tty documents exit 3 for a write error (tty.c:20, and main sets
  // initialize_exit_failure(TTY_WRITE_ERROR) at tty.c:92).
  if (view == "tty") return 3;
  // [GNU] ls.c registers close_stdout (ls.c:1661): a failed stdout write is
  // diagnosed and escalates to LS_FAILURE = 2 (#1368, pinned by
  // ls.issue1368_closed_stdout_reports_write_error_and_exits_2). The 1.x ls
  // body surfaced it as report_stdout_write_error("ls", 2); the buffered
  // rust2 drain must keep that status per command.
  if (view == "ls") return 2;
  return 1;
}

// [GNU] Issue #2209: coreutils 9.4 `ls` (and `dir` / `vdir`) writes operand
// diagnostics to unbuffered stderr while buffering stdout, so on a merged
// stream (`2>&1`) diagnostics appear before listed entries:
//   ls zz.txt missing_xyz zz.txt 2>&1
//   -> ls: cannot access 'missing_xyz': No such file or directory
//      zz.txt
//      zz.txt
auto drains_stderr_before_stdout(const char* name) -> bool {
  const std::string_view view(name);
  return view == "ls" || view == "dir" || view == "vdir";
}

// Shared drain for both ABI entries: the closed-stdout contract, the raw
// writers, and the buffer release. `status` is whatever the ABI entry
// returned (v2 may hand back the 124 host-stopped-feeding status here).
auto drain_result(const char* name, int status, winuxcmd_cbuf& out,
                  winuxcmd_cbuf& err) noexcept -> int {
  // [GNU] close_stdout contract for the closed-fd shape (issue #1368,
  // probed coreutils 9.4): a command that PRODUCED stdout bytes against a
  // closed fd 1 reports "<name>: write error: Bad file descriptor" and
  // fails (rc 1; the grep family keeps GNU's EXIT_TROUBLE 2); a command
  // that wrote nothing stays silent with its own status (`true >&-`
  // rc 0). Both ABIs buffer stdout, so the write failure surfaces here
  // at the drain instead of inside the library 闂?the same place GNU's
  // global close_stdout hook reports it. Broken-pipe write failures stay
  // with a future streaming write callback (README "Output side").
  if (out.ptr != nullptr && out.len > 0 && _fileno(stdout) < 0) {
    safeErrorPrintLn(std::string(name) + ": write error: Bad file descriptor");
    winuxcmd_free_buf(&out);
    winuxcmd_free_buf(&err);
    return write_error_status(name);
  }

  // stdout before stderr: the Rust side buffered both, so their relative
  // interleaving is not observable anyway; GNU's order for the commands
  // wired so far (no interleaved writes) is preserved either way.
  //
  // Both streams drain through the RAW writers (safePrintRaw /
  // safeErrorPrintRaw): Rust output is already final GNU-compatible text,
  // and the legacy catalog lookup in the translating writers would key on
  // the whole payload 闂?command data (a basename result, an env value)
  // must reach the handle byte-for-byte (#1488; see console.cppm).
  const bool stderr_first = drains_stderr_before_stdout(name);
  if (stderr_first && err.ptr != nullptr && err.len > 0) {
    safeErrorPrintRaw(
        std::string_view(reinterpret_cast<const char*>(err.ptr), err.len));
  }
  if (out.ptr != nullptr && out.len > 0) {
    safePrintRaw(
        std::string_view(reinterpret_cast<const char*>(out.ptr), out.len));
  }
  // tty owns a specific write-error contract: GNU's close_stdout reports
  // "tty: write error: <errno>" and exits 3 for both EPIPE (SIGPIPE is
  // ignored by the probe harness, tty.c:92 initialize_exit_failure) and
  // EBADF. The buffered ABI can only observe it here at the drain:
  // a closed read end of the stdout pipe sets the broken-pipe flag, a
  // handle that vanished after startup sets the write-error code.
  if (out.ptr != nullptr && out.len > 0) {
    if (std::string_view(name) == "tty" && is_stdout_pipe_closed()) {
      safeErrorPrintLn("tty: write error: Broken pipe");
      winuxcmd_free_buf(&out);
      winuxcmd_free_buf(&err);
      return write_error_status(name);
    }
    if (is_stdout_write_failed()) {
      safeErrorPrintLn(std::string(name) + ": write error: " +
                       std::string(stdout_write_error_text()));
      winuxcmd_free_buf(&out);
      winuxcmd_free_buf(&err);
      return write_error_status(name);
    }
    // [GNU] Default SIGPIPE death status (128 + 13 = 141) when the reader
    // closes the stdout pipe early (#2263). Keep tty's exit-3 contract above
    // and let tee/xargs keep their own pipe-handling rules.
    if (is_stdout_pipe_closed() && std::string_view(name) != "tee" &&
        std::string_view(name) != "xargs") {
      if (status == 0) {
        status = kSigpipeStatus;
      }
    }
  }
  if (!stderr_first && err.ptr != nullptr && err.len > 0) {
    safeErrorPrintRaw(
        std::string_view(reinterpret_cast<const char*>(err.ptr), err.len));
  }
  winuxcmd_free_buf(&out);
  winuxcmd_free_buf(&err);
  return status;
}

// ---- ABI v4 host facts (#2127) ----
//
// The v1/v2 entries carried no stream facts, so every command saw the
// default host (no terminal anywhere) and tty-gated behavior (the
// pager, --color=auto, nohup's redirect, test -t, tty itself) silently
// degraded in the shipped binary. The v4 entry takes one snapshot of
// the process's real std handles per run — the same handles the bridge
// reads and drains — computed here, once, for every command.

struct HostFactsState {
  winuxcmd_host_v4 facts{};
  std::wstring stdin_path;
};

auto handle_is_console(HANDLE h) -> bool {
  if (h == nullptr || h == INVALID_HANDLE_VALUE) return false;
  DWORD mode = 0;
  return GetConsoleMode(h, &mode) != 0;
}

auto compute_host_facts() -> HostFactsState {
  HostFactsState state;
  state.facts.size = sizeof(winuxcmd_host_v4);
  const HANDLE hin = GetStdHandle(STD_INPUT_HANDLE);
  const HANDLE hout = GetStdHandle(STD_OUTPUT_HANDLE);
  const HANDLE herr = GetStdHandle(STD_ERROR_HANDLE);
  unsigned tty = 0;
  if (handle_is_console(hin)) tty |= 1u;
  if (handle_is_console(hout)) tty |= 2u;
  if (handle_is_console(herr)) tty |= 4u;
  state.facts.stdio_tty = tty;
  for (const HANDLE h : {hout, herr}) {
    if (!handle_is_console(h)) continue;
    CONSOLE_SCREEN_BUFFER_INFO info{};
    if (GetConsoleScreenBufferInfo(h, &info)) {
      state.facts.console_width =
          static_cast<unsigned>(info.srWindow.Right - info.srWindow.Left + 1);
      state.facts.console_height =
          static_cast<unsigned>(info.srWindow.Bottom - info.srWindow.Top + 1);
    }
    break;
  }
  switch (GetFileType(hin)) {
    case FILE_TYPE_DISK: {
      // The ABI promises DISK input starts at offset 0 (rust2_abi.h),
      // and the reader never rewinds: an inherited handle can already
      // be positioned elsewhere, so verify before classifying. A
      // nonzero or unverifiable position degrades to PIPE.
      LARGE_INTEGER zero{};
      LARGE_INTEGER pos{};
      if (!SetFilePointerEx(hin, zero, &pos, FILE_CURRENT) ||
          pos.QuadPart != 0) {
        state.facts.stdin_kind = WINUXCMD_STDIN_PIPE;
        break;
      }
      state.facts.stdin_kind = WINUXCMD_STDIN_DISK;
      // The follow path must name the file this very handle reads
      // (design doc H1): classify the handle, never a guessed path.
      std::wstring buf(32768, L'\0');
      const DWORD n =
          GetFinalPathNameByHandleW(hin, buf.data(),
                                    static_cast<DWORD>(buf.size()), 0);
      if (n > 0 && n < buf.size()) {
        buf.resize(n);
        state.stdin_path = std::move(buf);
        state.facts.stdin_path =
            reinterpret_cast<const unsigned short*>(state.stdin_path.data());
        state.facts.stdin_path_len = state.stdin_path.size();
      }
      break;
    }
    case FILE_TYPE_CHAR:
      state.facts.stdin_kind = handle_is_console(hin)
                                   ? WINUXCMD_STDIN_CONSOLE
                                   : WINUXCMD_STDIN_CHARDEV;
      break;
    case FILE_TYPE_PIPE:
      state.facts.stdin_kind = WINUXCMD_STDIN_PIPE;
      break;
    default:
      state.facts.stdin_kind = WINUXCMD_STDIN_UNKNOWN;
      break;
  }
  return state;
}

// Live stream writer (ABI v4): bytes go straight to the process's real
// output handle during the run — the pager's screen cannot wait for
// the post-run drain. `failed` records a hard write failure so run_v4
// can apply the buffered path's write-error status after the run.
// `is_stdout` routes the failure into the same channel the buffered
// drain reads (utils' stdout-failure note), so the #1368 contract
// keeps one wording/status mapping for both paths.
struct LiveWriteState {
  HANDLE handle;
  bool failed = false;
  bool is_stdout = false;
  std::string utf8_pending;
};

// Return the byte count of an incomplete trailing UTF-8 sequence (0..3).
// Only holds back valid 2-, 3-, or 4-byte lead bytes that lack continuation
// bytes so split multi-byte characters across live console writes decode
// cleanly instead of turning into U+FFFD replacement pairs.
inline size_t incomplete_utf8_tail(std::string_view sv) noexcept {
  const size_t n = sv.size();
  const size_t max_check = std::min<size_t>(n, 3);
  for (size_t back = 1; back <= max_check; ++back) {
    const unsigned char b = static_cast<unsigned char>(sv[n - back]);
    if ((b & 0xC0u) == 0x80u) continue;  // continuation byte
    size_t need = 0;
    if ((b & 0xE0u) == 0xC0u)
      need = 2;
    else if ((b & 0xF0u) == 0xE0u)
      need = 3;
    else if ((b & 0xF8u) == 0xF0u)
      need = 4;
    if (need > back) return back;
    break;
  }
  return 0;
}

inline bool write_console_utf8(LiveWriteState* state, std::string_view utf8) {
  if (utf8.empty()) return true;
  const std::wstring wide = utf8_to_wstring(utf8);
  size_t done = 0;
  while (done < wide.size()) {
    DWORD written = 0;
    const DWORD want = static_cast<DWORD>(std::min<size_t>(
        wide.size() - done, std::numeric_limits<DWORD>::max()));
    if (!WriteConsoleW(state->handle, wide.data() + done, want, &written,
                       nullptr)) {
      return false;
    }
    done += written;
  }
  return true;
}

inline void flush_live_console(LiveWriteState& state) noexcept {
  if (state.utf8_pending.empty() || state.failed) return;
  try {
    if (handle_is_console(state.handle)) {
      if (!write_console_utf8(&state, state.utf8_pending)) {
        state.failed = true;
        if (state.is_stdout) note_failed_stdout_write();
      }
    }
    state.utf8_pending.clear();
  } catch (...) {
    state.failed = true;
  }
}

auto live_stream_write_impl(void* user_data, const unsigned char* buf,
                            size_t len) -> long long {
  auto* state = static_cast<LiveWriteState*>(user_data);
  if (state == nullptr || state->handle == nullptr ||
      state->handle == INVALID_HANDLE_VALUE) {
    // NULL/INVALID handle: the closed-stdout shape (`>&-` gives the
    // child no std-output handle at all, #1368). Record it the way a
    // failed WriteFile would be recorded so the drain-time contract
    // sees the same EBADF image; GetLastError has no live failure to
    // read here, so set the canonical one first.
    if (state != nullptr) {
      state->failed = true;
      if (state->is_stdout) {
        SetLastError(ERROR_INVALID_HANDLE);
        note_failed_stdout_write();
      }
    }
    return -1;
  }
  auto fail = [state]() -> long long {
    state->failed = true;
    // Keep the buffered path's contract: the first failed stdout write
    // records its Win32 error (broken pipe lands in the pipe-closed
    // flag instead) for the wording/status mapping at run end.
    if (state->is_stdout) {
      note_failed_stdout_write();
    }
    return -1;
  };
  if (handle_is_console(state->handle)) {
    // A console decodes WriteFile bytes with its output code page,
    // which setupConsoleForUnicode deliberately leaves non-UTF-8 for
    // consoles; take the safePrintRaw path instead: UTF-16 through
    // WriteConsoleW. Hold back any incomplete trailing UTF-8 sequence
    // until the next write (or end-of-run flush) so split characters
    // are not replaced with U+FFFD.
    const std::string_view incoming(reinterpret_cast<const char*>(buf), len);
    std::string combined;
    std::string_view data = incoming;
    if (!state->utf8_pending.empty()) {
      combined.reserve(state->utf8_pending.size() + incoming.size());
      combined.append(state->utf8_pending);
      combined.append(incoming);
      state->utf8_pending.clear();
      data = combined;
    }
    const size_t tail = incomplete_utf8_tail(data);
    if (tail > 0) {
      state->utf8_pending.assign(data.substr(data.size() - tail));
      data.remove_suffix(tail);
    }
    if (!write_console_utf8(state, data)) {
      return fail();
    }
    return static_cast<long long>(len);
  }
  DWORD written = 0;
  const DWORD want = static_cast<DWORD>(
      std::min<size_t>(len, std::numeric_limits<DWORD>::max()));
  if (!WriteFile(state->handle, buf, want, &written, nullptr)) return fail();
  return static_cast<long long>(written);
}

// S4: no C++ exception may unwind through the Rust frames above this call.
auto live_stream_write(void* user_data, const unsigned char* buf,
                       size_t len) noexcept -> long long {
  try {
    return live_stream_write_impl(user_data, buf, len);
  } catch (...) {
    if (auto* state = static_cast<LiveWriteState*>(user_data)) {
      state->failed = true;
    }
    return -1;
  }
}

// One v4 run shape: where stdin comes from, whether output is live,
// and the optional man page-source callbacks.
struct RunShape {
  bool* pager_document = nullptr;
  const unsigned char* stdin_buf = nullptr;
  size_t stdin_len = 0;
  winuxcmd_stream_read_fn* stdin_read = nullptr;
  void* stdin_user_data = nullptr;
  // Both streams live (the pager: screen and prompts ARE the run).
  bool live = false;
  // Live stdout for streaming-class applets (e.g. tr, #2194): output flows
  // straight to the real stdout handle as produced so pipelines (`yes | tr
  // y n | head -1`) deliver early bytes and stop reading on broken pipe
  // instead of buffering until EOF. stderr stays captured and drains at run
  // end.
  bool live_stdout = false;
  // Live stdout when the run follows a DISK stdin (tail -f -): a
  // follow never returns, so captured output would never drain.
  bool follow_live = false;
  // Live stdout when the body spawns children that inherit fd 1 mid-run
  // (find's -exec/-execdir/-ok/-okdir): the child writes straight to the
  // real handle the moment it runs, so the parent's own bytes must stream
  // live too or every child's output would land before the buffered
  // parent drain (gate fd327: GNU's `-print -exec echo` order is
  // print-then-exec, and the captured path printed exec-then-print).
  bool childproc_live = false;
  // Stream both channels during interactive confirmation so verbose
  // output stays ordered with stderr: the prompt has to reach the
  // user before the answer is read, not in the post-run drain.
  bool prompt_live = false;
  winuxcmd_page_fn* page = nullptr;
  winuxcmd_names_fn* names = nullptr;
  void* page_user_data = nullptr;
};

// The one body every bridge entry now shares: explicit buffers in,
// host facts computed from the real handles, result drained (or, for
// live runs, already on the console — nothing to drain).
auto run_v4(const char* name, std::span<std::string_view> args,
            const RunShape& shape) noexcept -> int {
  if (!abi_version_ok(name)) return kAbiFailureStatus;

  HostCall call(args);
  if (shape.pager_document) {
    *shape.pager_document = winuxcmd_pager_stdin_document(
        name, static_cast<int>(call.argv.size()), call.argv.data(),
        call.envp.data(), call.cwd.c_str()) != 0;
  }
  HostFactsState facts_state = compute_host_facts();
  const bool confirming =
      shape.prompt_live && (facts_state.facts.stdio_tty & 1u);
  const bool live_out = shape.live || confirming || shape.live_stdout ||
                        shape.childproc_live ||
                        (shape.follow_live &&
                         facts_state.facts.stdin_kind == WINUXCMD_STDIN_DISK);
  const bool live_err = shape.live || confirming;
  LiveWriteState out_state{GetStdHandle(STD_OUTPUT_HANDLE), false, true};
  LiveWriteState err_state{GetStdHandle(STD_ERROR_HANDLE), false, false};
  if (live_out) {
    facts_state.facts.stdout_write = &live_stream_write;
    facts_state.facts.stdout_user_data = &out_state;
  }
  if (live_err) {
    facts_state.facts.stderr_write = &live_stream_write;
    facts_state.facts.stderr_user_data = &err_state;
  }
  winuxcmd_cbuf out{nullptr, 0, 0};
  winuxcmd_cbuf err{nullptr, 0, 0};
  int status = winuxcmd_run_v4(
      name, static_cast<int>(call.argv.size()),
      call.argv.empty() ? nullptr : call.argv.data(), call.envp.data(),
      call.cwd.c_str(), shape.stdin_buf, shape.stdin_len, shape.stdin_read,
      shape.stdin_user_data, &facts_state.facts, &out, &err, shape.page,
      shape.names, shape.page_user_data);
  if (live_out) flush_live_console(out_state);
  if (live_err) flush_live_console(err_state);
  // S5: a contained Rust panic ends as 125 with both capture slots untouched.
  // Say why, through the raw writer (the message is data, not catalog text).
  if (status == kAbiFailureStatus) {
    winuxcmd_cbuf note{nullptr, 0, 0};
    if (winuxcmd_take_panic_note(&note) == 1 && note.ptr != nullptr) {
      safeErrorPrintRaw(std::string(name) + ": internal error: " +
                        std::string(reinterpret_cast<const char*>(note.ptr),
                                    note.len) +
                        "\n");
    }
    winuxcmd_free_buf(&note);
  }
  // A failed live write is this path's close_stdout moment: the failed
  // write recorded its Win32 error in utils' stdout-failure channel
  // (LiveWriteState.is_stdout), so report it through the same
  // report_stdout_write_error contract the buffered drain used
  // (issue #1368): "<name>: write error: <strerror>" plus the command's
  // write-error status for a non-broken-pipe failure, and for a
  // broken pipe — no diagnostic, GNU dies of SIGPIPE — map the status
  // the body's swallowed Io error left behind (0 or 125) so a live
  // write failure can never masquerade as success.
  if (live_out && out_state.failed) {
    if (int rc = report_stdout_write_error(name, write_error_status(name))) {
      status = rc;
    } else if (status == 0 || status == kAbiFailureStatus) {
      status = (is_stdout_pipe_closed() && std::string_view(name) != "tty" &&
                std::string_view(name) != "tee" &&
                std::string_view(name) != "xargs")
                   ? kSigpipeStatus
                   : write_error_status(name);
    }
  }
  if (live_out && live_err) {
    winuxcmd_free_buf(&out);
    winuxcmd_free_buf(&err);
    return status;
  }
  return drain_result(name, status, out, err);
}

// Shared v1-shaped body: the dispatcher's operands plus an explicit
// whole-buffer stdin, now through the v4 entry so the run still gets
// real host facts. `stdin_buf` is the v1 whole-buffer stdin (NULL/0 =
// empty stdin); the host slurped it before the call and owns the bytes
// for the duration of the run.
auto run_with_stdin_bytes(const char* name, std::span<std::string_view> args,
                          const unsigned char* stdin_buf,
                          size_t stdin_len) noexcept -> int {
  RunShape shape;
  shape.stdin_buf = stdin_buf;
  shape.stdin_len = stdin_len;
  return run_v4(name, args, shape);
}

// ---- ABI v2 streaming stdin (#1556 stream-ABI adoption, #1488) ----

// Per-run host state for the real-stdin pull callback. The callback fires
// synchronously on the caller's thread in the order the command reads
// (README "Threading model": single-threaded, no locks), so plain members
// are enough.
struct StdinFeedState {
  HANDLE handle = nullptr;
  bool prepared = false;
};

// The host pull callback (winuxcmd_stream_read_fn): fill up to `cap` bytes
// from the process's real stdin (console face / pipe / redirected file).
//
// Read-path parity with the v1 slurp (file_io::read_all_stdin): binary mode
// once before the first read (file_io::set_stdin_binary 闂?the text-mode CRT
// translator would otherwise stop at a 0x1A byte and collapse CRLF), then
// file_io::read_stdin_record for every fill, which carries the
// winux#1450 cooked-console VEOF contract: ^D at line start ends the
// stream (0), a mid-line ^D flushes the pending prefix as its own partial
// fill (the segmentation boundary), and the unread tail of the console
// record stays queued for the next reader. ^Z (0x1A) is NOT an EOF on this
// path: in binary mode it is ordinary data on every face 闂?console
// records, pipes, redirected files 闂?exactly as in the v1 slurp; the
// DOS text-mode ^Z EOF belongs to the CRT translator this path bypasses.
//
// ReadFile failure mapping, same as read_all_stdin: the broken-pipe EOF
// family (ERROR_BROKEN_PIPE / ERROR_NO_DATA / ERROR_HANDLE_EOF) is
// end-of-stream (0); anything else is -2, the ABI v2 host read failure 闂?// the channel v1 lacked, so the command now reports the #973-family
// closed/bad-stdin diagnostics in its own GNU wording.
auto stdin_feed_read_impl(void* user_data, unsigned char* buf, size_t cap)
    -> long long {
  if (cap == 0) return 0;  // defensive; the boundary never asks for 0
  auto* state = static_cast<StdinFeedState*>(user_data);
  if (!state->prepared) {
    state->prepared = true;
    file_io::set_stdin_binary();
    state->handle = GetStdHandle(STD_INPUT_HANDLE);
  }
  DWORD got = 0;
  const DWORD want = static_cast<DWORD>(
      std::min<size_t>(cap, std::numeric_limits<DWORD>::max()));
  if (!file_io::read_stdin_record(state->handle,
                                  reinterpret_cast<char*>(buf), want, &got)) {
    const DWORD err = GetLastError();
    if (err == ERROR_BROKEN_PIPE || err == ERROR_NO_DATA ||
        err == ERROR_HANDLE_EOF) {
      return 0;
    }
    return -2;
  }
  return static_cast<long long>(got);
}

// S4: exception barrier (see live_stream_write). -2 = host read failure.
auto stdin_feed_read(void* user_data, unsigned char* buf,
                     size_t cap) noexcept -> long long {
  try {
    return stdin_feed_read_impl(user_data, buf, cap);
  } catch (...) {
    return -2;
  }
}

// ---- Pager stdin feed (#2127) ----
//
// less/more consume ONE stream in two phases: the document (when it
// arrives on stdin) and then single keys. The phases need different
// console treatment, so the feed tracks them explicitly:
//
// - Document phase: the cooked record path (file_io::read_stdin_
//   record), whose line-start VEOF (^D) is what ends typed input.
//   Raw mode here would deliver those bytes as data and a document
//   typed at the console could never finish.
// - Key phase: single keys without Enter, so the console goes raw.
//   With a console stdin that is the same handle switched over at
//   document EOF; with a redirected stdin the document stays on the
//   real handle and keys move to CONIN$ — the /dev/tty analogue —
//   once the document is drained. Keys are read as console key
//   EVENTS (ReadConsoleInputW) and translated to bytes, because
//   ReadFile never reports the non-character keys (PageDown & co.).
//
// The console mode is touched only when the key phase begins, and
// run_command_pager restores it before returning.

struct PagerFeedState {
  PagerFeedState() = default;
  PagerFeedState(const PagerFeedState&) = delete;
  PagerFeedState& operator=(const PagerFeedState&) = delete;
  ~PagerFeedState() { restore(); }

  HANDLE handle = nullptr;      // the run's real stdin (document source)
  HANDLE key_handle = nullptr;  // CONIN$ when stdin is redirected
  DWORD saved_mode = 0;
  DWORD saved_key_mode = 0;
  bool less_keys = false;
  bool prepared = false;
  bool console_stdin = false;
  bool document = false;  // the document itself arrives on stdin
  unsigned high = 0;  // pending UTF-16 lead surrogate
  bool keys = false;      // key phase entered
  bool raw = false;       // raw mode applied to `handle`
  bool key_raw = false;   // raw mode applied to `key_handle`
  std::string key_bytes;  // translated key bytes not yet handed out

  // A console control callback runs on a separate thread. Serialize the
  // saved-mode snapshot with normal cleanup, including closing CONIN$.
  static inline SRWLOCK mode_lock = SRWLOCK_INIT;
  static inline PagerFeedState* foreground = nullptr;

  // Typed Ctrl-C arrives as a key. A delivered CTRL_C_EVENT can also
  // come from GenerateConsoleCtrlEvent and must restore the mode before
  // Windows invokes the default handler. TerminateProcess runs no handler.
  static BOOL WINAPI on_control(DWORD) noexcept {
    AcquireSRWLockShared(&mode_lock);
    if (foreground) foreground->restore_modes();
    ReleaseSRWLockShared(&mode_lock);
    return FALSE;  // preserve the host's normal termination policy
  }

  void restore_modes() const noexcept {
    if (raw) SetConsoleMode(handle, saved_mode);
    if (key_raw) SetConsoleMode(key_handle, saved_key_mode);
  }

  void apply_raw(HANDLE h, DWORD& saved, bool& flag) noexcept {
    DWORD mode = 0;
    if (h == nullptr || h == INVALID_HANDLE_VALUE) return;
    if (!GetConsoleMode(h, &mode)) return;
    const DWORD raw_mode =
        (mode | ENABLE_WINDOW_INPUT) &
        ~(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT |
          ENABLE_VIRTUAL_TERMINAL_INPUT);
    AcquireSRWLockExclusive(&mode_lock);
    if (!foreground && SetConsoleCtrlHandler(on_control, TRUE)) {
      if (SetConsoleMode(h, raw_mode)) {
        saved = mode;
        flag = true;
        foreground = this;
      } else {
        SetConsoleCtrlHandler(on_control, FALSE);
      }
    }
    ReleaseSRWLockExclusive(&mode_lock);
  }

  void enter_keys() noexcept {
    keys = true;
    // A stderr-only console cannot display a page. Never wait for keys.
    if (!handle_is_console(GetStdHandle(STD_OUTPUT_HANDLE))) return;
    if (console_stdin) {
      apply_raw(handle, saved_mode, raw);
      return;
    }
    key_handle = CreateFileW(L"CONIN$", GENERIC_READ | GENERIC_WRITE,
                             FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                             OPEN_EXISTING, 0, nullptr);
    if (key_handle == INVALID_HANDLE_VALUE) {
      key_handle = nullptr;
      return;
    }
    apply_raw(key_handle, saved_key_mode, key_raw);
  }

  auto key_source() const noexcept -> HANDLE {
    return console_stdin ? (raw ? handle : nullptr)
                         : (key_raw ? key_handle : nullptr);
  }

  void restore() noexcept {
    AcquireSRWLockExclusive(&mode_lock);
    if (foreground == this) {
      restore_modes();
      foreground = nullptr;
      SetConsoleCtrlHandler(on_control, FALSE);
    }
    raw = key_raw = false;
    ReleaseSRWLockExclusive(&mode_lock);
    if (key_handle) CloseHandle(key_handle);
    key_handle = nullptr;
  }
};

auto pager_feed_read_impl(void* user_data, unsigned char* buf, size_t cap)
    -> long long {
  if (cap == 0) return 0;
  auto* state = static_cast<PagerFeedState*>(user_data);
  if (!state->prepared) {
    state->prepared = true;
    file_io::set_stdin_binary();
    state->handle = GetStdHandle(STD_INPUT_HANDLE);
    DWORD mode = 0;
    state->console_stdin = state->handle != nullptr &&
                           state->handle != INVALID_HANDLE_VALUE &&
                           GetConsoleMode(state->handle, &mode) != 0;
    if (!state->document) state->enter_keys();
  }
  DWORD got = 0;
  const DWORD want = static_cast<DWORD>(
      std::min<size_t>(cap, std::numeric_limits<DWORD>::max()));
  if (!state->keys) {
    if (!file_io::read_stdin_record(state->handle,
                                    reinterpret_cast<char*>(buf), want,
                                    &got)) {
      const DWORD err = GetLastError();
      if (err == ERROR_BROKEN_PIPE || err == ERROR_NO_DATA ||
          err == ERROR_HANDLE_EOF) {
        state->enter_keys();
        return 0;
      }
      return -2;
    }
    if (got == 0) state->enter_keys();
    return static_cast<long long>(got);
  }
  // Key phase: translate console key EVENTS instead of reading bytes.
  // ReadFile on a console only ever returns character keys — PageDown,
  // PageUp, Home/End and the arrow keys generate no bytes at all, which
  // left PageDown dead in the pager (interactive gate T4). ConPTY turns
  // a terminal's VT key sequences into key events, and
  // ReadConsoleInputW reports them: navigation keys map onto the byte
  // commands the pager already speaks, ordinary characters pass
  // through as UTF-8. Non-key and key-up events are skipped.
  const HANDLE src = state->key_source();
  if (src == nullptr || src == INVALID_HANDLE_VALUE) return 0;
  while (state->key_bytes.empty()) {
    INPUT_RECORD rec{};
    DWORD n = 0;
    if (!ReadConsoleInputW(src, &rec, 1, &n) || n == 0) {
      const DWORD err = GetLastError();
      if (err == ERROR_BROKEN_PIPE || err == ERROR_NO_DATA ||
          err == ERROR_HANDLE_EOF) {
        return 0;
      }
      return -2;
    }
    if (rec.EventType == WINDOW_BUFFER_SIZE_EVENT) {
      // NUL S followed by little-endian u16 viewport width and height.
      // The event itself describes the buffer, not the visible window.
      const auto [width, height] = getConsoleViewportSize();
      state->key_bytes.append("\0S", 2);
      for (int value : {width, height}) {
        state->key_bytes.push_back(static_cast<char>(value & 255));
        state->key_bytes.push_back(static_cast<char>(value >> 8));
      }
      continue;
    }
    if (rec.EventType != KEY_EVENT || !rec.Event.KeyEvent.bKeyDown) {
      continue;
    }
    const auto& key = rec.Event.KeyEvent;
    const unsigned reps = key.wRepeatCount == 0 ? 1u : key.wRepeatCount;
    // Preserve special-key identity across the input boundary using a
    // NUL-prefixed 2-byte tag (ordinary characters never emit NUL here).
    // Pager command vs prompt-mode handling then happens in Rust (#2153).
    const DWORD mods = key.dwControlKeyState;
    const bool ctrl = (mods & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED)) != 0;
    const auto vk = key.wVirtualKeyCode;
    char nav = '\0';
    switch (vk) {
      case VK_NEXT:
        nav = 'N';
        break;
      case VK_PRIOR:
        nav = 'P';
        break;
      case VK_UP:
        nav = 'U';
        break;
      case VK_DOWN:
        nav = 'D';
        break;
      case VK_HOME:
        nav = 'H';
        break;
      case VK_END:
        nav = 'E';
        break;
      default:
        // Only less has a line editor. Do not let an editing key
        // advance more, where an ordinary byte means next page.
        if (!state->less_keys) {
          if (vk == VK_BACK || vk == VK_DELETE || vk == VK_INSERT ||
              vk == VK_LEFT || vk == VK_RIGHT || (vk >= VK_F1 && vk <= VK_F24))
            continue;
          break;
        }
        switch (vk) {
          case VK_LEFT:
            nav = ctrl ? 'l' : 'L';
            break;
          case VK_RIGHT:
            nav = ctrl ? 'r' : 'R';
            break;
          case VK_DELETE:
            nav = ctrl ? 'x' : 'X';
            break;
          case VK_INSERT:
            nav = 'I';
            break;
          case VK_BACK:
            if (ctrl) nav = 'B';
            break;
          default:
            if (vk >= VK_F1 && vk <= VK_F24)
              nav = static_cast<char>(0x81 + vk - VK_F1);
        }
    }
    if (nav != '\0') {
      state->high = 0;
      if (mods & (SHIFT_PRESSED | LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED))
        continue;
      if (ctrl && nav != 'H' && nav != 'E' && nav != 'l' && nav != 'r' &&
          nav != 'x' && nav != 'B')
        continue;
      const char seq[2] = {'\0', nav};
      for (unsigned i = 0; i < reps; ++i) state->key_bytes.append(seq, 2);
      continue;
    }
    const wchar_t wc = key.uChar.UnicodeChar;
    if (wc == L'\0') continue;  // bare modifier / unmapped function key
    unsigned cp = static_cast<unsigned>(wc);
    if (cp >= 0xD800 && cp <= 0xDBFF) {
      state->high = cp;
      continue;
    }
    if (cp >= 0xDC00 && cp <= 0xDFFF) {
      if (!state->high) continue;
      cp = 0x10000 + ((state->high - 0xD800) << 10) + (cp - 0xDC00);
    }
    state->high = 0;
    char tmp[4];
    size_t tn = 0;
    if (cp < 0x80) {
      tmp[0] = static_cast<char>(cp);
      tn = 1;
    } else if (cp < 0x800) {
      tmp[0] = static_cast<char>(0xC0u | (cp >> 6));
      tmp[1] = static_cast<char>(0x80u | (cp & 0x3Fu));
      tn = 2;
    } else if (cp < 0x10000) {
      tmp[0] = static_cast<char>(0xE0u | (cp >> 12));
      tmp[1] = static_cast<char>(0x80u | ((cp >> 6) & 0x3Fu));
      tmp[2] = static_cast<char>(0x80u | (cp & 0x3Fu));
      tn = 3;
    } else {
      tmp[0] = static_cast<char>(0xF0u | (cp >> 18));
      tmp[1] = static_cast<char>(0x80u | ((cp >> 12) & 0x3Fu));
      tmp[2] = static_cast<char>(0x80u | ((cp >> 6) & 0x3Fu));
      tmp[3] = static_cast<char>(0x80u | (cp & 0x3Fu));
      tn = 4;
    }
    for (unsigned i = 0; i < reps; ++i) state->key_bytes.append(tmp, tn);
  }
  const size_t out = std::min(state->key_bytes.size(), cap);
  std::memcpy(buf, state->key_bytes.data(), out);
  state->key_bytes.erase(0, out);
  return static_cast<long long>(out);
}

// S4: exception barrier (see live_stream_write). -2 = host read failure.
auto pager_feed_read(void* user_data, unsigned char* buf,
                     size_t cap) noexcept -> long long {
  try {
    return pager_feed_read_impl(user_data, buf, cap);
  } catch (...) {
    return -2;
  }
}

// Shared v2 body: same host-side setup and drain as v1, stdin through the
// host pull callback. `stdin_read` may be NULL (empty stdin, same as
// `stdin_buf == NULL` in v1). Status contract per the header: the command's
// own status; 124 when the host reported -1 (timeout convention) even if
// the command swallowed the read error; the command's own read-error rc on
// -2 (e.g. tac exits 1 with its GNU diagnostic 闂?#973 family, now flowing
// through the command instead of a host-side pre-check).
auto run_with_stdin_source(const char* name, std::span<std::string_view> args,
                           winuxcmd_stream_read_fn* stdin_read,
                           void* stdin_user_data,
                           bool live_stdout = false) noexcept -> int {
  RunShape shape;
  shape.stdin_read = stdin_read;
  shape.stdin_user_data = stdin_user_data;
  shape.live_stdout = live_stdout;
  // Name-level wiring, same style as write_error_status: tail is the
  // one streaming command that can follow its stdin, prompt_live commands are
  // the ones whose tty facts newly enable synchronous prompts, and
  // find is the one whose body spawns fd-1-inheriting children
  // (-exec/-execdir/-ok/-okdir) that must not outrun its own output.
  const std::string_view view(name);
  shape.follow_live = view == "tail";
  shape.prompt_live = view == "rm" || view == "mv" || view == "ln" ||
                      view == "killall" || view == "cp" || view == "find";
  shape.childproc_live = view == "find";
  return run_v4(name, args, shape);
}

// ---- man page-source seam (#1488 man lane) ----
//
// `man` needs the REGISTER-rendered page text, which only the dispatcher's
// core module can produce (`CommandRegistry::getManPage`). The bridge module
// does not import `core`, and should not: instead `man.cpp` 闂?which already
// imports it 闂?passes the lookup in, and this module only forwards the
// callbacks to the ABI. The page bytes are borrowed from the caller's
// scratch storage for one call; Rust copies them immediately.

/// Run `man` with a caller-supplied page lookup. `page` renders a name's
/// page text into `scratch->page` and returns true when the page exists.
auto run_man(std::span<std::string_view> args,
             bool (*page)(void* scratch, std::string_view name,
                          std::string* out),
             void* scratch) noexcept -> int {
  if (!abi_version_ok("man")) return kAbiFailureStatus;

  struct State {
    bool (*page)(void*, std::string_view, std::string*);
    void* scratch;
    std::string page_buf;
  } state{page, scratch, {}};

  auto page_cb = [](void* user_data, const char* name,
                    const unsigned char** out, size_t* out_len) -> int {
    auto* s = static_cast<State*>(user_data);
    if (s == nullptr || name == nullptr || s->page == nullptr) return 0;
    s->page_buf.clear();
    if (!s->page(s->scratch, std::string_view(name), &s->page_buf)) return 0;
    *out = reinterpret_cast<const unsigned char*>(s->page_buf.data());
    *out_len = s->page_buf.size();
    return 1;
  };

  auto names_cb = [](void* user_data, const unsigned char** out,
                     size_t* out_len) -> int {
    auto* s = static_cast<State*>(user_data);
    if (s == nullptr) return 0;
    winuxcmd_cbuf names{nullptr, 0, 0};
    if (winuxcmd_command_names(&names) != 1) return 0;
    s->page_buf.assign(reinterpret_cast<const char*>(names.ptr), names.len);
    winuxcmd_free_buf(&names);
    *out = reinterpret_cast<const unsigned char*>(s->page_buf.data());
    *out_len = s->page_buf.size();
    return 1;
  };

  RunShape shape;
  shape.page = page_cb;
  shape.names = names_cb;
  shape.page_user_data = &state;
  return run_v4("man", args, shape);
}

}  // namespace

export namespace winux::rust2 {

/// Run `man` with a page lookup supplied by the calling command unit.
///
/// The page text lives in `CommandRegistry` (the dispatcher's `core` module),
/// which this bridge deliberately does not import. `man.cpp` imports `core`,
/// so it hands the lookup in; `scratch` is opaque to this module and only
/// ever passed back to `page`. `page` writes the rendered text into `*out`
/// and returns false when there is no such page.
int run_man_with_pages(std::span<std::string_view> args,
                       bool (*page)(void*, std::string_view, std::string*),
                       void* scratch) noexcept {
  return run_man(args, page, scratch);
}

/// Routing query for the grep wire (#1488 grep lane): 1 when this
/// grep/egrep/fgrep argument vector selects the Perl matcher, judged by
/// the rust2 library's getopt-shaped [`uses_perl`] grammar over the
/// dispatcher's operands (winuxcmd_grep_uses_perl in the FFI). The grep
/// handler splits on this at the dispatch layer: a Perl invocation keeps
/// the C++ PCRE2 face (DOCS/2.0-regex-engine-decision.md 闂? owner point
/// 2 闂?the same command, two engines, the split point is HERE, before
/// either body runs); every other shape is the mechanical rust2
/// replacement. POSIXLY_CORRECT is read from the process environment 闂?/// the same source the run entries snapshot into the injected env 闂?so
/// both engines apply the same stop-at-first-operand rule.
int grep_uses_perl(std::span<std::string_view> args) noexcept {
  std::vector<std::string> storage;
  storage.assign(args.begin(), args.end());
  std::vector<const char*> argv;
  argv.reserve(storage.size());
  for (const auto& a : storage) argv.push_back(a.c_str());
  const int posixly =
      std::getenv("POSIXLY_CORRECT") != nullptr ? 1 : 0;
  return winuxcmd_grep_uses_perl(
      static_cast<int>(argv.size()),
      argv.empty() ? nullptr : argv.data(), posixly);
}

/// Run rust2 library command `name` with the dispatcher's operands.
///
/// stdin is forwarded ONLY for the declared stdin readers (see
/// kRust2StdinCommands), as the v1 whole buffer: slurp-then-run. All other
/// commands keep the pass-nothing contract, which keeps fd 0 live for
/// pipeline consumers and spawned children.
///
/// `man` does not come through here: it needs the REGISTER page text, which
/// only the command's own translation unit (which imports `core`) can look
/// up, so `man.cpp` calls `run_man` with its own lookup instead.
int run_command(const char* name, std::span<std::string_view> args) noexcept {
  // Whole-buffer forwarding for the declared stdin readers only. A slurp
  // error (closed fd 0) hands the command empty stdin 闂?the v1 buffer ABI
  // cannot carry the error, so the EOF shape is the closest the boundary
  // can express (GNU's own "Bad file descriptor" wording stays with the
  // streaming v2 ABI).
  std::string stdin_storage;
  const unsigned char* stdin_ptr = nullptr;
  size_t stdin_len = 0;
  if (rust2_reads_stdin(name)) {
    if (auto content = file_io::read_all_stdin()) {
      stdin_storage = std::move(*content);
    }
    stdin_ptr = reinterpret_cast<const unsigned char*>(stdin_storage.data());
    stdin_len = stdin_storage.size();
  }
  return run_with_stdin_bytes(name, args, stdin_ptr, stdin_len);
}

/// Run rust2 library command `name` with the dispatcher's operands and ABI
/// v1 whole-buffer stdin: fd 0 is slurped up front (binary-safe, the same
/// read_all_stdin path the 1.x applets used 闂?console VEOF, broken-pipe EOF,
/// NUL bytes) and handed to the command as one byte buffer.
///
/// The CALLER decides when stdin is an input: the registered handler applies
/// the command's own GNU operand rule (basenc/digest/tac read fd 0 when no
/// FILE operand is present or an operand is "-") and picks this entry, so
/// `base64 FILE` at an interactive console does not block on a slurp GNU
/// would never do 闂?and, unlike the kRust2StdinCommands allowlist above, a
/// non-stdin shape keeps fd 0 live for pipeline consumers and spawned
/// children. A slurp failure (bad fd) reports `name: <reason>` like the 1.x
/// bodies did and exits 1 闂?the command itself never runs.
///
/// This is deliberately NOT the streaming ABI (v2 `winuxcmd_run_stream`):
/// whole-buffer is the shape this wave wires (recipe 闂?); a pipe stdin is
/// drained to EOF even for shapes where GNU would leave it unread 闂?the
/// documented v1 price, revisited by the streaming wave.
int run_command_with_stdin(const char* name,
                           std::span<std::string_view> args) noexcept {
  if (!abi_version_ok(name)) return kAbiFailureStatus;

  auto content = file_io::read_all_stdin();
  if (!content) {
    safeErrorPrintLn(std::string(name) + ": " + content.error());
    return 1;
  }
  const std::string& bytes = *content;
  return run_with_stdin_bytes(
      name, args,
      bytes.empty() ? nullptr
                    : reinterpret_cast<const unsigned char*>(bytes.data()),
      bytes.size());
}

/// Run rust2 library command `name` with an explicit stdin BYTE BUFFER
/// through ABI v1: the generic form of run_command_with_stdin for hosts
/// that already hold the bytes (tests, the stream-ABI driver, the next
/// wiring wave's A/B comparisons). No fd 0 is touched.
int run_command_with_stdin_bytes(
    const char* name, std::span<std::string_view> args,
    std::span<const unsigned char> stdin_bytes) noexcept {
  return run_with_stdin_bytes(name, args, stdin_bytes.data(),
                              stdin_bytes.size());
}

/// Run rust2 library command `name` with stdin arriving through a host
/// pull callback (ABI v2, #1556): the generic streaming form. `stdin_read`
/// may be NULL (empty stdin). The callback contract, the 124
/// host-stops-feeding status and the -2 read-failure channel are specified
/// in src/shared/rust2_abi.h and rust2/README.md "Streaming stdin ABI".
/// Output stays v1-shaped: returned buffers drained by drain_result.
int run_command_with_stdin_source(
    const char* name, std::span<std::string_view> args,
    winuxcmd_stream_read_fn* stdin_read, void* stdin_user_data) noexcept {
  return run_with_stdin_source(name, args, stdin_read, stdin_user_data);
}

/// Run rust2 library command `name` with the dispatcher's operands and
/// ABI v2 STREAMING stdin: fd 0 is read in chunks through a host pull
/// callback (the same file_io read path as the v1 slurp 闂?binary mode,
/// cooked-console VEOF ^D records and flush boundaries, broken-pipe EOF 闂?/// but handed to the command segment by segment, so no whole-buffer input
/// residency: a 64 MiB input no longer costs the slurp plus the ABI's
/// `stdin_buf -> Vec` copy).
///
/// WIRED COMMANDS (#1488 stream adoption): the digest family 闂?b2sum,
/// sha224sum, sha384sum 闂?and tac route their stdin shapes through this
/// entry; their v1 bodies had a host-side slurp pre-check whose wording
/// GNU does not use (sha224sum/sha384sum/tac are silent rc 1 on a closed
/// stdin, probed coreutils 9.4), so the streaming entry is also the
/// GNU-exact error shape for them. `find` joins the streaming set in the
/// find wire lane: it reads fd 0 only for `-ok`/`-okdir` prompt replies
/// and `-files0-from -` (lazily, late), so the pull callback leaves the
/// handle untouched for a normal traversal and cannot block on an
/// interactive slurp the way the v1 whole-buffer entry would. The
/// remaining v1 behaviors of run_command / run_command_with_stdin and the
/// kRust2StdinCommands slurp are deliberately left untouched; later
/// wiring waves pick this entry for commands whose GNU shape is genuinely
/// streaming (see REPLACEMENT-RECIPE.md 闂?). The stream-ABI driver
/// (rust2-stream-driver) and its ctest lanes stay the bridge-level
/// regression net for the entry.
///
/// Unlike the v1 whole-buffer entry, a closed or bad fd 0 is NOT
/// pre-screened here: the callback reports -2 and the command emits its own
/// GNU read-error diagnostic (#973 family) 闂?the channel v1 could not
/// express.
int run_command_with_stdin_streaming(
    const char* name, std::span<std::string_view> args) noexcept {
  StdinFeedState state;
  return run_with_stdin_source(name, args, &stdin_feed_read, &state);
}

/// Run a streaming-class rust2 command with both streaming stdin and live
/// stdout (#2194): fd 0 is pulled in chunks through `stdin_feed_read` and
/// stdout bytes flow straight to the real stdout handle via
/// `live_stream_write` as produced (stderr stays captured and drains at run
/// end). A closed downstream pipe fails the live write immediately so the
/// command stops reading stdin instead of accumulating output in memory.
///
/// Applets opt in explicitly in their command shim (starting with `tr`),
/// paralleling `run_command_with_stdin_streaming` and `run_command_pager`.
int run_command_streaming(const char* name,
                          std::span<std::string_view> args) noexcept {
  StdinFeedState state;
  return run_with_stdin_source(name, args, &stdin_feed_read, &state,
                               /*live_stdout=*/true);
}

/// Run an interactive screen command (less/more, #2127): real host
/// facts, live stdout/stderr (the screen is written during the run),
/// and the two-phase stdin feed. The console modes saved by the feed
/// are restored before returning, whatever the run's status.
int run_command_pager(const char* name,
                      std::span<std::string_view> args) noexcept {
  PagerFeedState feed;
  feed.less_keys = std::string_view(name) == "less";
  RunShape shape;
  shape.pager_document = &feed.document;
  shape.stdin_read = &pager_feed_read;
  shape.stdin_user_data = &feed;
  shape.live = true;
  return run_v4(name, args, shape);
}

}  // namespace winux::rust2
