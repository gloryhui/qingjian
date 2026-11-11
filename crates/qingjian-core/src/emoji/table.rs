//! 词 → emoji 列表。
//!
//! 所有条目连续存放，词只记录条目序号区间。合并时从两张紧凑表逐词重建并去重。

use std::collections::HashMap;
use std::path::Path;

use super::items::Items;

/// 表里一个词后面的条目按相关度排好（名字正好是这个词的在前）。
#[derive(Debug, Default)]
pub struct EmojiTable {
    /// 词 → 它的条目在 `bounds` 里的序号区间 `[起, 止)`。
    words: HashMap<Box<str>, (usize, usize)>,

    /// 所有条目首尾相接。
    text: String,

    /// 第 i 条是 `text[bounds[i]..bounds[i + 1]]`；非空表以 0 开头。
    bounds: Vec<usize>,
}

/// 解析时使用的临时展开结构。
type Lists = HashMap<String, Vec<String>>;

impl EmojiTable {
    /// 解析 TSV：`词\temoji emoji …`，空行与 `#` 开头跳过；格式不对的行返回行号。
    pub fn parse(source: &str) -> Result<Self, usize> {
        let mut lists = Lists::new();
        for (index, raw) in source.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (word, emojis) = line.split_once('\t').ok_or(index + 1)?;
            let list = lists.entry(word.to_owned()).or_default();
            for emoji in emojis.split(' ').filter(|emoji| !emoji.is_empty()) {
                if !list.iter().any(|existing| existing == emoji) {
                    list.push(emoji.to_owned());
                }
            }
        }
        Ok(Self::pack(lists))
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, std::io::Error> {
        let source = std::fs::read_to_string(path)?;
        Self::parse(&source).map_err(|line| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("emoji table line {line}: malformed entry"),
            )
        })
    }

    /// 并入另一张表（中文表 + 英文表合成一张：键是不同文字，不会撞）；同键的 emoji 追加去重。
    pub fn merge(&mut self, other: EmojiTable) {
        let EmojiTable {
            words: previous_words,
            text: previous_text,
            bounds: previous_bounds,
        } = std::mem::take(self);

        let item_capacity = previous_bounds
            .len()
            .saturating_sub(1)
            .saturating_add(other.bounds.len().saturating_sub(1));
        let mut text = String::with_capacity(previous_text.len().saturating_add(other.text.len()));
        let mut bounds = Vec::with_capacity(item_capacity.saturating_add(1));
        bounds.push(0);
        let mut words =
            HashMap::with_capacity(previous_words.len().saturating_add(other.words.len()));

        // 先按词重建旧表，再紧跟同词的旧表新条目。这样每个词的区间始终连续，也不会把
        // 新条目误挂到旧缓冲末尾的另一个词名下。
        for (word, (start, end)) in previous_words {
            let merged_start = bounds.len() - 1;
            for index in start..end {
                text.push_str(item_at(&previous_text, &previous_bounds, index));
                bounds.push(text.len());
            }
            if let Some(&(other_start, other_end)) = other.words.get(word.as_ref()) {
                for index in other_start..other_end {
                    append_unique(&mut text, &mut bounds, merged_start, other.item(index));
                }
            }
            words.insert(word, (merged_start, bounds.len() - 1));
        }
        for (word, &(start, end)) in &other.words {
            if words.contains_key(word.as_ref()) {
                continue;
            }
            let merged_start = bounds.len() - 1;
            for index in start..end {
                text.push_str(other.item(index));
                bounds.push(text.len());
            }
            words.insert(word.clone(), (merged_start, bounds.len() - 1));
        }

        text.shrink_to_fit();
        bounds.shrink_to_fit();
        *self = Self {
            words,
            text,
            bounds,
        };
    }

    fn pack(lists: Lists) -> Self {
        let item_count: usize = lists.values().map(Vec::len).sum();
        let mut text = String::with_capacity(lists.values().flatten().map(String::len).sum());
        let mut bounds = Vec::with_capacity(item_count + 1);
        bounds.push(0);
        let mut words = HashMap::with_capacity(lists.len());
        for (word, list) in lists {
            let start = bounds.len() - 1;
            for item in list {
                text.push_str(&item);
                bounds.push(text.len());
            }
            let end = bounds.len() - 1;
            words.insert(word.into_boxed_str(), (start, end));
        }
        text.shrink_to_fit();
        bounds.shrink_to_fit();
        Self {
            words,
            text,
            bounds,
        }
    }

    pub(super) fn item(&self, index: usize) -> &str {
        item_at(&self.text, &self.bounds, index)
    }

    /// 这个词对应的条目（没有就是空）。
    pub fn lookup(&self, word: &str) -> Items<'_> {
        let (start, end) = self.words.get(word).copied().unwrap_or((0, 0));
        Items::new(self, start, end)
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

fn item_at<'a>(text: &'a str, bounds: &[usize], index: usize) -> &'a str {
    &text[bounds[index]..bounds[index + 1]]
}

fn append_unique(text: &mut String, bounds: &mut Vec<usize>, range_start: usize, item: &str) {
    let range_end = bounds.len() - 1;
    if (range_start..range_end).any(|index| item_at(text, bounds, index) == item) {
        return;
    }
    text.push_str(item);
    bounds.push(text.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_deduplicates() {
        let table = EmojiTable::parse("# 注释\n笑\t😄 😆\n笑\t😆 🤣\n").unwrap();
        assert!(table.lookup("笑").eq(["😄", "😆", "🤣"]));
        assert_eq!(table.lookup("哭").len(), 0);
        assert_eq!(EmojiTable::parse("坏行\n").unwrap_err(), 1);
    }

    #[test]
    fn merge_appends_without_duplicates() {
        let mut zh = EmojiTable::parse("笑\t😄 😀\n").unwrap();
        let en = EmojiTable::parse("smile\t😀\n笑\t😀 😁\n").unwrap();
        zh.merge(en);
        assert!(zh.lookup("smile").eq(["😀"]));
        assert!(zh.lookup("笑").eq(["😄", "😀", "😁"]));
        assert_eq!(zh.len(), 2);
    }

    #[test]
    fn merge_keeps_each_existing_word_contiguous() {
        let mut table =
            EmojiTable::parse("first\t1\nshared\tA B\nthird\t3\nfourth\t4\nfifth\t5\n").unwrap();
        table.merge(
            EmojiTable::parse("first\tone\nshared\tB C\nthird\tthree\nfourth\tfour\nfifth\tfive\n")
                .unwrap(),
        );

        assert!(table.lookup("first").eq(["1", "one"]));
        assert!(table.lookup("shared").eq(["A", "B", "C"]));
        assert!(table.lookup("third").eq(["3", "three"]));
        assert!(table.lookup("fourth").eq(["4", "four"]));
        assert!(table.lookup("fifth").eq(["5", "five"]));
    }

    #[test]
    fn utf8_entries_use_byte_offsets_without_changing_lookup_order() {
        let table = EmojiTable::parse("表情\t😀 😄\n中文\t🇨🇳\nnaïve\t🙂\n").unwrap();
        assert!(table.lookup("表情").eq(["😀", "😄"]));
        assert!(table.lookup("中文").eq(["🇨🇳"]));
        assert!(table.lookup("naïve").eq(["🙂"]));
    }
}
