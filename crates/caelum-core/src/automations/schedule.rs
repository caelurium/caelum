//! Five-field UTC cron schedules used by automation definitions.

use std::{fmt, str::FromStr};

const MINUTE_MS: i64 = 60_000;
const MAX_SCAN_MINUTES: i64 = 8 * 366 * 24 * 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronSchedule {
    minutes: u64,
    hours: u32,
    days: u32,
    months: u16,
    weekdays: u8,
    days_any: bool,
    weekdays_any: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronError(String);

impl fmt::Display for CronError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CronError {}

impl FromStr for CronSchedule {
    type Err = CronError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value).map_err(CronError)
    }
}

impl CronSchedule {
    /// Parse the standard five fields: minute, hour, day of month, month and
    /// day of week. Times are UTC. Sunday is `0` or `7`.
    pub fn parse(value: &str) -> Result<Self, String> {
        let fields: Vec<_> = value.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(format!(
                "Cron schedule must have five fields, found {}.",
                fields.len()
            ));
        }
        let minutes = parse_field(fields[0], 0, 59, &[])?;
        let hours = parse_field(fields[1], 0, 23, &[])?;
        let days = parse_field(fields[2], 1, 31, &[])?;
        let months = parse_field(fields[3], 1, 12, MONTHS)?;
        let weekdays = parse_weekdays(fields[4])?;
        let schedule = Self {
            minutes: minutes.bits(),
            hours: hours.bits() as u32,
            days: days.bits() as u32,
            months: months.bits() as u16,
            weekdays: weekdays.bits() as u8,
            days_any: days.is_full(1, 31),
            weekdays_any: weekdays.is_full(0, 6),
        };
        if schedule
            .next_after_ms(i64::from(u32::MAX) * 1_000)
            .is_none()
        {
            return Err("Cron schedule has no future occurrence.".into());
        }
        Ok(schedule)
    }

    /// First matching minute strictly after `after_ms`.
    pub fn next_after_ms(&self, after_ms: i64) -> Option<i64> {
        let mut timestamp = after_ms.div_euclid(MINUTE_MS) * MINUTE_MS + MINUTE_MS;
        for _ in 0..MAX_SCAN_MINUTES {
            let days = timestamp.div_euclid(MINUTE_MS) / 1_440;
            let minute_of_day = timestamp.div_euclid(MINUTE_MS).rem_euclid(1_440) as u32;
            let (_, month, day) = civil_from_days(days);
            let weekday = (days + 4).rem_euclid(7) as u32;
            let hour = minute_of_day / 60;
            let minute = minute_of_day % 60;
            let month_match = self.months & (1 << month) != 0;
            let day_match = self.days & (1 << day) != 0;
            let weekday_match = self.weekdays & (1 << weekday) != 0;
            let calendar_match = if self.days_any || self.weekdays_any {
                day_match && weekday_match
            } else {
                day_match || weekday_match
            };
            if month_match
                && calendar_match
                && self.hours & (1 << hour) != 0
                && self.minutes & (1 << minute) != 0
            {
                return Some(timestamp);
            }
            timestamp += MINUTE_MS;
        }
        None
    }
}

struct Field {
    values: u64,
}

impl Field {
    fn bits(&self) -> u64 {
        self.values
    }

    fn is_full(&self, start: u32, end: u32) -> bool {
        let mask = range_mask(start, end, 0);
        self.values & mask == mask
    }
}

fn parse_weekdays(value: &str) -> Result<Field, String> {
    let mut field = Field { values: 0 };
    for part in value.split(',') {
        if part.is_empty() {
            return Err("Cron day of week contains an empty list item.".into());
        }
        let (base, step) = split_step(part)?;
        let (start, end) = if base == "*" || base == "?" {
            (0, 7)
        } else if let Some((start, end)) = split_range(base) {
            (weekday(start)?, weekday(end)?)
        } else {
            let value = weekday(base)?;
            (value, if step.is_some() { 7 } else { value })
        };
        if step.is_some() && end < start {
            return Err(format!("Cron day of week range '{part}' is reversed."));
        }
        for raw in (start..=end).step_by(step.unwrap_or(1) as usize) {
            field.values |= 1 << (raw % 7);
        }
    }
    Ok(field)
}

fn weekday(value: &str) -> Result<u32, String> {
    let upper = value.trim().to_ascii_uppercase();
    let parsed = WEEKDAYS
        .iter()
        .position(|name| *name == upper)
        .map(|index| index as u32)
        .or_else(|| upper.parse::<u32>().ok())
        .ok_or_else(|| format!("Invalid cron day of week '{value}'."))?;
    if parsed > 7 {
        return Err(format!("Cron day of week '{value}' is outside 0-7."));
    }
    Ok(parsed)
}

fn parse_field(value: &str, start: u32, end: u32, names: &[&str]) -> Result<Field, String> {
    let mut field = Field { values: 0 };
    for part in value.split(',') {
        if part.is_empty() {
            return Err("Cron field contains an empty list item.".into());
        }
        let (base, step) = split_step(part)?;
        let (range_start, range_end) = if base == "*" || base == "?" {
            (start, end)
        } else if let Some((left, right)) = split_range(base) {
            (
                number(left, start, end, names)?,
                number(right, start, end, names)?,
            )
        } else {
            let value = number(base, start, end, names)?;
            (value, if step.is_some() { end } else { value })
        };
        if range_end < range_start {
            return Err(format!("Cron range '{part}' is reversed."));
        }
        let step = step.unwrap_or(1);
        for raw in (range_start..=range_end).step_by(step as usize) {
            field.values |= 1 << raw;
        }
    }
    Ok(field)
}

