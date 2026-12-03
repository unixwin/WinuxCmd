//! `diff -e` scripts. GNU patch pipes them into `ed -`; Windows has no
//! `ed`, so the subset patch forwards (`a`, `c`, `d`, `i`, `s/.//`) runs
//! here (pch.c get_ed_command_letter / do_ed_script).

use super::TLine;

#[derive(Clone, Debug)]
pub(super) struct EdCommand {
    letter: u8,
    first: Option<i64>,
    last: Option<i64>,
    /// Input-mode text of `a`/`c`/`i`.
    text: Vec<String>,
}

fn parse_command(line: &str) -> Option<EdCommand> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let number = |i: &mut usize| -> Option<i64> {
        let start = *i;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            *i += 1;
        }
        line[start..*i].parse().ok()
    };
    let first = number(&mut i);
    let mut last = None;
    if first.is_some() && bytes.get(i) == Some(&b',') {
        i += 1;
        last = Some(number(&mut i)?);
    }
    let letter = *bytes.get(i)?;
    i += 1;
    match letter {
        b'a' | b'i' if last.is_none() => {}
        b'c' | b'd' => {}
        b's' if line[i..].starts_with("/.//") => i += 4,
        _ => return None,
    }
    if !line[i..].bytes().all(|b| b == b' ' || b == b'\t') {
        return None;
    }
    Some(EdCommand {
        letter,
        first,
        last,
        text: Vec::new(),
    })
}

pub(super) fn is_command(line: &str) -> bool {
    parse_command(line).is_some()
}

/// Read the script starting at `start`; returns the commands and the
/// index of the first line that is not part of it. `text_of` yields a
/// body line as it must be written (with its CR under `--binary`).
pub(super) fn parse_script(
    lines: &[String],
    start: usize,
    text_of: impl Fn(usize) -> String,
) -> (Vec<EdCommand>, usize) {
    let mut commands = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let Some(mut command) = parse_command(&lines[i]) else {
            break;
        };
        i += 1;
        if matches!(command.letter, b'a' | b'c' | b'i') {
            while i < lines.len() {
                if lines[i] == "." {
                    i += 1;
                    break;
                }
                command.text.push(text_of(i));
                i += 1;
            }
        }
        commands.push(command);
    }
    (commands, i)
}

/// Run the script. `Err(())` is ed's `?`: a bad address.
pub(super) fn apply(input: &[TLine], commands: &[EdCommand]) -> Result<Vec<TLine>, ()> {
    let mut buffer: Vec<TLine> = input.to_vec();
    // ed's current line, 1-based; it starts on the last line.
    let mut dot = buffer.len() as i64;
    for command in commands {
        let len = buffer.len() as i64;
        let first = command.first.unwrap_or(dot);
        let last = command.last.unwrap_or(first);
        let new_line = |text: &String| TLine {
            text: text.clone(),
            nl: true,
        };
        match command.letter {
            b'a' | b'i' => {
                if first < 0 || first > len {
                    return Err(());
                }
                let at = if command.letter == b'a' {
                    first
                } else {
                    (first - 1).max(0)
                } as usize;
                buffer.splice(at..at, command.text.iter().map(new_line));
                dot = if command.text.is_empty() {
                    first
                } else {
                    (at + command.text.len()) as i64
                };
            }
            b'c' | b'd' => {
                if first < 1 || last < first || last > len {
                    return Err(());
                }
                let range = (first - 1) as usize..last as usize;
                let text: Vec<TLine> = if command.letter == b'c' {
                    command.text.iter().map(new_line).collect()
                } else {
                    Vec::new()
                };
                let added = text.len() as i64;
                buffer.splice(range, text);
                dot = if added > 0 {
                    first - 1 + added
                } else {
                    first.min(buffer.len() as i64)
                };
            }
            _ => {
                if first < 1 || last < first || last > len {
                    return Err(());
                }
                for line in &mut buffer[(first - 1) as usize..last as usize] {
                    if line.text.is_empty() {
                        return Err(());
                    }
                    line.text.remove(0);
                }
                dot = last;
            }
        }
    }
    // ed writes every line newline-terminated.
    for line in &mut buffer {
        line.nl = true;
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(input: &[&str], script: &str) -> Result<Vec<String>, ()> {
        let lines: Vec<String> = script.lines().map(str::to_string).collect();
        let (commands, _) = parse_script(&lines, 0, |i| lines[i].clone());
        let input: Vec<TLine> = input
            .iter()
            .map(|t| TLine {
                text: t.to_string(),
                nl: true,
            })
            .collect();
        apply(&input, &commands).map(|out| out.into_iter().map(|l| l.text).collect())
    }

    #[test]
    fn diff_e_script_with_lone_dot() {
        // `diff -e` output for one/two/three/four/five ->
        // one/TWO/three/five/six/.
        let got = run(
            &["one", "two", "three", "four", "five"],
            "5a\nsix\n..\n.\ns/.//\n4d\n2c\nTWO\n.\n",
        )
        .unwrap();
        assert_eq!(got, ["one", "TWO", "three", "five", "six", "."]);
    }

    #[test]
    fn bad_address_is_an_error() {
        assert!(run(&["a"], "99d\n").is_err());
        assert!(!is_command("2c2"));
        assert!(!is_command("garbage"));
    }
}
