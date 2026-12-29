// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
// C declarations of the rust2 command-library ABI (WinuxCmd 2.0, #1488).
//
// The definitions live in rust2/crates/winuxcmd-ffi/src/lib.rs and reach
// winuxcmd.exe as the staticlib `winuxcmd_ffi.lib` (CMake option
// WINUXCMD_ENABLE_RUST2). This header is the C++ mirror of that ABI and
// must change in the same commit as lib.rs (bump winuxcmd_abi_version()).
//
// ABI rules (#1488 "ABI 面只传显式句柄/缓冲，不传环境状态"): argv, envp and
// cwd arrive as explicit UTF-8 C strings, stdin as an explicit byte buffer,
// stdout/stderr come back as Rust-owned buffers freed with
// winuxcmd_free_buf(). No CRT fd, no process stdio crosses the boundary; a
// Rust panic is caught at the boundary and returned as status 125.
//
// Plain C types only (no std:: names): this header is included from a
// module's global fragment, and the command TUs take their std from the
// PCH + `import std` (see the note in argv_adapters.h).
#pragma once

#include <stddef.h>

extern "C" {

// Mirror of rust2 `#[repr(C)] struct CBuf { ptr, len, cap }`.
struct winuxcmd_cbuf {
  unsigned char* ptr;
  size_t len;
  size_t cap;
};

// ABI surface version; the bridge refuses to run on a mismatch.
int winuxcmd_abi_version(void);

// Run command `name` with `argc` arguments (argv[0] NOT included), a
// NULL-terminated `name=value` envp array, an explicit cwd, and an explicit
// stdin buffer (may be NULL/0). Returns the command's status, or 125 on
// panic / injected-handle IO error / unknown command.
int winuxcmd_run(const char* name, int argc, const char* const* argv,
                 const char* const* envp, const char* cwd,
                 const unsigned char* stdin_buf, size_t stdin_len,
                 winuxcmd_cbuf* stdout_buf, winuxcmd_cbuf* stderr_buf);

// Host-side "fill this buffer" stdin pull callback (ABI v2, #1556; the
// Rust mirror is winux_core::stream::StreamReadFn). The boundary calls it
// synchronously on the caller's thread whenever the command asks for more
// input; `user_data` is passed through opaquely and never dereferenced by
// Rust. `buf` is host-owned and borrowed for the duration of ONE call.
// Returns:
//   > 0   bytes filled (must be <= cap; partial reads are legal, no minimum)
//   0     end of stream
//  -1     host stopped feeding: timeout / interrupt (the run returns 124)
//  -2     host read failure (any other negative is reserved, same as -2)
typedef long long winuxcmd_stream_read_fn(void* user_data, unsigned char* buf,
                                          size_t cap);

// Like winuxcmd_run, but stdin arrives through the host pull callback
// (ABI v2, additive over v1). `stdin_read` may be NULL: empty stdin, same
// as `stdin_buf == NULL` in v1. stdout/stderr keep the v1 shape: Rust-owned
// buffers freed with winuxcmd_free_buf. Returns the command's status; 124
// when the host reported -1 at any point (GNU timeout(1) convention, even
// if the command swallowed the read error); 125 on panic / handle IO error
// / unknown command. A -2 propagates per the command's own contract (e.g.
// tac reports the read error and exits 1). Rust never touches a CRT fd or
// process stdio: the host reads its own console/pipe/file (#1487 red line).
// Page-source seam (#1488 man lane). `man` needs the REGISTER-rendered page
// text and the registered command names, and the Rust library cannot see
// either. Both arrive as per-invocation callbacks over host-owned memory:
//
//   int (*)(void* user_data, const char* name,
//           const unsigned char** out, size_t* out_len)
//       -> 1 and a borrowed view of the page (UTF-8) when it exists, else 0.
//   int (*)(void* user_data, const unsigned char** out, size_t* out_len)
//       -> 1 and newline-separated registered names, else 0.
//
// The bytes are borrowed until the next call on the same user_data; Rust
// copies immediately and never frees them. A NULL page callback is the
// supported default (the driver, and any caller that is not driving `man`):
// `man` then answers existence from the Rust registry and has no page text.
typedef int winuxcmd_page_fn(void* user_data, const char* name,
                             const unsigned char** out, size_t* out_len);
typedef int winuxcmd_names_fn(void* user_data, const unsigned char** out,
                              size_t* out_len);

int winuxcmd_run_stream(const char* name, int argc, const char* const* argv,
                        const char* const* envp, const char* cwd,
                        winuxcmd_stream_read_fn* stdin_read,
                        void* stdin_user_data, winuxcmd_cbuf* stdout_buf,
                        winuxcmd_cbuf* stderr_buf,
                        winuxcmd_page_fn* page, winuxcmd_names_fn* names,
                        void* page_user_data);

// Host-side "write these bytes now" callback (ABI v4, #2127; the Rust
// mirror is winux_core::stream::StreamWriteFn). The boundary calls it
// synchronously on the caller's thread whenever an interactive command
// writes to a live stream. Returns bytes written (<= len; partial is
// legal), or a negative value on host write failure.
typedef long long winuxcmd_stream_write_fn(void* user_data,
                                           const unsigned char* buf,
                                           size_t len);

// stdin classification for winuxcmd_host_v4 (values are stable; 0 is
// "unspecified" and any unknown value degrades to the pipe class).
#define WINUXCMD_STDIN_UNSPECIFIED 0u
#define WINUXCMD_STDIN_PIPE 1u
#define WINUXCMD_STDIN_DISK 2u
#define WINUXCMD_STDIN_CONSOLE 3u
#define WINUXCMD_STDIN_CHARDEV 4u
#define WINUXCMD_STDIN_UNKNOWN 5u

// Host stream facts for one run (ABI v4, #2127; the Rust mirror is
// winuxcmd_ffi::HostV4). The host answers for the SAME streams it hands
// over: stdio_tty bit i says fd i is a terminal, console_width/height
// are the geometry of the host's stdout (0 = unknown), and for a DISK
// stdin, stdin_path (UTF-16, stdin_path_len code units, no terminator
// required) names the file the stdin bytes come from, from offset 0.
// A host that cannot promise that passes PIPE instead. When
// stdout_write/stderr_write are non-NULL, that stream's bytes go to
// the callback during the run and its capture buffer stays empty;
// NULL keeps the capture shape. `size` is sizeof(winuxcmd_host_v4);
// fields beyond `size` read as defaults on the Rust side.
struct winuxcmd_host_v4 {
  size_t size;
  unsigned stdio_tty;
  unsigned console_width;
  unsigned console_height;
  unsigned stdin_kind;
  const unsigned short* stdin_path;
  size_t stdin_path_len;
  winuxcmd_stream_write_fn* stdout_write;
  void* stdout_user_data;
  winuxcmd_stream_write_fn* stderr_write;
  void* stderr_user_data;
};

// Like winuxcmd_run_stream, plus the host-facts table (ABI v4,
// additive). stdin is the whole buffer when stdin_read is NULL, else
// the pull callback (v2 rules, including the 124 status). `host` may
// be NULL: every fact at its default (no terminal, pipe-class stdin,
// captured output) — byte-identical to the v2 entry.
int winuxcmd_run_v4(const char* name, int argc, const char* const* argv,
                    const char* const* envp, const char* cwd,
                    const unsigned char* stdin_buf, size_t stdin_len,
                    winuxcmd_stream_read_fn* stdin_read,
                    void* stdin_user_data, const winuxcmd_host_v4* host,
                    winuxcmd_cbuf* stdout_buf, winuxcmd_cbuf* stderr_buf,
                    winuxcmd_page_fn* page, winuxcmd_names_fn* names,
                    void* page_user_data);

// Release a buffer handed out by winuxcmd_run / winuxcmd_run_stream (safe
// on an empty buffer).
void winuxcmd_free_buf(winuxcmd_cbuf* buf);

// Take (and clear) the message of the last contained Rust panic as UTF-8
// text (S5, #2167). Returns 1 and fills `out` when there is one, else 0;
// free the buffer with winuxcmd_free_buf. Additive export: no ABI bump.
int winuxcmd_take_panic_note(winuxcmd_cbuf* out);

// 1 when `name` is in the rust2 registry, else 0.
int winuxcmd_has_command(const char* name);

// The rust2 registry's command names as one newline-separated, sorted
// buffer (additive export, #1488 man lane; free with winuxcmd_free_buf).
// Returns 1 on success, 0 on a NULL `out`.
int winuxcmd_command_names(winuxcmd_cbuf* out);

// Routing query for the grep wire (WinuxCmd #1488 grep lane): 1 when this
// grep/egrep/fgrep argument vector selects the Perl matcher (`-P`,
// --perl-regexp or -X perl as options, judged with grep's own getopt_long
// grammar), else 0. The C++ grep handler routes such invocations to its
// PCRE2 face; everything else reaches the rust2 library. `posixly_correct`
// is the host's POSIXLY_CORRECT presence (the same flag the library derives
// from the injected env), because getopt stops at the first operand under
// it. Returns 0 on a NULL argv slot. Additive export: the version below
// stays 2 (no run-contract change).
int winuxcmd_grep_uses_perl(int argc, const char* const* argv,
                            int posixly_correct);
int winuxcmd_pager_stdin_document(const char* name, int argc,
                                  const char* const* argv,
                                  const char* const* envp, const char* cwd);
}

// Version of the ABI this header describes (lib.rs winuxcmd_abi_version()).
// 2 since the C++ bridge adopted winuxcmd_run_stream (#1556 stream-ABI
// adoption, #1488): v1 symbols and semantics are unchanged, v2 is additive.
// 3 since winuxcmd_run_stream gained the man page-source parameters
// (page/names/page_user_data, #1488 man lane): still additive, but the
// signature changed, so the header must match the library.
// 4 since the additive winuxcmd_run_v4 entry and winuxcmd_host_v4
// facts table (#2127): the bridge adopts the new entry for every run,
// so the header must match the library.
#define WINUXCMD_RUST2_ABI_VERSION 4
