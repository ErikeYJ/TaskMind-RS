use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueLabel {
    pub text: String,
    pub tone: DueTone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueTone {
    Overdue,
    Today,
    Soon,
    Normal,
    None,
}

pub fn now_local() -> DateTime<Local> {
    Local::now()
}

pub fn now_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn to_date_string(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn to_time_string(dt: DateTime<Local>) -> String {
    dt.format("%H:%M").to_string()
}

pub fn get_today_string(now: DateTime<Local>) -> String {
    to_date_string(now.date_naive())
}

pub fn get_local_time_zone() -> String {
    std::env::var("TZ")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| iana_time_zone::get_timezone().ok())
        .unwrap_or_else(|| "Asia/Shanghai".to_string())
}

pub fn parse_local_date(date_string: Option<&str>) -> Option<NaiveDate> {
    let value = date_string?;
    let (year, month, day) = parse_ymd(value)?;
    NaiveDate::from_ymd_opt(year, month, day)
}

fn parse_ymd(value: &str) -> Option<(i32, u32, u32)> {
    let re = ymd_regex();
    let caps = re.captures(value)?;
    Some((
        caps.get(1)?.as_str().parse().ok()?,
        caps.get(2)?.as_str().parse().ok()?,
        caps.get(3)?.as_str().parse().ok()?,
    ))
}

pub fn is_valid_date_string(date_string: Option<&str>) -> bool {
    parse_local_date(date_string).is_some()
}

pub fn is_valid_time_string(time_string: Option<&str>) -> bool {
    let Some(value) = time_string else {
        return false;
    };
    let re = time_regex();
    if !re.is_match(value) {
        return false;
    }
    let Some((h, m)) = parse_hm(value) else {
        return false;
    };
    (0..=23).contains(&h) && (0..=59).contains(&m)
}

fn parse_hm(value: &str) -> Option<(u32, u32)> {
    let (left, right) = value.split_once(':')?;
    let h: u32 = left.parse().ok()?;
    let m: u32 = right.parse().ok()?;
    Some((h, m))
}

pub fn combine_date_time(
    date_string: Option<&str>,
    time_string: Option<&str>,
    local: bool,
) -> Option<DateTime<Local>> {
    let date = parse_local_date(date_string)?;
    let (hour, minute, second, nano) = if is_valid_time_string(time_string) {
        let (h, m) = parse_hm(time_string?)?;
        (h, m, 0, 0)
    } else {
        (23, 59, 59, 999_000_000)
    };
    let naive = date.and_hms_nano_opt(hour, minute, second, nano)?;
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => Some(dt),
        chrono::LocalResult::Ambiguous(dt, _) => Some(dt),
        chrono::LocalResult::None => {
            if local {
                None
            } else {
                None
            }
        }
    }
}

pub fn is_task_overdue(
    due_date: Option<&str>,
    due_time: Option<&str>,
    now: DateTime<Local>,
) -> bool {
    let Some(date) = parse_local_date(due_date) else {
        return false;
    };
    let today = now.date_naive();
    if date < today {
        return true;
    }
    if date > today {
        return false;
    }
    if !is_valid_time_string(due_time) {
        return false;
    }
    match combine_date_time(due_date, due_time, true) {
        Some(due) => due < now,
        None => false,
    }
}

pub fn format_due_label(
    due_date: Option<&str>,
    due_time: Option<&str>,
    now: DateTime<Local>,
) -> DueLabel {
    let Some(date_value) = due_date else {
        return DueLabel {
            text: "未设日期".into(),
            tone: DueTone::None,
        };
    };
    let Some(due_date_naive) = parse_local_date(Some(date_value)) else {
        return DueLabel {
            text: "日期无效".into(),
            tone: DueTone::None,
        };
    };
    let base = now.date_naive();
    let diff = (due_date_naive - base).num_days();
    let time = if is_valid_time_string(due_time) {
        format!(" {}", due_time.unwrap_or(""))
    } else {
        String::new()
    };

    if diff < 0 {
        return DueLabel {
            text: format!("逾期 {} 天{}", diff.abs(), time),
            tone: DueTone::Overdue,
        };
    }
    if diff == 0 {
        if is_valid_time_string(due_time) {
            if let Some(due) = combine_date_time(due_date, due_time, true) {
                if due < now {
                    let minutes = ((now - due).num_minutes()).max(1);
                    let late = if minutes < 60 {
                        format!("{minutes} 分钟")
                    } else {
                        format!("{} 小时", minutes / 60)
                    };
                    return DueLabel {
                        text: format!("已超时 {late}"),
                        tone: DueTone::Overdue,
                    };
                }
            }
        }
        return DueLabel {
            text: format!("今天{time}"),
            tone: DueTone::Today,
        };
    }
    if diff == 1 {
        return DueLabel {
            text: format!("明天{time}"),
            tone: DueTone::Soon,
        };
    }
    if diff > 1 && diff <= 7 {
        let weekday = weekday_cn(due_date_naive.weekday());
        return DueLabel {
            text: format!("周{weekday}{time}"),
            tone: DueTone::Normal,
        };
    }
    if due_date_naive.year() == now.year() {
        return DueLabel {
            text: format!(
                "{}月{}日{}",
                due_date_naive.month(),
                due_date_naive.day(),
                time
            ),
            tone: DueTone::Normal,
        };
    }
    DueLabel {
        text: format!(
            "{}年{}月{}日{}",
            due_date_naive.year(),
            due_date_naive.month(),
            due_date_naive.day(),
            time
        ),
        tone: DueTone::Normal,
    }
}

