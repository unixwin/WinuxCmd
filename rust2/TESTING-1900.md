# VFS acceptance checks (Refs #1900)

Run from `rust2` on this branch.

- `cargo test --offline -p winux-core --test paths1900` checks file operations, shell leaf selection and temporary directory mapping. The candidate passed two checks on Linux. The TMPDIR spelling comparison remains red. Use an unused Q drive for the synthetic paths.
- On Windows, run `cargo test --offline -p winux-cmds --test dispatch1900` for the mkdir, tee, head and cat round trip. This test was type-checked for x86_64-pc-windows-msvc only.
