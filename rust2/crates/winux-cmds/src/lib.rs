//! winux-cmds: the WinuxCmd 2.0 command library (#1488).
//!
//! Every command is a [`CmdFn`]: `fn(args: &[OsString], io: &mut Io, ctx:
//! &Ctx) -> CmdResult` — explicit IO handles, explicit env/cwd, the host's
//! stream facts through `ctx.host`, no process globals, a status code
//! returned instead of exit().
//!
//! [`run`] is THE entry point (#1998): the CLI driver, a Rust host that
//! links this crate (niu), and the thin C shell serving winuxcmd.exe's C++
//! host (winuxcmd-ffi) all dispatch through it, so a command behaves the
//! same on every surface. It looks the name up in [`registry`] and runs the
//! function under the boundary contract ([`winux_core::run_contained`]).

pub mod arch;
pub mod argopt;
pub mod b64core;
pub mod basename;
pub mod basenc;
pub mod bre;
pub mod canon;
pub mod cat;
pub mod chcon;
pub mod chgrp;
pub mod childproc;
pub mod chmod;
pub mod chown;
pub mod cksum;
pub mod cp;
pub mod csplit;
pub mod cut;

pub mod date;
pub mod df;
pub mod digest;
pub mod digestsum;
pub mod dirname;
pub mod du;
pub mod echo;
pub mod expand;
pub mod expr;
pub mod factor;
pub mod file;
pub mod find;

pub mod fmt;
pub mod fold;
pub mod fs_win;
pub mod fsutil;
pub mod getconf;
pub mod glob;
pub mod gnuhelp;
pub mod grep;
pub mod groups;
pub mod head;

pub mod hostid;
pub mod hostname;
pub mod id;
pub mod join;
pub mod ln;
pub mod ls;
pub mod lsof;
pub mod messages;
pub mod mkdir;
pub mod mkfifo;
pub mod mknod;
pub mod mktemp;
pub mod modemap;
pub mod mv;
pub mod nice;
pub mod nohup;

pub mod nproc;
pub mod numfmt;
pub mod od;

pub mod paste;
pub mod pathchk;
pub mod pinky;
pub mod printenv;
pub mod ps;
pub mod ptx;
pub mod pwd;
pub mod readlink;
pub mod realpath;
pub mod rev;
pub mod rm;
pub mod rmdir;
pub mod runcon;
pub mod sed;
pub mod seq;
pub mod shuf;
pub mod sleep;
pub mod sort;
pub mod stat;
pub mod sum;
pub mod sync;
pub mod tac;
pub mod tail;
pub mod tee;
pub mod test_cmd;
pub mod timeout;
pub mod touch;
pub mod tr;

pub mod truefalse;
pub mod truncate;
pub mod tsort;
pub mod tty;
pub mod uname;
pub mod unexpand;
pub mod uniq;
pub mod unlink;
pub mod users;
#[cfg(target_os = "linux")]
mod utmp;
pub mod who;
pub mod whoami;
pub mod winproc;
pub mod winsys;
pub mod xargs;
pub mod cal;
pub mod chattr;
pub mod col;
pub mod column;
pub mod col_unicode;
pub mod comm;
pub mod cpio;
pub mod cygpath;
pub mod dd;
pub mod diff;
pub mod diff3;
pub mod diff_engine;
pub mod dir;
pub mod dircolors;
pub mod env;
pub mod free;
pub mod getopt;
pub mod getfacl;
pub mod hexdump;
pub mod hmac256;
pub mod infocmp;
pub mod ldd;
pub mod line_endings;
pub mod less;
mod pager_key;
pub mod kill;
pub mod killall;
pub mod locate;
pub mod locale;
pub mod look;
pub mod logname;
pub mod logger;
pub mod man;
pub mod mkpasswd;
pub mod mpicalc;
pub mod more;
pub mod namei;
pub mod nl;
pub mod patch;
pub mod pgrep;
pub mod pr;
pub mod pldd;
pub mod pkill;
pub mod procps_select;
pub mod printf;
pub mod regtool;
pub mod sdiff;
pub mod shred;
pub mod stdbuf;
pub mod strings;
pub mod stty;
pub mod time;
pub mod top;
pub mod tree;
pub mod tzset;
pub mod updatedb;
pub mod wc;
pub mod w;
pub mod watch;
pub mod which;
pub mod whereis;
pub mod wincon;
pub mod xxd;
pub mod yes;
pub mod renice;
pub mod pidof;
pub mod clear;
pub mod reset;
pub mod uptime;
pub mod vmstat;
pub mod toe;
pub mod envsubst;
pub mod install;
pub mod chroot;
pub mod split;
pub mod cmp;

#[cfg(test)]
mod run_tests;

use std::ffi::OsString;

pub use winux_core::{CmdFn, Outcome};
use winux_core::{Ctx, Io};

