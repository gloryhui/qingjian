//! 英文词表的解析、查询、补全与长度边界回归测试。

use super::{WordList, checked_text_span};
use crate::error::DictionaryError;

#[test]
fn empty_and_comment_only_inputs_are_empty() {
    for source in ["", "\n\t\n", "# generated\n# nothing else\n"] {
        let list = WordList::parse(source).unwrap();
        assert!(list.is_empty());
        assert_eq!(list.len(), 0);
        assert_eq!(list.entries().count(), 0);
    }
}

#[test]
fn looks_up_by_lowercase_code_and_keeps_original_case() {
    let list = WordList::parse("GitHub\tGitHub\t700\niPhone\n").unwrap();
    assert_eq!(list.get("github"), Some("GitHub"));
    assert_eq!(list.frequency("github"), Some(700));
    assert_eq!(list.get("iphone"), Some("iPhone"));
    assert_eq!(list.get("GitHub"), None);
    assert_eq!(list.get("nope"), None);
    assert_eq!(list.frequency("nope"), None);
}

#[test]
fn utf8_entries_use_byte_offsets_and_only_lowercase_ascii_codes() {
    let list = WordList::parse("naïve\tnaïve\t7\n中文MiX\n").unwrap();
    assert_eq!(list.get("naïve"), Some("naïve"));
    assert_eq!(list.get("中文mix"), Some("中文MiX"));
    assert_eq!(list.get("中文MiX"), None);
    assert_eq!(
        list.entries().collect::<Vec<_>>(),
        [("naïve", "naïve", 7), ("中文mix", "中文MiX", 0)]
    );
}

#[test]
fn duplicate_codes_keep_the_first_entry() {
    let list = WordList::parse(
        "iPhone\tiPhone\t700\niPhone\tIPHONE\t900\niPhone\tiphone\t5\nAndroid\tandroid\n",
    )
    .unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list.get("iphone"), Some("iPhone"));
    assert_eq!(list.frequency("iphone"), Some(700));
    assert_eq!(
        list.entries().collect::<Vec<_>>(),
        [("android", "Android", 0), ("iphone", "iPhone", 700)]
    );
}

#[test]
fn completes_after_the_exact_code_by_frequency_then_code() {
    let list = WordList::parse(
        "compass\tcompass\t300\ncompany\tcompany\t900\ncompare\tcompare\t900\ncom\tcom\t100\ncomma\tcomma\n",
    )
    .unwrap();
    assert_eq!(list.complete("comp", 2), ["company", "compare"]);
    assert_eq!(
        list.complete("com", 10),
        ["company", "compare", "compass", "comma"]
    );
    assert_eq!(list.complete("com", 1), ["company"]);
    assert_eq!(
        list.complete("com", 20),
        ["company", "compare", "compass", "comma"]
    );
    assert!(list.complete("zzz", 3).is_empty());
    assert!(list.complete("", 3).is_empty());
    assert!(list.complete("com", 0).is_empty());
    assert!(list.complete("compass", 3).is_empty());
}

#[test]
fn rejects_fields_that_do_not_fit_entry_lengths() {
    let oversized = "a".repeat(usize::from(u16::MAX) + 1);
    let word_error = WordList::parse(&format!("{oversized}\tok\t1\n")).unwrap_err();
    assert!(matches!(word_error, DictionaryError::Line { line: 1, .. }));

    let code_error = WordList::parse(&format!("ok\t{oversized}\t1\n")).unwrap_err();
    assert!(matches!(code_error, DictionaryError::Line { line: 1, .. }));
}

#[test]
fn accepts_fields_at_the_u16_length_boundary() {
    let maximum = "a".repeat(usize::from(u16::MAX));

    let word_list = WordList::parse(&format!("{maximum}\tok\t1\n")).unwrap();
    assert_eq!(word_list.get("ok").unwrap().len(), usize::from(u16::MAX));
    assert_eq!(word_list.frequency("ok"), Some(1));

    let code_list = WordList::parse(&format!("ok\t{maximum}\t2\n")).unwrap();
    assert_eq!(code_list.get(&maximum), Some("ok"));
    assert_eq!(code_list.frequency(&maximum), Some(2));
}

#[test]
fn rejects_text_beyond_u32_offsets() {
    let error = checked_text_span(u32::MAX as usize, 1, 17).unwrap_err();
    assert!(matches!(error, DictionaryError::Line { line: 17, .. }));
}
