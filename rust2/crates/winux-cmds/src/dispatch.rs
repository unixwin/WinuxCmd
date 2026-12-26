use super::REGISTRY;
use std::ffi::OsString;

pub use winux_core::{CmdFn, Outcome};
use winux_core::{Ctx, Io};

/// Every library command by name: one row per name, registration order.
pub fn registry() -> &'static [(&'static str, CmdFn)] {
    REGISTRY
}

/// The library function registered under `name`.
pub fn lookup(name: &str) -> Option<CmdFn> {
    REGISTRY
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, cmd)| cmd)
}

/// Run library command `name` — the canonical entry every host uses
/// (#1998).
///
/// The caller supplies everything the command sees: `args` (argv[0] not
/// included), the injected [`Io`] handles, and the [`Ctx`] (cwd, env, and
/// the host that answers for those handles — terminal classes, the stdin
/// class, the stdout retiming face). The run is contained
/// ([`winux_core::run_contained`]): a broken downstream pipe is
/// [`Outcome::status`] 141 (`SIGPIPE`), any other broken handle or a panic is
/// 125, and panics never unwind into the caller. Flushing the
/// writers stays with the caller.
///
/// `None` when `name` is not a library command: the caller decides the
/// "command not found" behavior (the CLI driver: 127; the C shell: 125) —
/// the library has no opinion.
pub fn run(name: &str, args: &[OsString], io: &mut Io, ctx: &Ctx) -> Option<Outcome> {
    lookup(name).map(|cmd| winux_core::run_contained(cmd, args, io, ctx))
}
