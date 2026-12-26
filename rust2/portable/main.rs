#[path = "../crates/winuxcmd-driver/src/direct.rs"]
mod direct;

fn main() {
    let argv: Vec<_> = std::env::args_os().skip(1).collect();
    // Unix shells already expanded unquoted patterns before exec.
    let host = winux_core::host::MapHost {
        expand_wildcards: !cfg!(unix),
        ..Default::default()
    };
    std::process::exit(direct::run_direct(&argv, &host));
}