fn split_step(value: &str) -> Result<(&str, Option<u32>), String> {
    let Some((base, step)) = value.split_once('/') else {
        return Ok((value, None));
    };
    let step = step
        .parse::<u32>()
        .map_err(|_| format!("Invalid cron step '{step}'."))?;
    if step == 0 {
        return Err("Cron step must be greater than zero.".into());
    }
    Ok((base, Some(step)))
}

fn split_range(value: &str) -> Option<(&str, &str)> {
    value.split_once('-')
}

fn number(value: &str, start: u32, end: u32, names: &[&str]) -> Result<u32, String> {
    let upper = value.trim().to_ascii_uppercase();
    let parsed = names
        .iter()
        .position(|name| *name == upper)
        .map(|index| start as usize + index)
        .or_else(|| upper.parse::<usize>().ok())
        .ok_or_else(|| format!("Invalid cron value '{value}'."))? as u32;
    if !(start..=end).contains(&parsed) {
        return Err(format!("Cron value '{value}' is outside {start}-{end}."));
    }
    Ok(parsed)
}

fn range_mask(start: u32, end: u32, offset: u32) -> u64 {
    ((start - offset)..=end).fold(0, |mask, value| mask | (1 << (value - offset)))
}

const MONTHS: &[&str] = &[
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const WEEKDAYS: &[&str] = &["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(year: i64, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        let days = days_from_civil(year, month, day);
        (days * 1_440 + i64::from(hour * 60 + minute)) * MINUTE_MS
    }

    fn days_from_civil(mut year: i64, month: u32, day: u32) -> i64 {
        year -= i64::from(month <= 2);
        let era = if year >= 0 { year } else { year - 399 } / 400;
        let year_of_era = year - era * 400;
        let month_prime = (if month > 2 { month - 3 } else { month + 9 }) as i64;
        let day_of_year = (153 * month_prime + 2) / 5 + day as i64 - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    #[test]
    fn every_minute_advances_strictly() {
        let cron = CronSchedule::parse("* * * * *").unwrap();
        let start = utc(2026, 12, 4, 12, 34) + 15_000;

        assert_eq!(cron.next_after_ms(start), Some(utc(2026, 12, 4, 12, 35)));
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 4, 12, 35)),
            Some(utc(2026, 12, 4, 12, 36))
        );
    }

    #[test]
    fn weekdays_and_named_months_match_in_utc() {
        let cron = CronSchedule::parse("30 9 * JAN MON-FRI").unwrap();
        let start = utc(2026, 12, 4, 12, 0);

        assert_eq!(cron.next_after_ms(start), Some(utc(2027, 1, 1, 9, 30)));
    }

    #[test]
    fn lists_ranges_and_steps_are_supported() {
        let cron = CronSchedule::parse("*/15 8-10 1,15 * *").unwrap();

        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 4, 12, 0)),
            Some(utc(2026, 12, 15, 8, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2027, 1, 1, 8, 16)),
            Some(utc(2027, 1, 1, 8, 30))
        );
    }

    #[test]
    fn day_of_month_or_day_of_week_matches_standard_cron() {
        let cron = CronSchedule::parse("0 0 1 * MON").unwrap();

        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 1, 0, 0)),
            Some(utc(2026, 12, 7, 0, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 7, 0, 0)),
            Some(utc(2026, 12, 14, 0, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 28, 0, 0)),
            Some(utc(2027, 1, 1, 0, 0))
        );
    }

    #[test]
    fn leap_day_is_reachable() {
        let cron = CronSchedule::parse("0 0 29 2 *").unwrap();

        assert_eq!(
            cron.next_after_ms(utc(2026, 1, 1, 0, 0)),
            Some(utc(2028, 2, 29, 0, 0))
        );
    }

    #[test]
    fn sunday_can_be_written_as_seven() {
        let cron = CronSchedule::parse("0 12 * * 7").unwrap();

        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 5, 0, 0)),
            Some(utc(2026, 12, 6, 12, 0))
        );
    }

    #[test]
    fn weekday_steps_advance_the_weekday_value() {
        let cron = CronSchedule::parse("0 9 * * MON/2").unwrap();

        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 4, 12, 0)),
            Some(utc(2026, 12, 6, 9, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 6, 9, 0)),
            Some(utc(2026, 12, 7, 9, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 7, 9, 0)),
            Some(utc(2026, 12, 9, 9, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 11, 9, 0)),
            Some(utc(2026, 12, 13, 9, 0))
        );
        assert_eq!(
            cron.next_after_ms(utc(2026, 12, 13, 9, 0)),
            Some(utc(2026, 12, 14, 9, 0))
        );

        let every_other = CronSchedule::parse("0 9 * * */2").unwrap();
        assert_eq!(
            every_other.next_after_ms(utc(2026, 12, 4, 12, 0)),
            Some(utc(2026, 12, 5, 9, 0))
        );
    }

    #[test]
    fn rejects_malformed_schedules() {
        for value in [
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
            "0 0 31 2 *",
        ] {
            assert!(CronSchedule::parse(value).is_err(), "{value}");
        }
    }
}
