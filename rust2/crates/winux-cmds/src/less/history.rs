//! The search section of GNU less's history file (cmdbuf.c): read at
//! startup, so `n` can repeat a search from an earlier session, and
//! merged back into the file on quit. The `.shell` and `.mark`
//! sections are kept as they are; this pager writes neither.

use std::path::{Path, PathBuf};

use winux_core::Ctx;

use crate::fsutil;

const FIRST_LINE: &[u8] = b".less-history-file:";
const SEARCH_SECTION: &[u8] = b".search";
const SHELL_SECTION: &[u8] = b".shell";
const MARK_SECTION: &[u8] = b".mark";
/// GNU's Windows build name (defines.wn). Inside an XDG or
/// `.local/state` directory the leading `_` is dropped: `lesshst`.
const HOME_FILE: &str = "_lesshst";

struct Entry {
    text: Vec<u8>,
    /// Added in this session and not yet in the file.
    modified: bool,
}

pub(super) struct SearchHistory {
    read_path: Option<PathBuf>,
    write_path: Option<PathBuf>,
    entries: Vec<Entry>,
    no_dups: bool,
}

#[derive(Default)]
struct FileSections {
    search: Vec<Vec<u8>>,
    shell: Vec<Vec<u8>>,
    marks: Vec<Vec<u8>>,
}

fn env(ctx: &Ctx, key: &str) -> Option<String> {
    winux_core::win32_env_get(ctx.env, key)
        .map(|v| v.to_string_lossy().into_owned())
        .filter(|v| !v.is_empty())
}

/// GNU `histfile_find`: `$XDG_STATE_HOME`, `$HOME/.local/state`,
/// `$XDG_DATA_HOME`, then `$HOME`. To read, the file must exist; to
/// write, its directory must. HOME falls back to USERPROFILE, because
/// a Windows console seldom sets HOME and GNU would keep no history.
fn find(ctx: &Ctx, must_exist: bool) -> Option<PathBuf> {
    let usable = |p: PathBuf| (!must_exist || p.is_file()).then_some(p);
    let in_env_dir = |var: &str| {
        let dir = fsutil::resolve(ctx, env(ctx, var)?);
        if !must_exist && !dir.is_dir() {
            return None;
        }
        usable(dir.join(&HOME_FILE[1..]))
    };
    let home = env(ctx, "HOME")
        .or_else(|| env(ctx, "USERPROFILE"))
        .map(|h| fsutil::resolve(ctx, h));
    in_env_dir("XDG_STATE_HOME")
        .or_else(|| {
            let state = home.as_ref()?.join(".local").join("state");
            state
                .is_dir()
                .then(|| usable(state.join(&HOME_FILE[1..])))
                .flatten()
        })
        .or_else(|| in_env_dir("XDG_DATA_HOME"))
        .or_else(|| usable(home.as_ref()?.join(HOME_FILE)))
}

/// GNU `histfile_name`: `LESSHISTFILE` names the file, `-` or
/// `/dev/null` disables it. Writing prefers a file that already exists.
/// Secure mode (`LESSSECURE`) disables it unless `LESSSECURE_ALLOW`
/// lists `history` (GNU `secure_allow(SF_HISTORY)`).
fn history_path(ctx: &Ctx, must_exist: bool) -> Option<PathBuf> {
    if env(ctx, "LESSSECURE").is_some()
        && !env(ctx, "LESSSECURE_ALLOW")
            .is_some_and(|allow| allow.split(',').any(|f| f.trim() == "history"))
    {
        return None;
    }
    if let Some(name) = env(ctx, "LESSHISTFILE") {
        if name == "-" || name == "/dev/null" {
            return None;
        }
        return Some(fsutil::resolve(ctx, name));
    }
    if must_exist {
        find(ctx, true)
    } else {
        find(ctx, true).or_else(|| find(ctx, false))
    }
}