/// The command table: one row per command name (the run_tests guard keeps
/// it that way), in registration-wave order.
static REGISTRY: &[(&str, CmdFn)] = &[
    ("sync", sync::sync_cmd),
    ("true", truefalse::true_cmd),
    ("false", truefalse::false_cmd),
    ("test", test_cmd::test_cmd),
    ("[", test_cmd::bracket_cmd),
    ("basename", basename::basename_cmd),
    ("cat", cat::cat_cmd),
    ("dirname", dirname::dirname_cmd),
    ("printenv", printenv::printenv_cmd),
    ("ps", ps::ps_cmd),
    ("pwd", pwd::pwd_cmd),
    ("mkdir", mkdir::mkdir_cmd),
    ("rm", rm::rm_cmd),
    ("rmdir", rmdir::rmdir_cmd),
    ("readlink", readlink::readlink_cmd),
    ("realpath", realpath::realpath_cmd),
    ("chmod", chmod::chmod_cmd),
    ("chown", chown::chown_cmd),
    ("cp", cp::cp_cmd),
    ("mv", mv::mv_cmd),
    ("df", df::df_cmd),
    ("base64", basenc::base64_cmd),
    ("base32", basenc::base32_cmd),
    ("whoami", whoami::whoami_cmd),
    ("nproc", nproc::nproc_cmd),
    // wave2 completion (#1488 help-surface wave): these four modules
    // shipped unregistered on main — their gate tables ran 22 FAIL
    // (driver rc 127 vs cpp rc 0) because dispatch could not find them.
    ("getconf", getconf::getconf_cmd),
    ("hostname", hostname::hostname_cmd),
    ("id", id::id_cmd),
    ("uname", uname::uname_cmd),
    ("unlink", unlink::unlink_cmd),
    ("sleep", sleep::sleep_cmd),
    ("sort", sort::sort_cmd),
    ("tac", tac::tac_cmd),
    ("truncate", truncate::truncate_cmd),
    ("b2sum", digestsum::b2sum_cmd),
    ("sha224sum", digestsum::sha224sum_cmd),
    ("sha384sum", digestsum::sha384sum_cmd),
    // wave6 (#1488): completes the *sum digest family (md5sum/sha1sum
    // via the new digest.rs primitives; sha256sum/sha512sum reuse the
    // wave2 SHA-2 cores).
    ("md5sum", digestsum::md5sum_cmd),
    ("sha1sum", digestsum::sha1sum_cmd),
    ("sha256sum", digestsum::sha256sum_cmd),
    ("sha512sum", digestsum::sha512sum_cmd),
    // wave6 (#1488): simple text/applet family
    ("echo", echo::echo_cmd),
    ("rev", rev::rev_cmd),
    ("factor", factor::factor_cmd),
    ("arch", arch::arch_cmd),
    ("groups", groups::groups_cmd),
    // wave3a (#1488): alphabetical insertions
    ("fmt", fmt::fmt_cmd),
    ("fold", fold::fold_cmd),
    ("paste", paste::paste_cmd),
    ("seq", seq::seq_cmd),
    ("tee", tee::tee_cmd),
    ("stat", stat::stat_cmd),
    ("touch", touch::touch_cmd),
    ("ln", ln::ln_cmd),
    ("join", join::join_cmd),
    ("tsort", tsort::tsort_cmd),
    ("hostid", hostid::hostid_cmd),
    ("users", users::users_cmd),
    ("timeout", timeout::timeout_cmd),
    ("expand", expand::expand_cmd),
    ("unexpand", unexpand::unexpand_cmd),
    ("uniq", uniq::uniq_cmd),
    ("numfmt", numfmt::numfmt_cmd),
    // wave4a (#1488): alphabetical insertions
    ("head", head::head_cmd),
    ("tail", tail::tail_cmd),
    ("cut", cut::cut_cmd),
    ("tr", tr::tr_cmd),
    ("od", od::od_cmd),
    ("sum", sum::sum_cmd),
    ("mktemp", mktemp::mktemp_cmd),
    ("nice", nice::nice_cmd),
    // #1587: nohup lands with its spawn family — it shares the
    // childproc resolver with timeout (same non-PE child surface).
    // wave4b (#1488; factor and groups are registered with wave6 above)
    ("pathchk", pathchk::pathchk_cmd),
    ("csplit", csplit::csplit_cmd),
    ("shuf", shuf::shuf_cmd),
    ("ptx", ptx::ptx_cmd),
    ("nohup", nohup::nohup_cmd),
    ("who", who::who_cmd),
    // wave5 (#1488)
    ("tty", tty::tty_cmd),
    ("mkfifo", mkfifo::mkfifo_cmd),
    ("mknod", mknod::mknod_cmd),
    ("chgrp", chgrp::chgrp_cmd),
    ("chcon", chcon::chcon_cmd),
    ("runcon", runcon::runcon_cmd),
    ("cksum", cksum::cksum_cmd),
    ("date", date::date_cmd),
    ("du", du::du_cmd),
    ("pinky", pinky::pinky_cmd),
    // #1488 find lane: GNU findutils 4.9 find
    ("find", find::find_cmd),
    // #1504 wave-J: GNU 9.4 ls on the 1.x Windows value model
    // (reparse SYMLINK/MOUNT_POINT/LX tags, junction identity,
    // FSCTL_GET_REPARSE_POINT targets, synthesized permission strings,
    // no exec bit).
    ("lsof", lsof::lsof_cmd),
    ("ls", ls::ls_cmd),
    // #1488: GNU findutils 4.9 xargs (shared childproc spawner family)
    ("xargs", xargs::xargs_cmd),
    // sed lane (#1488): GNU sed 4.9 on winux-regex
    ("sed", sed::sed_cmd),
    // #1488 grep wave: BRE/ERE via winux-regex; -P stays on the C++
    // PCRE2 path (the wired dispatcher routes it before this library).
    ("grep", grep::grep_cmd),
    ("egrep", grep::egrep_cmd),
    ("fgrep", grep::fgrep_cmd),
    ("expr", expr::expr_cmd),
    ("time", time::time_cmd),
    ("cal", cal::cal_cmd),
    ("dir", dir::dir_cmd),
    ("dircolors", dircolors::dircolors_cmd),
    ("vdir", dir::vdir_cmd),
    ("vmstat", vmstat::vmstat_cmd),
    ("regtool", regtool::regtool_cmd),
    ("cpio", cpio::cpio_cmd),
    ("basenc", basenc::basenc_cmd),
    ("getopt", getopt::getopt_cmd),
    ("updatedb", updatedb::updatedb_cmd),
    ("env", env::env_cmd),
    ("free", free::free_cmd),
    ("patch", patch::patch_cmd),
    ("stdbuf", stdbuf::stdbuf_cmd),
    ("man", man::man_cmd),
    ("stty", stty::stty_cmd),
    ("top", top::top_cmd),
    ("locate", locate::locate_cmd),
    ("look", look::look_cmd),
    ("logname", logname::logname_cmd),
    ("logger", logger::logger_cmd),
    ("dos2unix", line_endings::dos2unix_cmd),
    ("d2u", line_endings::d2u_cmd),
    ("unix2dos", line_endings::unix2dos_cmd),
    ("u2d", line_endings::u2d_cmd),
    ("killall", killall::killall_cmd),
    ("wc", wc::wc_cmd),
    ("w", w::w_cmd),
    ("watch", watch::watch_cmd),
    ("which", which::which_cmd),
    ("whereis", whereis::whereis_cmd),
    ("namei", namei::namei_cmd),
    ("getfacl", getfacl::getfacl_cmd),
    ("chattr", chattr::chattr_cmd),
    ("lsattr", chattr::lsattr_cmd),
    ("ldd", ldd::ldd_cmd),
    ("infocmp", infocmp::infocmp_cmd),
    ("tput", infocmp::tput_cmd),
    ("hmac256", hmac256::hmac256_cmd),
    ("hexdump", hexdump::hexdump_cmd),
    ("cygpath", cygpath::cygpath_cmd),
    ("tree", tree::tree_cmd),
    ("mpicalc", mpicalc::mpicalc_cmd),
    ("nl", nl::nl_cmd),
    ("shred", shred::shred_cmd),
    ("cmp", cmp::cmp_cmd),
    ("pr", pr::pr_cmd),
    ("tzset", tzset::tzset_cmd),
    ("mkgroup", mkpasswd::mkgroup_cmd),
    ("mkpasswd", mkpasswd::mkpasswd_cmd),
    ("col", col::col_cmd),
    ("comm", comm::comm_cmd),
    ("dd", dd::dd_cmd),
    ("pgrep", pgrep::pgrep_cmd),
    ("pldd", pldd::pldd_cmd),
    ("pkill", pkill::pkill_cmd),
    ("xxd", xxd::xxd_cmd),
    ("strings", strings::strings_cmd),
    ("printf", printf::printf_cmd),
    ("more", more::more_cmd),
    ("less", less::less_cmd),
    ("locale", locale::locale_cmd),
    ("sdiff", sdiff::sdiff_cmd),
    ("diff", diff::diff_cmd),
    ("diff3", diff3::diff3_cmd),
    ("yes", yes::yes_cmd),
    ("renice", renice::renice_cmd),
    ("pidof", pidof::pidof_cmd),
    ("clear", clear::clear_cmd),
    ("reset", reset::reset_cmd),
    ("uptime", uptime::uptime_cmd),
    ("toe", toe::toe_cmd),
    ("tic", toe::tic_cmd),
    ("envsubst", envsubst::envsubst_cmd),
    ("install", install::install_cmd),
    ("chroot", chroot::chroot_cmd),
    ("split", split::split_cmd),
    ("kill", kill::kill_cmd),
    ("column", column::column_cmd),
    ("file", file::file_cmd),
];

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
