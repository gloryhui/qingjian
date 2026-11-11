//! 自定义短语配置及共享校验、预览；由 Core 匹配，平台负责编辑与展示。

use std::borrow::Cow;

use jiff::Zoned;
use jiff::civil::Weekday;
use serde::{Deserialize, Serialize};

/// 按原始输入码匹配的固定位置文本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomPhrase {
    /// 小写英文字母输入码，1–32 个字符。
    pub code: String,

    /// 短语模板，保留空格和换行；时间变量在生成候选时展开。
    pub text: String,

    /// 从 1 开始的固定候选位置，最大 9。
    pub position: usize,

    /// 是否启用；停用规则仍保留位置。
    #[serde(default = "enabled")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

/// 展开短语里的本地时间变量。
///
/// `{month}`、`{day}`、`{hour}` 默认不补零，`{minute}`、`{second}` 默认补两位；
/// 数字变量支持 `:0N`（N 为 1–9）补零。`{{` / `}}` 表示字面花括号，未知或非法变量原样保留。
pub fn expand_variables<'a>(text: &'a str, now: &Zoned) -> Cow<'a, str> {
    if !text.contains(['{', '}']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find(['{', '}']) {
        out.push_str(&rest[..index]);
        let tail = &rest[index..];
        if let Some(after) = tail.strip_prefix("{{") {
            out.push('{');
            rest = after;
            continue;
        }
        if let Some(after) = tail.strip_prefix("}}") {
            out.push('}');
            rest = after;
            continue;
        }
        let value = tail
            .strip_prefix('{')
            .and_then(|body| body.split_once('}'))
            .and_then(|(name, after)| Some((variable(name, now)?, after)));
        match value {
            Some((value, after)) => {
                out.push_str(&value);
                rest = after;
            }
            None => {
                out.push_str(&tail[..1]);
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn variable(name: &str, now: &Zoned) -> Option<String> {
    if let Some((name, spec)) = name.split_once(':') {
        let width = match spec.as_bytes() {
            [b'0', digit @ b'1'..=b'9'] => usize::from(*digit - b'0'),
            _ => return None,
        };
        let value = variable(name, now)?;
        if name == "weekday" {
            return None;
        }
        return Some(format!("{value:0>width$}"));
    }
    Some(match name {
        "year" => now.year().to_string(),
        "month" => now.month().to_string(),
        "day" => now.day().to_string(),
        "hour" => now.hour().to_string(),
        "minute" => format!("{:02}", now.minute()),
        "second" => format!("{:02}", now.second()),
        "weekday" => match now.weekday() {
            Weekday::Monday => "一",
            Weekday::Tuesday => "二",
            Weekday::Wednesday => "三",
            Weekday::Thursday => "四",
            Weekday::Friday => "五",
            Weekday::Saturday => "六",
            Weekday::Sunday => "日",
        }
        .to_owned(),
        _ => return None,
    })
}

/// 保存和加载使用同一校验，不覆盖冲突条目。
pub fn validate_phrases(phrases: &[CustomPhrase]) -> Result<(), String> {
    let mut occupied = std::collections::BTreeSet::new();
    for phrase in phrases {
        if !valid_code(&phrase.code) {
            return Err("输入码须为 1–32 个小写英文字母".into());
        }
        if !(1..=9).contains(&phrase.position) {
            return Err("候选位置须为 1–9".into());
        }
        if phrase.text.is_empty() {
            return Err("自定义短语不能为空".into());
        }
        if !occupied.insert((&phrase.code, phrase.position)) {
            return Err(format!(
                "输入码 {} 的第 {} 位已被占用，不能保存",
                phrase.code, phrase.position
            ));
        }
    }
    Ok(())
}

/// 输入码能不能当自定义短语用：1–32 个小写英文字母。
fn valid_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 32 && code.bytes().all(|c| c.is_ascii_lowercase())
}

/// 把系统的文本替换（macOS「键盘 → 文本替换」这类「输入码 → 短语」表）并进自定义短语：
/// 每条占该输入码最靠前的空位（1–9），输入码不是小写字母、短语为空、九位都满、或用户已有同码同文本的规则时跳过。
/// 结果保证通过 [`validate_phrases`]（前提是 `base` 本身合法）。
pub fn merge_replacements<'a>(
    base: &[CustomPhrase],
    replacements: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<CustomPhrase> {
    let mut phrases = base.to_vec();
    for (code, text) in replacements {
        if !valid_code(code) || text.is_empty() {
            continue;
        }
        if phrases.iter().any(|p| p.code == code && p.text == text) {
            continue;
        }
        let Some(position) =
            (1..=9).find(|n| !phrases.iter().any(|p| p.code == code && p.position == *n))
        else {
            continue;
        };
        phrases.push(CustomPhrase {
            code: code.to_owned(),
            text: text.to_owned(),
            position,
            enabled: true,
        });
    }
    phrases
}

impl CustomPhrase {
    /// 单行预览保留 Unicode 字符边界，用可见符号表示换行和制表符。
    pub fn preview(text: &str, max_chars: usize) -> String {
        let mut chars = text.chars().peekable();
        let mut preview = String::new();
        for _ in 0..max_chars {
            let Some(c) = chars.next() else {
                break;
            };
            preview.push(match c {
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    '↵'
                }
                '\n' => '↵',
                '\t' => '⇥',
                _ => c,
            });
        }
        if chars.next().is_some() {
            preview.push('…');
        }
        preview
    }
}

#[cfg(test)]
mod tests {
    use super::{CustomPhrase, expand_variables, merge_replacements, validate_phrases};

    fn phrase(code: &str, text: &str, position: usize) -> CustomPhrase {
        CustomPhrase {
            code: code.into(),
            text: text.into(),
            position,
            enabled: true,
        }
    }

    #[test]
    fn replacements_take_the_first_free_slot_of_their_code() {
        let base = vec![phrase("yx", "第一位", 1), phrase("ee", "：", 1)];
        let merged = merge_replacements(
            &base,
            [
                ("yx", "qi@example.com"),
                ("omw", "On my way!"),
                ("ee", "："),
                ("Gs", "大写不算"),
                ("a1", "带数字不算"),
                ("", "空码不算"),
                ("kong", ""),
            ],
        );
        validate_phrases(&merged).unwrap();
        assert_eq!(merged.len(), 4);
        assert_eq!(merged[2], phrase("yx", "qi@example.com", 2));
        assert_eq!(merged[3], phrase("omw", "On my way!", 1));
    }

    #[test]
    fn replacements_stop_at_nine_slots_per_code() {
        let base: Vec<_> = (1..=9).map(|n| phrase("x", &n.to_string(), n)).collect();
        let merged = merge_replacements(&base, [("x", "第十条")]);
        assert_eq!(merged.len(), 9);
    }

    #[test]
    fn time_variables_expand_with_defaults_padding_and_literal_braces() {
        let now = jiff::civil::date(2026, 3, 8)
            .at(9, 5, 7, 0)
            .to_zoned(jiff::tz::TimeZone::fixed(jiff::tz::offset(8)))
            .unwrap();
        assert_eq!(
            expand_variables(
                "今天是{year}年{month}月{day}日 {hour}:{minute}:{second}，星期{weekday}",
                &now
            ),
            "今天是2026年3月8日 9:05:07，星期日"
        );
        assert_eq!(
            expand_variables("{year}-{month:02}-{day:02} {hour:02}:{minute:02}", &now),
            "2026-03-08 09:05"
        );
        assert_eq!(
            expand_variables("{month:2} {day:00} {weekday:02} {unknown}", &now),
            "{month:2} {day:00} {weekday:02} {unknown}"
        );
        assert_eq!(
            expand_variables("{month:002} {day:0+2} {hour:09}", &now),
            "{month:002} {day:0+2} 000000009"
        );
        assert_eq!(
            expand_variables("{{year}} {unknown} }", &now),
            "{year} {unknown} }"
        );
        assert!(matches!(
            expand_variables("没有变量", &now),
            std::borrow::Cow::Borrowed(_)
        ));
    }
}
