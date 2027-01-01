//! `uname` — GNU option grammar and field order. Linux reads uname(2);
//! Windows follows the 1.x C++ applet (src/commands/uname.cpp).

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('a'),
        long: "all",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "kernel-name",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "nodename",
        takes_value: false,
    },
    OptSpec {
        short: Some('r'),
        long: "kernel-release",
        takes_value: false,
    },
    OptSpec {
        short: Some('v'),
        long: "kernel-version",
        takes_value: false,
    },
    OptSpec {
        short: Some('m'),
        long: "machine",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "processor",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "hardware-platform",
        takes_value: false,
    },
    OptSpec {
        short: Some('o'),
        long: "operating-system",
        takes_value: false,
    },
    // obsolescent aliases GNU keeps
    OptSpec {
        short: None,
        long: "sysname",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "release",
        takes_value: false,
    },
];

// `--help` body verbatim from `env uname --help` under WSL coreutils 9.4,
// minus the shared gnuhelp::footer tail.
const UNAME_HELP_BODY: &str = r#"Usage: uname [OPTION]...
Print certain system information.  With no OPTION, same as -s.

  -a, --all                print all information, in the following order,
                             except omit -p and -i if unknown:
  -s, --kernel-name        print the kernel name
  -n, --nodename           print the network node hostname
  -r, --kernel-release     print the kernel release
  -v, --kernel-version     print the kernel version
  -m, --machine            print the machine hardware name
  -p, --processor          print the processor type (non-portable)
  -i, --hardware-platform  print the hardware platform (non-portable)
  -o, --operating-system   print the operating system
      --help        display this help and exit
      --version     output version information and exit

"#;

struct Identity {
    kernel_name: Vec<u8>,
    nodename: Vec<u8>,
    release: Vec<u8>,
    version: Vec<u8>,
    machine: Vec<u8>,
    // Missing fields print "unknown" when selected, but are omitted by -a.
    processor: Option<&'static [u8]>,
    hardware: Option<&'static [u8]>,
    operating_system: &'static [u8],
}

