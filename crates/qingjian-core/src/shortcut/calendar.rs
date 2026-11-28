//! 日期、时间、星期的各种常用写法。
//!
//! `rq` / `sj` / `xq` 的前三条保持原有顺序；新增写法排在后面，给导入表格、文件名和跨时区日志留出常用格式。

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{Span, Zoned};

use super::numeral::chinese_lower;

/// 表达式模式里敲的日期，以及 `vnow` / 日期加减：返回中文日期在前，数字日期随后。
pub fn input_date_forms(body: &str, now: &Zoned) -> Option<Vec<String>> {
    now_forms(body, now)
        .or_else(|| shift_by_days(body))
        .or_else(|| date_forms_of(body))
}

/// `now`、`now+4`、`now-4`、`now;-4` 等相对今天的日期。
fn now_forms(body: &str, now: &Zoned) -> Option<Vec<String>> {
    let days = parse_now_offset(body.strip_prefix("now")?)?;
    let moved = now.date().checked_add(Span::new().days(days)).ok()?;
    date_forms_of(&format!(
        "{}.{}.{}",
        moved.year(),
        moved.month(),
        moved.day()
    ))
}

/// `now` 后的天数偏移。分号和冒号是键盘变体；不写符号表示往后。
fn parse_now_offset(rest: &str) -> Option<i64> {
    if rest.is_empty() {
        return Some(0);
    }
    let trimmed = rest.trim_start_matches([';', '；', ':', '：']);
    if trimmed.is_empty() {
        return None;
    }
    let (sign, digits) = match trimmed.as_bytes()[0] {
        b'+' => (1, &trimmed[1..]),
        b'-' => (-1, &trimmed[1..]),
        _ => (1, trimmed),
    };
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(sign * digits.parse::<i64>().ok()?)
}

/// 完整日期末尾的 `+N` / `-N` 天数偏移。
fn shift_by_days(body: &str) -> Option<Vec<String>> {
    let (head, days) = split_day_offset(body)?;
    // `1998-3-8-1` 既可读作四段日期，也可读作减一天；沿用「多于三段不是日期」的既有约定。
    if days < 0 && head.contains('-') {
        return None;
    }
    let mut parts = head.split(['.', '-', '/']);
    let year = parse_year(parts.next()?, 3, false)?;
    let month: i8 = parts.next()?.parse().ok()?;
    let day: i8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || year < 100 {
        return None;
    }
    let date = Date::new(year, month, day).ok()?;
    let moved = date.checked_add(Span::new().days(days)).ok()?;
    date_forms_of(&format!(
        "{}.{}.{}",
        moved.year(),
        moved.month(),
        moved.day()
    ))
}

/// 末尾的 `+N` / `-N` 天数与它前面的日期部分。
fn split_day_offset(body: &str) -> Option<(&str, i64)> {
    let at = body.rfind(['+', '-'])?;
    if at == 0 || at + 1 >= body.len() {
        return None;
    }
    let (head, tail) = body.split_at(at);
    let digits = &tail[1..];
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let count: i64 = digits.parse().ok()?;
    Some((head, if tail.starts_with('-') { -count } else { count }))
}

