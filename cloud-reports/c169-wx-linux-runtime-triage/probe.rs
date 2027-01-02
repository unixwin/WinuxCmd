// Standalone caller of the public C130 library. No test binary or source patch.
use std::io::{stderr, stdin, stdout};
use winux_cmds::{childproc, cp::winfs};
use winux_core::{test_support::ScratchCtx, Ctx, Io, MapEnv, ProcessEnv};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap();
    match args[0].as_str() {
        "posix" => println!("{}", ScratchCtx::new("probe").posix()),
        "times" => println!(
            "{:?}",
            winux_cmds::fs_win::set_file_times(
                &Ctx::new(cwd, &ProcessEnv),
                "a",
                None,
                None,
                Some(winux_cmds::fs_win::FileTime::from_epoch(1000000000, 0)),
                false,
                false
            )
        ),
        "tmp" => println!("{:?}", winux_core::path::tmp_base(&MapEnv::new())),
        "exec" => {
            let ctx = Ctx::new(cwd, &ProcessEnv);
            println!("{:?}", childproc::resolve_child("./img.bin", &ctx));
            println!(
                "{:?}",
                childproc::resolve_execvp_sh_fallback("./hook", &ctx)
            );
        }
        "drive" => {
            for path in [r"C:\", r"Q:\", r"T:\sandbox\root"] {
                println!(
                    "{path:?} absolute={}",
                    std::path::Path::new(path).is_absolute()
                );
            }
            let seg = "a".repeat(260);
            for path in [format!(r"C:\{seg}/"), format!(r"\\server\share\{seg}\")] {
                println!("unchanged={}", winfs::extended_path(&path) == path);
            }
        }
        "long" => {
            let p = cwd.join(&args[1]);
            let api = winfs::extended_path(p.to_str().unwrap());
            println!(
                "native={} api_absolute={} error={:?}",
                p.is_file(),
                std::path::Path::new(&api).is_absolute(),
                std::fs::metadata(api).err().and_then(|e| e.raw_os_error())
            );
        }
        "ctx" => {
            let ctx = Ctx::new(cwd.join("logical"), &ProcessEnv);
            let mut input = stdin();
            let mut output = stdout();
            let mut error = stderr();
            let mut io = Io::new(&mut input, &mut output, &mut error);
            let argv = args[2..].iter().map(Into::into).collect::<Vec<_>>();
            let result = winux_cmds::run(&args[1], &argv, &mut io, &ctx).unwrap();
            std::process::exit(result.status() as i32);
        }
        _ => panic!("unknown probe"),
    }
}
