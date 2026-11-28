//! 快捷候选（搜狗「v 模式」的那一套）：不查词库、由输入本身直接算出来的候选。
//!
//! - `rq` / `sj` / `xq`：今天的日期、现在的时间、星期几，前三条插在本地候选第二位起，其余写法垫到末尾。
//! - 表达式键（缺省 `v`）开头进表达式模式：`v1+2` 出 `3` 与 `1+2=3`，`v123` 出中文数字与金额（小写与大写），
//!   `v123.5` 出小数读法与金额，同样各有小写与大写（一百二十三元五角 / 壹佰贰拾叁元伍角）。
//!   `v1998-3-8` 出日期，`vnow+4` 出相对今天的日期，`vuuid` / `vts` 出 UUID 与时间戳。
//!   表达式模式下缓冲区允许数字与运算符，候选不走拼音解析。
//! - 问字键（缺省 `u`）后跟十六进制码点出那个字符：`u4e00` → 一，`u+1f600` → 😀。模式键本身在 `engine::ModeKeys`。

mod base;
mod bitwise;
mod calendar;
mod color;
mod evaluator;
pub(crate) mod modes;
mod numeral;
mod occasions;
mod stat;
mod uuid_forms;

use jiff::Zoned;

use crate::candidate::{Candidate, CandidateKind};

pub use calendar::{
    TIMESTAMP_KEYWORD, date_forms, input_date_forms, time_forms, timestamp_forms, weekday_forms,
};
pub use evaluator::evaluate;
pub use numeral::{
    amount_lower, amount_upper, chinese_decimal_lower, chinese_decimal_upper, chinese_lower,
    chinese_upper,
};
pub use uuid_forms::{UUID_KEYWORD, uuid_forms};

/// 表达式模式的缺省前缀。`v` 不是任何拼音音节的开头，用它不会和拼音冲突。
pub const EXPRESSION_PREFIX: char = 'v';

/// 码点最长几位十六进制（U+10FFFF）。
const MAX_CODEPOINT_DIGITS: usize = 6;