/// 公历年、年月或完整日期。单年份和年月要求四位，完整日期允许三位年。
fn date_forms_of(body: &str) -> Option<Vec<String>> {
    let (negative, positive_body) = body
        .strip_prefix('-')
        .map_or((false, body), |rest| (true, rest));
    let used: Vec<char> = ['.', '-', '/']
        .into_iter()
        .filter(|separator| positive_body.contains(*separator))
        .collect();
    if used.len() > 1 {
        return None;
    }
    let parts: Vec<&str> = match used.first() {
        Some(separator) => positive_body.split(*separator).collect(),
        None => vec![positive_body],
    };
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let year = parse_year(parts[0], parts.len(), negative)?;
    let month: i8 = parts.get(1).map_or(Some(1), |text| text.parse().ok())?;
    let day: i8 = parts.get(2).map_or(Some(1), |text| text.parse().ok())?;
    let date = Date::new(year, month, day).ok()?;
    let has_month = parts.len() >= 2;
    let has_day = parts.len() >= 3;
    let (month, day) = (date.month(), date.day());

    let chinese = if has_day {
        format!(
            "{}年{}月{}日",
            chinese_year(year),
            chinese_lower(&month.to_string()),
            chinese_lower(&day.to_string())
        )
    } else if has_month {
        format!(
            "{}年{}月",
            chinese_year(year),
            chinese_lower(&month.to_string())
        )
    } else {
        format!("{}年", chinese_year(year))
    };
    let chinese_numeric = if has_day {
        format!("{year}年{month}月{day}日")
    } else if has_month {
        format!("{year}年{month}月")
    } else {
        format!("{year}年")
    };
    let mut forms = vec![chinese, chinese_numeric];
    if has_day {
        let weekday = weekday_name(date.weekday());
        let weekday_long = weekday_long_name(date.weekday());
        let iso = date.iso_week_date();
        forms.extend([
            format!("{year}-{month:02}-{day:02}"),
            format!("{year}/{month:02}/{day:02}"),
            format!("{year}.{month:02}.{day:02}"),
            format!("{year}年{month}月{day}日 {weekday_long}"),
            format!("{year}-{month:02}-{day:02} {weekday}"),
            format!("{month}月{day}日"),
            format!("{year:04}{month:02}{day:02}"),
            format!("{:02}-{month:02}-{day:02}", year % 100),
            format!("{day:02}/{month:02}/{year}"),
            format!("{month:02}/{day:02}/{year}"),
            format!(
                "{}-W{:02}-{}",
                iso.year(),
                iso.week(),
                iso.weekday().to_monday_one_offset()
            ),
        ]);
    } else if has_month {
        forms.extend([
            format!("{year}-{month:02}"),
            format!("{year}/{month:02}"),
            format!("{year}.{month:02}"),
            format!("{:02}-{month:02}", year % 100),
        ]);
    } else {
        forms.push(year.to_string());
    }
    forms.dedup();
    Some(forms)
}

/// 规范年份：单年 / 年月恰好四位，完整日期允许三或四位；只接受 ASCII 数字（负号另行给出）。
fn parse_year(text: &str, part_count: usize, negative: bool) -> Option<i16> {
    let valid_len = if part_count == 3 {
        matches!(text.len(), 3 | 4)
    } else {
        text.len() == 4
    };
    if !valid_len || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let magnitude: i16 = text.parse().ok()?;
    if magnitude == 0 {
        return None;
    }
    Some(if negative { -magnitude } else { magnitude })
}

/// 年份逐位读：`2006` → 二〇〇六。
fn chinese_year(year: i16) -> String {
    const DIGITS: [&str; 10] = ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    if year < 0 {
        return format!("前{}", chinese_year(year.unsigned_abs() as i16));
    }
    year.to_string()
        .bytes()
        .map(|byte| DIGITS[usize::from(byte.wrapping_sub(b'0'))])
        .collect()
}

/// `rq`：今天。前三条保持原有顺序，其余补入导入表格、文件名和日期代码常用格式。
pub fn date_forms(now: &Zoned) -> Vec<String> {
    let (year, month, day) = (now.year(), now.month(), now.day());
    let weekday = weekday_name(now.weekday());
    let weekday_long = weekday_long_name(now.weekday());
    let iso = now.date().iso_week_date();
    let mut forms = vec![
        format!("{year}年{month}月{day}日"),
        format!("{year}-{month:02}-{day:02}"),
        format!("{year}/{month:02}/{day:02}"),
    ];
    forms.extend([
        format!("{year}年{month}月{day}日 {weekday_long}"),
        format!("{year}-{month:02}-{day:02} {weekday}"),
        format!("{year}.{month:02}.{day:02}"),
        format!("{month}月{day}日"),
        format!("{year:04}{month:02}{day:02}"),
        format!("{:02}-{month:02}-{day:02}", year % 100),
        format!("{day:02}/{month:02}/{year}"),
        format!("{month:02}/{day:02}/{year}"),
        format!(
            "{}-W{:02}-{}",
            iso.year(),
            iso.week(),
            iso.weekday().to_monday_one_offset()
        ),
        format!(
            "{}年{}月{}日",
            chinese_year(year),
            chinese_lower(&month.to_string()),
            chinese_lower(&day.to_string())
        ),
    ]);
    forms.dedup();
    forms
}