#[cfg(target_os = "linux")]
fn host_identity() -> std::io::Result<Identity> {
    // Linux UAPI <linux/utsname.h>: new_utsname has six 64-byte fields
    // plus a NUL per field. Keep the raw bytes, even for a non-UTF-8 hostname.
    type UtsName = [[u8; 65]; 6];
    extern "C" {
        fn uname(name: *mut UtsName) -> std::ffi::c_int;
    }

    let mut name = [[0; 65]; 6];
    // SAFETY: name is a writable buffer with the complete Linux utsname
    // layout, including the trailing domainname that we don't display.
    if unsafe { uname(&mut name) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    let [sysname, nodename, release, version, machine, _domainname] = name;
    let field = |bytes: &[u8]| bytes.split(|&b| b == 0).next().unwrap().to_vec();
    Ok(Identity {
        kernel_name: field(&sysname),
        nodename: field(&nodename),
        release: field(&release),
        version: field(&version),
        machine: field(&machine),
        processor: None,
        hardware: None,
        operating_system: b"GNU/Linux",
    })
}

#[cfg(not(target_os = "linux"))]
fn host_identity() -> std::io::Result<Identity> {
    use crate::winsys::imp;

    let (major, minor, build) = imp::os_version();
    Ok(Identity {
        kernel_name: b"Windows_NT".to_vec(),
        nodename: imp::computer_name().into_bytes(),
        release: format!("{major}.{minor}").into_bytes(),
        version: build.to_string().into_bytes(),
        machine: imp::machine_arch().as_bytes().to_vec(),
        // Windows includes the literal processor value even under -a.
        processor: Some(b"unknown"),
        hardware: Some(b"PC"),
        operating_system: b"Windows_NT",
    })
}

pub fn uname_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("uname", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    // GNU exits at the first --help/--version getopt_long encounters; the
    // ordered find reproduces that for `--version --help` (version wins).
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    UNAME_HELP_BODY,
                    gnuhelp::footer("uname", "uname invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("uname", "David MacKenzie")
                )?;
                0
            }
        });
    }
    if let Some(first) = p.positionals.first() {
        let shown = first.to_string_lossy().into_owned();
        // [GNU] uname.c: uname takes no operands (#1215 parity).
        let _ = usage_error(
            ctx,
            io,
            "uname",
            &tr!(
                ctx,
                "command.uname.error.extra_operand",
                "extra operand '{operand}'",
                operand = shown
            ),
        );
        return Ok(1);
    }

    let id = host_identity()?;
    let all = p.has("all");
    let kernel_name = p.flags.is_empty() || p.has("kernel-name") || p.has("sysname");
    let release = p.has("kernel-release") || p.has("release");
    let fields: [(bool, Option<&[u8]>); 8] = [
        (kernel_name, Some(&id.kernel_name)),
        (p.has("nodename"), Some(&id.nodename)),
        (release, Some(&id.release)),
        (p.has("kernel-version"), Some(&id.version)),
        (p.has("machine"), Some(&id.machine)),
        (p.has("processor"), id.processor),
        (p.has("hardware-platform"), id.hardware),
        (p.has("operating-system"), Some(id.operating_system)),
    ];

    let mut pieces = Vec::new();
    for (selected, value) in fields {
        if all {
            pieces.extend(value);
        } else if selected {
            pieces.push(value.unwrap_or(b"unknown"));
        }
    }
    io.stdout.write_all(&pieces.join(&b' '))?;
    io.stdout.write_all(b"\n")?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    // [GNU] `--help`/`--version` print the probed coreutils text, rc 0
    // (strict rows un17/un18).
    #[test]
    fn gnu_help_version_surface() {
        let (r, out, err) = run(&["--help"]);
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert!(out.starts_with("Usage: uname [OPTION]...\n"));
        assert!(out.contains("-i, --hardware-platform  print the hardware platform (non-portable)"));
        assert!(out.ends_with("info '(coreutils) uname invocation'\n"));
        let (r, out, _) = run(&["--version"]);
        assert_eq!(r, 0);
        assert!(out.starts_with("uname (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by David MacKenzie.\n"));
    }

    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_raw(args: &[&str]) -> (u32, MemIo) {
        let mut io = MemIo::new("");
        let sc = ScratchCtx::new("uname");
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = super::uname_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io)
    }

    fn run(args: &[&str]) -> (u32, String, String) {
        let (r, io) = run_raw(args);
        (r, io.out(), io.err())
    }

    #[test]
    fn default_is_kernel_name() {
        let default = run(&[]);
        assert_eq!(default.0, 0);
        assert_eq!(default, run(&["-s"]));
        assert_eq!(default, run(&["--kernel-name"]));
        assert_eq!(default, run(&["--sysname"]));
        assert_eq!(run(&["-r"]), run(&["--release"]));
    }

    #[cfg(target_os = "linux")]
    fn assert_linux_uname(args: &[&str]) {
        let expected = std::process::Command::new("/usr/bin/uname")
            .args(args)
            .output()
            .unwrap();
        assert!(expected.status.success(), "{args:?}");
        let (status, io) = run_raw(args);
        assert_eq!(status, 0, "{args:?}");
        assert_eq!(io.output, expected.stdout, "{args:?}");
        assert_eq!(io.errout, expected.stderr, "{args:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_identity_matches_host() {
        assert_linux_uname(&[]);
        for flag in [
            "-s",
            "--kernel-name",
            "--sysname",
            "-n",
            "--nodename",
            "-r",
            "--kernel-release",
            "--release",
            "-v",
            "--kernel-version",
            "-m",
            "--machine",
            "-p",
            "--processor",
            "-i",
            "--hardware-platform",
            "-o",
            "--operating-system",
        ] {
            assert_linux_uname(&[flag]);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_all_omits_unknown_fields_only_in_all_mode() {
        for flags in ["-a", "--all", "-api", "-pi", "-snrvmpio", "-oimprvns"] {
            assert_linux_uname(&[flags]);
        }
        assert_linux_uname(&["--processor", "--all", "--hardware-platform"]);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn all_prints_every_field_in_gnu_order() {
        let (r, out, _) = run(&["-a"]);
        assert_eq!(r, 0);
        let parts: Vec<&str> = out.trim_end().split(' ').collect();
        assert_eq!(parts[0], "Windows_NT");
        assert_eq!(parts[2], "10.0"); // release = major.minor
        assert_eq!(parts[4], crate::winsys::imp::machine_arch());
        assert_eq!(parts[5], "unknown"); // processor
        assert_eq!(parts[6], "PC"); // hardware platform
        assert_eq!(parts[7], "Windows_NT"); // OS
        assert_eq!(parts.len(), 8);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn single_flags_hold_positions() {
        let (_, out, _) = run(&["-r"]);
        assert_eq!(out, "10.0\n");
        let (_, out, _) = run(&["-v"]);
        assert!(out.trim_end().parse::<u32>().is_ok()); // build number
        let (_, out, _) = run(&["-m"]);
        assert_eq!(out.trim_end(), crate::winsys::imp::machine_arch());
        let (_, out, _) = run(&["-p"]);
        assert_eq!(out.trim_end(), "unknown");
        let (_, out, _) = run(&["-i"]);
        assert_eq!(out.trim_end(), "PC");
        let (_, out, _) = run(&["-o"]);
        assert_eq!(out.trim_end(), "Windows_NT");
        let (_, out, _) = run(&["-n"]);
        assert!(!out.trim_end().is_empty());
    }

    #[test]
    fn operands_and_options() {
        let (r, _, err) = run(&["extra"]);
        assert_eq!(r, 1);
        assert!(err.contains("extra operand 'extra'"));
        let (r, _, _) = run(&["--bogus"]);
        assert_eq!(r, 1);
        let (r, _, _) = run(&["-Z"]);
        assert_eq!(r, 1);
        let (r, _, _) = run(&["--help"]);
        assert_eq!(r, 0);
    }
}
