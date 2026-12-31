//! `date_time`: time zones and days between dates, for Chat.
//!
//! The time-zone data is built in, so the answer is the same on every computer.
//! A date that can be read in two ways, or a time the clocks skip, is refused
//! with the reason, never guessed. Every answer names the day, the zone and its
//! distance from UTC, so a wrong zone or a missing summer time can be seen.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{self, AmbiguousOffset, Offset, TimeZone};
use jiff::{ToSpan, Unit, ZonedDateTime};
use serde_json::Value;

const MAX_CHARS: usize = 80;
const HOW: &str = "Write a date as 2027-02-14 and a time as 15:00.";
const MONTHS: [&str; 12] =
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const WEEKDAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

pub fn date_time(args: &Value) -> Result<String, String> {
    answer(args, &ZonedDateTime::now())
}

fn answer(args: &Value, now: &ZonedDateTime) -> Result<String, String> {
    let start = text(args, "start")?.ok_or_else(|| format!("start is missing. {HOW}"))?;
    let (from, to, until) = (text(args, "from")?, text(args, "to")?, text(args, "until")?);
    // Models fill in the zone they are in twice, which asks for no conversion.
    let converts = to.is_some() && to != from;
    if until.is_some() && converts {
        return Err("Give from and to to convert a time, or until to count days, not both.".into());
    }
    if let Some(until) = until {
        return between(read(&start, now)?.day(now), read(&until, now)?.day(now));
    }
    let zone = |name: Option<String>| name.map_or_else(|| Ok(now.time_zone().clone()), |name| find_zone(&name));
    let is_now = start.eq_ignore_ascii_case("now");
    if from.is_none() && to.is_none() {
        if is_now {
            return Ok(format!("It is {}.", place(now)));
        }
        let read = read(&start, now)?;
        if read.time.is_none() {
            return from_today(read.day(now), now.date());
        }
    }
    let to = zone(to)?;
    if is_now {
        let there = now.with_time_zone(to);
        return Ok(match from {
            None => format!("It is {}.", place(&there)),
            Some(from) => format!("It is {}, and {}.", place(&now.with_time_zone(find_zone(&from)?)), place(&there)),
        });
    }
    let from = zone(from)?;
    let read = read(&start, &now.with_time_zone(from.clone()))?;
    let from = if read.utc { TimeZone::UTC } else { from };
    let time = read.time.ok_or("Write the time to convert as well, such as 2027-02-14 15:00.")?;
    convert(read.day(&now.with_time_zone(from.clone())).to_datetime(time), &from, &to)
}

fn text(args: &Value, key: &str) -> Result<Option<String>, String> {
    let value = match args.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(value)) => value.trim().to_string(),
        Some(Value::Number(value)) => value.to_string(),
        Some(_) => return Err(format!("{key} must be text.")),
    };
    if value.chars().count() > MAX_CHARS {
        return Err(format!("{key} is too long. {HOW}"));
    }
    Ok(Some(value).filter(|value| !value.is_empty()))
}

fn convert(when: DateTime, from: &TimeZone, to: &TimeZone) -> Result<String, String> {
    let out_of_range = |_| "That date is too far away.".to_string();
    let at = |offset: Offset| offset.to_timestamp(when).map(|at| (at.to_zoned_datetime(from.clone()), at.to_zoned_datetime(to.clone()))).map_err(out_of_range);
    match from.to_ambiguous_timestamp(when).offset() {
        AmbiguousOffset::Unambiguous { offset } => {
            let (here, there) = at(offset)?;
            Ok(format!("{} is {}.", place(&here), place(&there)))
        }
        AmbiguousOffset::Fold { before, after } => {
            let (first, second) = (at(before)?.1, at(after)?.1);
            Ok(format!("{} comes twice in {}, as the clocks go back. It is {}, or {} ({}).", clock(when), name(from), place(&first), clock(second.datetime()), utc(second.offset())))
        }
        AmbiguousOffset::Gap { .. } => Err(format!("{} does not exist in {}: the clocks go forward past it.", clock(when), name(from))),
    }
}

