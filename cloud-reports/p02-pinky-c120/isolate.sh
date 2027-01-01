#!/usr/bin/env bash
# From the repository root, prepare two standalone Linux pinky test hosts.
set -euo pipefail
out=$(realpath "${1:?supply a scratch directory}")
base=5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f
candidate=0e200a882b1c90c79486362a3424c930654fba8c
src=rust2/crates/winux-cmds/src
git diff --exit-code "$base" -- rust2/crates/winux-core PROJECT_VERSION
git diff --exit-code "$base" "$candidate" -- rust2/crates/winux-core PROJECT_VERSION
mkdir -p "$out"

for side in main c120; do
    rev=$base
    if [[ $side == c120 ]]; then rev=$candidate; fi
    dir="$out/$side"
    mkdir "$dir"
    mkdir "$dir/src"
    for module in argopt fs_win gnuhelp pinky winsys; do
        git show "$rev:$src/$module.rs" > "$dir/src/$module.rs"
    done
    # E0308 at winsys.rs:539. Only this unused CPU helper changes, in scratch.
    sed -i 's/available_parallelism()\.map(/available_parallelism().ok().map(/' "$dir/src/winsys.rs"
    cat > "$dir/Cargo.toml" <<TOML
[package]
name = "pinky"
version = "0.1.0"
edition = "2021"
[dependencies]
winux-core = {path = "$PWD/rust2/crates/winux-core"}
TOML
    if [[ $side == c120 ]]; then
        mkdir "$dir/src/pinky"
        git show "$rev:$src/pinky/linux.rs" > "$dir/src/pinky/linux.rs"
        echo 'libc = "=0.2.192"' >> "$dir/Cargo.toml"
    fi
    cat > "$dir/src/main.rs" <<'RS'
#![allow(dead_code, unused_imports)]
mod argopt;
mod fs_win;
mod gnuhelp;
mod pinky;
mod winsys;

fn main() {
    use winux_core::{run_contained, Ctx, Io, ProcessEnv};
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &ProcessEnv);
    let (mut input, mut out, mut err) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = Io::new(&mut input, &mut out, &mut err);
    std::process::exit(run_contained(pinky::pinky_cmd, &args, &mut io, &ctx).status() as i32);
}
RS
    cargo build --manifest-path "$dir/Cargo.toml" --target-dir "$dir/target"
    cargo test --manifest-path "$dir/Cargo.toml" --target-dir "$dir/target" --locked pinky::
    cp "$dir/target/debug/pinky" "$out/pinky-$side"
done
