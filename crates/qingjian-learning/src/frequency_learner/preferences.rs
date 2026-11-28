//! 按输入键保存的有效候选偏好事件与双衰减计算。

use std::io::Write;
use std::path::{Path, PathBuf};

use foldhash::{HashMap, HashSet};
use qingjian_core::storage::write_atomic;

use super::{FrequencyLearner, RAW_MARK, USER_PREFERENCES_FILE};
use crate::error::LearningError;

/// 同一输入键上，新纪录到来时每条历史事件的保留比例。
pub(super) const HISTORY_RETENTION: f64 = 0.8;

/// 偏好事件的半衰期（天）。
pub(super) const PREFERENCE_HALF_LIFE_DAYS: f64 = 30.0;

/// 每个输入键保留的事件数；比每次撤销通常需要的事件多留余量。
pub(super) const MAX_EVENTS_PER_KEY: usize = 24;

/// 全表键数上限。配合每键事件上限，磁盘与查询规模都有确定上界。
pub(super) const MAX_PREFERENCE_KEYS: usize = 32_768;

/// 有效权重低于此值的事件视为已经冷却。
pub(super) const MIN_EVENT_WEIGHT: f64 = 0.001;

/// 一条可精确撤销的偏好事件。
#[derive(Debug, Clone)]
pub(super) struct PreferenceEvent {
    pub token: u64,
    /// 同键选择组序号；一次迁移产生的历史种子共用同一组。
    pub sequence: u64,
    pub text: String,
    pub strength: f64,
    pub day: u64,
}

impl PreferenceEvent {
    /// 每个后续选择组把此前证据乘 0.8，再按 30 日半衰期做时间衰减。
    pub fn effective(&self, now: u64, latest_sequence: u64) -> f64 {
        let age_days = now.saturating_sub(self.day) as f64;
        let history_factor =
            HISTORY_RETENTION.powf(latest_sequence.saturating_sub(self.sequence) as f64);
        self.strength * history_factor * (-age_days / PREFERENCE_HALF_LIFE_DAYS).exp2()
    }
}

/// 输入键 → 有限个近期偏好事件。
pub(super) type PreferenceTable = HashMap<String, Vec<PreferenceEvent>>;

impl FrequencyLearner {
    /// 偏好事件文件与词频文件同目录。
    pub(super) fn preferences_path(frequency_path: &Path) -> PathBuf {
        frequency_path.with_file_name(USER_PREFERENCES_FILE)
    }