fn between(start: Date, end: Date) -> Result<String, String> {
    let (first, last) = (start.min(end), start.max(end));
    Ok(match length(first, last)? {
        None => format!("Both are {}.", long(start)),
        Some(length) if start <= end => format!("From {} to {} is {length}.", long(start), long(end)),
        Some(length) => format!("{} is before {}, by {length}.", long(end), long(start)),
    })
}

fn from_today(day: Date, today: Date) -> Result<String, String> {
    Ok(match length(day.min(today), day.max(today))? {
        None => format!("{} is today.", long(day)),
        Some(length) if day > today => format!("{} is {length} from today, {}.", long(day), long(today)),
        Some(length) => format!("{} was {length} before today, {}.", long(day), long(today)),
    })
}

/// The days from one date to a later one, and the same in weeks or in years and months.
fn length(first: Date, last: Date) -> Result<Option<String>, String> {
    let failed = |_| "Those dates are too far apart.".to_string();
    let days = first.until(last).map_err(failed)?.get_days();
    if days == 0 {
        return Ok(None);
    }
    let span = first.until((Unit::Year, last)).map_err(failed)?;
    let (years, months) = (i64::from(span.get_years()), i64::from(span.get_months()));
    let mut also = Vec::new();
    if (7..366).contains(&days) {
        also.push(listed(&[(i64::from(days / 7), "week"), (i64::from(days % 7), "day")]));
    }
    if years > 0 || months > 0 {
        also.push(listed(&[(years, "year"), (months, "month"), (i64::from(span.get_days()), "day")]));
    }
    let days = listed(&[(i64::from(days), "day")]);
    Ok(Some(if also.is_empty() { days } else { format!("{days} ({})", also.join(", or ")) }))
}

fn listed(parts: &[(i64, &str)]) -> String {
    let parts: Vec<String> = parts.iter().filter(|(n, _)| *n != 0).map(|(n, unit)| format!("{n} {unit}{}", if *n == 1 { "" } else { "s" })).collect();
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => parts.concat(),
    }
}

fn long(day: Date) -> String {
    day.strftime("%A %-d %B %Y").to_string()
}

fn clock(when: DateTime) -> String {
    format!("{} on {}", when.strftime(if when.second() == 0 { "%H:%M" } else { "%H:%M:%S" }), long(when.date()))
}

fn place(at: &ZonedDateTime) -> String {
    let (zone, utc) = (name(at.time_zone()), utc(at.offset()));
    // A zone given as a distance from UTC, and UTC itself, have no other name.
    format!("{} in {zone}{}", clock(at.datetime()), if zone == utc { String::new() } else { format!(" ({utc})") })
}

fn name(zone: &TimeZone) -> String {
    match (zone.iana_name(), zone.to_fixed_offset()) {
        (Some(name), _) => name.into(),
        (None, Ok(offset)) => utc(offset),
        (None, Err(_)) => "the time zone of this computer".into(),
    }
}

fn utc(offset: Offset) -> String {
    let (sign, seconds) = (if offset.seconds() < 0 { '-' } else { '+' }, offset.seconds().abs());
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => "UTC".into(),
        (hours, 0) => format!("UTC{sign}{hours}"),
        (hours, minutes) => format!("UTC{sign}{hours}:{minutes:02}"),
    }
}

fn find_zone(wanted: &str) -> Result<TimeZone, String> {
    // Before the names: the data has an "Etc/GMT+5" that is five hours *behind*.
    if let Some(offset) = distance(wanted) {
        return Ok(TimeZone::fixed(offset));
    }
    if let Ok(zone) = tz::db().get(wanted) {
        return Ok(zone);
    }
    let city = wanted.split(',').next().unwrap_or(wanted).trim().replace(' ', "_");
    let named = tz::db().available().find(|name| name.as_str().rsplit_once('/').is_some_and(|(_, last)| last.eq_ignore_ascii_case(&city)));
    named
        .and_then(|name| tz::db().get(name.as_str()).ok())
        .ok_or_else(|| format!("There is no time zone called {wanted}. Use a name such as Europe/London or America/New_York, or UTC+2."))
}

