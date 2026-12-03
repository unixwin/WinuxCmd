//! Header timestamps for `-T/--set-time` and `-Z/--set-utc`. Values are
//! FILETIME ticks so they compare exactly with the file's own times.

use crate::fs_win;

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `HH:MM[:SS[.fraction]]` as (hour, minute, second, nanoseconds).
fn clock(token: &str) -> Option<(i64, i64, i64, u32)> {
    let mut parts = token.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let (second, nanos) = match parts.next() {
        None => (0, 0),
        Some(s) => {
            let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
            let mut nanos = 0u32;
            let mut scale = 100_000_000u32;
            for c in fraction.chars().take(9) {
                nanos += c.to_digit(10)? * scale;
                scale /= 10;
            }
            (whole.parse().ok()?, nanos)
        }
    };
    let valid = parts.next().is_none() && hour < 24 && minute < 60 && second <= 60;
    valid.then_some((hour, minute, second, nanos))
}

/// `+HHMM`, `+HH:MM`, `Z`, `UTC` or `GMT` as seconds east of Greenwich.
fn zone(token: &str) -> Option<i64> {
    if matches!(token, "Z" | "UTC" | "GMT") {
        return Some(0);
    }
    let sign = match token.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits: String = token[1..].chars().filter(|c| *c != ':').collect();
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: i64 = digits.parse().ok()?;
    Some(sign * (value / 100 * 3600 + value % 100 * 60))
}

/// Parse the date that follows the file name in a diff header. Without
/// an explicit zone it is local time, or UTC when `utc` is set (`-Z`).
fn parse_date(text: &str, utc: bool) -> Option<u64> {
    let text = text.trim().replace(',', " ");
    // ISO 8601 joins date and time with a 'T'.
    let text = match text.split_once('T') {
        Some((d, t)) if d.len() >= 8 && d.ends_with(|c: char| c.is_ascii_digit()) => {
            format!("{d} {t}")
        }
        _ => text,
    };
    let mut date: Option<(i64, i64, i64)> = None;
    let (mut year, mut month, mut day) = (None, None, None);
    let mut time = None;
    let mut offset = None;
    for token in text.split_whitespace() {
        if let Some(z) = zone(token) {
            offset = Some(z);
        } else if token.contains(':') {
            time = Some(clock(token)?);
        } else if token.matches('-').count() == 2 {
            let mut p = token.split('-').map(|n| n.parse::<i64>().ok());
            date = Some((p.next()??, p.next()??, p.next()??));
        } else if let Ok(number) = token.parse::<i64>() {
            if number > 31 {
                year = Some(number);
            } else {
                day = Some(number);
            }
        } else {
            let lower = token.to_ascii_lowercase();
            if let Some(i) = MONTHS.iter().position(|m| lower.starts_with(m)) {
                month = Some(i as i64 + 1);
            }
        }
    }
    let (year, month, day) = match date {
        Some(d) => d,
        None => (year?, month?, day?),
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1601..=30000).contains(&year) {
        return None;
    }
    let (hour, minute, second, nanos) = time.unwrap_or((0, 0, 0, 0));
    let naive = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    match offset.or(utc.then_some(0)) {
        Some(east) => Some(fs_win::FileTime::from_epoch(naive - east, nanos).as_u64()),
        None => {
            let local = fs_win::SystemTime {
                year: year as u16,
                month: month as u16,
                day_of_week: 0,
                day: day as u16,
                hour: hour as u16,
                minute: minute as u16,
                second: second as u16,
                milliseconds: 0,
            };
            let whole = fs_win::from_local(&local)?.as_u64();
            Some(whole + u64::from(nanos / 100))
        }
    }
}

/// The timestamp of a raw header (`name<TAB>date`), if it carries one.
pub(super) fn header_time(raw: &str, utc: bool) -> Option<u64> {
    let (_, date) = raw.split_once('\t')?;
    parse_date(date, utc)
}

/// The file's modification time in the same unit.
pub(super) fn modified(path: &std::path::Path) -> Option<u64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    let (secs, nanos) = match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => (-(e.duration().as_secs() as i64), 0),
    };
    Some(fs_win::FileTime::from_epoch(secs, nanos).as_u64())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(ticks: u64) -> i64 {
        fs_win::FileTime::from_u64(ticks).to_epoch().0
    }

    #[test]
    fn header_formats_match_the_oracle() {
        // Values measured with GNU patch 2.7.6 -T/-Z.
        let iso = header_time("t\t2021-06-07 08:09:10.000000000 +0200", false).unwrap();
        assert_eq!(epoch(iso), 1_623_046_150);
        let utc = header_time("t\t2021-06-07 08:09:10", true).unwrap();
        assert_eq!(epoch(utc), 1_623_053_350);
        let old = header_time("t\tMon Jun  7 08:09:10 2021", true).unwrap();
        assert_eq!(epoch(old), 1_623_053_350);
        assert!(header_time("t", true).is_none());
    }
}