pub fn weekday_cn(day: Weekday) -> &'static str {
    match day {
        Weekday::Sun => "日",
        Weekday::Mon => "一",
        Weekday::Tue => "二",
        Weekday::Wed => "三",
        Weekday::Thu => "四",
        Weekday::Fri => "五",
        Weekday::Sat => "六",
    }
}

pub fn weekday_label(date_string: &str) -> String {
    match parse_local_date(Some(date_string)) {
        Some(date) => format!("周{}", weekday_cn(date.weekday())),
        None => String::new(),
    }
}

pub fn parse_iso_to_local(iso: Option<&str>) -> Option<DateTime<Local>> {
    let value = iso?;
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.with_timezone(&Local))
}

pub fn format_timestamp(iso: Option<&str>) -> String {
    match parse_iso_to_local(iso) {
        Some(dt) => dt.format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

pub fn format_short_date_time(iso: Option<&str>) -> String {
    match parse_iso_to_local(iso) {
        Some(dt) => dt.format("%-m月%-d日 %H:%M").to_string(),
        None => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NaturalDateResult {
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub matched: bool,
}

fn normalize_natural_input(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.trim().chars() {
        match ch {
            '０'..='９' => {
                let code = ch as u32 - 0xfee0;
                if let Some(c) = char::from_u32(code) {
                    out.push(c);
                }
            }
            '：' => out.push(':'),
            '／' => out.push('/'),
            '－' => out.push('-'),
            _ => out.push(ch),
        }
    }
    out
}

fn next_monday(base: NaiveDate) -> NaiveDate {
    let day = base.weekday().num_days_from_monday();
    let days = (7 - day) as i64;
    base + Duration::days(days)
}

fn weekday_from_cn(ch: &str) -> Option<u32> {
    Some(match ch {
        "日" | "天" => 0,
        "一" => 1,
        "二" => 2,
        "三" => 3,
        "四" => 4,
        "五" => 5,
        "六" => 6,
        _ => return None,
    })
}

fn parse_time_part(text: &str) -> Option<String> {
    let period_re = period_time_regex();
    let colon_re = colon_time_regex();
    let plain_re = plain_time_regex();

    let mut period = String::new();
    let mut hour_text = String::new();
    let mut minute_text = String::new();

    if let Some(caps) = period_re.captures(text) {
        period = caps.get(1)?.as_str().to_string();
        hour_text = caps.get(2)?.as_str().to_string();
        minute_text = caps
            .get(3)
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| "0".to_string());
    } else if let Some(caps) = colon_re.captures(text) {
        hour_text = caps.get(1)?.as_str().to_string();
        minute_text = caps.get(2)?.as_str().to_string();
    } else if let Some(caps) = plain_re.captures(text) {
        hour_text = caps.get(1)?.as_str().to_string();
        minute_text = caps
            .get(2)
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| "0".to_string());
    }

    if hour_text.is_empty() {
        return None;
    }
    let mut hour: i32 = hour_text.parse().ok()?;
    let minute: i32 = if minute_text.is_empty() {
        0
    } else {
        minute_text.parse().ok()?
    };
    if !(0..=59).contains(&minute) {
        return None;
    }
    match period.as_str() {
        "下午" | "晚上" | "夜里" => {
            if hour < 12 {
                hour += 12;
            }
        }
        "中午" => {
            if hour < 11 {
                hour += 12;
            }
        }
        "凌晨" => {
            if hour == 12 {
                hour = 0;
            }
        }
        _ => {}
    }
    if !(0..=23).contains(&hour) {
        return None;
    }
    Some(format!("{hour:02}:{minute:02}"))
}

pub fn parse_natural_date(input: &str, now: DateTime<Local>) -> NaturalDateResult {
    let text = normalize_natural_input(input);
    if text.is_empty() {
        return NaturalDateResult {
            due_date: None,
            due_time: None,
            matched: false,
        };
    }

    let base = now.date_naive();
    let mut date: Option<NaiveDate> = None;

    if let Some(caps) = explicit_full_regex().captures(&text) {
        let y: i32 = caps.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let m: u32 = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let d: u32 = caps.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        date = NaiveDate::from_ymd_opt(y, m, d);
    } else if let Some(caps) = explicit_month_day_regex().captures(&text) {
        let m: u32 = caps.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let d: u32 = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        date = NaiveDate::from_ymd_opt(now.year(), m, d);
    } else if let Some(caps) = next_week_regex().captures(&text) {
        if let Some(ch) = caps.get(1) {
            if let Some(target) = weekday_from_cn(ch.as_str()) {
                let monday = next_monday(base);
                let offset = if target == 0 { 6 } else { target - 1 };
                date = Some(monday + Duration::days(offset as i64));
            }
        }
    } else if text.contains("下周") {
        date = Some(next_monday(base));
    } else if let Some(caps) = weekday_regex().captures(&text) {
        if let Some(ch) = caps.get(1) {
            if let Some(target) = weekday_from_cn(ch.as_str()) {
                let current = base.weekday().num_days_from_sunday();
                let delta = (target + 7 - current) % 7;
                date = Some(base + Duration::days(delta as i64));
            }
        }
    } else if text.contains("大后天") {
        date = Some(base + Duration::days(3));
    } else if text.contains("后天") {
        date = Some(base + Duration::days(2));
    } else if text.contains("明天") || text.contains("明日") {
        date = Some(base + Duration::days(1));
    } else if text.contains("今天") || text.contains("今日") {
        date = Some(base);
    }

    let due_time = parse_time_part(&text);

    if date.is_none() && due_time.is_none() {
        return NaturalDateResult {
            due_date: None,
            due_time: None,
            matched: false,
        };
    }

    let date = if date.is_none() && due_time.is_some() {
        Some(base)
    } else {
        date
    };

    NaturalDateResult {
        due_date: date.map(to_date_string),
        due_time,
        matched: true,
    }
}

pub fn add_months_clamped(date: NaiveDate, months: i32) -> NaiveDate {
    let total = date.year() * 12 + (date.month() as i32 - 1) + months;
    let year = total.div_euclid(12);
    let month = (total.rem_euclid(12)) as u32 + 1;
    let mut day = date.day();
    loop {
        if let Some(candidate) = NaiveDate::from_ymd_opt(year, month, day) {
            return candidate;
        }
        if day <= 1 {
            return NaiveDate::from_ymd_opt(year, month, 1)
                .unwrap_or_else(|| NaiveDate::from_ymd_opt(year, month, 28).unwrap_or(date));
        }
        day -= 1;
    }
}

pub fn local_datetime(date: NaiveDate, time: NaiveTime) -> Option<DateTime<Local>> {
    let naive = NaiveDateTime::new(date, time);
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => Some(dt),
        chrono::LocalResult::Ambiguous(dt, _) => Some(dt),
        chrono::LocalResult::None => None,
    }
}

fn ymd_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})$").unwrap())
}

fn time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([01]\d|2[0-3]):[0-5]\d$").unwrap())
}

fn period_time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(上午|早上|早晨|凌晨|中午|下午|晚上|夜里)\s*(\d{1,2})\s*[点时:]\s*(\d{1,2})?\s*分?")
            .unwrap()
    })
}

fn colon_time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d{1,2}):(\d{2})").unwrap())
}

fn plain_time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d{1,2})\s*[点时:]\s*(\d{1,2})?\s*分?").unwrap())
}

fn explicit_full_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(\d{4})\s*[年\-/.]\s*(\d{1,2})\s*[月\-/.]\s*(\d{1,2})\s*[日号]?").unwrap()
    })
}

fn explicit_month_day_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d{1,2})\s*月\s*(\d{1,2})\s*[日号]").unwrap())
}

fn next_week_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"下周([一二三四五六日天])").unwrap())
}

fn weekday_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:周|星期|礼拜)([一二三四五六日天])").unwrap())
}

#[allow(dead_code)]
pub fn datetime_to_iso(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}
