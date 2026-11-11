//! 按输入语言、拼音显示方式与组句状态选择 marked text。

use super::MarkedTextAction;

/// 拼音只在候选窗口显示时，活跃中文组句交给应用的 marked text 占位。
pub(in crate::imk::controller) const HIDDEN_MARKED_TEXT: &str = "\u{200B}";

pub(in crate::imk::controller) fn marked_text_action(
    marked: &str,
    cursor: usize,
    inline: bool,
    active_chinese_composition: bool,
) -> MarkedTextAction<'_> {
    if !active_chinese_composition {
        MarkedTextAction::Clear
    } else if inline {
        MarkedTextAction::Set(marked, cursor)
    } else if marked.is_empty() {
        MarkedTextAction::Clear
    } else {
        MarkedTextAction::Hidden
    }
}
