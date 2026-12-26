//! Small crate root for rust2/portable only. The shipping registry stays in lib.rs.
pub mod argopt;
pub mod cut;
mod dispatch;
pub mod fs_win;
pub mod fsutil;
pub mod glob;
pub mod gnuhelp;
pub mod head;

pub use dispatch::{lookup, registry, run, CmdFn, Outcome};

static REGISTRY: &[(&str, CmdFn)] = &[("head", head::head_cmd), ("cut", cut::cut_cmd)];
