//! 一次刷新对应用 marked text 的动作。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::imk::controller) enum MarkedTextAction<'a> {
    Set(&'a str, usize),
    Hidden,
    Clear,
}
