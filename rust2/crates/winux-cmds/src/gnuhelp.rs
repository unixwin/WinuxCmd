//! Shared GNU-shaped `--help` / `--version` text surface for the rust2
//! commands (#1488 help-surface wave).
//!
//! The differential gate (`rust2/gate/run-gate.sh`) compares the driver's
//! stdout byte-for-byte against the WSL coreutils 9.4 oracle for `strict`
//! rows, so the help/version text here is the probed oracle text, not the
//! WinuxCmd-branded product text: the product exe keeps the dispatcher's
//! sole `--help`/`--version` interception (REPLACEMENT-RECIPE.md), which
//! only ever shows the branded form. These helpers serve the standalone
//! driver and the in-process FFI path (`winuxcmd-driver --abi ...` shares
//! the same `dispatch`).
//!
//! Provenance: every body embedded next to a `gnuhelp::` call was captured
//! from `env <cmd> --help|--version` under WSL coreutils 9.4 (Ubuntu
//! 24.04, 2026-11-11) and stored under the gate probe artifacts
//! (`target/help-probe/gnu/`); the strict gate rows keep the bytes honest.

/// The GNU coreutils `--version` block: `<name> (GNU coreutils) 9.4`,
/// the GPLv3 copyright stanza and the per-command authors line.
pub fn coreutils_version(prog: &str, authors: &str) -> String {
    version_banner(prog, "GNU coreutils", authors)
}

/// The same block for the one coreutils program whose banner omits "GNU":
/// `dd (coreutils) 9.4` (probed `dd --version` under WSL coreutils 9.4).
pub fn coreutils_version_no_gnu(prog: &str, authors: &str) -> String {
    version_banner(prog, "coreutils", authors)
}

fn version_banner(prog: &str, package: &str, authors: &str) -> String {
    format!(
        "{prog} ({package}) 9.4\n\
         Copyright (C) 2023 Free Software Foundation, Inc.\n\
         License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
         This is free software: you are free to change and redistribute it.\n\
         There is NO WARRANTY, to the extent permitted by law.\n\
         \n\
         Written by {authors}.\n"
    )
}

/// The GNU diffutils `--version` block: `<name> (GNU diffutils) 3.10`,
/// the GPLv3 copyright stanza and the per-command authors line.
pub fn diffutils_version(prog: &str, authors: &str) -> String {
    format!(
        "{prog} (GNU diffutils) 3.10\n\
         Copyright (C) 2023 Free Software Foundation, Inc.\n\
         License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
         This is free software: you are free to change and redistribute it.\n\
         There is NO WARRANTY, to the extent permitted by law.\n\
         \n\
         Written by {authors}.\n"
    )
}

/// The GNU coreutils `--help` tail block. `info_node` is the texinfo
/// node name after `info '(coreutils) '` — usually `"<prog> invocation"`,
/// except the sha2 family which shares `sha2 utilities`.
pub fn footer(prog: &str, info_node: &str) -> String {
    format!(
        "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n\
         Report any translation bugs to <https://translationproject.org/team/>\n\
         Full documentation <https://www.gnu.org/software/coreutils/{prog}>\n\
         or available locally via: info '(coreutils) {info_node}'\n"
    )
}

/// `man --help`: the product's own usage block, unchanged from the pre-port
/// body. Unlike the coreutils commands, `man` is man-db's program and the
/// product has always documented its own option subset; the strict gate rows
/// for `man` are the option *errors*, not this block.
pub fn man_usage(ctx: &winux_core::Ctx) -> String {
    winux_core::i18n::text(
        ctx,
        "command.man.usage",
        "\
Usage: man [OPTION]... [COMMAND]...
Print the manual page for a WinuxCmd command.

  -l, --list          list all available commands
  -w, --where         print physical location of manual page
  -a, --all           display all matching manual pages
  -k, --apropos       search page names and descriptions
  -C, --config-file   use this user configuration file
  -d, --debug         emit debugging messages
  -7, --ascii         display ASCII translation of characters
  -P, --pager         use program PAGER to display output
  -V, --version       print program version
",
    )
}

/// `man --version` / `-V`: the product's branded block.
///
/// Printing `man 2.12.0` would be a false claim about which program this is —
/// it is man-db's version, and the product is not man-db. So the block is
/// WinuxCmd-branded and the version row is `win`, by design.
pub fn man_version(ctx: &winux_core::Ctx) -> String {
    winux_core::i18n::text(
        ctx,
        "command.man.version",
        "man (WinuxCmd) 1.2.4\nCopyright (C) 2026 WinuxCmd contributors.\n\
         This is free software; see the source for copying conditions.\n\
         There is NO warranty; not even for MERCHANTABILITY or FITNESS FOR A\n\
         PARTICULAR PURPOSE.\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_block_shape() {
        let v = coreutils_version("whoami", "Richard Mlynarik");
        assert!(v.starts_with("whoami (GNU coreutils) 9.4\n"));
        assert!(v.contains("Copyright (C) 2023 Free Software Foundation, Inc.\n"));
        assert!(v.ends_with("Written by Richard Mlynarik.\n"));
    }

    #[test]
    fn diffutils_version_block_shape() {
        let v = diffutils_version("diff3", "Randy Smith");
        assert!(v.starts_with("diff3 (GNU diffutils) 3.10\n"));
        assert!(v.contains("Copyright (C) 2023 Free Software Foundation, Inc.\n"));
        assert!(v.ends_with("Written by Randy Smith.\n"));
    }

    #[test]
    fn footer_block_shape() {
        let f = footer("tac", "tac invocation");
        assert!(f.starts_with("GNU coreutils online help:"));
        assert!(f.contains("Full documentation <https://www.gnu.org/software/coreutils/tac>\n"));
        assert!(f.ends_with("info '(coreutils) tac invocation'\n"));
    }
}
