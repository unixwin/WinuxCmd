//! GNU who selects record types independently of the columns it prints.
use super::idle_string;
use crate::argopt::Parsed;
use crate::utmp::{self, field, Record};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use winux_core::{tr, CmdResult, Ctx, Io};

struct Columns {
    mesg: bool,
    idle: bool,
    pid: bool,
    exit: bool,
    time_width: usize,
}

#[derive(Default)]
struct Row<'a> {
    user: &'a [u8],
    state: Option<u8>,
    line: &'a [u8],
    time: &'a str,
    idle: String,
    pid: String,
    comment: Vec<u8>,
    exit: String,
}

impl Columns {
    fn print(&self, out: &mut dyn Write, row: Row) -> io::Result<()> {
        let mut buf = Vec::with_capacity(96);
        field(&mut buf, row.user, 8);
        if self.mesg {
            buf.extend([b' ', row.state.unwrap_or(b' ')]);
        }
        buf.push(b' ');
        field(&mut buf, row.line, 12);
        buf.push(b' ');
        field(&mut buf, row.time.as_bytes(), self.time_width);
        if self.idle {
            buf.push(b' ');
            field(&mut buf, row.idle.as_bytes(), 6);
        }
        if self.pid {
            write!(buf, " {:>10}", row.pid)?;
        }
        buf.push(b' ');
        field(&mut buf, &row.comment, 8);
        if self.exit {
            write!(buf, " {}", row.exit)?;
        }
        while buf.last() == Some(&b' ') {
            buf.pop();
        }
        buf.push(b'\n');
        out.write_all(&buf)
    }

    fn heading(&self, out: &mut dyn Write, ctx: &Ctx) -> io::Result<()> {
        self.print(
            out,
            Row {
                user: tr!(ctx, "command.who.column.name", "NAME").as_bytes(),
                line: tr!(ctx, "command.who.column.line", "LINE").as_bytes(),
                time: &tr!(ctx, "command.who.column.time", "TIME"),
                idle: tr!(ctx, "command.who.column.idle", "IDLE"),
                pid: tr!(ctx, "command.who.column.pid", "PID"),
                comment: tr!(ctx, "command.who.column.comment", "COMMENT").into_bytes(),
                exit: tr!(ctx, "command.who.column.exit", "EXIT"),
                state: None,
            },
        )
    }

    fn record(&self, out: &mut dyn Write, ctx: &Ctx, r: &Record, lookup: bool) -> io::Result<()> {
        let mut row = Row {
            time: &utmp::time(ctx, r.seconds),
            ..Row::default()
        };
        let mut label;
        match r.kind {
            utmp::USER_PROCESS => {
                row.user = &r.user;
                row.line = &r.line;
                row.pid = r.pid.to_string();
                if self.mesg || self.idle {
                    let (state, idle) = r.terminal();
                    row.state = Some(state);
                    row.idle = idle_string(idle);
                }
                if !r.host.is_empty() {
                    row.comment.push(b'(');
                    row.comment.extend(utmp::hostname(&r.host, lookup));
                    row.comment.push(b')');
                }
            }
            utmp::BOOT_TIME => {
                label = tr!(ctx, "command.who.boot", "system boot").into_bytes();
                row.line = &label;
            }
            utmp::NEW_TIME => {
                label = tr!(ctx, "command.who.clock", "clock change").into_bytes();
                row.line = &label;
            }
            utmp::RUN_LVL => {
                let [current, previous, ..] = r.pid.to_le_bytes();
                label = tr!(ctx, "command.who.run_level", "run-level").into_bytes();
                if current != 0 {
                    label.extend([b' ', current]);
                }
                row.line = &label;
                if previous.is_ascii_graphic() {
                    row.comment.extend(b"last=");
                    row.comment
                        .push(if previous == b'N' { b'S' } else { previous });
                }
            }
            utmp::INIT_PROCESS | utmp::LOGIN_PROCESS | utmp::DEAD_PROCESS => {
                if r.kind == utmp::LOGIN_PROCESS {
                    row.user = b"LOGIN";
                }
                row.line = &r.line;
                row.pid = r.pid.to_string();
                row.comment.extend(b"id=");
                row.comment.extend(&r.id);
                if r.kind == utmp::DEAD_PROCESS {
                    row.exit = format!("term={} exit={}", r.termination, r.exit);
                }
            }
            _ => return Ok(()),
        }
        self.print(out, row)
    }
}

pub(super) fn run(p: &Parsed, io: &mut Io, ctx: &Ctx) -> CmdResult {
    let file = (p.positionals.len() == 1).then(|| &p.positionals[0]);
    let records = utmp::records(ctx, file);
    if p.has("count") {
        let mut n = 0;
        for r in records.filter(Record::is_user) {
            if n > 0 {
                io.stdout.write_all(b" ")?;
            }
            io.stdout.write_all(r.login())?;
            n += 1;
        }
        writeln!(
            io.stdout,
            "\n{}",
            tr!(ctx, "command.who.count", "# users={count}", count = n)
        )?;
        return Ok(0);
    }

    let all = p.has("all");
    let selected = |name| all || p.has(name);
    let default_users = ![
        "boot", "dead", "login", "process", "runlevel", "time", "users",
    ]
    .iter()
    .any(|s| selected(s));
    // -d requests exit status and overrides -s, including as part of -a.
    let long = selected("dead") || (!default_users && !p.has("short"));
    let columns = Columns {
        mesg: all
            || ["mesg", "mesg-T", "message", "writable"]
                .iter()
                .any(|s| p.has(s)),
        idle: long
            && ["dead", "login", "runlevel", "users"]
                .iter()
                .any(|s| selected(s)),
        pid: long,
        exit: selected("dead"),
        time_width: utmp::time_width(ctx),
    };
    if p.has("heading") {
        columns.heading(io.stdout, ctx)?;
    }
    let my_line = if p.has("w-internal-m") || p.positionals.len() == 2 {
        let Some(path) = ctx.host.stdin_terminal() else {
            return Ok(0);
        };
        Some(
            path.strip_prefix("/dev")
                .unwrap_or(&path)
                .as_os_str()
                .as_bytes()
                .to_vec(),
        )
    } else {
        None
    };
    for r in records {
        if my_line.as_ref().is_some_and(|line| line != &r.line) {
            continue;
        }
        let show = match r.kind {
            utmp::USER_PROCESS => r.is_user() && (default_users || selected("users")),
            utmp::BOOT_TIME => selected("boot"),
            utmp::RUN_LVL => selected("runlevel"),
            utmp::NEW_TIME => selected("time"),
            utmp::DEAD_PROCESS => selected("dead"),
            utmp::INIT_PROCESS => selected("process"),
            utmp::LOGIN_PROCESS => selected("login"),
            _ => false,
        };
        if show {
            columns.record(io.stdout, ctx, &r, p.has("lookup"))?;
        }
    }
    Ok(0)
}
