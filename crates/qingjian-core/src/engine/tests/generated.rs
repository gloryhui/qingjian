//! 生成型快捷候选：`vuuid` / `uuid` 与 `ts` 的稳定性、生命周期和输入键边界。

use super::*;

fn texts_of(engine: &Engine) -> Vec<String> {
    engine
        .query()
        .unwrap()
        .candidates
        .items
        .into_iter()
        .map(|candidate| candidate.text)
        .collect()
}

#[test]
fn expression_uuid_is_stable_and_the_uppercase_form_commits_verbatim() {
    let mut engine = engine();
    engine.set_input("vuuid");
    let first = texts_of(&engine);
    assert_eq!(first.len(), 4, "{first:?}");
    assert_eq!(&first[0][14..15], "4");
    assert_eq!(&first[1][14..15], "7");
    assert_eq!(first[2], first[0].to_ascii_uppercase());
    assert_eq!(first[3], first[0].replace('-', ""));
    assert_eq!(texts_of(&engine), first);
    assert!(!engine.expression_input('2'));

    let upper = engine.query().unwrap().candidates.items[2].clone();
    assert_eq!(engine.commit(&upper), first[2]);
    assert!(engine.composition().is_empty());
}

#[test]
fn expression_timestamp_is_stable_and_digits_select() {
    let mut engine = engine();
    engine.set_input("vts");
    let first = texts_of(&engine);
    assert_eq!(first.len(), 4, "{first:?}");
    assert!(first[0].bytes().all(|byte| byte.is_ascii_digit()));
    assert!(first[1].ends_with('Z'));
    assert!(first[2].bytes().all(|byte| byte.is_ascii_digit()));
    assert!(first[3].contains('T'));
    std::thread::sleep(std::time::Duration::from_millis(2));
    assert_eq!(texts_of(&engine), first);
    assert!(!engine.expression_input('1'));
}

#[test]
fn vnow_offsets_still_accept_digits_and_separators() {
    let mut engine = engine();
    engine.set_input("vnow");
    for c in ['4', '+', '-', ';', ':', '：'] {
        assert!(engine.expression_input(c), "{c}");
    }
}

#[test]
fn editing_or_clearing_inside_the_same_composition_refreshes_uuid() {
    let mut engine = engine();
    engine.set_input("vuuid");
    let first = texts_of(&engine);
    engine.backspace();
    engine.push('d');
    let edited = texts_of(&engine);
    assert_ne!(edited[0], first[0]);

    engine.clear();
    engine.set_input("vuuid");
    let after_clear = texts_of(&engine);
    assert_ne!(after_clear[0], edited[0]);

    engine.discard_input();
    engine.set_input("vuuid");
    let after_discard = texts_of(&engine);
    assert_ne!(after_discard[0], after_clear[0]);
}

#[test]
fn generated_cache_travels_with_its_session() {
    let mut engine = engine();
    let mut first_session = EngineSession::default();
    let mut second_session = EngineSession::default();

    engine.set_input("vts");
    let timestamp = texts_of(&engine);
    engine.swap_session(&mut first_session);

    engine.set_input("vuuid");
    let uuid = texts_of(&engine);
    engine.swap_session(&mut second_session);

    engine.swap_session(&mut first_session);
    assert_eq!(texts_of(&engine), timestamp);
    engine.swap_session(&mut second_session);
    assert_eq!(texts_of(&engine), uuid);

    second_session.discard_input();
    engine.swap_session(&mut second_session);
    assert!(engine.composition().is_empty());
}

#[test]
fn bare_uuid_does_not_need_an_english_word_and_preserves_typed_case() {
    let mut engine = engine();
    engine.set_input("uuid");
    assert!(engine.question_mode());
    let full_pinyin = texts_of(&engine);
    assert_eq!(full_pinyin.len(), 4, "{full_pinyin:?}");

    let mut engine = xiaohe();
    engine.set_input("Uuid");
    assert!(engine.question_mode());
    let query = engine.query().unwrap();
    assert_eq!(query.marked_text(), "Uuid");
    assert_eq!(query.candidates.items.len(), 4);
    let upper = query.candidates.items[2].clone();
    let expected = upper.text.clone();
    assert!(expected.chars().all(|c| !c.is_ascii_lowercase()));
    assert_eq!(engine.commit(&upper), expected);
}

#[test]
fn shifted_shuangpin_expression_uuid_keeps_preedit_and_commit_case() {
    let mut engine = xiaohe();
    engine.set_input("Vuuid");
    assert!(engine.expression_mode());
    let query = engine.query().unwrap();
    assert_eq!(query.marked_text(), "Vuuid");
    let upper = query.candidates.items[2].clone();
    let expected = upper.text.clone();
    assert!(expected.chars().all(|c| !c.is_ascii_lowercase()));
    assert_eq!(engine.commit(&upper), expected);
}

