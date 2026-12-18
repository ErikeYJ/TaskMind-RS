use crate::models::SnoozeOption;
use chrono::{DateTime, Duration, Local, NaiveTime, TimeZone};

pub fn snooze_until(option: SnoozeOption, now: DateTime<Local>) -> DateTime<Local> {
    match option {
        SnoozeOption::TenMinutes => now + Duration::minutes(10),
        SnoozeOption::OneHour => now + Duration::hours(1),
        SnoozeOption::Tomorrow => {
            let next_day = now.date_naive() + Duration::days(1);
            let time = NaiveTime::from_hms_opt(9, 0, 0).expect("valid time");
            let naive = next_day.and_time(time);
            match Local.from_local_datetime(&naive) {
                chrono::LocalResult::Single(dt) => dt,
                chrono::LocalResult::Ambiguous(dt, _) => dt,
                chrono::LocalResult::None => now + Duration::days(1),
            }
        }
    }
}
