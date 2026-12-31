// Linux pipe host for the report. Link only the registry entries under test
// and their dependencies. Keep all path resolution and I/O in the applets.
#![allow(dead_code)]
use std::io::{self, Write};
use winux_core::{run_contained, CmdFn, Ctx, Io, ProcessEnv};

#[path = "../../../rust2/crates/winux-cmds/src/argopt.rs"]
mod argopt;
#[path = "../../../rust2/crates/winux-cmds/src/b64core.rs"]
mod b64core;
#[path = "../../../rust2/crates/winux-cmds/src/basenc.rs"]
mod basenc;
#[path = "../../../rust2/crates/winux-cmds/src/cksum.rs"]
mod cksum;
#[path = "../../../rust2/crates/winux-cmds/src/digest.rs"]
mod digest;
#[path = "../../../rust2/crates/winux-cmds/src/digestsum.rs"]
mod digestsum;
#[path = "../../../rust2/crates/winux-cmds/src/fs_win.rs"]
mod fs_win;
#[path = "../../../rust2/crates/winux-cmds/src/fsutil.rs"]
mod fsutil;
#[path = "../../../rust2/crates/winux-cmds/src/glob.rs"]
mod glob;
#[path = "../../../rust2/crates/winux-cmds/src/gnuhelp.rs"]
mod gnuhelp;
#[path = "../../../rust2/crates/winux-cmds/src/hexdump.rs"]
mod hexdump;
#[path = "../../../rust2/crates/winux-cmds/src/messages.rs"]
mod messages;
#[path = "../../../rust2/crates/winux-cmds/src/od.rs"]
mod od;
#[path = "../../../rust2/crates/winux-cmds/src/sum.rs"]
mod sum;
#[path = "../../../rust2/crates/winux-cmds/src/xxd.rs"]
mod xxd;

fn main() {
    let mut argv = std::env::args_os().skip(1);
    let name = argv.next().expect("missing applet");
    let cmd: CmdFn = match name.to_str().unwrap() {
        "md5sum" => digestsum::md5sum_cmd,
        "sha1sum" => digestsum::sha1sum_cmd,
        "sha224sum" => digestsum::sha224sum_cmd,
        "sha256sum" => digestsum::sha256sum_cmd,
        "sha384sum" => digestsum::sha384sum_cmd,
        "sha512sum" => digestsum::sha512sum_cmd,
        "b2sum" => digestsum::b2sum_cmd,
        "cksum" => cksum::cksum_cmd,
        "sum" => sum::sum_cmd,
        "base32" => basenc::base32_cmd,
        "base64" => basenc::base64_cmd,
        "basenc" => basenc::basenc_cmd,
        "od" => od::od_cmd,
        "hexdump" => hexdump::hexdump_cmd,
        "xxd" => xxd::xxd_cmd,
        _ => panic!("unknown applet"),
    };
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &ProcessEnv);
    let (mut input, mut out, mut err) =
        (io::stdin().lock(), io::stdout().lock(), io::stderr().lock());
    let mut streams = Io::new(&mut input, &mut out, &mut err);
    let status = run_contained(cmd, &argv.collect::<Vec<_>>(), &mut streams, &ctx).status();
    out.flush().unwrap();
    err.flush().unwrap();
    std::process::exit(status as i32);
}