/// `UTC+2`, `GMT-3:30`, `+05:30`.
fn distance(text: &str) -> Option<Offset> {
    let text = text.to_ascii_lowercase().replace(' ', "");
    let rest = text.strip_prefix("utc").or_else(|| text.strip_prefix("gmt")).unwrap_or(&text);
    let sign = match rest.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits = &rest[1..];
    let (hours, minutes) = digits.split_once(':').unwrap_or(if digits.len() == 4 { digits.split_at_checked(2)? } else { (digits, "0") });
    let (hours, minutes) = (number(hours)?, number(minutes)?);
    if hours > 14 || minutes > 59 {
        return None;
    }
    Offset::from_seconds(sign * (hours * 3600 + minutes * 60)).ok()
}

fn number(text: &str) -> Option<i32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) { None } else { text.parse().ok() }
}

#[derive(Default)]
struct Read {
    date: Option<Date>,
    time: Option<Time>,
    utc: bool,
}

impl Read {
    /// A time on its own is one of today. The answer says which day that is.
    fn day(&self, now: &ZonedDateTime) -> Date {
        self.date.unwrap_or_else(|| now.date())
    }
}

fn read(text: &str, now: &ZonedDateTime) -> Result<Read, String> {
    let bad = || format!("{text} is not a date or time this can read. {HOW}");
    let mut lower = text.to_ascii_lowercase().replace(',', " ").replace("a.m.", "am").replace("p.m.", "pm").replace(" am", "am").replace(" pm", "pm");
    // 2027-02-14T15:00
    if lower.as_bytes().get(10) == Some(&b't') && lower.is_char_boundary(10) {
        lower.replace_range(10..11, " ");
    }
    let mut read = Read::default();
    let (mut day, mut month, mut year) = (None, None, None);
    for word in lower.split_whitespace() {
        let date = match word {
            "on" | "at" | "of" | "the" => continue,
            _ if WEEKDAYS.contains(&word) => continue,
            "now" => {
                read.time = Some(now.time());
                Some(now.date())
            }
            "today" => Some(now.date()),
            "tomorrow" => Some(now.date().checked_add(1.day()).map_err(|_| bad())?),
            "yesterday" => Some(now.date().checked_sub(1.day()).map_err(|_| bad())?),
            _ => iso(word),
        };
        if let Some(date) = date {
            if read.date.replace(date).is_some() {
                return Err(bad());
            }
        } else if let Some((time, utc)) = time(word) {
            if read.time.replace(time).is_some() {
                return Err(bad());
            }
            read.utc = utc;
        } else if let Some(at) = MONTHS.iter().position(|name| *name == word || (word.len() >= 3 && name.starts_with(word.trim_end_matches('.')))) {
            if month.replace(at as i8 + 1).is_some() {
                return Err(bad());
            }
        } else {
            let digits = ["st", "nd", "rd", "th"].iter().find_map(|end| word.strip_suffix(end)).unwrap_or(word);
            let slot = if digits.len() == 4 { &mut year } else { &mut day };
            if slot.replace(number(digits).ok_or_else(bad)?).is_some() {
                return Err(bad());
            }
        }
    }
    match (day, month, year) {
        (None, None, None) => {}
        (Some(day), Some(month), Some(year)) if read.date.is_none() => {
            let day = i8::try_from(day).map_err(|_| bad())?;
            read.date = Some(Date::new(year as i16, month, day).map_err(|_| format!("There is no such day as {text}."))?);
        }
        (Some(_), Some(_), None) => return Err(format!("Write the year as well. {HOW}")),
        _ => return Err(bad()),
    }
    if read.date.is_none() && read.time.is_none() { Err(bad()) } else { Ok(read) }
}

/// Only year first: 03/04/2027 is a day in March or in April.
fn iso(word: &str) -> Option<Date> {
    let mut parts = word.split(['-', '/']);
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if year.len() != 4 || parts.next().is_some() {
        return None;
    }
    Date::new(number(year)? as i16, i8::try_from(number(month)?).ok()?, i8::try_from(number(day)?).ok()?).ok()
}

