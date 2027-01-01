//! Per-invocation host services injected through [`Ctx`](crate::Ctx).
//!
//! This is the seam a caller uses to supply what only the host knows,
//! without any process-global state: runtime message lookup (i18n
//! catalogs) and the facts about the streams the host injected — the
//! `isatty` classes of fd 0/1/2, what `fstat(0)` says about stdin, and the
//! `touch -` retiming face of stdout. The host travels with the
//! invocation's context, every method runs synchronously on the caller's
//! thread, and the trait is deliberately not `Send`/`Sync`-bound. Nothing
//! here touches the process environment, the filesystem, or catalogs on
//! disk.
//!
//! A command never reads these facts from the process (the #1487 red line);
//! each host answers for the streams it handed in (#1998: one dispatch,
//! many hosts):
//! * the CLI driver composes them from its process handles;
//! * the C shell (winuxcmd-ffi) keeps every default — its stdin is a whole
//!   buffer or a pull stream and its stdout/stderr are capture buffers, none
//!   of which is a terminal or retimable;
//! * a Rust host that links the crates answers for whatever it injected.
//!
//! Every method's default is the honest answer for captured streams, so a
//! host overrides only what it can actually tell ([`EmptyHost`] overrides
//! nothing). A host answers the stream facts from the same handles it
//! injected, once per run (GNU reads `isatty`/`fstat` at startup too).

use std::collections::BTreeMap;

use crate::page::PageSource;
use crate::{ConsoleSize, StdinMeta, StdioMeta};

/// Win32 `ERROR_INVALID_PARAMETER`: the default answer for retiming a
/// capture-buffer stdout (GNU's EINVAL for an untimable fd 1, rendered
/// "Invalid argument").
pub const ERROR_INVALID_PARAMETER: u32 = 87;

/// What a host provides to the commands it runs.
pub trait HostServices {
    /// Request the default SIGPIPE action for a standalone Unix producer.
    /// Embedded hosts keep their signal policy and report write errors as usual.
    #[cfg(unix)]
    fn use_default_sigpipe(&self) -> std::io::Result<()> {
        Ok(())
    }

    /// Catalog text for `key`, or `None` when the host has no entry -
    /// callers then use their compiled-in English fallback.
    #[allow(unused_variables)]
    fn message(&self, key: &str) -> Option<&str> {
        None
    }

    /// `isatty` of the host's fd 0/1/2 (`tty`, `test -t`, `nohup`'s
    /// terminal faces, the `rm`/`mv` write-protect prompt gates). Default:
    /// no terminal anywhere.
    fn stdio(&self) -> StdioMeta {
        StdioMeta::pipe()
    }

    /// Measured terminal geometry for the injected stdout (the pager).
    /// Unknown dimensions defer to the invocation's environment.
    fn console_size(&self) -> ConsoleSize {
        ConsoleSize::unknown()
    }

    /// What `fstat(0)` says about the injected stdin (`tail -f -`).
    /// Default: a finite stream of the pipe class, never followed.
    fn stdin_meta(&self) -> StdinMeta {
        StdinMeta::pipe_stream()
    }

    /// `touch -`: set the times of the host's stdout (POSIX; GNU
    /// touch.c:127-128 retimes fd 1). Times are FILETIME ticks (100 ns
    /// since 1601-01-01 UTC); `None` leaves that time untouched. `Err` is a
    /// Win32 error code. Default: a capture buffer has no settable times,
    /// [`ERROR_INVALID_PARAMETER`].
    #[allow(unused_variables)]
    fn set_stdout_times(&self, atime: Option<u64>, mtime: Option<u64>) -> Result<(), u32> {
        Err(ERROR_INVALID_PARAMETER)
    }

    /// The `man` page source for this invocation. Defaults to
    /// [`PageSource::None`]: no host, so `man` answers from the Rust
    /// registry and has no page text (the driver and every test). The
    /// product's bridge overrides this with a callback onto its REGISTER
    /// metadata; see `winux_core::page`.
    fn page_source(&self) -> PageSource {
        PageSource::None
    }

    /// Whether commands may perform Windows-style wildcard expansion on path
    /// operands (`*`, `?`, `[...]`).
    ///
    /// Defaults to `true` for standalone executables and hosts that do not
    /// expand globs themselves. A POSIX shell host (`rubash`, `niubash`) that
    /// already performed pathname expansion overrides this to `false` so
    /// quoted or unmatched wildcards are never expanded a second time, without
    /// polluting the child environment.
    fn expand_wildcards(&self) -> bool {
        true
    }
}

/// The default host: no catalog at all, every lookup misses, and the
/// streams are described as captured buffers.
pub struct EmptyHost;

pub static DEFAULT_HOST: EmptyHost = EmptyHost;

impl HostServices for EmptyHost {}

/// In-memory host for tests and injected catalogs: key -> text, plus the
/// stream classes and glob policy to report (defaults: no terminal,
/// pipe-class stdin, operand wildcard expansion enabled).
pub struct MapHost {
    pub messages: BTreeMap<String, String>,
    pub stdio: StdioMeta,
    pub stdin: StdinMeta,
    pub expand_wildcards: bool,
}

impl Default for MapHost {
    fn default() -> Self {
        Self {
            messages: BTreeMap::new(),
            stdio: StdioMeta::default(),
            stdin: StdinMeta::default(),
            expand_wildcards: true,
        }
    }
}

impl HostServices for MapHost {
    fn message(&self, key: &str) -> Option<&str> {
        self.messages.get(key).map(String::as_str)
    }

    fn stdio(&self) -> StdioMeta {
        self.stdio
    }

    fn stdin_meta(&self) -> StdinMeta {
        self.stdin.clone()
    }

    fn expand_wildcards(&self) -> bool {
        self.expand_wildcards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StdinKind;

    #[test]
    fn empty_host_always_misses() {
        assert_eq!(DEFAULT_HOST.message("any.key"), None);
    }

    #[test]
    fn empty_host_describes_captured_streams() {
        assert_eq!(DEFAULT_HOST.stdio(), StdioMeta::pipe());
        assert_eq!(DEFAULT_HOST.stdin_meta(), StdinMeta::pipe_stream());
        assert_eq!(
            DEFAULT_HOST.set_stdout_times(Some(1), None),
            Err(ERROR_INVALID_PARAMETER)
        );
    }

    #[test]
    fn map_host_lookup_and_default() {
        let mut host = MapHost::default();
        assert_eq!(host.message("k"), None);
        host.messages
            .insert("k".to_string(), "catalog text".to_string());
        assert_eq!(host.message("k"), Some("catalog text"));
        assert_eq!(host.message("other"), None);
    }

    #[test]
    fn host_expand_wildcards_defaults_true_and_can_opt_out() {
        assert!(DEFAULT_HOST.expand_wildcards());
        assert!(MapHost::default().expand_wildcards());
        let shell_host = MapHost {
            expand_wildcards: false,
            ..MapHost::default()
        };
        assert!(!shell_host.expand_wildcards());
    }

    #[test]
    fn map_host_reports_its_stream_classes() {
        let host = MapHost {
            stdio: StdioMeta::with_tty([true, false, true]),
            stdin: StdinMeta {
                kind: StdinKind::Console,
                follow_path: None,
            },
            ..MapHost::default()
        };
        assert!(host.stdio().is_tty(0) && !host.stdio().is_tty(1));
        assert_eq!(host.stdin_meta().kind, StdinKind::Console);
        // No retiming face: MapHost keeps the captured-buffer answer.
        assert_eq!(
            host.set_stdout_times(None, Some(1)),
            Err(ERROR_INVALID_PARAMETER)
        );
    }
}
