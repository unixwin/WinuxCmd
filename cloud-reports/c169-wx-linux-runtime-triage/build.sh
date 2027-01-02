#!/bin/sh
# Run from any directory. Use an empty output directory outside the repository.
set -eu
here=$(CDPATH='' cd -- "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=${1:?pass an empty output directory}
mkdir -p "$out"
out=$(cd "$out" && pwd)
mkdir "$out/host"
cat > "$out/host/Cargo.toml" <<EOF
[workspace]
[package]
name = "probe"
version = "0.0.0"
edition = "2021"
[dependencies]
winux-core = { path = "$root/rust2/crates/winux-core" }
winux-cmds = { path = "$root/rust2/crates/winux-cmds" }
[[bin]]
name = "probe"
path = "$here/probe.rs"
EOF
export CARGO_TARGET_DIR="$out/target"
cargo build --offline --locked --manifest-path "$root/rust2/Cargo.toml" -p winuxcmd-driver
cargo build --offline --manifest-path "$out/host/Cargo.toml"