#[test]
fn two_page_word_limit_keeps_shortcut_tails_reachable() {
    let dictionary = format!("{SAMPLE}日期\tri qi\t10000\n");
    let mut engine = Engine::new(Dictionary::parse(&dictionary).unwrap());
    engine.set_word_candidate_limit(Some(3));
    engine.set_input("rq");
    let query = engine.query().unwrap().candidates.items;
    let shortcut_positions: Vec<usize> = query
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            (candidate.kind == CandidateKind::Shortcut).then_some(index)
        })
        .collect();
    assert_eq!(&shortcut_positions[..3], [1, 2, 3]);
    assert!(shortcut_positions[3] > 3, "{shortcut_positions:?}");

    engine.set_input("vnow");
    let generated = engine.query().unwrap().candidates.items;
    assert!(
        generated
            .iter()
            .all(|candidate| candidate.kind == CandidateKind::Shortcut)
    );
}

#[test]
fn two_page_word_limit_still_drops_extra_words_but_keeps_single_characters() {
    let dictionary = concat!(
        "开发者\tkai\t10000\n",
        "开发\tkai\t9000\n",
        "开饭\tkai\t8000\n",
        "开\tkai\t7000\n",
        "凯\tkai\t6000\n",
        "慨\tkai\t5000\n",
    );
    let mut engine = Engine::new(Dictionary::parse(dictionary).unwrap());
    engine.set_input("kai");
    let unrestricted = engine.query().unwrap().candidates.items;
    let tail_words: Vec<String> = unrestricted
        .iter()
        .enumerate()
        .filter(|(index, candidate)| {
            *index >= 2
                && matches!(candidate.kind, CandidateKind::Chinese | CandidateKind::Code)
                && candidate.text.chars().count() > 1
        })
        .map(|(_, candidate)| candidate.text.clone())
        .collect();
    let singles: Vec<String> = unrestricted
        .iter()
        .enumerate()
        .filter(|(index, candidate)| {
            *index >= 2
                && matches!(candidate.kind, CandidateKind::Chinese | CandidateKind::Code)
                && candidate.text.chars().count() == 1
        })
        .map(|(_, candidate)| candidate.text.clone())
        .collect();
    assert!(!tail_words.is_empty(), "{unrestricted:?}");
    assert!(!singles.is_empty(), "{unrestricted:?}");

    engine.set_word_candidate_limit(Some(2));
    let limited = engine.query().unwrap().candidates.items;
    assert!(limited.len() > 2, "{limited:?}");
    for word in tail_words {
        assert!(
            limited.iter().all(|candidate| candidate.text != word),
            "limited={limited:?}"
        );
    }
    for single in singles {
        assert!(
            limited.iter().any(|candidate| candidate.text == single),
            "limited={limited:?}"
        );
    }
}

#[test]
fn parameterized_shortcuts_preserve_existing_generation_and_key_routing() {
    let mut engine = engine();
    engine.set_input("vts");
    assert!(!engine.expression_input('1'));
    assert!(engine.expression_input(';'));
    engine.set_input("vts;1969.12.31.23.59.59.500");
    assert!(!texts_of(&engine).is_empty());
    assert!(engine.expression_input('1'));
    engine.set_input("vbit;8u;255+1");
    assert_eq!(texts_of(&engine)[0], "0");
    engine.set_input("vbase;128;16");
    assert!(texts_of(&engine).iter().any(|s| s.contains("80")));
    engine.set_input("vstat;1;2;3");
    assert!(!texts_of(&engine).is_empty());
    engine.set_input("vstat;nan;1");
    assert!(texts_of(&engine).is_empty());
    engine.set_input("vcol;");
    assert!(engine.expression_input('#'));
    engine.set_input("vcol;#ff8800");
    assert!(!texts_of(&engine).is_empty());
}

#[test]
fn calendar_priority_is_opt_in_and_preserves_word_candidates() {
    let mut engine = Engine::new(Dictionary::parse("日期\tri qi\t10000\n").unwrap());
    engine.set_input("rq");
    let normal = engine.query().unwrap().candidates.items;
    assert_eq!(normal[0].text, "日期");
    engine.set_calendar_shortcuts_first(true);
    engine.set_word_candidate_limit(Some(2));
    let first = engine.query().unwrap().candidates.items;
    assert_eq!(first[0].kind, CandidateKind::Shortcut);
    assert!(first.iter().any(|c| c.text == "日期"));
}
