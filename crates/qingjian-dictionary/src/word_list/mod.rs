//! 英文词表：按小写编码查原样大小写的词，也能按前缀补全。
//!
//! 编码与原样词拼进一块连续文字缓冲，条目只记位置与词频。条目按编码排序后，
//! 精确查询和前缀范围都用二分区。

mod entry;

use std::collections::HashSet;
use std::path::Path;

use crate::error::DictionaryError;
use entry::Entry;

/// 文件格式 TSV：`词\t编码[\t词频]`（编码缺省为词的小写，词频缺省 0）。
#[derive(Debug, Default)]
pub struct WordList {
    /// 所有编码与原样词首尾相接。
    text: String,

    /// 按编码字节序排列。
    entries: Vec<Entry>,
}

impl WordList {
    pub fn parse(source: &str) -> Result<Self, DictionaryError> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut rows: Vec<(String, &str, u32, usize)> = Vec::new();
        for (index, raw) in source.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let number = index + 1;
            let mut fields = line.split('\t');
            let word =
                fields
                    .next()
                    .filter(|value| !value.is_empty())
                    .ok_or(DictionaryError::Line {
                        line: number,
                        reason: "missing word",
                    })?;
            let code = fields
                .next()
                .filter(|value| !value.is_empty())
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| word.to_ascii_lowercase());
            let frequency = fields
                .next()
                .map(|value| value.trim().parse::<u32>())
                .transpose()
                .map_err(|_| DictionaryError::Line {
                    line: number,
                    reason: "frequency is not a non-negative integer",
                })?
                .unwrap_or(0);
            // 同一编码取第一个；词表按常用度排序时，这就是最常用的写法。
            if seen.insert(code.clone()) {
                rows.push((code, word, frequency, number));
            }
        }

        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut text = String::with_capacity(rows.iter().map(|row| row.0.len()).sum());
        let mut entries = Vec::with_capacity(rows.len());
        for (code, word, frequency, line) in rows {
            let (code_start, code_len) = push_text(&mut text, &code, line)?;
            let (word_start, word_len) = if word == code {
                (code_start, code_len)
            } else {
                push_text(&mut text, word, line)?
            };
            entries.push(Entry {
                code_start,
                code_len,
                word_start,
                word_len,
                frequency,
            });
        }
        text.shrink_to_fit();
        tracing::debug!(words = entries.len(), "英文词表加载完成");
        Ok(Self { text, entries })
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, DictionaryError> {
        Self::parse(&std::fs::read_to_string(path)?)
    }

    fn code<'a>(&'a self, entry: &Entry) -> &'a str {
        let start = entry.code_start as usize;
        &self.text[start..start + usize::from(entry.code_len)]
    }

    fn word<'a>(&'a self, entry: &Entry) -> &'a str {
        let start = entry.word_start as usize;
        &self.text[start..start + usize::from(entry.word_len)]
    }

    fn find(&self, code: &str) -> Option<&Entry> {
        self.entries
            .binary_search_by(|entry| self.code(entry).cmp(code))
            .ok()
            .map(|index| &self.entries[index])
    }

    /// 输入（已小写）对应的英文词。
    pub fn get(&self, code: &str) -> Option<&str> {
        self.find(code).map(|entry| self.word(entry))
    }

    /// 输入（已小写）对应的词频；词表里没有为 `None`。
    pub fn frequency(&self, code: &str) -> Option<u32> {
        self.find(code).map(|entry| entry.frequency)
    }

    /// 以 `prefix` 开头（不含正好相等的）的词里词频最高的 `limit` 个，按词频降序。
    pub fn complete(&self, prefix: &str, limit: usize) -> Vec<&str> {
        if prefix.is_empty() || limit == 0 {
            return Vec::new();
        }
        let start = self
            .entries
            .partition_point(|entry| self.code(entry) < prefix);
        let end = start
            + self.entries[start..].partition_point(|entry| self.code(entry).starts_with(prefix));
        let mut hits: Vec<&Entry> = self.entries[start..end]
            .iter()
            .filter(|entry| self.code(entry) != prefix)
            .collect();
        hits.sort_by(|a, b| {
            b.frequency
                .cmp(&a.frequency)
                .then_with(|| self.code(a).cmp(self.code(b)))
        });
        hits.into_iter()
            .take(limit)
            .map(|entry| self.word(entry))
            .collect()
    }

    /// 全部词目：(小写编码, 原样词, 词频)，按编码字节序。
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str, u32)> {
        self.entries
            .iter()
            .map(|entry| (self.code(entry), self.word(entry), entry.frequency))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn push_text(text: &mut String, value: &str, line: usize) -> Result<(u32, u16), DictionaryError> {
    let (start, len) = checked_text_span(text.len(), value.len(), line)?;
    text.push_str(value);
    Ok((start, len))
}

fn checked_text_span(
    text_len: usize,
    value_len: usize,
    line: usize,
) -> Result<(u32, u16), DictionaryError> {
    let end = text_len
        .checked_add(value_len)
        .ok_or(DictionaryError::Line {
            line,
            reason: "word list text exceeds the u32 offset space",
        })?;
    let start = u32::try_from(text_len).map_err(|_| DictionaryError::Line {
        line,
        reason: "word list text exceeds the u32 offset space",
    })?;
    u32::try_from(end).map_err(|_| DictionaryError::Line {
        line,
        reason: "word list text exceeds the u32 offset space",
    })?;
    let len = u16::try_from(value_len).map_err(|_| DictionaryError::Line {
        line,
        reason: "word list field is longer than 65535 bytes",
    })?;
    Ok((start, len))
}

#[cfg(test)]
mod tests;
