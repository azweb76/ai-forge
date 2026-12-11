//! Cron expressions for schedule triggers (spec §5.4, read in UTC).
//!
//! Forge accepts standard five-field cron and the `@` descriptors, including `@every <duration>`
//! (see `design/spec-gaps.md`). The schema's own pattern accepts any five tokens, so this module
//! is what decides whether an expression can ever fire.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Schedule {
    /// Five-field cron. Each field is a bit set of allowed values.
    Fields {
        minute: u64,
        hour: u64,
        day_of_month: u64,
        month: u64,
        /// Sunday is bit 0. A `7` in the expression also sets bit 0.
        day_of_week: u64,
        /// Whether day-of-month or day-of-week was `*`; standard cron ORs the two fields when
        /// both are restricted.
        dom_any: bool,
        dow_any: bool,
    },
    /// `@every <duration>`, measured from when the server starts.
    Every(Duration),
}

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

pub fn parse(expr: &str) -> Result<Schedule, String> {
    let expr = expr.trim();
    if let Some(rest) = expr.strip_prefix('@') {
        let (word, arg) = match rest.split_once(char::is_whitespace) {
            Some((w, a)) => (w, a.trim()),
            None => (rest, ""),
        };
        let fields = match word.to_ascii_lowercase().as_str() {
            "yearly" | "annually" => "0 0 1 1 *",
            "monthly" => "0 0 1 * *",
            "weekly" => "0 0 * * 0",
            "daily" | "midnight" => "0 0 * * *",
            "hourly" => "0 * * * *",
            "every" => return parse_every(arg).map(Schedule::Every),
            other => return Err(format!("`@{other}` is not a supported descriptor")),
        };
        if !arg.is_empty() {
            return Err(format!("`@{word}` takes no argument"));
        }
        return parse(fields);
    }

    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return Err(format!(
            "a cron expression has five fields (minute hour day-of-month month day-of-week); this one has {}",
            parts.len()
        ));
    }
    let minute = field(parts[0], "minute", 0, 59, &[])?;
    let hour = field(parts[1], "hour", 0, 23, &[])?;
    let day_of_month = field(parts[2], "day-of-month", 1, 31, &[])?;
    let month = field(parts[3], "month", 1, 12, &MONTHS)?;
    let mut day_of_week = field(parts[4], "day-of-week", 0, 7, &DAYS)?;
    if day_of_week & (1 << 7) != 0 {
        day_of_week = (day_of_week & !(1 << 7)) | 1;
    }
    Ok(Schedule::Fields {
        minute,
        hour,
        day_of_month,
        month,
        day_of_week,
        dom_any: parts[2] == "*",
        dow_any: parts[4] == "*",
    })
}

/// Parses one field into a bit set. `names` are accepted case-insensitively for the values
/// starting at `min` (months) or at 0 (days).
fn field(text: &str, label: &str, min: u32, max: u32, names: &[&str]) -> Result<u64, String> {
    let value = |s: &str| -> Result<u32, String> {
        if let Some(i) = names.iter().position(|n| n.eq_ignore_ascii_case(s)) {
            return Ok(i as u32 + if names.len() == 12 { 1 } else { 0 });
        }
        let n: u32 = s
            .parse()
            .map_err(|_| format!("`{s}` is not a number in the {label} field"))?;
        if n < min || n > max {
            return Err(format!("{n} is outside {min}-{max} in the {label} field"));
        }
        Ok(n)
    };
    let mut bits = 0u64;
    for item in text.split(',') {
        if item.is_empty() {
            return Err(format!("the {label} field has an empty list item"));
        }
        let (range, step) = match item.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s
                    .parse()
                    .map_err(|_| format!("`{s}` is not a step in the {label} field"))?;
                if step == 0 {
                    return Err(format!("the step in the {label} field must be at least 1"));
                }
                (r, step)
            }
            None => (item, 1),
        };
        let (lo, hi) = if range == "*" {
            (min, if label == "day-of-week" { 6 } else { max })
        } else if let Some((a, b)) = range.split_once('-') {
            let (a, b) = (value(a)?, value(b)?);
            if a > b {
                return Err(format!("the range {a}-{b} in the {label} field runs backwards"));
            }
            (a, b)
        } else {
            let a = value(range)?;
            // `a/n` means from a to the end of the field, as in Vixie cron.
            (a, if step > 1 { max } else { a })
        };
        let mut v = lo;
        while v <= hi {
            bits |= 1 << v;
            v += step;
        }
    }
    Ok(bits)
}

/// Parses a duration such as `90s`, `15m`, `1h30m`. The total must be a whole number of seconds
/// and at least one minute, the scheduler's resolution.
fn parse_every(text: &str) -> Result<Duration, String> {
    if text.is_empty() {
        return Err("`@every` needs a duration such as `15m` or `1h30m`".into());
    }
    let mut total: u64 = 0;
    let mut digits = String::new();
    let chars = text.chars().peekable();
    let mut seen_unit = false;
    for c in chars {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            'd' => 86_400,
            _ => return Err(format!("`{text}` is not a duration; use h, m and s, as in 1h30m")),
        };
        if digits.is_empty() {
            return Err(format!("`{text}` is not a duration; a number comes before each unit"));
        }
        let n: u64 = digits.parse().map_err(|_| format!("`{text}` is too large"))?;
        total = n
            .checked_mul(unit)
            .and_then(|x| total.checked_add(x))
            .ok_or_else(|| format!("`{text}` is too large"))?;
        digits.clear();
        seen_unit = true;
    }
    if !digits.is_empty() || !seen_unit {
        return Err(format!(
            "`{text}` is not a duration; each number needs a unit (h, m or s)"
        ));
    }
    if total < 60 {
        return Err(format!("`@every {text}` is shorter than one minute"));
    }
    Ok(Duration::from_secs(total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_standard_forms() {
        for ok in [
            "* * * * *",
            "0 9 * * 1-5",
            "*/15 * * * *",
            "0 0 1,15 * *",
            "30 2 * JAN-MAR sun",
            "0 0 * * 7",
            "5/10 * * * *",
            "@daily",
            "@hourly",
            "@every 1h",
            "@every 1h30m",
            "@every 90s",
        ] {
            assert!(parse(ok).is_ok(), "{ok}: {:?}", parse(ok));
        }
    }

    #[test]
    fn rejects_bad_forms() {
        for bad in [
            "",
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "*/0 * * * *",
            "5-1 * * * *",
            "a b c d e",
            "@reboot",
            "@every",
            "@every 30s",
            "@every 10",
            "@every 1x",
            "@daily 5",
        ] {
            assert!(parse(bad).is_err(), "{bad} should fail");
        }
    }

    #[test]
    fn sunday_is_zero_or_seven() {
        let Schedule::Fields { day_of_week, .. } = parse("0 0 * * 7").unwrap() else {
            panic!()
        };
        assert_eq!(day_of_week, 1);
        let Schedule::Fields { day_of_week, .. } = parse("0 0 * * *").unwrap() else {
            panic!()
        };
        assert_eq!(day_of_week, 0b111_1111);
    }

    #[test]
    fn every_duration() {
        assert_eq!(
            parse("@every 1h30m").unwrap(),
            Schedule::Every(Duration::from_secs(5400))
        );
    }
}
