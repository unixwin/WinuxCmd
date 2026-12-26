#[path = "../crates/winuxcmd-driver/src/direct.rs"]
mod direct;

fn main() {
    let argv: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(direct::run_direct(&argv, &winux_core::host::EmptyHost));
}
