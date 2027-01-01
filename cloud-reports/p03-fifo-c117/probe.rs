// Standalone Linux host for the two Rust registry entries. The imported
// modules come from one git revision, including its own FIFO backend.
#![allow(dead_code, unused_imports)]

mod argopt;
mod fs_win;
mod fsutil;
mod gnuhelp;
mod messages;
mod mkfifo;
mod mknod;

use std::io;
use std::process::ExitCode;
use winux_core::{run_contained, CmdFn, Ctx, Io, ProcessEnv};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let cmd: CmdFn = match args.first().and_then(|s| s.to_str()) {
        Some("mkfifo") => mkfifo::mkfifo_cmd,
        Some("mknod") => mknod::mknod_cmd,
        _ => return 127.into(),
    };
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &ProcessEnv);
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();
    let mut io = Io::new(&mut input, &mut out, &mut err);
    (run_contained(cmd, &args[1..], &mut io, &ctx).status() as u8).into()
}
