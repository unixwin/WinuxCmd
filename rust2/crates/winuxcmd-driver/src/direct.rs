use std::io::Write;
use winux_core::host::HostServices;
use winux_core::{Ctx, Io, ProcessEnv};

/// Default gate path: the canonical entry, process stdio injected as-is
/// and the caller answering for it.
pub(crate) fn run_direct(argv: &[std::ffi::OsString], host: &dyn HostServices) -> i32 {
    if argv.is_empty() {
        eprintln!("winuxcmd-driver: missing command name");
        return 2;
    }
    let name = argv[0].to_string_lossy().into_owned();

    let env = ProcessEnv;
    let cwd = std::env::current_dir().unwrap_or_default();
    let ctx = Ctx::with_host(cwd, &env, host);

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let mut stdin_lock = stdin.lock();
    let mut stdout_lock = stdout.lock();
    let mut stderr_lock = stderr.lock();
    let mut io = Io::new(&mut stdin_lock, &mut stdout_lock, &mut stderr_lock);

    let status = match winux_cmds::run(&name, &argv[1..], &mut io, &ctx) {
        Some(outcome) => outcome.status() as i32,
        None => {
            let _ = writeln!(stderr_lock, "winuxcmd-driver: unknown command: {name}");
            127
        }
    };
    let _ = stdout_lock.flush();
    let _ = stderr_lock.flush();
    status
}
