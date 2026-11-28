use super::preferences::{HISTORY_RETENTION, MAX_EVENTS_PER_KEY};
use super::*;
use qingjian_core::sentence::Context;
use qingjian_core::{Candidate, Learner};
use std::path::{Path, PathBuf};

fn candidate(text: &str) -> Candidate {
    Candidate {
        text: text.to_owned(),
        kind: qingjian_core::CandidateKind::Chinese,
        syllables: Vec::new(),
        reading: None,
        translation: None,
        aux_code: None,
    }
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new(label: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should follow the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "qingjian-learning-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn parse_keeps_counts_as_fresh() {
    let learner = FrequencyLearner::parse("我\t3\n");
    assert_eq!(learner.weight("我"), 3);
}

#[test]
fn records_and_round_trips_through_tsv() {
    let mut learner = FrequencyLearner::default();
    learner.record(&candidate("开发"));
    learner.record(&candidate("开发"));
    learner.record(&candidate("中文"));
    assert_eq!(learner.weight("开发"), 2);
    assert!(learner.is_dirty());

    let dir = std::env::temp_dir().join(format!("qingjian-learning-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    learner.save_to(&path).unwrap();
    assert!(!learner.is_dirty());

    let mut restored = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(restored.weight("开发"), 2);
    assert_eq!(restored.weight("中文"), 1);
    assert_eq!(restored.weight("没有"), 0);

    // flush 写回加载时的路径
    restored.record(&candidate("中文"));
    restored.flush();
    assert_eq!(
        FrequencyLearner::from_path(&path).unwrap().weight("中文"),
        2
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn choices_are_keyed_by_input_and_round_trip() {
    let dir = std::env::temp_dir().join("qingjian-user-choices-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    let _ = std::fs::remove_file(dir.join(USER_CHOICES_FILE));

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner.record_choice("ba", "", "吧");
    learner.record_choice("ba", "", "吧");
    learner.record_choice("bazhege", "", "把");
    learner.record_raw("nihooma");
    assert_eq!(learner.raw_count("nihooma"), 1);
    assert_eq!(learner.choice_weight("ba", "吧"), 2);
    assert_eq!(learner.choice_weight("ba", "把"), 0);
    assert_eq!(learner.choice_weight("bazhege", "把"), 1);
    learner.flush();

    let reloaded = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(reloaded.choice_count(), 3);
    assert_eq!(reloaded.choice_weight("ba", "吧"), 2);
    assert_eq!(reloaded.raw_count("nihooma"), 1);
    assert_eq!(reloaded.choice_weight("bazhege", "把"), 1);

    // 撤销到 0 的条目不落盘：再重载也不会复活那条选择。
    let mut learner = reloaded;
    learner.unrecord_choice("ba", "", "吧");
    learner.unrecord_choice("ba", "", "吧");
    learner.flush();
    let reloaded = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(reloaded.choice_weight("ba", "吧"), 0);
    // 只剩 bazhege → 把 与 raw 标记（`nihooma`），撤销掉的那条没有复活。
    assert_eq!(reloaded.choice_count(), 2);
    assert_eq!(reloaded.raw_count("nihooma"), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unrecord_reverses_each_kind_of_record() {
    let mut learner = FrequencyLearner::default();
    let candidate = Candidate {
        text: "开放".into(),
        kind: qingjian_core::CandidateKind::Chinese,
        syllables: vec!["kai".into(), "fang".into()],
        reading: None,
        translation: None,
        aux_code: None,
    };
    learner.record(&candidate);
    learner.record_choice("kaifa", "", "开放");
    learner.record_transition(Context::START, "开放", 2);
    learner.unrecord("开放");
    learner.unrecord_choice("kaifa", "", "开放");
    learner.unrecord_transition(Context::START, "开放", 2);
    assert_eq!(learner.weight("开放"), 0);
    assert_eq!(learner.choice_weight("kaifa", "开放"), 0);
    assert_eq!(learner.choice_count(), 0);
    assert!(learner.user_ngram().is_none());
    // 没记过的撤销不会变成负数
    learner.unrecord("没有");
    learner.unrecord_choice("x", "", "没有");
    assert_eq!(learner.weight("没有"), 0);
}

#[test]
fn choices_decay_when_over_the_cap() {
    let mut learner = FrequencyLearner::default();
    learner.record_choice("a", "", "甲");
    learner.record_choice("a", "", "甲");
    learner.record_choice("a", "", "甲");
    learner.record_choice("a", "", "乙");
    learner.decay_choices();
    assert_eq!(learner.choice_weight("a", "甲"), 1);
    assert_eq!(learner.choice_weight("a", "乙"), 0);
    assert_eq!(learner.choice_count(), 1);
}

#[test]
fn transitions_round_trip_through_ngram_tsv() {
    let dir = std::env::temp_dir().join("qingjian-user-ngram-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    let _ = std::fs::remove_file(dir.join(USER_NGRAM_FILE));

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert!(learner.user_ngram().is_none());
    learner.record_transition(Context::START, "我", 1);
    learner.record_transition(Context::after("我"), "想", 1);
    learner.record_transition(Context::after("我"), "想", 1);
    learner.record_transition(Context::after_two("我", "想"), "去", 1);
    assert_eq!(learner.user_ngram().unwrap().pair(Some("我"), "想"), 2);
    learner.flush();

    let reloaded = FrequencyLearner::from_path(&path).unwrap();
    // 二元 <s>我 / 我想 / 想去，三元 <s>我想 / 我想去
    assert_eq!(reloaded.ngram_transition_count(), 5);
    assert_eq!(reloaded.user_ngram().unwrap().pair(None, "我"), 1);
    assert_eq!(reloaded.user_ngram().unwrap().count("想"), 2);
    assert_eq!(
        reloaded
            .user_ngram()
            .unwrap()
            .triple(Some("我"), "想", "去"),
        1
    );
}

#[test]
fn typos_round_trip_and_unrecord() {
    let dir = std::env::temp_dir().join("qingjian-user-typos-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    let _ = std::fs::remove_file(dir.join(USER_TYPOS_FILE));

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner.record_typo("gan", "guan");
    learner.record_typo("gan", "guan");
    learner.record_typo("shou", "shuo");
    learner.unrecord_typo("shou", "shuo");
    learner.unrecord_typo("mei", "you");
    assert_eq!(learner.typo_count("gan", "guan"), 2);
    assert_eq!(learner.typo_count("shou", "shuo"), 0);
    assert_eq!(learner.typo_count_total(), 1);
    learner.flush();

    let reloaded = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(reloaded.typo_count("gan", "guan"), 2);
    assert_eq!(reloaded.typo_count_total(), 1);
}

#[test]
fn broken_lines_are_skipped_instead_of_failing_the_load() {
    let dir = std::env::temp_dir().join("qingjian-broken-lines-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    std::fs::write(&path, "开发\t3\n没有次数\n中文\tabc\n中文\t1\n").unwrap();
    std::fs::write(dir.join(USER_NGRAM_FILE), "<s>\t我\t3\n坏行\n我\t想\t2\n").unwrap();
    std::fs::write(dir.join(USER_CHOICES_FILE), "ba\t吧\t2\nba\n").unwrap();
    std::fs::write(dir.join(USER_TYPOS_FILE), "gan\tguan\tx\ngan\tguan\t1\n").unwrap();
    std::fs::write(dir.join(USER_WORDS_FILE), "账套\tzhang tao\t100\n只有词\n").unwrap();
    // 编码坏掉的字节也不能让整个文件读不了
    std::fs::write(dir.join(USER_ENGLISH_FILE), b"gist\t2\n\xff\xfe\t1\n").unwrap();

    let learner = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(learner.weight("开发"), 3);
    assert_eq!(learner.weight("中文"), 1);
    assert_eq!(learner.user_ngram().unwrap().pair(Some("我"), "想"), 2);
    assert_eq!(learner.choice_weight("ba", "吧"), 2);
    assert_eq!(learner.typo_count("gan", "guan"), 1);
    assert_eq!(learner.word_count(), 1);
    assert_eq!(learner.english_count(), 2);
    assert!(learner.path.is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saving_is_atomic_and_leaves_no_temporary_files() {
    let dir = std::env::temp_dir().join("qingjian-atomic-save-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner.record(&candidate("开发"));
    learner.record_choice("kaifa", "", "开发");
    learner.record_preference("kaifa", "", "开发", 1.0).unwrap();
    learner.record_transition(Context::START, "开发", 1);
    learner.record_typo("gan", "guan");
    learner.learn_word("账套", &["zhang".into(), "tao".into()]);
    learner.learn_english("gist");
    assert!(learner.has_unsaved());
    learner.flush();
    assert!(!learner.has_unsaved());
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 10, "{names:?}");
    assert!(names.iter().all(|name| !name.contains(".tmp")), "{names:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_file_is_empty_table() {
    let learner = FrequencyLearner::from_path("/nonexistent/qingjian-user.tsv").unwrap();
    assert!(learner.is_empty());
}

#[test]
fn forget_removes_the_user_word_and_every_trace_of_learning() {
    let mut learner = FrequencyLearner::default();
    learner.learn_word("账套", &["zhang".into(), "tao".into()]);
    learner.record(&candidate("账套"));
    learner.record_choice("zhangtao", "", "账套");
    learner.record_choice("zt", "", "账套");
    learner.record_choice("zt", "", "周天");
    learner.record_transition(Context::START, "账套", 1);
    learner.record_transition(Context::after("账套"), "建好", 1);
    let forgotten = learner.forget("账套");
    assert!(forgotten.user_word && forgotten.learning);
    assert!(learner.user_words().is_none());
    assert_eq!(learner.weight("账套"), 0);
    assert_eq!(learner.choice_weight("zt", "账套"), 0);
    assert_eq!(learner.choice_weight("zt", "周天"), 1);
    assert!(learner.user_ngram().is_none());
    // 词库词、没学过：什么都没清
    assert!(learner.forget("开发").is_nothing());
    // 只学过、不是用户词
    learner.record(&candidate("开发"));
    let forgotten = learner.forget("开发");
    assert!(!forgotten.user_word && forgotten.learning);
    // 个人英文词
    learner.learn_english("gist");
    assert!(learner.forget_english("Gist"));
    assert!(!learner.forget_english("gist"));
    assert!(learner.user_english().is_none());
}

#[test]
fn user_words_round_trip_through_tsv_and_form_a_dictionary() {
    let dir = std::env::temp_dir().join("qingjian-user-words-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(dir.join(USER_WORDS_FILE));

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert!(learner.user_words().is_none());
    learner.learn_word("账套", &["zhang".to_owned(), "tao".to_owned()]);
    learner.learn_word("账套", &["zhang".to_owned(), "tao".to_owned()]);
    assert_eq!(learner.word_count(), 1);
    let hits = learner
        .user_words()
        .unwrap()
        .lookup(&["zhang", "tao"], false);
    assert_eq!(hits[0].text, "账套");
    learner.flush();

    let reloaded = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(reloaded.word_count(), 1);
    let hits = reloaded.user_words().unwrap().lookup(&["zhang"], true);
    assert_eq!(hits[0].text, "账套");
}

#[test]
fn english_words_round_trip_through_tsv_and_form_a_word_list() {
    struct TestDirectory(std::path::PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let dir = std::env::temp_dir().join(format!(
        "qingjian-user-english-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let _test_directory = TestDirectory(dir.clone());
    let path = dir.join("user.tsv");
    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert!(learner.user_english().is_none());
    learner.learn_english("Gist");
    assert_eq!(learner.user_english().unwrap().get("gist"), Some("Gist"));
    learner.today.set(0);
    learner.learn_english("gist");
    assert_eq!(learner.user_english().unwrap().get("gist"), Some("gist"));
    learner.today.set(0);
    learner.learn_english("Gist");
    learner.learn_english("hello");
    learner.learn_english("Hello");
    learner.learn_english("python");
    assert_eq!(learner.english_count(), 3);
    // 写法跟最近一次输入走；次数和最近使用日仍在同一条记录上累计。
    assert_eq!(learner.user_english().unwrap().get("gist"), Some("Gist"));
    assert_eq!(learner.user_english().unwrap().get("hello"), Some("Hello"));
    assert_eq!(learner.user_english().unwrap().complete("g", 3), ["Gist"]);
    let entry = learner.english.get("gist").unwrap();
    assert_eq!(entry.1.count, 3);
    assert_eq!(entry.1.last_used, learner.today.get());
    assert_ne!(entry.1.last_used, 0);
    assert_eq!(learner.english.get("hello").unwrap().1.count, 2);
    learner.flush();

    let reloaded = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(reloaded.english_count(), 3);
    assert_eq!(reloaded.user_english().unwrap().get("gist"), Some("Gist"));
    assert_eq!(reloaded.user_english().unwrap().get("hello"), Some("Hello"));
    let entry = reloaded.english.get("gist").unwrap();
    assert_eq!(entry.1.count, 3);
    assert_eq!(entry.1.last_used, learner.today.get());
    assert_eq!(reloaded.english.get("hello").unwrap().1.count, 2);
    assert_eq!(
        reloaded.user_english().unwrap().get("python"),
        Some("python")
    );
    let saved = std::fs::read_to_string(FrequencyLearner::english_path(&path)).unwrap();
    assert!(saved.contains("Gist\t3"), "{saved:?}");
    assert!(saved.contains("Hello\t2"), "{saved:?}");
    let days = std::fs::read_to_string(FrequencyLearner::english_days_path(&path)).unwrap();
    assert!(
        days.contains(&format!("gist\t{}", learner.today.get())),
        "{days:?}"
    );
}

#[test]
fn weight_decays_by_half_life_and_only_year_cold_entries_are_pruned() {
    let dir = std::env::temp_dir().join("qingjian-decay-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner.record(&candidate("开发"));
    learner.record(&candidate("开发"));
    learner.record(&candidate("中文"));
    // 拨到 90 天前：90 天半衰期下 2 次变 1 次、1 次变 0.5 回 1
    for entry in learner.counts.values_mut() {
        entry.last_used -= 90;
    }
    assert_eq!(learner.weight("开发"), 1);
    assert_eq!(learner.weight("中文"), 1);
    // 冷却到 0 也只压排序：记录留着，重排后仍能查出原次数
    for entry in learner.counts.values_mut() {
        entry.last_used -= 180;
    }
    assert_eq!(learner.weight("开发"), 0);
    assert_eq!(learner.counts.get("开发").unwrap().count, 2, "记录本身不减");
    learner.flush();
    // 冷不到一年的记录原样保留（主表旧格式两列，日期在侧车）
    assert_eq!(learner.counts.len(), 2);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("开发\t2"), "{saved:?}");
    let days = std::fs::read_to_string(FrequencyLearner::days_path(&path)).unwrap();
    assert!(days.contains("开发\t"), "{days:?}");

    // 拨过一年：落盘时文件与内存一起清出（没有新记录也清，直接走保存）
    for entry in learner.counts.values_mut() {
        entry.last_used -= 400;
    }
    learner.save_to(&path).unwrap();
    assert!(learner.counts.is_empty());
    let days = std::fs::read_to_string(FrequencyLearner::days_path(&path)).unwrap();
    assert!(!days.contains("开发"), "{days:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn days_come_from_the_sidecar_and_fall_back_to_mtime() {
    let mut learner = FrequencyLearner::default();
    // 主表旧格式两列；日期在侧车文件里，没有的条目退回 fallback_day
    let today = learner.today.get();
    let loaded = learner.load_counts("开发\t10\n中文\t4\n", today);
    assert_eq!(loaded, 0);
    learner.load_days(&format!("开发\t{}\n", today - 180));
    assert_eq!(
        learner.counts.get("开发").unwrap().count,
        10,
        "记录本身不减"
    );
    assert_eq!(
        learner.weight("开发"),
        3,
        "180 天前的 10 次折半两次，四舍五入 3"
    );
    assert_eq!(
        learner.weight("中文"),
        4,
        "侧车没提的条目按 fallback_day（今天）算"
    );
    // 旧版本写的主表（没有侧车）照读，整份按文件的修改日计
    let mut learner = FrequencyLearner::default();
    let loaded = learner.load_counts("旧词\t7\n坏行\n", today - 90);
    assert_eq!(loaded, 1);
    assert_eq!(
        learner.weight("旧词"),
        4,
        "90 天前的 7 次衰减到约 3.5，四舍五入 4"
    );
}

#[test]
fn cold_english_words_stay_in_the_list_until_a_year_cold() {
    let dir = std::env::temp_dir().join("qingjian-english-decay-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user.tsv");

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner.learn_english("stale");
    learner.learn_english("fresh");
    // 冷到 0 的英文词仍在词表里（排序权重最低按 1），别让用户觉得学过的词被忘掉了
    learner.english.get_mut("stale").unwrap().1.last_used -= 200;
    learner.flush();
    assert_eq!(learner.english_count(), 2);
    assert_eq!(learner.user_english().unwrap().get("stale"), Some("stale"));
    let saved = std::fs::read_to_string(FrequencyLearner::english_path(&path)).unwrap();
    assert!(saved.contains("stale\t1"), "{saved:?}");
    // 冷过一年：落盘时清出（没有新记录也清，直接走保存）
    learner.english.get_mut("stale").unwrap().1.last_used -= 600;
    learner
        .save_english_to(&FrequencyLearner::english_path(&path))
        .unwrap();
    assert_eq!(learner.english_count(), 1);
    let saved = std::fs::read_to_string(FrequencyLearner::english_path(&path)).unwrap();
    assert!(!saved.contains("stale"), "{saved:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn choices_generalize_by_reading_key() {
    let mut learner = FrequencyLearner::default();
    // `wod` 下选的 我的：字面键与读音键各记一份
    learner.record_choice("wod", "wode", "我的");
    assert_eq!(learner.choice_weight("wod", "我的"), 1);
    // 换个打法把音节打全：读音键在记录侧已写好，查询按字面键直接命中
    assert_eq!(learner.choice_weight("wode", "我的"), 1);
    // 别的词不受影响
    assert_eq!(learner.choice_weight("wode", "沃德"), 0);
    // 打一半的短查询不带走更长输入下的选择：`yiyi` 选的 意义 不冒到 `yiy` 上
    //（`yiy` 是用户选 一样 的地方，长输入的历史不该隔串压它）
    learner.record_choice("yiyi", "yiyi", "意义");
    assert_eq!(learner.choice_weight("yiy", "意义"), 0);
    // 双字母简拼也泛化到全拼读音（`sm` 选的 上面，`shangmian` 再打认账）
    learner.record_choice("sm", "shangmian", "上面");
    assert_eq!(learner.choice_weight("shangmian", "上面"), 1);
    // 单字母简拼不泛化：`g` 选的 该 不进 `gai` 键（那里是用户认真打 改 的地方）
    learner.record_choice("g", "gai", "该");
    assert_eq!(learner.choice_weight("gai", "该"), 0);
    assert_eq!(learner.choice_weight("g", "该"), 1);
    // 撤销把两个键一起退掉
    learner.unrecord_choice("wod", "wode", "我的");
    assert_eq!(learner.choice_weight("wod", "我的"), 0);
    assert_eq!(learner.choice_weight("wode", "我的"), 0);
    // 与撤销无关的记录还在：意义 / 上面（两条键）/ 该
    assert_eq!(learner.choice_count(), 4);
}

#[test]
fn retracting_generalized_choices_is_persisted_after_an_earlier_save() {
    let dir = std::env::temp_dir().join(format!("qingjian-choice-retract-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("frequency.tsv");
    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner.record_choice("wod", "wode", "我的");
    learner.flush();
    learner.unrecord_choice("wod", "wode", "我的");
    learner.flush();
    let restored = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(restored.choice_weight("wod", "我的"), 0);
    assert_eq!(restored.choice_weight("wode", "我的"), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_choices_migrate_once_with_three_seeds_per_active_total() {
    let dir = TestDirectory::new("preference-migration");
    let path = dir.path().join("user.tsv");
    let choices_path = FrequencyLearner::choices_path(&path);
    std::fs::write(
        &choices_path,
        "ba\t吧\t1\nba\t把\t1\nba\t<raw>\t20\nma\t吗\t399\nma\t嘛\t1\n",
    )
    .unwrap();

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(learner.choice_weight("ba", "吧"), 1);
    assert_eq!(learner.choice_weight("ba", "把"), 1);
    assert_eq!(learner.raw_count("ba"), 20);
    assert_close(learner.preference_weight("ba", "吧"), 3.0);
    assert_close(learner.preference_weight("ba", "把"), 3.0);
    assert_close(learner.preference_weight("ba", RAW_MARK), 0.0);
    assert_close(learner.preference_weight("ma", "吗"), 5.985);
    assert_close(learner.preference_weight("ma", "嘛"), 0.015);
    learner.record_preference("ba", "", "吧", 1.0).unwrap();
    assert_close(learner.preference_weight("ba", "吧"), 3.4);
    assert_close(learner.preference_weight("ba", "把"), 2.4);

    learner.flush();
    assert!(FrequencyLearner::preferences_path(&path).exists());
    let before = FrequencyLearner::from_path(&path).unwrap();
    assert_close(before.preference_weight("ba", "吧"), 3.4);
    assert_close(before.preference_weight("ma", "吗"), 5.985);

    std::fs::write(&choices_path, "ba\t吧\t50\nma\t吗\t1\nba\t<raw>\t20\n").unwrap();
    let after = FrequencyLearner::from_path(&path).unwrap();
    assert_close(after.preference_weight("ba", "吧"), 3.4);
    assert_close(after.preference_weight("ma", "吗"), 5.985);
}

#[test]
fn existing_empty_preferences_file_is_a_completed_migration_marker() {
    let dir = TestDirectory::new("preference-empty-marker");
    let path = dir.path().join("user.tsv");
    let choices_path = FrequencyLearner::choices_path(&path);
    let preferences_path = FrequencyLearner::preferences_path(&path);
    std::fs::write(&choices_path, "ba\t吧\t9\nba\t<raw>\t2\n").unwrap();
    std::fs::File::create(&preferences_path).unwrap();

    let learner = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(learner.choice_weight("ba", "吧"), 9);
    assert_eq!(learner.raw_count("ba"), 2);
    assert_close(learner.preference_weight("ba", "吧"), 0.0);
}

#[test]
fn preferences_round_trip_and_exact_token_rollback_restores_remaining_evidence() {
    let dir = TestDirectory::new("preference-round-trip");
    let path = dir.path().join("user.tsv");
    let mut learner = FrequencyLearner::from_path(&path).unwrap();

    let first = learner.record_preference("ba", "", "吧", 1.0).unwrap();
    let second = learner.record_preference("ba", "", "吧", 1.0).unwrap();
    assert_ne!(first, second);
    assert_close(learner.preference_weight("ba", "吧"), 1.8);
    learner.flush();

    let mut restored = FrequencyLearner::from_path(&path).unwrap();
    assert_close(restored.preference_weight("ba", "吧"), 1.8);
    restored.unrecord_preference("ba", "", second);
    // 第二条选择从未发生过时，第一条恢复原强度，不带撤销后的额外 0.8。
    assert_close(restored.preference_weight("ba", "吧"), 1.0);
    restored.flush();

    let mut restored = FrequencyLearner::from_path(&path).unwrap();
    assert_close(restored.preference_weight("ba", "吧"), 1.0);
    assert_eq!(restored.preferences.get("ba").unwrap()[0].token, first);
    let next = restored.record_preference("ba", "", "吧", 1.0).unwrap();
    assert_eq!(next, 3, "restart must not reuse the retracted token");
}

#[test]
fn retracting_the_latest_choice_restores_prior_evidence_without_extra_decay() {
    let mut learner = FrequencyLearner::default();
    let first = learner.record_preference("ba", "", "吧", 1.0).unwrap();
    let second = learner.record_preference("ba", "", "吧", 1.0).unwrap();
    let third = learner.record_preference("ba", "", "吧", 1.0).unwrap();
    assert_close(learner.preference_weight("ba", "吧"), 2.44);
    learner.unrecord_preference("ba", "", third);
    assert_close(learner.preference_weight("ba", "吧"), 1.8);
    learner.unrecord_preference("ba", "", second);
    assert_close(learner.preference_weight("ba", "吧"), 1.0);
    learner.unrecord_preference("ba", "", first);
    assert_close(learner.preference_weight("ba", "吧"), 0.0);
}

#[test]
fn migration_seed_group_is_not_decayed_by_its_own_members() {
    let mut learner = FrequencyLearner::default();
    learner.today.set(crate::frequency_learner::decay::today());
    learner.load_choices("ma\t吗\t2\nma\t嘛\t1\nma\t<raw>\t4\n");
    learner.migrate_choices_to_preferences(learner.today.get());
    assert_close(learner.preference_weight("ma", "吗"), 4.0);
    assert_close(learner.preference_weight("ma", "嘛"), 2.0);
    assert_eq!(learner.preferences.get("ma").unwrap().len(), 2);
}

#[test]
fn preference_history_uses_both_retention_and_time_decay() {
    let mut learner = FrequencyLearner::default();
    learner.record_preference("ba", "", "吧", 1.0).unwrap();
    learner.record_preference("ba", "", "吧", 1.0).unwrap();
    assert_close(learner.preference_weight("ba", "吧"), 1.8);

    let now = learner.today.get();
    let events = learner.preferences.get_mut("ba").unwrap();
    events[0].day = now.saturating_sub(30);
    events[1].day = now;
    // 第一条先乘 0.8，再过 30 天再减半；第二条只经历时间衰减。
    assert_close(learner.preference_weight("ba", "吧"), 1.4);
}

#[test]
fn generalized_preference_uses_one_token_and_is_removed_from_both_keys() {
    let mut learner = FrequencyLearner::default();
    let token = learner
        .record_preference("wod", "wode", "我的", 2.0)
        .unwrap();
    assert_close(learner.preference_weight("wod", "我的"), 2.0);
    assert_close(learner.preference_weight("wode", "我的"), 2.0);
    let other = learner.record_preference("wode", "", "沃德", 1.0).unwrap();
    assert_ne!(token, other);

    learner.unrecord_preference("wod", "wode", token);
    assert_close(learner.preference_weight("wod", "我的"), 0.0);
    assert_close(learner.preference_weight("wode", "我的"), 0.0);
    assert_close(learner.preference_weight("wode", "沃德"), 1.0);

    learner.unrecord_preference("wode", "", other);
    assert_close(learner.preference_weight("wode", "沃德"), 0.0);
}

#[test]
fn preference_events_are_bounded_per_key_and_reject_invalid_strength() {
    let mut learner = FrequencyLearner::default();
    assert!(learner.record_preference("ba", "", "", 1.0).is_none());
    assert!(learner.record_preference("", "", "吧", 1.0).is_none());
    assert!(
        learner
            .record_preference("ba", "", "吧", f64::NAN)
            .is_none()
    );
    assert!(learner.record_preference("ba", "", "吧", 0.0).is_none());

    for _ in 0..(MAX_EVENTS_PER_KEY + 8) {
        learner.record_preference("ba", "", "吧", 1.0).unwrap();
    }
    learner.record_preference("other", "", "他", 1.0).unwrap();
    assert_eq!(
        learner.preferences.get("ba").unwrap().len(),
        MAX_EVENTS_PER_KEY
    );
    let retained = (0..MAX_EVENTS_PER_KEY)
        .map(|age| HISTORY_RETENTION.powi(age as i32))
        .sum();
    assert_close(learner.preference_weight("ba", "吧"), retained);
    assert_close(learner.preference_weight("other", "他"), 1.0);
}

#[test]
fn refresh_preference_clock_updates_day_decay_without_a_write() {
    let mut learner = FrequencyLearner::default();
    learner.record_preference("ba", "", "吧", 1.0).unwrap();
    let recorded_day = learner.today.get().saturating_sub(30);
    learner.preferences.get_mut("ba").unwrap()[0].day = recorded_day;
    learner.today.set(recorded_day);
    assert_close(learner.preference_weight("ba", "吧"), 1.0);
    learner.refresh_preference_clock();
    assert_close(learner.preference_weight("ba", "吧"), 0.5);
}

#[test]
fn forgetting_text_and_english_also_removes_preference_events() {
    let dir = TestDirectory::new("preference-forget");
    let path = dir.path().join("user.tsv");
    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    learner
        .record_preference("kaifa", "kaifa", "开发", 2.0)
        .unwrap();
    learner.record_preference("gist", "", "Gist", 1.0).unwrap();
    learner.record_choice("gist", "", "Gist");
    learner.record_choice("prefix", "", "GIST");
    learner.learn_english("Gist");

    let forgotten = learner.forget("开发");
    assert!(forgotten.learning);
    assert_close(learner.preference_weight("kaifa", "开发"), 0.0);
    assert!(learner.forget_english("gist"));
    assert_close(learner.preference_weight("gist", "Gist"), 0.0);
    assert_eq!(learner.choice_weight("gist", "Gist"), 0);
    assert_eq!(learner.choice_weight("prefix", "GIST"), 0);

    learner.flush();
    let restored = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(restored.choice_weight("gist", "Gist"), 0);
    assert_eq!(restored.choice_weight("prefix", "GIST"), 0);
    assert_close(restored.preference_weight("gist", "Gist"), 0.0);
}

mod preferences;