    /// 从 `键\tID\t序号\t词\t强度\t天数` 读偏好事件；坏行跳过并计入警告。
    pub(super) fn load_preferences(&mut self, source: &str) -> usize {
        let mut skipped: usize = 0;
        let now = self.today.get();
        let mut loaded = PreferenceTable::default();
        let mut tokens_by_key: HashMap<String, HashSet<u64>> = HashMap::default();
        let mut max_token = 0;
        let mut persisted_next = None;
        for line in source.lines().map(str::trim) {
            if let Some(next) = line.strip_prefix("# next-token\t") {
                if let Ok(next) = next.parse::<u64>() {
                    persisted_next = Some(next);
                }
                continue;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(event) = parse_preference_event(line) else {
                skipped += 1;
                continue;
            };
            let tokens = tokens_by_key.entry(event.key.clone()).or_default();
            if !tokens.insert(event.event.token) {
                skipped += 1;
                continue;
            }
            max_token = max_token.max(event.event.token);
            loaded.entry(event.key).or_default().push(event.event);
        }
        for events in loaded.values_mut() {
            trim_events(events, now);
        }
        loaded.retain(|_, events| !events.is_empty());
        let before_limit = loaded.len();
        enforce_global_limit(&mut loaded);
        skipped = skipped.saturating_add(before_limit.saturating_sub(loaded.len()));
        if skipped > 0 {
            self.preferences_dirty = true;
        }
        self.preferences = loaded;
        let after_max = max_token.checked_add(1).unwrap_or(0);
        self.next_preference_token = match persisted_next {
            Some(0) => 0,
            Some(next) if after_max == 0 || next > after_max => next,
            _ => after_max,
        };
        skipped
    }

    /// 旧选择计数按输入键总计最多迁 6 份强度，并保持同键候选之间的相对比例。
    /// 每次主动选择提供 3 份种子，另加封顶，让少量高置信记录仍能压过词库频差。
    pub(super) fn migrate_choices_to_preferences(&mut self, fallback_day: u64) {
        let mut keys: Vec<String> = self.choices.keys().cloned().collect();
        keys.sort_unstable();
        let legacy_key_count = keys.len();
        for key in keys {
            let Some(choices) = self.choices.get(&key) else {
                continue;
            };
            let mut rows: Vec<(String, u32)> = choices
                .iter()
                .filter(|(text, count)| text.as_str() != RAW_MARK && **count > 0)
                .map(|(text, count)| (text.clone(), *count))
                .collect();
            if rows.is_empty() {
                continue;
            }
            rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            rows.truncate(MAX_EVENTS_PER_KEY);
            let total: u64 = rows.iter().map(|(_, count)| u64::from(*count)).sum();
            let seed_total = (3.0 * total as f64).min(6.0);
            let first_token = self.allocate_preference_tokens(rows.len() as u64);
            let Some(first_token) = first_token else {
                return;
            };
            let events = self.preferences.entry(key).or_default();
            for (offset, (text, count)) in rows.into_iter().enumerate() {
                let strength = seed_total * f64::from(count) / total as f64;
                events.push(PreferenceEvent {
                    token: first_token + offset as u64,
                    sequence: 0,
                    text,
                    strength,
                    day: fallback_day,
                });
            }
            trim_events(events, self.today.get());
        }
        self.preferences.retain(|_, events| !events.is_empty());
        enforce_global_limit(&mut self.preferences);
        if legacy_key_count > self.preferences.len() {
            tracing::warn!(
                migrated_keys = self.preferences.len(),
                legacy_keys = legacy_key_count,
                limit = MAX_PREFERENCE_KEYS,
                "旧选择表超过偏好键上限，按近期和强度保留"
            );
        }
    }

    /// 原子写回所有非冷偏好事件。
    pub(super) fn save_preferences_to(&mut self, path: &Path) -> Result<(), LearningError> {
        let now = self.today.get();
        for events in self.preferences.values_mut() {
            trim_events(events, now);
        }
        self.preferences.retain(|_, events| !events.is_empty());
        enforce_global_limit(&mut self.preferences);
        let mut keys: Vec<&String> = self.preferences.keys().collect();
        keys.sort_unstable();
        write_atomic(path, |file| {
            writeln!(
                file,
                "# 青简有效候选偏好事件 v1：输入键\\tID\\t序号\\t词\\t强度\\t天数（unix 天）"
            )?;
            writeln!(file, "# next-token\t{}", self.next_preference_token)?;
            for key in keys {
                let Some(events) = self.preferences.get(key) else {
                    continue;
                };
                let mut rows: Vec<&PreferenceEvent> = events.iter().collect();
                rows.sort_by_key(|event| (event.sequence, event.token));
                for event in rows {
                    writeln!(
                        file,
                        "{key}\t{}\t{}\t{}\t{:.17}\t{}",
                        event.token, event.sequence, event.text, event.strength, event.day
                    )?;
                }
            }
            Ok(())
        })?;
        self.preferences_dirty = false;
        self.preference_bridge_dirty = false;
        Ok(())
    }

    /// 记录一组同 ID 的偏好事件；读音满足泛化条件时同时写入读音键。
    pub(super) fn remember_preference(
        &mut self,
        input: &str,
        reading: &str,
        text: &str,
        strength: f64,
        generalize: bool,
    ) -> Option<u64> {
        if input.is_empty()
            || text.is_empty()
            || text == RAW_MARK
            || !strength.is_finite()
            || strength <= 0.0
            || has_record_separator(input)
            || has_record_separator(text)
            || (generalize && has_record_separator(reading))
        {
            return None;
        }
        self.tick();
        let new_key_count = usize::from(!self.preferences.contains_key(input))
            + usize::from(generalize && !self.preferences.contains_key(reading));
        let token = self.allocate_preference_token()?;
        // 表满时淘汰最久未选的键，不能让已有历史使新输入永久无法学习。
        while self.preferences.len().saturating_add(new_key_count) > MAX_PREFERENCE_KEYS {
            let oldest = self
                .preferences
                .iter()
                .filter(|(key, _)| {
                    key.as_str() != input && (!generalize || key.as_str() != reading)
                })
                .min_by_key(|(_, events)| events.iter().map(|event| (event.day, event.token)).max())
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else {
                break;
            };
            self.preferences.remove(&oldest);
        }
        let now = self.today.get();
        let input_sequence = next_sequence(&self.preferences, input);
        self.preferences
            .entry(input.to_owned())
            .or_default()
            .push(PreferenceEvent {
                token,
                sequence: input_sequence,
                text: text.to_owned(),
                strength,
                day: now,
            });
        trim_key(&mut self.preferences, input, now);
        if generalize {
            let reading_sequence = next_sequence(&self.preferences, reading);
            self.preferences
                .entry(reading.to_owned())
                .or_default()
                .push(PreferenceEvent {
                    token,
                    sequence: reading_sequence,
                    text: text.to_owned(),
                    strength,
                    day: now,
                });
            trim_key(&mut self.preferences, reading, now);
        }
        self.preferences_dirty = true;
        Some(token)
    }

    /// 按键和稳定 ID 删除偏好事件，保留同键其他证据。
    pub(super) fn forget_preference_token(
        &mut self,
        input: &str,
        reading: &str,
        generalize: bool,
        token: u64,
    ) {
        let mut changed = remove_token(&mut self.preferences, input, token);
        if generalize {
            changed |= remove_token(&mut self.preferences, reading, token);
        }
        if changed {
            self.preferences_dirty = true;
        }
    }

    /// 单键内按词求和；查询不扫描其他键。
    pub(super) fn stored_preference_weight(&self, input: &str, text: &str) -> f64 {
        let now = self.today.get();
        self.preferences.get(input).map_or(0.0, |events| {
            let latest_sequence = events.last().map_or(0, |event| event.sequence);
            events
                .iter()
                .filter(|event| event.text == text)
                .map(|event| event.effective(now, latest_sequence))
                .sum()
        })
    }

    /// 删除中文候选时清掉所有同文本事件。
    pub(super) fn forget_preference_text(&mut self, text: &str) -> bool {
        let mut changed = false;
        for events in self.preferences.values_mut() {
            let before = events.len();
            events.retain(|event| event.text != text);
            changed |= events.len() != before;
        }
        self.preferences.retain(|_, events| !events.is_empty());
        if changed {
            self.preferences_dirty = true;
        }
        changed
    }

    /// 删除个人英文词时按大小写不敏感匹配事件文本。
    pub(super) fn forget_preference_english(&mut self, word: &str) -> bool {
        let mut changed = false;
        for events in self.preferences.values_mut() {
            let before = events.len();
            events.retain(|event| !event.text.eq_ignore_ascii_case(word));
            changed |= events.len() != before;
        }
        self.preferences.retain(|_, events| !events.is_empty());
        if changed {
            self.preferences_dirty = true;
        }
        changed
    }

    /// 英文词删除时同步清掉旧选择计数中的同一文本，保持旧表与偏好桥接一致。
    pub(super) fn forget_english_choices(&mut self, word: &str) -> bool {
        let mut changed = false;
        self.choices.retain(|_, counts| {
            let before = counts.len();
            counts.retain(|text, _| !text.eq_ignore_ascii_case(word));
            changed |= counts.len() != before;
            !counts.is_empty()
        });
        if changed {
            self.choices_dirty = true;
            self.preference_bridge_dirty = true;
        }
        changed
    }

    /// 已保存事件总数。
    pub fn preference_count(&self) -> usize {
        self.preferences.values().map(Vec::len).sum()
    }

    fn allocate_preference_token(&mut self) -> Option<u64> {
        let token = self.next_preference_token;
        if token == 0 {
            return None;
        }
        self.next_preference_token = token.checked_add(1).unwrap_or(0);
        Some(token)
    }

    fn allocate_preference_tokens(&mut self, count: u64) -> Option<u64> {
        let first = self.next_preference_token;
        if first == 0 {
            return None;
        }
        let next = first.checked_add(count)?;
        self.next_preference_token = next;
        Some(first)
    }
}

struct ParsedPreference {
    key: String,
    event: PreferenceEvent,
}

fn parse_preference_event(line: &str) -> Option<ParsedPreference> {
    let mut fields = line.split('\t');
    let (Some(key), Some(token), Some(sequence), Some(text), Some(strength), Some(day), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return None;
    };
    let strength = strength.parse::<f64>().ok()?;
    if key.is_empty() || text.is_empty() || !strength.is_finite() || strength <= 0.0 {
        return None;
    }
    Some(ParsedPreference {
        key: key.to_owned(),
        event: PreferenceEvent {
            token: token.parse().ok().filter(|token| *token > 0)?,
            sequence: sequence.parse().ok()?,
            text: text.to_owned(),
            strength,
            day: day.parse().ok()?,
        },
    })
}

fn has_record_separator(value: &str) -> bool {
    value
        .chars()
        .any(|character| matches!(character, '\t' | '\n' | '\r'))
}

fn trim_key(table: &mut PreferenceTable, key: &str, now: u64) {
    let Some(events) = table.get_mut(key) else {
        return;
    };
    trim_events(events, now);
    if events.is_empty() {
        table.remove(key);
    }
}

fn trim_events(events: &mut Vec<PreferenceEvent>, now: u64) {
    let latest_sequence = events.iter().map(|event| event.sequence).max().unwrap_or(0);
    events.retain(|event| event.effective(now, latest_sequence) >= MIN_EVENT_WEIGHT);
    if events.len() > MAX_EVENTS_PER_KEY {
        events.sort_by(|a, b| {
            b.sequence
                .cmp(&a.sequence)
                .then_with(|| b.day.cmp(&a.day))
                .then_with(|| b.token.cmp(&a.token))
        });
        events.truncate(MAX_EVENTS_PER_KEY);
    }
    events.sort_by_key(|event| (event.sequence, event.day, event.token));
}

fn remove_token(table: &mut PreferenceTable, key: &str, token: u64) -> bool {
    let Some(events) = table.get_mut(key) else {
        return false;
    };
    let Some(sequence) = events
        .iter()
        .find(|event| event.token == token)
        .map(|event| event.sequence)
    else {
        return false;
    };
    events.retain(|event| event.token != token);
    if !events.iter().any(|event| event.sequence == sequence) {
        for event in events.iter_mut().filter(|event| event.sequence > sequence) {
            event.sequence -= 1;
        }
    }
    if events.is_empty() {
        table.remove(key);
    }
    true
}

fn next_sequence(table: &PreferenceTable, key: &str) -> u64 {
    table
        .get(key)
        .and_then(|events| events.last())
        .map_or(0, |event| event.sequence.saturating_add(1))
}

fn enforce_global_limit(table: &mut PreferenceTable) {
    enforce_global_key_limit(table, MAX_PREFERENCE_KEYS);
}

fn enforce_global_key_limit(table: &mut PreferenceTable, limit: usize) {
    if table.len() <= limit {
        return;
    }
    let mut keys: Vec<(String, u64, f64)> = table
        .iter()
        .filter_map(|(key, events)| {
            events
                .iter()
                .max_by_key(|event| (event.day, event.sequence))
                .map(|newest| (key.clone(), newest.day, newest.strength))
        })
        .collect();
    keys.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    let retained = keys
        .into_iter()
        .take(limit)
        .map(|(key, _, _)| key)
        .collect::<HashSet<_>>();
    table.retain(|key, _| retained.contains(key));
}
