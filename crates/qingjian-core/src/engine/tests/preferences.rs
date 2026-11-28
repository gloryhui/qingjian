//! 候选确认方式、分段事务和撤销对有效偏好的影响。

use super::*;
use crate::SelectionIntent;

type PreferenceEvent = (u64, String, String, f64);

#[derive(Default)]
struct PreferenceLearner {
    next: u64,
    events: Arc<Mutex<Vec<PreferenceEvent>>>,
}

impl Learner for PreferenceLearner {
    fn record(&mut self, _: &Candidate) {}

    fn weight(&self, _: &str) -> u32 {
        0
    }

    fn record_preference(
        &mut self,
        input: &str,
        _: &str,
        text: &str,
        strength: f64,
    ) -> Option<u64> {
        self.next += 1;
        self.events
            .lock()
            .unwrap()
            .push((self.next, input.to_owned(), text.to_owned(), strength));
        Some(self.next)
    }

    fn unrecord_preference(&mut self, _: &str, _: &str, token: u64) {
        self.events.lock().unwrap().retain(|event| event.0 != token);
    }
}

fn candidate(engine: &mut Engine, input: &str, text: &str) -> Candidate {
    engine.set_input(input);
    engine
        .query()
        .unwrap()
        .candidates
        .items
        .into_iter()
        .find(|c| c.text == text)
        .unwrap()
}

#[test]
fn selection_intent_controls_learning_strength_and_privacy() {
    let learner = PreferenceLearner::default();
    let events = learner.events.clone();
    let mut engine = engine().with_learner(Box::new(learner));
    for intent in [
        SelectionIntent::Default,
        SelectionIntent::Explicit,
        SelectionIntent::Alternative,
        SelectionIntent::Automatic,
    ] {
        let selected = candidate(&mut engine, "kaifa", "开发");
        engine.commit_with_intent(&selected, intent);
    }
    let selected = candidate(&mut engine, "kaifa", "开发");
    engine.set_private(true);
    engine.commit_with_intent(&selected, SelectionIntent::Alternative);
    let strengths: Vec<_> = events.lock().unwrap().iter().map(|event| event.3).collect();
    assert_eq!(strengths, [1.0, 2.0, 3.0, 0.25]);
}

#[test]
fn staged_selection_learns_only_when_confirmed() {
    let learner = PreferenceLearner::default();
    let events = learner.events.clone();
    let mut engine = engine().with_learner(Box::new(learner));
    let selected = candidate(&mut engine, "kaifabu", "开发");
    assert_eq!(
        engine.select_candidate_with_intent(&selected, SelectionIntent::Alternative),
        None
    );
    assert!(events.lock().unwrap().is_empty());
    assert!(engine.undo_selection());
    assert!(events.lock().unwrap().is_empty());
    let selected = candidate(&mut engine, "kaifabu", "开发");
    assert_eq!(
        engine.select_candidate_with_intent(&selected, SelectionIntent::Alternative),
        None
    );
    let tail = engine
        .query()
        .unwrap()
        .candidates
        .items
        .into_iter()
        .find(|c| c.text == "不")
        .unwrap();
    assert_eq!(
        engine
            .select_candidate_with_intent(&tail, SelectionIntent::Default)
            .as_deref(),
        Some("开发不")
    );
    let events = events.lock().unwrap();
    assert_eq!(events[0].1, "kaifa");
    assert_eq!(events[0].3, 3.0);
    assert_eq!(events[1].1, "bu");
    assert_eq!(events[1].3, 1.0);
}

#[test]
fn correcting_an_erased_candidate_withdraws_the_old_event() {
    let learner = PreferenceLearner::default();
    let events = learner.events.clone();
    let mut engine = engine().with_learner(Box::new(learner));
    let wrong = candidate(&mut engine, "kaif", "开放");
    engine.commit_with_intent(&wrong, SelectionIntent::Default);
    engine.note_backspace();
    engine.note_backspace();
    let right = candidate(&mut engine, "kaif", "开发");
    engine.commit_with_intent(&right, SelectionIntent::Default);
    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].2, "开发");
    assert_eq!(events[0].3, 3.0);
}