/// `sj`：现在。前三条保持原有顺序，后面补毫秒、完整日期时间、12 小时制与纯数字格式。
pub fn time_forms(now: &Zoned) -> Vec<String> {
    let (year, month, day) = (now.year(), now.month(), now.day());
    let (hour, minute, second) = (now.hour(), now.minute(), now.second());
    let millis = now.millisecond();
    let (hour12, meridiem_cn, meridiem_en) = match hour {
        0 => (12, "午夜", "AM"),
        1..=11 => (hour, "上午", "AM"),
        12 => (12, "中午", "PM"),
        _ => (hour - 12, "下午", "PM"),
    };
    vec![
        format!("{hour:02}:{minute:02}"),
        format!("{hour:02}:{minute:02}:{second:02}"),
        format!("{hour}点{minute:02}分"),
        format!("{hour:02}:{minute:02}:{second:02}.{millis:03}"),
        format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millis:03}"),
        format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"),
        format!("{hour}点{minute:02}分{second:02}秒"),
        format!("{meridiem_cn}{hour12}:{minute:02}"),
        format!("{hour12}:{minute:02} {meridiem_en}"),
        format!("{hour:02}{minute:02}{second:02}{millis:03}"),
        format!("{hour:02}{minute:02}{second:02}"),
        format!("{hour:02}{minute:02}"),
        format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}"),
        format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}"),
    ]
}

/// 表达式键之后是这个词时出时间戳（`vts`）。
pub const TIMESTAMP_KEYWORD: &str = "ts";

/// `vts`：Unix 秒、UTC RFC 3339、Unix 毫秒、带本地时区偏移的 ISO 8601（后两条带毫秒）。
pub fn timestamp_forms(now: &Zoned) -> Vec<String> {
    let instant = now.timestamp();
    let unix_nanoseconds = instant.as_nanosecond();
    let seconds = unix_nanoseconds.div_euclid(1_000_000_000);
    let unix_millis = unix_nanoseconds.div_euclid(1_000_000);
    let display_millis = now.millisecond();
    vec![
        seconds.to_string(),
        format!(
            "{}.{display_millis:03}Z",
            now.with_time_zone(TimeZone::UTC)
                .strftime("%Y-%m-%dT%H:%M:%S")
        ),
        unix_millis.to_string(),
        format!(
            "{}.{display_millis:03}{}",
            now.strftime("%Y-%m-%dT%H:%M:%S"),
            now.strftime("%:z")
        ),
    ]
}

/// 指定本地时刻：三至七段，未指定的时分秒及毫秒为零。
pub(super) fn moment_of(at: &str, now: &Zoned) -> Option<Zoned> {
    if at.trim().is_empty() {
        return Some(now.clone());
    }
    let parts: Vec<&str> = at
        .split(['.', '-', '/', ':', '：', ';', '；'])
        .map(str::trim)
        .collect();
    if !(3..=7).contains(&parts.len())
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let year = parts[0].parse().ok()?;
    let month = parts[1].parse().ok()?;
    let day = parts[2].parse().ok()?;
    let field = |index| {
        parts
            .get(index)
            .map_or(Some(0), |part: &&str| part.parse::<i32>().ok())
    };
    let hour = field(3)?;
    let minute = field(4)?;
    let second = field(5)?;
    let millis = field(6)?;
    if !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
        || !(0..=999).contains(&millis)
    {
        return None;
    }
    Date::new(year, month, day)
        .ok()?
        .at(hour as i8, minute as i8, second as i8, millis * 1_000_000)
        .to_zoned(now.time_zone().clone())
        .ok()
}

/// `xq`：`星期四`、`周四`、`礼拜四`。
pub fn weekday_forms(now: &Zoned) -> Vec<String> {
    let name = weekday_name(now.weekday());
    vec![
        format!("星期{name}"),
        format!("周{name}"),
        format!("礼拜{name}"),
    ]
}

fn weekday_name(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "一",
        Weekday::Tuesday => "二",
        Weekday::Wednesday => "三",
        Weekday::Thursday => "四",
        Weekday::Friday => "五",
        Weekday::Saturday => "六",
        Weekday::Sunday => "日",
    }
}