/// 问字前缀之后的部分是不是 Unicode 码点：`4e00`、`+1f600`。全是十六进制且至少含一个数字，
/// 或以 `+` 开头（`+face` 这种纯字母也算）；纯字母不带 `+` 当拼音问题（`fade` 是合法拼音）。
/// 是码点就返回那个字符（不可显示的控制字符、代理区、超范围返回 `None`）。
pub fn unicode_form(body: &str) -> Option<String> {
    let (explicit, hex) = match body.strip_prefix('+') {
        Some(rest) => (true, rest),
        None => (false, body),
    };
    if hex.is_empty()
        || hex.len() > MAX_CODEPOINT_DIGITS
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
        || (!explicit && !hex.bytes().any(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let c = char::from_u32(value)?;
    (!c.is_control()).then(|| c.to_string())
}

/// 到目前为止敲的还可能是码点（空、`+`、或全是十六进制）：壳据此决定数字进缓冲区还是选词。
pub fn could_be_unicode(body: &str) -> bool {
    let hex = body.strip_prefix('+').unwrap_or(body);
    hex.len() <= MAX_CODEPOINT_DIGITS && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 表达式模式下允许敲进缓冲区的非字母字符：数字与四则运算符号。
/// 字母（`x` 当乘号）本来就能进缓冲区，不在此列。
pub fn is_expression_char(c: char) -> bool {
    c.is_ascii_digit()
        || matches!(
            c,
            '+' | '-' | '*' | '/' | '(' | ')' | '.' | '^' | ';' | ':' | '；' | '：'
        )
}

/// 屏幕键盘上的字符在算式里当什么：乘除号换算后，其余合法算式字符原样返回。
pub fn expression_char(c: char) -> Option<char> {
    let c = match c {
        '×' => '*',
        '÷' => '/',
        value => value,
    };
    is_expression_char(c).then_some(c)
}

/// 表达式键之后整段是 `uuid` / `ts` 时生成的写法；每次调用都生成新值，会话缓存由 Engine 持有。
pub fn generated_forms(keyword: &str, now: &Zoned) -> Option<Vec<String>> {
    match modes::parse(keyword)? {
        modes::Mode::Uuid => Some(uuid_forms()),
        modes::Mode::Timestamp { at } => Some(
            calendar::moment_of(at, now).map_or_else(Vec::new, |moment| timestamp_forms(&moment)),
        ),
        _ => None,
    }
}

/// 是不是 [`generated_forms`] 认的词。
pub fn is_generated_keyword(keyword: &str) -> bool {
    matches!(
        modes::parse(keyword),
        Some(modes::Mode::Uuid | modes::Mode::Timestamp { .. })
    )
}

/// 按输入算快捷候选；不是快捷输入时为空。`expression` 是表达式键；`now` 由调用方给，测试可固定时间。
pub fn candidates(input: &str, expression: char, now: &Zoned) -> Vec<Candidate> {
    let texts: Vec<String> = match input {
        "rq" => date_forms(now),
        "sj" => time_forms(now),
        "xq" => weekday_forms(now),
        "jq" => occasions::solar_terms(now.date()),
        "jr" => occasions::festivals(now.date()),
        _ => match input.strip_prefix(expression) {
            Some(body) => expression_forms(body, now),
            None => Vec::new(),
        },
    };
    as_candidates(texts)
}

/// 快捷写法包成候选。
pub(crate) fn as_candidates(texts: Vec<String>) -> Vec<Candidate> {
    texts
        .into_iter()
        .map(|text| Candidate {
            text,
            kind: CandidateKind::Shortcut,
            syllables: Vec::new(),
            reading: None,
            translation: None,
            aux_code: None,
        })
        .collect()
}

/// 金额最多几位小数（角、分）。
const AMOUNT_FRACTION_DIGITS: usize = 2;

/// 表达式键之后的部分：一个数出中文数字与金额，四则运算出结果与「算式=结果」。
fn expression_forms(body: &str, now: &Zoned) -> Vec<String> {
    if let Some(mode) = modes::parse(body) {
        return match mode {
            modes::Mode::Uuid | modes::Mode::Timestamp { .. } => Vec::new(),
            modes::Mode::Bit { width, body } => {
                let Some(result) = bitwise::evaluate(body, width) else {
                    return Vec::new();
                };
                let mut forms = result.forms();
                if let Some(first) = forms.first()
                    && body.trim() != first
                {
                    forms.insert(1, format!("{body}={first}"));
                }
                forms
            }
            modes::Mode::Base { args } => base::forms(args),
            modes::Mode::Stat { args } => stat::forms(args),
            modes::Mode::Color { args } => color::forms(args)
                .into_iter()
                .map(|(value, _)| value)
                .collect(),
        };
    }

    let mut forms = number_forms(body).unwrap_or_default();
    let dated = input_date_forms(body, now).is_some_and(|date_forms| {
        forms.extend(date_forms);
        true
    });
    if !forms.is_empty() {
        if dated
            && let Some(result) = evaluate(body)
            && result != body.trim()
        {
            forms.push(result.clone());
            forms.push(format!("{body}={result}"));
        }
        return forms;
    }
    match evaluate(body) {
        Some(result) => vec![result.clone(), format!("{body}={result}")],
        None => Vec::new(),
    }
}

/// 单个非负数（`123`、`123.5`）：中文数字在前，金额在后；小数超过两位没有金额写法。
/// 末尾刚敲了 `.`（`123.`）按整数给，候选不闪。
fn number_forms(body: &str) -> Option<Vec<String>> {
    let (integer, fraction) = body.split_once('.').unwrap_or((body, ""));
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if integer.is_empty() || !digits(integer) || !digits(fraction) {
        return None;
    }
    let mut forms = if fraction.is_empty() {
        vec![chinese_lower(integer), chinese_upper(integer)]
    } else {
        vec![
            chinese_decimal_lower(integer, fraction),
            chinese_decimal_upper(integer, fraction),
        ]
    };
    if fraction.len() <= AMOUNT_FRACTION_DIGITS {
        forms.push(amount_lower(integer, fraction));
        forms.push(amount_upper(integer, fraction));
    }
    Some(forms)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    use super::*;

    #[test]
    fn unicode_bodies_need_a_digit_or_a_plus() {
        assert_eq!(unicode_form("4e00").as_deref(), Some("一"));
        assert_eq!(unicode_form("+1f600").as_deref(), Some("😀"));
        assert_eq!(unicode_form("+face").as_deref(), Some("\u{face}"));
        // 纯字母没有 + 当拼音问题（fade 是合法拼音）
        assert_eq!(unicode_form("fade"), None);
        assert_eq!(unicode_form(""), None);
        assert_eq!(unicode_form("+"), None);
        // 控制字符、代理区、超范围
        assert_eq!(unicode_form("07"), None);
        assert_eq!(unicode_form("d800"), None);
        assert_eq!(unicode_form("110000"), None);
        assert_eq!(unicode_form("1234567"), None);
        assert!(could_be_unicode(""));
        assert!(could_be_unicode("+"));
        assert!(could_be_unicode("4e"));
        assert!(could_be_unicode("face"));
        assert!(!could_be_unicode("sangemu"));
    }

    fn now() -> Zoned {
        date(2026, 9, 3)
            .at(19, 6, 23, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
    }

    fn texts(input: &str) -> Vec<String> {
        candidates(input, EXPRESSION_PREFIX, &now())
            .into_iter()
            .map(|c| c.text)
            .collect()
    }

    #[test]
    fn calendar_shortcuts() {
        let rq = texts("rq");
        assert_eq!(&rq[..3], ["2026年9月3日", "2026-09-03", "2026/09/03"]);
        assert!(rq.contains(&"20260903".to_owned()), "{rq:?}");
        assert!(rq.contains(&"二〇二六年九月三日".to_owned()), "{rq:?}");
        let sj = texts("sj");
        assert_eq!(&sj[..3], ["19:06", "19:06:23", "19点06分"]);
        assert!(sj.contains(&"19:06:23.000".to_owned()), "{sj:?}");
        assert_eq!(texts("xq"), ["星期四", "周四", "礼拜四"]);
        assert!(texts("rqi").is_empty());
    }

    #[test]
    fn timestamp_forms_are_generated_from_the_fixed_clock() {
        assert_eq!(
            timestamp_forms(&now()),
            [
                "1788462383",
                "2026-09-03T19:06:23.000Z",
                "1788462383000",
                "2026-09-03T19:06:23.000+00:00"
            ]
        );
    }

    #[test]
    fn expression_shortcuts() {
        assert_eq!(texts("v1+2"), ["3", "1+2=3"]);
        assert_eq!(
            texts("v123"),
            [
                "一百二十三",
                "壹佰贰拾叁",
                "一百二十三元整",
                "壹佰贰拾叁元整"
            ]
        );
        assert_eq!(
            texts("v123.5"),
            [
                "一百二十三点五",
                "壹佰贰拾叁点伍",
                "一百二十三元五角",
                "壹佰贰拾叁元伍角"
            ]
        );
        assert_eq!(texts("v123."), texts("v123"));
        // 超过角分的小数只有读法；带运算符的照常算
        assert_eq!(texts("v3.14159"), ["三点一四一五九", "叁点壹肆壹伍玖"]);
        assert_eq!(texts("v1.5*2"), ["3", "1.5*2=3"]);
        assert!(texts("v").is_empty());
        assert!(texts("v1+").is_empty());
        assert!(texts("very").is_empty());
    }

    #[test]
    fn date_inputs_and_now_offsets_are_available_in_expression_mode() {
        let date = texts("v1998.3.8");
        assert_eq!(date[0], "一九九八年三月八日");
        assert!(date.iter().any(|text| text == "1998-03-08"));
        assert!(
            texts("v2024.2.28+1")
                .iter()
                .any(|text| text == "2024-02-29")
        );
        assert!(texts("vnow;-4").iter().any(|text| text == "2026-08-30"));
        assert!(texts("vnow：+10").iter().any(|text| text == "2026-09-13"));
    }

    #[test]
    fn expression_chars() {
        assert!(is_expression_char('7'));
        assert!(is_expression_char('('));
        assert!(is_expression_char(';'));
        assert!(is_expression_char('：'));
        assert!(!is_expression_char('='));
        assert!(!is_expression_char('x'));
        assert_eq!(expression_char('×'), Some('*'));
        assert_eq!(expression_char('÷'), Some('/'));
    }
}
