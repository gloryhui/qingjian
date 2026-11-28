//! 偏好表的迁移边界、坏行恢复与全局容量回归。

use super::{TestDirectory, assert_close};
use crate::frequency_learner::decay;
use crate::frequency_learner::preferences::MAX_PREFERENCE_KEYS;
use crate::frequency_learner::{FrequencyLearner, USER_CHOICES_FILE};
use qingjian_core::Learner;

#[test]
fn empty_legacy_choices_are_migrated_to_an_empty_table_marker() {
    let dir = TestDirectory::new("preference-empty-migration");
    let path = dir.path().join("user.tsv");
    let choices_path = path.with_file_name(USER_CHOICES_FILE);
    let preferences_path = FrequencyLearner::preferences_path(&path);
    std::fs::write(&choices_path, "").unwrap();

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert!(learner.preferences_dirty);
    learner.flush();
    assert!(preferences_path.exists());

    std::fs::write(&choices_path, "ba\t吧\t9\n").unwrap();
    let restored = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(restored.choice_weight("ba", "吧"), 9);
    assert_close(restored.preference_weight("ba", "吧"), 0.0);
}

#[test]
fn preference_tables_are_bounded_globally_without_touching_legacy_choices() {
    let dir = TestDirectory::new("preference-global-limit");
    let path = dir.path().join("user.tsv");
    let choices_path = path.with_file_name(USER_CHOICES_FILE);
    let choices = (0..=MAX_PREFERENCE_KEYS)
        .map(|index| format!("k{index}\t词{index}\t1\n"))
        .collect::<String>();
    std::fs::write(&choices_path, choices).unwrap();

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(learner.preferences.len(), MAX_PREFERENCE_KEYS);
    assert_eq!(learner.choice_count(), MAX_PREFERENCE_KEYS + 1);
    assert!(
        learner
            .record_preference("new-key", "", "新", 3.0)
            .is_some()
    );
    assert_close(learner.preference_weight("new-key", "新"), 3.0);
    assert_eq!(learner.preferences.len(), MAX_PREFERENCE_KEYS);
    learner.flush();
    let restored = FrequencyLearner::from_path(&path).unwrap();
    assert_eq!(restored.preferences.len(), MAX_PREFERENCE_KEYS);
    assert_eq!(restored.choice_count(), MAX_PREFERENCE_KEYS + 1);
}

#[test]
fn preference_file_skips_bad_rows_and_keeps_the_largest_token() {
    let dir = TestDirectory::new("preference-corrupt");
    let path = dir.path().join("user.tsv");
    let preferences_path = FrequencyLearner::preferences_path(&path);
    let today = decay::today();
    std::fs::write(
        &preferences_path,
        format!(
            "# header\n\
             ba\t7\t0\t吧\t1.5\t{today}\n\
             bad row\n\
             ba\t7\t0\t吧\t2.0\t{today}\n\
             wode\t9\t0\t我的\tNaN\t{today}\n\
             wode\t10\t0\t我的\t1.0\t{today}\n"
        ),
    )
    .unwrap();

    let mut learner = FrequencyLearner::from_path(&path).unwrap();
    assert_close(learner.preference_weight("ba", "吧"), 1.5);
    assert_close(learner.preference_weight("wode", "我的"), 1.0);
    assert!(learner.preferences_dirty);
    let next = learner.record_preference("new", "", "新", 1.0).unwrap();
    assert_eq!(next, 11);
    learner.flush();
}

#[test]
fn historic_homophone_can_be_demoted_by_recent_deliberate_choices() {
    use qingjian_core::{Engine, SelectionIntent};
    use qingjian_dictionary::Dictionary;

    let dir = TestDirectory::new("preference-engine-ranking");
    let path = dir.path().join("user.tsv");
    std::fs::write(&path, "嘛\t60\n吗\t20\n").unwrap();
    std::fs::write(
        FrequencyLearner::choices_path(&path),
        "ma\t嘛\t60\nma\t吗\t20\nma\t妈\t8\n",
    )
    .unwrap();
    let dictionary = || Dictionary::parse("嘛\tma\t90000\n吗\tma\t10000\n妈\tma\t1000\n").unwrap();
    let mut engine = Engine::new(dictionary())
        .with_learner(Box::new(FrequencyLearner::from_path(&path).unwrap()));
    engine.set_input("ma");
    assert_eq!(engine.query().unwrap().candidates.items[0].text, "嘛");
    for _ in 0..2 {
        let query = engine.query().unwrap();
        let selected = query
            .candidates
            .items
            .iter()
            .find(|c| c.text == "吗")
            .unwrap();
        engine.commit_with_intent(selected, SelectionIntent::Alternative);
        engine.set_input("ma");
        if engine.query().unwrap().candidates.items[0].text == "吗" {
            break;
        }
    }
    assert_eq!(engine.query().unwrap().candidates.items[0].text, "吗");
    engine.learner_mut().flush();
    let mut restored = Engine::new(dictionary())
        .with_learner(Box::new(FrequencyLearner::from_path(&path).unwrap()));
    restored.set_input("ma");
    assert_eq!(restored.query().unwrap().candidates.items[0].text, "吗");
}
