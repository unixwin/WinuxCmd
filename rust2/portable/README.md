# Portable Rust smoke host

From this directory, with Cargo and the host Rust standard library installed:

```sh
cargo build --locked
printf 'one\ntwo\n' | cargo run --locked -- head -n 1
printf 'a:b\n' | cargo run --locked -- cut -d: -f2
cargo test --locked
```

This standalone workspace selects two existing modules and their helpers.
It shares the library dispatch and the driver's direct entry, using
`MapHost` for non-interactive input. No ABI modes or terminal metadata
are provided. Use the regular workspace for the full driver and Windows
build. No installation or PATH changes are needed.

On Unix the smoke host disables automatic wildcard expansion through
`HostServices::expand_wildcards`. Shell expansion is already complete.
Rust callers using the default host still opt into Windows-style globbing.
Unix reads resolve native filenames against the injected cwd. Diagnostic
text can still replace non-UTF-8 bytes. Windows drive and UNC tests run
on Windows. The current cut implementation buffers each input in full.
