//! marked text 选择与生命周期边界回归。

use super::{HIDDEN_MARKED_TEXT, MarkedTextAction, marked_text_action};

#[test]
fn window_only_chinese_composition_sets_the_hidden_placeholder() {
    assert_eq!(
        marked_text_action("nihao", 5, false, true),
        MarkedTextAction::Hidden
    );
    assert_eq!(HIDDEN_MARKED_TEXT, "\u{200B}");
}

#[test]
fn inactive_or_english_composition_always_clears_marked_text() {
    for inline in [false, true] {
        assert_eq!(
            marked_text_action("nihao", 5, inline, false),
            MarkedTextAction::Clear
        );
    }
}

#[test]
fn inline_composition_keeps_the_engine_text_and_cursor_unchanged() {
    assert_eq!(
        marked_text_action("NiHao", 3, true, true),
        MarkedTextAction::Set("NiHao", 3)
    );
}

#[test]
fn an_empty_window_composition_clears_instead_of_adding_zero_width_text() {
    assert_eq!(
        marked_text_action("", 0, false, true),
        MarkedTextAction::Clear
    );
}
