# Portable Rust smoke host

From this directory, with Cargo and the host Rust standard library installed:

```sh
cargo build --locked
printf 'one\ntwo\n' | cargo run --locked -- head -n 1
printf 'a:b\n' | cargo run --locked -- cut -d: -f2
cargo test --locked --test smoke
```

This standalone workspace selects two existing modules and their helpers.
It shares the library dispatch and the driver's direct entry, using
`EmptyHost` for non-interactive input. No ABI modes or terminal metadata
are provided. Use the regular workspace for the full driver and Windows
build. No installation or PATH changes are needed.

The integration tests check injected binary IO and working directory.
`cargo test --locked --lib` also runs the original modules' unit tests,
including Windows drive and shell namespace assumptions that fail on
Linux (see #2236 for host testing context). File operands still use the
existing path and glob rules. The current cut implementation buffers
each input in full.