fn read_sections(path: &Path) -> std::io::Result<FileSections> {
    let mut out = FileSections::default();
    let data = std::fs::read(path)?;
    let mut lines = data
        .split(|&b| b == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    if !lines.next().is_some_and(|l| l.starts_with(FIRST_LINE)) {
        return Ok(out);
    }
    #[derive(PartialEq)]
    enum Section {
        None,
        Search,
        Shell,
    }
    let mut section = Section::None;
    for line in lines {
        if line == SEARCH_SECTION {
            section = Section::Search;
        } else if line == SHELL_SECTION {
            section = Section::Shell;
        } else if line == MARK_SECTION {
            section = Section::None;
        } else if let Some(entry) = line.strip_prefix(b"\"") {
            match section {
                Section::Search => out.search.push(entry.to_vec()),
                Section::Shell => out.shell.push(entry.to_vec()),
                Section::None => {}
            }
        } else if line.first() == Some(&b'm') {
            out.marks.push(line.to_vec());
        }
    }
    Ok(out)
}

impl SearchHistory {
    pub(super) fn load(ctx: &Ctx, no_dups: bool) -> Self {
        let mut history = SearchHistory {
            read_path: history_path(ctx, true),
            write_path: history_path(ctx, false),
            entries: Vec::new(),
            no_dups,
        };
        if let Some(path) = &history.read_path {
            for entry in read_sections(path).unwrap_or_default().search {
                history.push(&entry, false);
            }
        }
        history
    }

    /// The pattern `n` repeats when this session has none of its own.
    pub(super) fn last(&self) -> Option<&[u8]> {
        self.entries.last().map(|e| e.text.as_slice())
    }

    pub(super) fn add(&mut self, pattern: &[u8]) {
        self.push(pattern, true);
    }

    /// GNU `cmd_addhist`: never an empty entry, never the same entry
    /// twice in a row; `--no-histdups` drops every earlier copy.
    fn push(&mut self, text: &[u8], modified: bool) {
        if text.is_empty() {
            return;
        }
        if self.no_dups {
            self.entries.retain(|e| e.text != text);
        }
        if self.last() != Some(text) {
            self.entries.push(Entry {
                text: text.to_vec(),
                modified,
            });
        }
    }

    /// GNU `save_cmdhist`: the file as it is now (another session may
    /// have written it since startup) with this session's searches
    /// appended, keeping the newest `LESSHISTSIZE` (default 100). A file
    /// that exists but cannot be read is left alone rather than replaced
    /// by this session's searches. Written to a sibling file and renamed
    /// over the original, so a failed write keeps the old file.
    pub(super) fn save(&mut self, ctx: &Ctx) {
        let added: Vec<&[u8]> = self
            .entries
            .iter()
            .filter(|e| e.modified)
            .map(|e| e.text.as_slice())
            .collect();
        if added.is_empty() {
            return;
        }
        let Some(path) = &self.write_path else {
            return;
        };
        let size = env(ctx, "LESSHISTSIZE")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(100) as usize;
        let mut old = match read_sections(path) {
            Ok(sections) => sections,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileSections::default(),
            Err(_) => return,
        };
        if self.no_dups {
            old.search.retain(|e| !added.contains(&e.as_slice()));
        }
        let skip = (old.search.len() + added.len()).saturating_sub(size);

        let mut out = Vec::new();
        let mut line = |prefix: &[u8], text: &[u8]| {
            out.extend_from_slice(prefix);
            out.extend_from_slice(text);
            out.push(b'\n');
        };
        line(FIRST_LINE, b"");
        line(SEARCH_SECTION, b"");
        for entry in old.search.iter().map(Vec::as_slice).chain(added).skip(skip) {
            line(b"\"", entry);
        }
        if !old.shell.is_empty() {
            line(SHELL_SECTION, b"");
            for entry in &old.shell {
                line(b"\"", entry);
            }
        }
        if !old.marks.is_empty() {
            line(MARK_SECTION, b"");
            for mark in &old.marks {
                line(b"", mark);
            }
        }

        // A sibling, so the rename never crosses a volume; named per
        // process, so two sessions quitting together never publish each
        // other's half-written file. Without a lock around the whole
        // read-merge-rename, one of those sessions' searches can still
        // be lost.
        let mut temp = path.clone().into_os_string();
        temp.push(format!(".{}.tmp", std::process::id()));
        let temp = PathBuf::from(temp);
        // A temporary file this save did not create is never removed.
        let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        else {
            return;
        };
        let written = std::io::Write::write_all(&mut file, &out);
        drop(file);
        if written.is_ok() && std::fs::rename(&temp, path).is_ok() {
            for entry in &mut self.entries {
                entry.modified = false;
            }
        } else {
            let _ = std::fs::remove_file(&temp);
        }
    }
}
