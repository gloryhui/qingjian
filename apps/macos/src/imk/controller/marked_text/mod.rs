//! 应用侧 marked text：选择窗口占位、行内文本或清空。

mod action;
mod select;

pub(super) use action::MarkedTextAction;
pub(super) use select::{HIDDEN_MARKED_TEXT, marked_text_action};

#[cfg(test)]
mod tests;