fn weekday_long_name(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "星期一",
        Weekday::Tuesday => "星期二",
        Weekday::Wednesday => "星期三",
        Weekday::Thursday => "星期四",
        Weekday::Friday => "星期五",
        Weekday::Saturday => "星期六",
        Weekday::Sunday => "星期日",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定的北京时间：2026-11-01 17:07:25.123。用固定偏移，避免依赖 CI 的 tzdata。
    fn fixed() -> Zoned {
        jiff::civil::date(2026, 11, 1)
            .at(17, 7, 25, 123_000_000)
            .to_zoned(TimeZone::fixed(jiff::tz::offset(8)))
            .unwrap()
    }

    #[test]
    fn date_covers_common_layouts_and_keeps_the_first_three() {
        let forms = date_forms(&fixed());
        assert_eq!(&forms[..3], ["2026年11月1日", "2026-11-01", "2026/11/01"]);
        assert!(forms.iter().any(|form| form == "2026年11月1日 星期日"));
        assert!(forms.iter().any(|form| form == "20261101"));
        assert!(forms.iter().any(|form| form == "26-11-01"));
        assert!(forms.iter().any(|form| form == "01/11/2026"));
        assert!(forms.iter().any(|form| form == "二〇二六年十一月一日"));
    }

    #[test]
    fn time_covers_common_layouts_and_keeps_the_first_three() {
        let forms = time_forms(&fixed());
        assert_eq!(&forms[..3], ["17:07", "17:07:25", "17点07分"]);
        assert!(forms.iter().any(|form| form == "17:07:25.123"));
        assert!(forms.iter().any(|form| form == "2026-11-01 17:07:25"));
        assert!(forms.iter().any(|form| form == "下午5:07"));
        assert!(forms.iter().any(|form| form == "170725"));
    }

    #[test]
    fn timestamp_uses_unix_utc_and_fixed_local_offset() {
        assert_eq!(
            timestamp_forms(&fixed()),
            [
                "1793524045",
                "2026-11-01T09:07:25.123Z",
                "1793524045123",
                "2026-11-01T17:07:25.123+08:00"
            ]
        );
    }

    #[test]
    fn timestamp_keeps_milliseconds_positive_before_the_unix_epoch() {
        let utc = jiff::civil::date(1969, 12, 31)
            .at(23, 59, 59, 500_000_000)
            .to_zoned(TimeZone::UTC)
            .unwrap();
        let local = utc.with_time_zone(TimeZone::fixed(jiff::tz::offset(8)));
        assert_eq!(
            timestamp_forms(&utc),
            [
                "-1",
                "1969-12-31T23:59:59.500Z",
                "-500",
                "1969-12-31T23:59:59.500+00:00"
            ]
        );
        let local_forms = timestamp_forms(&local);
        assert_eq!(local_forms[1], "1969-12-31T23:59:59.500Z");
        assert_eq!(local_forms[3], "1970-01-01T07:59:59.500+08:00");
    }

    #[test]
    fn dates_shift_across_month_year_and_leap_day() {
        let shifted = |body| input_date_forms(body, &fixed()).unwrap();
        assert!(
            shifted("2024.2.28+1")
                .iter()
                .any(|form| form == "2024-02-29")
        );
        assert!(
            shifted("2023.2.28+1")
                .iter()
                .any(|form| form == "2023-03-01")
        );
        assert!(
            shifted("2023.12.31+1")
                .iter()
                .any(|form| form == "2024-01-01")
        );
        assert!(
            shifted("2024.1.1-1")
                .iter()
                .any(|form| form == "2023-12-31")
        );
    }

    #[test]
    fn date_input_rejects_noncanonical_year_spellings_and_handles_bce_safely() {
        assert!(input_date_forms("+2026", &fixed()).is_none());
        assert!(input_date_forms("02026", &fixed()).is_none());
        assert!(input_date_forms("+2026.3.8", &fixed()).is_none());
        assert!(input_date_forms("+2026.3.8+1", &fixed()).is_none());
        assert!(input_date_forms("02026.3.8+1", &fixed()).is_none());
        let bce = input_date_forms("-221.6.1", &fixed()).unwrap();
        assert!(bce.iter().any(|form| form == "前二二一年六月一日"));

        let bce_now = Date::new(-221, 6, 1)
            .unwrap()
            .at(9, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap();
        assert!(
            date_forms(&bce_now)
                .iter()
                .any(|form| form.starts_with("前二二一年"))
        );
    }

    #[test]
    fn date_forms_deduplicate_same_day_numeric_layouts() {
        let now = jiff::civil::date(2026, 11, 11)
            .at(9, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap();
        let forms = date_forms(&now);
        assert_eq!(&forms[..3], ["2026年11月11日", "2026-11-11", "2026/11/11"]);
        assert_eq!(
            forms
                .iter()
                .filter(|form| form.as_str() == "11/11/2026")
                .count(),
            1
        );
    }

    #[test]
    fn now_accepts_day_offsets_and_keyboard_separators() {
        let now_forms = |body| input_date_forms(body, &fixed()).unwrap();
        assert!(now_forms("now").iter().any(|form| form == "2026-11-01"));
        assert!(now_forms("now+4").iter().any(|form| form == "2026-11-05"));
        assert!(now_forms("now-4").iter().any(|form| form == "2026-10-28"));
        assert!(now_forms("now;-4").iter().any(|form| form == "2026-10-28"));
        assert!(
            now_forms("now：+10")
                .iter()
                .any(|form| form == "2026-11-11")
        );
    }
}