/// `15:00`, `15:00:30`, `3pm`, `3:30pm`, `noon`, and `15:00z`, which is UTC.
fn time(word: &str) -> Option<(Time, bool)> {
    match word {
        "noon" => return Some((Time::constant(12, 0, 0, 0), false)),
        "midnight" => return Some((Time::midnight(), false)),
        _ => {}
    }
    let (word, utc) = word.strip_suffix('z').map_or((word, false), |rest| (rest, true));
    let (digits, half) = match (word.strip_suffix("am"), word.strip_suffix("pm")) {
        (Some(rest), _) => (rest, Some(0)),
        (_, Some(rest)) => (rest, Some(12)),
        _ => (word, None),
    };
    if half.is_none() && !digits.contains(':') {
        return None;
    }
    let parts: Vec<i32> = digits.split(':').map(number).collect::<Option<_>>()?;
    let hour = match half {
        Some(_) if !(1..=12).contains(&parts[0]) => return None,
        Some(half) => parts[0] % 12 + half,
        None => parts[0],
    };
    if parts.len() > 3 {
        return None;
    }
    let part = |at: usize| i8::try_from(parts.get(at).copied().unwrap_or(0)).ok();
    Some((Time::new(i8::try_from(hour).ok()?, part(1)?, part(2)?, 0).ok()?, utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn now() -> ZonedDateTime {
        "2026-12-31T09:30:00+00:00[Europe/London]".parse().unwrap()
    }

    fn ask(args: Value) -> Result<String, String> {
        let said = answer(&args, &now());
        let (Ok(line) | Err(line)) = &said;
        assert!(line.chars().count() <= 300, "{} characters: {line}", line.chars().count());
        said
    }

    fn zones(start: &str, from: &str, to: &str) -> Result<String, String> {
        ask(json!({ "start": start, "from": from, "to": to }))
    }

    fn days(start: &str, until: &str) -> String {
        ask(json!({ "start": start, "until": until })).unwrap()
    }

    #[test]
    fn a_time_is_converted_with_the_day_it_falls_on() {
        assert_eq!(
            zones("2026-12-31 15:00", "Europe/London", "Asia/Tokyo").unwrap(),
            "15:00 on Thursday 31 December 2026 in Europe/London (UTC) is 00:00 on Friday 1 January 2027 in Asia/Tokyo (UTC+9)."
        );
        assert!(zones("2026-12-31 15:00", "UTC", "Asia/Kolkata").unwrap().contains("15:00 on Thursday 31 December 2026 in UTC is 20:30 on Thursday 31 December 2026 in Asia/Kolkata (UTC+5:30)"));
    }

    /// Calls a 30B model at 2 bits made, word for word. It fills in zones that
    /// are not needed.
    #[test]
    fn the_calls_of_a_real_model_are_answered() {
        for (call, said) in [
            (json!({"start":"2026-12-31","until":"2027-02-14"}), "45 days"),
            (json!({"start":"now","from":"Europe/London"}), "09:30"),
            (json!({"start":"2027-01-05 15:00","from":"America/New_York","to":"Europe/London"}), "is 20:00 on Tuesday 5 January 2027"),
            (json!({"start":"now","from":"Europe/London","to":"Asia/Tokyo"}), "18:30 on Thursday 31 December 2026 in Asia/Tokyo"),
            (json!({"start":"1990-03-12","from":"Europe/London","to":"Europe/London","until":"2026-12-31"}), "13443 days"),
            (json!({"start":"2027-07-04"}), "Sunday"),
        ] {
            let line = ask(call.clone());
            assert!(line.as_ref().is_ok_and(|line| line.contains(said)), "{call}: {line:?}");
        }
    }

    #[test]
    fn summer_time_counts_where_it_applies() {
        // The United States change three weeks before Europe.
        assert!(zones("2026-03-01 12:00", "America/New_York", "Europe/London").unwrap().contains("is 17:00"));
        assert!(zones("2026-03-15 12:00", "America/New_York", "Europe/London").unwrap().contains("is 16:00"));
        assert!(zones("2026-07-15 12:00", "America/New_York", "Europe/London").unwrap().contains("is 17:00"));
    }

    #[test]
    fn a_time_the_clocks_skip_is_refused_and_one_that_comes_twice_is_given_twice() {
        assert_eq!(
            zones("2027-03-28 01:30", "Europe/London", "UTC").unwrap_err(),
            "01:30 on Sunday 28 March 2027 does not exist in Europe/London: the clocks go forward past it."
        );
        assert_eq!(
            zones("2026-10-25 01:30", "Europe/London", "Asia/Tokyo").unwrap(),
            "01:30 on Sunday 25 October 2026 comes twice in Europe/London, as the clocks go back. It is 09:30 on Sunday 25 October 2026 in Asia/Tokyo (UTC+9), or 10:30 on Sunday 25 October 2026 (UTC+9)."
        );
    }

    #[test]
    fn zones_are_found_by_name_city_or_distance_from_utc() {
        for (to, clock) in [
            ("asia/tokyo", "00:00"), ("Tokyo", "00:00"), ("New York", "10:00"), ("New York, USA", "10:00"), ("Sao Paulo", "12:00"),
            ("UTC+2", "17:00"), ("GMT-5", "10:00"), ("+05:30", "20:30"), ("+0530", "20:30"), ("utc", "15:00"),
        ] {
            let said = zones("2026-12-31 15:00", "Europe/London", to).unwrap();
            assert!(said.contains(&format!(" is {clock} on ")), "{to}: {said}");
        }
        for wrong in ["Atlantis/Main", "PST8", "UTC+99", "+", "../etc/passwd", "/etc/localtime", "é"] {
            assert!(zones("15:00", "UTC", wrong).unwrap_err().starts_with("There is no time zone called"), "{wrong}");
        }
    }

    #[test]
    fn what_is_left_out_is_here_and_today() {
        assert!(ask(json!({ "start": "3pm", "to": "Asia/Tokyo" })).unwrap().starts_with("15:00 on Thursday 31 December 2026 in Europe/London (UTC) is 00:00 on Friday 1 January 2027"));
        assert!(ask(json!({ "start": "9am", "from": "Asia/Tokyo" })).unwrap().contains("is 00:00 on Thursday 31 December 2026 in Europe/London"));
        // It is already tomorrow there.
        assert!(ask(json!({ "start": "9am", "from": "Pacific/Kiritimati" })).unwrap().starts_with("09:00 on Thursday 31 December 2026"));
        assert!(ask(json!({ "start": "2026-12-31T15:00:00Z", "to": "Tokyo" })).unwrap().starts_with("15:00 on Thursday 31 December 2026 in UTC is 00:00"));
        assert!(ask(json!({ "start": "2026-12-31", "to": "Tokyo" })).unwrap_err().contains("Write the time"));
    }

    #[test]
    fn it_knows_what_time_it_is() {
        assert_eq!(ask(json!({ "start": "now" })).unwrap(), "It is 09:30 on Thursday 31 December 2026 in Europe/London (UTC).");
        assert_eq!(ask(json!({ "start": "now", "to": "Tokyo" })).unwrap(), "It is 18:30 on Thursday 31 December 2026 in Asia/Tokyo (UTC+9).");
        assert!(zones("now", "New York", "Tokyo").unwrap().starts_with("It is 04:30 on Thursday 31 December 2026 in America/New_York (UTC-5), and 18:30"));
        assert!(date_time(&json!({ "start": "now" })).unwrap().starts_with("It is "));
    }

    #[test]
    fn days_are_counted_both_ways_and_over_a_leap_day() {
        assert_eq!(days("2026-12-31", "2027-02-14"), "From Thursday 31 December 2026 to Sunday 14 February 2027 is 45 days (6 weeks and 3 days, or 1 month and 14 days).");
        assert!(days("2028-02-28", "2028-03-01").ends_with("is 2 days."));
        assert!(days("2027-02-28", "2027-03-01").ends_with("is 1 day."));
        assert_eq!(days("2027-01-02", "2026-12-31"), "Thursday 31 December 2026 is before Saturday 2 January 2027, by 2 days.");
        assert_eq!(days("today", "2026-12-31"), "Both are Thursday 31 December 2026.");
        assert!(days("1990-03-12", "today").contains("is 13443 days (36 years, 9 months and 19 days)."));
        // A day on which the clocks change is still one day.
        assert!(days("2027-03-27", "2027-03-29").ends_with("is 2 days."));
    }

    #[test]
    fn one_date_is_told_from_today() {
        assert_eq!(ask(json!({ "start": "2027-02-14" })).unwrap(), "Sunday 14 February 2027 is 45 days (6 weeks and 3 days, or 1 month and 14 days) from today, Thursday 31 December 2026.");
        assert_eq!(ask(json!({ "start": "yesterday" })).unwrap(), "Wednesday 30 December 2026 was 1 day before today, Thursday 31 December 2026.");
        assert_eq!(ask(json!({ "start": "today" })).unwrap(), "Thursday 31 December 2026 is today.");
    }

    #[test]
    fn dates_are_read_as_people_write_them() {
        for date in ["14 February 2027", "February 14, 2027", "14 Feb 2027", "Feb. 14th 2027", "Sunday, 14 February 2027", "the 14th of February 2027", "2027/02/14", "2027-2-14"] {
            assert!(days(date, "2027-02-15").ends_with("Monday 15 February 2027 is 1 day."), "{date}");
        }
        for (written, clock) in [("12am", "00:00"), ("12 pm", "12:00"), ("3:30 p.m.", "15:30"), ("noon", "12:00"), ("midnight", "00:00"), ("9:05", "09:05"), ("23:59:30", "23:59:30")] {
            assert!(zones(written, "UTC", "UTC").unwrap().starts_with(&format!("{clock} on")), "{written}");
        }
    }

    #[test]
    fn what_could_mean_two_things_or_nothing_is_refused() {
        for bad in ["03/04/2027", "soon", "2027-02-30", "2027-13-01", "25:00", "13pm", "0am", "12", "2027", "March 2027", "15:00 16:00", "2027-01-01 2027-01-02", "14 14 March 2027", "2027-02-14T15:00+01:00", "15:00:00:00", ":", "é日本語日本語", "14-Feb-27"] {
            assert!(ask(json!({ "start": bad, "until": "today" })).is_err(), "{bad}");
        }
        assert!(ask(json!({ "start": "30 February 2027" })).unwrap_err().contains("no such day"));
        assert!(ask(json!({ "start": "25 December" })).unwrap_err().contains("Write the year"));
        assert!(ask(json!({})).unwrap_err().contains("start is missing"));
        assert!(ask(json!({ "start": " " })).unwrap_err().contains("start is missing"));
        assert!(ask(json!({ "start": ["now"] })).unwrap_err().contains("must be text"));
        assert!(ask(json!({ "start": "9".repeat(5000) })).unwrap_err().contains("too long"));
        assert!(ask(json!({ "start": "now", "to": "UTC", "until": "today" })).unwrap_err().contains("not both"));
    }

    #[test]
    fn the_longest_answers_stay_short() {
        let zone = "America/Argentina/ComodRivadavia";
        zones("2026-09-30 23:59:59", "America/North_Dakota/New_Salem", zone).unwrap();
        zones("2026-11-01 01:59:59", "America/North_Dakota/New_Salem", zone).unwrap();
        zones("15:00", "UTC", &"x".repeat(MAX_CHARS)).unwrap_err();
        for far in ["9999-12-31 23:59", "0001-01-01 00:00"] {
            let _ = zones(far, "UTC-12", "UTC+14");
            let _ = ask(json!({ "start": far, "until": "today" }));
        }
        let _ = ask(json!({ "start": "9999-12-31", "until": "0001-01-01" })).unwrap();
    }
}
