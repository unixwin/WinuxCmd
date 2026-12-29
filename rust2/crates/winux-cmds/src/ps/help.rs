//! procps-ng 4.0.4 `ps` help (help.c do_help) and version (parser.c
//! display_ps_version). Each section is one catalog string so a locale can
//! translate it whole.

use super::parse::Section;
use winux_core::{i18n, Ctx};

const HEAD: &str = "\nUsage:\n ps [options]\n";

const SIMPLE: &str = "\
\nBasic options:
 -A, -e               all processes
 -a                   all with tty, except session leaders
  a                   all with tty, including other users
 -d                   all except session leaders
 -N, --deselect       negate selection
  r                   only running processes
  T                   all processes on this terminal
  x                   processes without controlling ttys
";

const LIST: &str = "\
\nSelection by list:
 -C <command>         command name
 -G, --Group <GID>    real group id or name
 -g, --group <group>  session or effective group name
 -p, p, --pid <PID>   process id
        --ppid <PID>  parent process id
 -q, q, --quick-pid <PID>
                      process id (quick mode)
 -s, --sid <session>  session id
 -t, t, --tty <tty>   terminal
 -u, U, --user <UID>  effective user id or name
 -U, --User <UID>     real user id or name

  The selection options take as their argument either:
    a comma-separated list e.g. '-u root,nobody' or
    a blank-separated list e.g. '-p 123 4567'
";

const OUTPUT: &str = "\
\nOutput formats:
 -D <format>          date format for lstart
 -F                   extra full
 -f                   full-format, including command lines
  f, --forest         ascii art process tree
 -H                   show process hierarchy
 -j                   jobs format
  j                   BSD job control format
 -l                   long format
  l                   BSD long format
 -M, Z                add security data (for SELinux)
 -O <format>          preloaded with default columns
  O <format>          as -O, with BSD personality
 -o, o, --format <format>
                      user-defined format
  -P                  add psr column
  s                   signal format
  u                   user-oriented format
  v                   virtual memory format
  X                   register format
 -y                   do not show flags, show rss vs. addr (used with -l)
     --context        display security context (for SELinux)
     --headers        repeat header lines, one per page
     --no-headers     do not print header at all
     --cols, --columns, --width <num>
                      set screen width
     --rows, --lines <num>
                      set screen height
     --signames       display signal masks using signal names
";

const THREADS: &str = "\
\nShow threads:
  H                   as if they were processes
 -L                   possibly with LWP and NLWP columns
 -m, m                after processes
 -T                   possibly with SPID column
";

const MISC: &str = "\
\nMiscellaneous options:
 -c                   show scheduling class with -l option
  c                   show true command name
  e                   show the environment after command
  k,    --sort        specify sort order as: [+|-]key[,[+|-]key[,...]]
  L                   show format specifiers
  n                   display numeric uid and wchan
  S,    --cumulative  include some dead child process data
 -y                   do not show flags, show rss (only with -l)
 -V, V, --version     display version information and exit
 -w, w                unlimited output width

        --help <simple|list|output|threads|misc|all>
                      display help and exit
";

const DEFAULT_TAIL: &str = "\
\n Try 'ps --help <simple|list|output|threads|misc|all>'
  or 'ps --help <s|l|o|t|m|a>'
 for additional help text.
";

const MAN_TAIL: &str = "\nFor more details see ps(1).\n";

/// WinuxCmd's Windows notes (the -W listing face of niubash#993 S5).
const WINDOWS: &str = "\
\nWindows:
 -W, --windows        all Windows processes in the Cygwin listing face
";

/// The help text for one section (do_help).
pub fn help_text(ctx: &Ctx, section: Section) -> String {
    let mut out = i18n::text(ctx, "command.ps.help.usage", HEAD);
    let all = section == Section::All;
    if section == Section::Simple || all {
        out.push_str(&i18n::text(ctx, "command.ps.help.simple", SIMPLE));
    }
    if section == Section::List || all {
        out.push_str(&i18n::text(ctx, "command.ps.help.list", LIST));
    }
    if section == Section::Output || all {
        out.push_str(&i18n::text(ctx, "command.ps.help.output", OUTPUT));
    }
    if section == Section::Threads || all {
        out.push_str(&i18n::text(ctx, "command.ps.help.threads", THREADS));
    }
    if section == Section::Misc || all {
        out.push_str(&i18n::text(ctx, "command.ps.help.misc", MISC));
    }
    // Keep the opt-in WINPID face discoverable from bare --help too.
    if matches!(section, Section::Default | Section::Misc) || all {
        out.push_str(&i18n::text(ctx, "command.ps.help.windows", WINDOWS));
    }
    if section == Section::Default {
        out.push_str(&i18n::text(
            ctx,
            "command.ps.help.default_tail",
            DEFAULT_TAIL,
        ));
    }
    out.push_str(&i18n::text(ctx, "command.ps.help.man_tail", MAN_TAIL));
    out
}

/// `ps from procps-ng 4.0.4` (PROCPS_NG_VERSION).
pub const VERSION: &str = "ps from procps-ng 4.0.4\n";
