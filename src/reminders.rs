//! Reminder times. Everything takes `now` (epoch milliseconds) so it can be tested at any hour;
//! times are local.
use chrono::{DateTime, Datelike as _, Duration, Local, NaiveTime, TimeZone as _, Timelike as _};

use crate::model::Note;

const MIN: i64 = 60 * 1000;
pub const SNOOZE_MS: i64 = 10 * MIN;
const MORNING_H: u32 = 9;
const EVENING_H: u32 = 18;

pub struct Preset {
    pub label: &'static str,
    pub at: i64,
}

fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().expect("a valid local time")
}

/// `days` after `now`'s date, at `hour`:00 local. A clock change that skips that hour lands an hour later.
fn day_at(now: i64, days: i64, hour: u32) -> i64 {
    let date = local(now).date_naive() + Duration::days(days);
    let naive = date.and_time(NaiveTime::from_hms_opt(hour, 0, 0).expect("a valid hour"));
    Local.from_local_datetime(&naive).earliest().unwrap_or_else(|| Local.from_utc_datetime(&naive)).timestamp_millis()
}

/// The menu's choices for `now`. "This evening" only shows until 5 PM, while it's still an hour off.
pub fn presets(now: i64) -> Vec<Preset> {
    let t = local(now);
    let to_monday = match (8 - t.weekday().number_from_monday()) % 7 {
        0 => 7,
        n => i64::from(n),
    };
    let mut list = vec![
        Preset { label: "In 20 minutes", at: now + 20 * MIN },
        Preset { label: "In 1 hour", at: now + 60 * MIN },
    ];
    if t.hour() < EVENING_H - 1 {
        list.push(Preset { label: "This evening", at: day_at(now, 0, EVENING_H) });
    }
    list.push(Preset { label: "Tomorrow morning", at: day_at(now, 1, MORNING_H) });
    let monday = if to_monday == 1 { "Monday morning" } else { "Next Monday" };
    list.push(Preset { label: monday, at: day_at(now, to_monday, MORNING_H) });
    list
}

fn live(notes: &[Note]) -> impl Iterator<Item = (usize, i64)> + '_ {
    notes.iter().enumerate().filter(|(_, n)| n.deleted_at.is_none()).filter_map(|(i, n)| n.remind_at.map(|t| (i, t)))
}

/// The next reminder to wait for.
pub fn next_due(notes: &[Note]) -> Option<i64> {
    live(notes).map(|(_, t)| t).min()
}

/// Indexes of notes whose reminder time has come.
pub fn due_now(notes: &[Note], now: i64) -> Vec<usize> {
    live(notes).filter(|&(_, t)| t <= now).map(|(i, _)| i).collect()
}

/// "Today 3:30 PM", "Tomorrow 9:00 AM", "Mon 16 Nov 9:00 AM".
pub fn describe(when: i64, now: i64) -> String {
    let w = local(when);
    let time = w.format("%-I:%M %p");
    let days = (w.date_naive() - local(now).date_naive()).num_days();
    match days {
        0 => format!("Today {time}"),
        1 => format!("Tomorrow {time}"),
        -1 => format!("Yesterday {time}"),
        _ => format!("{} {time}", w.format("%a %-d %b")),
    }
}

/// Reads "2026-11-12" and "9:30" or "21:30" from the pick-a-time form.
pub fn parse_local(date: &str, time: &str) -> Option<i64> {
    let date = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let time = NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()?;
    Local.from_local_datetime(&date.and_time(time)).earliest().map(|t| t.timestamp_millis())
}

/// The pick-a-time form starts an hour from now, on the next quarter hour.
pub fn form_default(now: i64) -> (String, String) {
    let t = local(now + 60 * MIN);
    let quarter = (t.minute() + 14) / 15 * 15;
    let t = if quarter == 60 { t + Duration::minutes(i64::from(60 - t.minute())) } else { t.with_minute(quarter).expect("a valid minute") };
    (t.format("%Y-%m-%d").to_string(), t.format("%H:%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::Style;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp_millis()
    }

    #[test]
    fn afternoon_presets_include_this_evening() {
        let list = presets(at(2026, 11, 11, 14, 0));
        assert_eq!(list.iter().map(|p| p.label).collect::<Vec<_>>(), ["In 20 minutes", "In 1 hour", "This evening", "Tomorrow morning", "Next Monday"]);
        assert_eq!(list[2].at, at(2026, 11, 11, 18, 0));
        assert_eq!(list[3].at, at(2026, 11, 12, 9, 0));
        assert_eq!(list[4].at, at(2026, 11, 16, 9, 0));
    }

    #[test]
    fn evening_drops_off_late() {
        assert!(!presets(at(2026, 11, 11, 20, 0)).iter().any(|p| p.label == "This evening"));
    }

    #[test]
    fn on_sunday_monday_is_tomorrow_and_says_so() {
        let monday = presets(at(2026, 11, 15, 10, 0)).pop().unwrap();
        assert_eq!(monday.label, "Monday morning");
        assert_eq!(monday.at, at(2026, 11, 16, 9, 0));
    }

    #[test]
    fn on_monday_next_monday_is_a_week_off() {
        assert_eq!(presets(at(2026, 11, 16, 10, 0)).pop().unwrap().at, at(2026, 11, 23, 9, 0));
    }

    #[test]
    fn next_due_ignores_cleared_and_trashed_notes() {
        let note = |remind: Option<i64>, deleted: Option<i64>| Note { remind_at: remind, deleted_at: deleted, ..Note::blank(0, Style::Sticky, None) };
        let notes = [note(Some(300), None), note(Some(100), Some(5)), note(None, None), note(Some(200), None)];
        assert_eq!(next_due(&notes), Some(200));
        assert_eq!(next_due(&[]), None);
        assert_eq!(due_now(&notes, 250), vec![3]);
    }

    #[test]
    fn describe_reads_relative_days() {
        let now = at(2026, 11, 11, 14, 0);
        assert_eq!(describe(at(2026, 11, 11, 18, 0), now), "Today 6:00 PM");
        assert_eq!(describe(at(2026, 11, 12, 9, 0), now), "Tomorrow 9:00 AM");
        assert_eq!(describe(at(2026, 11, 16, 9, 5), now), "Mon 16 Nov 9:05 AM");
    }

    #[test]
    fn the_form_parses_and_starts_on_a_quarter_hour() {
        assert_eq!(parse_local("2026-11-12", "21:30"), Some(at(2026, 11, 12, 21, 30)));
        assert_eq!(parse_local("tomorrow", "9"), None);
        assert_eq!(form_default(at(2026, 11, 11, 14, 7)), ("2026-11-11".into(), "15:15".into()));
        assert_eq!(form_default(at(2026, 11, 11, 23, 50)), ("2026-11-12".into(), "01:00".into()));
    }
}
