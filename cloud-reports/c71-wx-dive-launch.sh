#!/usr/bin/env bash
# Run from a WinuxCmd checkout. Pass a fresh output directory outside the tree.
# Only the two support crates go through Cargo. Each probe gets a new crate root.
set -eu
export LC_ALL=C
out=$(mkdir "${1:?specify a new output directory}" && realpath "$1")
src=$PWD/rust2/crates/winux-cmds/src
target=${2:-$(rustc -vV | sed -n 's/^host: //p')}
cargo build --manifest-path rust2/Cargo.toml --offline --locked -p winux-core -p winux-regex \
    --target "$target" --target-dir "$out/deps"
lib=$out/deps/$target/debug
flags=(--edition=2021 --target "$target" --error-format=short -L "dependency=$lib"
       --extern "winux_core=$lib/libwinux_core.rlib" --extern "winux_regex=$lib/libwinux_regex.rlib")
mkdir "$out/src"
ln -s "$src"/* "$out/src/"
ln -s "$src/../tests" "$out/tests"
for name in diff3 env install nice nohup patch sdiff sed split stdbuf time timeout watch xargs; do
    d=$out/$name
    mkdir "$d"
    root=$out/src/probe_$name.rs
    case "$name" in
        diff3|sdiff) extra="diff_engine fs_win fsutil glob gnuhelp" ;;
        env|nice)    extra=gnuhelp ;;
        install)     extra="fs_win fsutil glob gnuhelp modemap" ;;
        nohup)       extra="fs_win gnuhelp messages" ;;
        patch)       extra="fs_win fsutil glob" ;;
        sed|time)    extra="fs_win fsutil" ;;
        split)       extra="fs_win fsutil glob gnuhelp" ;;
        stdbuf)      extra="fs_win fsutil gnuhelp" ;;
        timeout|watch) extra="" ;;
        xargs)       extra="echo fs_win fsutil gnuhelp" ;;
    esac
    for m in argopt childproc $extra "$name"; do echo "pub mod $m;"; done >"$root"
    if [[ $name == install ]]; then echo '#[cfg(windows)] pub mod chown;' >>"$root"; fi
    if [[ $target == *-windows-* ]]; then
        # Cross-check type resolution only, without a Windows linker.
        rustc "${flags[@]}" --test --emit=metadata "$root" -o "$d/test.rmeta" >"$d/check.log" 2>&1 \
            && echo "$name metadata OK" || grep -m1 'error' "$d/check.log"
        continue
    fi
    if g++ -std=c++23 -fmodules-ts -Isrc -c "src/commands/$name.cpp" -o "$d/wrapper.o" >"$d/cpp.log" 2>&1; then
        echo "$name C++ OK"
    else
        echo "$name C++ $(grep -m1 'error:' "$d/cpp.log")"
    fi
    if rustc "${flags[@]}" --crate-type=rlib "$root" -o "$d/libprobe.rlib" >"$d/build.log" 2>&1; then
        echo "$name rlib OK"
        # A direct host for manual checks of paths not exercised by libtest.
        cat >"$d/applet.rs" <<RS
use winux_core::{run_contained, Ctx, Io, ProcessEnv};
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &ProcessEnv);
    let (mut i, mut o, mut e) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = Io::new(&mut i, &mut o, &mut e);
    let outcome = run_contained(probe::${name}::${name}_cmd, &args, &mut io, &ctx);
    std::process::exit(outcome.status() as i32);
}
RS
        rustc "${flags[@]}" --extern "probe=$d/libprobe.rlib" "$d/applet.rs" \
            -o "$d/applet" >"$d/host.log" 2>&1 && echo "$name host OK" || cat "$d/host.log"
    else
        echo "$name rlib $(grep -m1 error "$d/build.log")"
    fi
    if rustc "${flags[@]}" --test "$root" -o "$d/tests" >"$d/link.log" 2>&1; then
        (cd "$d" && timeout 120 ./tests "$name::" --test-threads=1 >tests.log 2>&1) || echo "$name test exit $?"
        grep 'test result:' "$d/tests.log" || tail "$d/tests.log"
    else
        echo "$name tests $(grep -m1 error "$d/link.log")"
    fi
done
