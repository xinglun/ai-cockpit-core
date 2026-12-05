use chrono::{Datelike, NaiveDate, NaiveDateTime, TimeDelta, Weekday};

pub(super) enum TimestampError {
    Invalid,
    MissingOffset,
    Legacy,
}

pub(super) fn parse(value: &str) -> Result<NaiveDateTime, TimestampError> {
    let text = value.replace('Z', "+00:00");
    let separator = date_end(text.as_bytes()).ok_or(TimestampError::Invalid)?;
    let day = parse_date(text.get(..separator).ok_or(TimestampError::Invalid)?)
        .ok_or(TimestampError::Invalid)?;
    let tail = text.get(separator..).ok_or(TimestampError::Invalid)?;
    let sep = tail.chars().next().ok_or(TimestampError::MissingOffset)?;
    let time = &tail[sep.len_utf8()..];
    let zone_index = time.find('-').or_else(|| time.find('+'));
    let clock = zone_index.map_or(time, |index| &time[..index]);
    let clock = match time_parts(clock) {
        Some(clock) => clock,
        None if zone_index.is_some() && decimal_prefix(clock) => {
            return Err(TimestampError::Legacy);
        }
        None => return Err(TimestampError::Invalid),
    };
    let local = day
        .and_hms_micro_opt(clock.hour, clock.minute, clock.second, clock.micros)
        .ok_or(TimestampError::Invalid)?;
    let zone_index = zone_index.ok_or(TimestampError::MissingOffset)?;
    let offset = time_parts(&time[zone_index + 1..]).ok_or(TimestampError::Invalid)?;
    let seconds =
        i64::from(offset.hour) * 3600 + i64::from(offset.minute) * 60 + i64::from(offset.second);
    if seconds >= 86_400 {
        return Err(TimestampError::Invalid);
    }
    let micros = seconds * 1_000_000
        + if seconds == 0 {
            0
        } else {
            i64::from(offset.micros)
        };
    let signed_micros = if time.as_bytes()[zone_index] == b'-' {
        -micros
    } else {
        micros
    };
    local
        .checked_sub_signed(TimeDelta::microseconds(signed_micros))
        .filter(|utc| (1..=9999).contains(&utc.year()))
        .ok_or(TimestampError::Legacy)
}

fn date_end(bytes: &[u8]) -> Option<usize> {
    match bytes.get(4)? {
        b'-' if bytes.get(5) == Some(&b'W') => {
            if bytes.get(8) != Some(&b'-') || bytes.get(10).is_some_and(u8::is_ascii_digit) {
                Some(8)
            } else {
                Some(10)
            }
        }
        b'-' => Some(10),
        b'W' => {
            let week_suffix = bytes.get(7..)?;
            let digits = week_suffix
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits < 2 {
                Some(7 + digits)
            } else if digits.is_multiple_of(2) {
                Some(8)
            } else {
                Some(7)
            }
        }
        _ => Some(8),
    }
}

fn decimal(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn parse_date(text: &str) -> Option<NaiveDate> {
    let year = i32::try_from(decimal(text.get(..4)?)?).ok()?;
    if !(1..=9999).contains(&year) {
        return None;
    }
    let rest = text.get(4..)?;
    let extended = rest.starts_with('-');
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let date = if let Some(week) = rest.strip_prefix('W') {
        let number = decimal(week.get(..2)?)?;
        let day = match (extended, week.len()) {
            (_, 2) => 1,
            (false, 3) => decimal(week.get(2..)?)?,
            (true, 4) => decimal(week.get(2..)?.strip_prefix('-')?)?,
            _ => return None,
        };
        let days = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ];
        NaiveDate::from_isoywd_opt(
            year,
            number,
            *days.get(usize::try_from(day.checked_sub(1)?).ok()?)?,
        )?
    } else {
        let month = decimal(rest.get(..2)?)?;
        let day = rest.get(2..)?;
        let day = if extended {
            day.strip_prefix('-')?
        } else {
            day
        };
        if day.len() != 2 {
            return None;
        }
        NaiveDate::from_ymd_opt(year, month, decimal(day)?)?
    };
    (1..=9999).contains(&date.year()).then_some(date)
}

struct TimeParts {
    hour: u32,
    minute: u32,
    second: u32,
    micros: u32,
}

fn decimal_prefix(value: &str) -> bool {
    value
        .as_bytes()
        .get(..2)
        .is_some_and(|bytes| bytes.iter().all(u8::is_ascii_digit))
}

fn time_parts(value: &str) -> Option<TimeParts> {
    let (whole, fraction) = value
        .split_once(['.', ','])
        .map_or((value, None), |(whole, end)| (whole, Some(end)));
    let micros = if let Some(fraction) = fraction {
        if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let count = fraction.len().min(6);
        decimal(fraction.get(..count)?)? * 10_u32.pow((6 - count) as u32)
    } else {
        0
    };
    let mut parts = [0; 3];
    if whole.contains(':') {
        for (index, component) in whole.split(':').enumerate() {
            if component.len() != 2 {
                return None;
            }
            *parts.get_mut(index)? = decimal(component)?;
        }
    } else {
        if !matches!(whole.len(), 2 | 4 | 6) {
            return None;
        }
        for index in (0..whole.len()).step_by(2) {
            parts[index / 2] = decimal(whole.get(index..index + 2)?)?;
        }
    }
    let [hour, minute, second] = parts;
    Some(TimeParts {
        hour,
        minute,
        second,
        micros,
    })
}
