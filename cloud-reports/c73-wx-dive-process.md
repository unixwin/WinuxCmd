# Linux portability of WinuxCmd process applets

## Baseline and scope

I tested `unixwin/WinuxCmd` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` (the fetched `main` tip) on Linux 6.18.64 x86_64, using rustc 1.101.0 (4fe83d837), Cargo 1.101.0 (6b5fa4792) and g++ 14.2.0 (Debian 14.2.0-19). Rust used the host target `x86_64-unknown-linux-gnu`. I compiled individual translation units and Rust module sets only. I did not configure or build the product, run its Windows integration suite or compare with a system shell.

Unless marked otherwise, Rust paths below are relative to `rust2/crates/winux-cmds/src/` at that baseline. The C++ entries are relative to `src/commands/`. All eleven names appear in `CMakeLists.txt:74-80`. Turning Rust off removes their registrations (`CMakeLists.txt:612-616`).

## What fails first

**C++ host.** Every individual wrapper reported the same first diagnostic on Linux.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
```

The next includes at `src/pch/pch.h:19-32` require `windows.h`, `io.h`, Toolhelp and other SDK headers. The shared fix is a portable host and bridge. Even with a separate PCH, `src/bridge/rust2_bridge.cppm:38,54-71,289-297,559-571` uses the Windows environment block, wide cwd and console handles to call `winuxcmd_run_v4`. CMake selects MSVC triples, a `.lib` and Windows import libraries (`CMakeLists.txt:748-766,798-816`). A Linux host could call the Rust command interface with native streams and environment. These downstream requirements are source observations. The wrapper probes stopped at the header.

**Rust command bodies.** Nine linked and ran 55 existing applet tests successfully. Both remaining builds, including their test builds, stopped at the same import.

```text
error[E0433]: cannot find `windows` in `os`
  --> childproc.rs:43:14
43 | use std::os::windows::process::CommandExt as _;
```

`ps/collect.rs:34-44` reaches into `nice.rs:65-74` for one numeric conversion, even on Linux. That compiles the entire `nice` module including `childproc` (`nice.rs:34`), the unguarded `kernel32` link (`nice.rs:46-55`), `AsRawHandle`, `CommandExt`, `creation_flags` and `as_raw_handle` (`nice.rs:336-338,361`). The batch launcher also needs `CommandExt::raw_arg` (`childproc.rs:745-746`). The compiler failed before linking. `lsof.rs:1351` references `ps::model::comm_of_image`, so declaring the real `ps` module also brings in `ps.rs:22-27` and that collector. A narrower control exposing only the original `ps/model.rs` under `ps::model` linked and passed 33 `lsof` tests on the baseline.

**Additional shared module.** Adding `winsys` to the isolated `ps`, `lsof` and `vmstat` sets exposed a separate error. It was first for `vmstat` and secondary to E0433 for the others. The registry declares it unconditionally (`lib.rs:118`), but the relevant calls are Windows-only (`winproc.rs:340-341,952`, `ps.rs:249-252`, `ps/collect.rs:255-272`, `vmstat.rs:1123-1124,1192`). Minimal Linux `vmstat` therefore builds without it.

```text
error[E0308]: mismatched types
   --> winsys.rs:539:9
expected `Option<u32>`, found `Result<u32, Error>`
```
